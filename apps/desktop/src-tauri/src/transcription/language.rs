use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct LanguageDecision {
    pub detected_language: Option<String>,
    pub language_confidence: f32,
    pub is_uncertain: bool,
    pub raw_top_language: Option<String>,
}

/// Normalizes Whisper language labels (both ISO codes and English full names) into ISO 639-1.
pub fn normalize_language_code(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_lowercase();
    if trimmed.is_empty() || trimmed == "auto" || trimmed == "unknown" {
        return None;
    }
    let mapped = match trimmed.as_str() {
        "english" | "en" => "en",
        "hindi" | "hi" => "hi",
        "bengali" | "bangla" | "bn" => "bn",
        "spanish" | "es" => "es",
        "french" | "fr" => "fr",
        "german" | "de" => "de",
        "japanese" | "ja" => "ja",
        "chinese" | "mandarin" | "zh" => "zh",
        "tamil" | "ta" => "ta",
        "telugu" | "te" => "te",
        "marathi" | "mr" => "mr",
        "gujarati" | "gu" => "gu",
        "urdu" | "ur" => "ur",
        "punjabi" | "pa" => "pa",
        "arabic" | "ar" => "ar",
        "portuguese" | "pt" => "pt",
        "russian" | "ru" => "ru",
        "korean" | "ko" => "ko",
        other if other.len() <= 8 && other.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => {
            other
        }
        _ => return None,
    };
    Some(mapped.to_string())
}

/// Per-track rolling tracker enforcing anti-flapping hysteresis and explicit uncertainty rules.
#[derive(Debug, Default)]
pub struct TrackLanguageTracker {
    active_language: Option<String>,
    active_confidence: f32,
}

impl TrackLanguageTracker {
    pub fn reset(&mut self) {
        self.active_language = None;
        self.active_confidence = 0.0;
    }

    pub fn active_language(&self) -> Option<&str> {
        self.active_language.as_deref()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn resolve(
        &mut self,
        language_mode: &str,
        preferred_languages: &[String],
        raw_detected_lang: Option<&str>,
        raw_detected_prob: Option<f32>,
        lang_probs: &HashMap<String, f32>,
        voiced_duration_ms: i64,
        text: &str,
        no_speech_prob: Option<f32>,
        confidence_threshold: f32,
    ) -> LanguageDecision {
        // Manual single-language lock
        if language_mode == "manual" {
            let forced = preferred_languages
                .first()
                .and_then(|c| normalize_language_code(c));
            if let Some(lang) = forced {
                let raw_conf = raw_detected_prob.unwrap_or(0.95).clamp(0.0, 1.0);
                self.active_language = Some(lang.clone());
                self.active_confidence = raw_conf;
                return LanguageDecision {
                    detected_language: Some(lang.clone()),
                    language_confidence: raw_conf,
                    is_uncertain: false,
                    raw_top_language: Some(lang),
                };
            }
        }

        // Reject high no_speech_prob or empty lexical content as uncertain
        let lexical_chars = text.chars().filter(|c| c.is_alphanumeric()).count();
        if lexical_chars == 0 || no_speech_prob.unwrap_or(0.0) > 0.75 {
            return LanguageDecision {
                detected_language: None,
                language_confidence: raw_detected_prob.unwrap_or(0.0).clamp(0.0, 1.0),
                is_uncertain: true,
                raw_top_language: raw_detected_lang.and_then(normalize_language_code),
            };
        }

        // Gather candidate scores normalized to ISO codes
        let mut scores: HashMap<String, f32> = HashMap::new();
        for (k, v) in lang_probs {
            if let Some(norm) = normalize_language_code(k) {
                let entry = scores.entry(norm).or_insert(0.0);
                if *v > *entry {
                    *entry = *v;
                }
            }
        }
        let raw_top_norm = raw_detected_lang.and_then(normalize_language_code);
        if let Some(ref top) = raw_top_norm {
            let p = raw_detected_prob.unwrap_or(0.0);
            let entry = scores.entry(top.clone()).or_insert(0.0);
            if p > *entry {
                *entry = p;
            }
        }

        if scores.is_empty() {
            return LanguageDecision {
                detected_language: None,
                language_confidence: 0.0,
                is_uncertain: true,
                raw_top_language: raw_top_norm,
            };
        }

        // Preferred languages prior (+0.10) + sticky hysteresis (+0.12)
        let preferred_norm: Vec<String> = preferred_languages
            .iter()
            .filter_map(|p| normalize_language_code(p))
            .collect();

        let mut best_lang = String::new();
        let mut best_adj_score = -1.0f32;
        let mut best_raw_prob = 0.0f32;

        for (lang, &raw_prob) in &scores {
            let mut adj = raw_prob;
            if preferred_norm.iter().any(|p| p == lang) {
                adj += 0.10;
            }
            if self.active_language.as_deref() == Some(lang.as_str()) {
                adj += 0.12;
            }
            if adj > best_adj_score {
                best_adj_score = adj;
                best_lang = lang.clone();
                best_raw_prob = raw_prob;
            }
        }

        let word_count = text.split_whitespace().count();
        let is_short_clip = voiced_duration_ms < 2_500 || word_count < 3;
        let very_short = voiced_duration_ms < 1_200;

        // Anti-flapping rule for short interjections
        if let Some(prev) = self.active_language.clone() {
            if best_lang != prev && is_short_clip && best_raw_prob < 0.80 {
                // Keep previous active track language ONLY if raw prob isn't completely garbage;
                // if short clip probability is below confidence floor, mark uncertain instead of flapping.
                let prev_prob = scores.get(&prev).copied().unwrap_or(0.0);
                if prev_prob >= 0.18 {
                    let conf = (prev_prob.max(self.active_confidence * 0.7)).clamp(0.0, 1.0);
                    return LanguageDecision {
                        detected_language: Some(prev),
                        language_confidence: conf,
                        is_uncertain: false,
                        raw_top_language: raw_top_norm,
                    };
                }
            }
        }

        // Script sanity boost when Whisper outputs Devanagari / Bengali script explicitly
        let has_devanagari = text.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c));
        let has_bengali = text.chars().any(|c| ('\u{0980}'..='\u{09FF}').contains(&c));

        let calibrated_prob = if (best_lang == "hi" && has_devanagari)
            || (best_lang == "bn" && has_bengali)
        {
            best_raw_prob.max(0.75)
        } else {
            best_raw_prob
        };

        // Explicit uncertainty guardrail
        if calibrated_prob < confidence_threshold
            || (very_short && calibrated_prob < 0.65)
        {
            return LanguageDecision {
                detected_language: None,
                language_confidence: calibrated_prob.clamp(0.0, 1.0),
                is_uncertain: true,
                raw_top_language: raw_top_norm,
            };
        }

        self.active_language = Some(best_lang.clone());
        self.active_confidence = calibrated_prob;

        LanguageDecision {
            detected_language: Some(best_lang),
            language_confidence: calibrated_prob.clamp(0.0, 1.0),
            is_uncertain: false,
            raw_top_language: raw_top_norm,
        }
    }
}

pub fn contains_devanagari_script(text: &str) -> bool {
    text.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c))
}

pub fn contains_bengali_script(text: &str) -> bool {
    text.chars().any(|c| ('\u{0980}'..='\u{09FF}').contains(&c))
}

/// Detects when Whisper's Indic language head selected `"hi"` on spoken Bengali and phonetically
/// transliterated Bengali words into Devanagari/Latin script (observed on `large-v3-turbo` in auto mode).
pub fn looks_like_bengali_in_devanagari(
    text: &str,
    detected_iso: Option<&str>,
    hi_prob: f32,
    bn_prob: f32,
    preferred_languages: &[String],
) -> bool {
    let bn_enabled = preferred_languages
        .iter()
        .any(|p| p.eq_ignore_ascii_case("bn") || p.eq_ignore_ascii_case("bengali"));
    if !bn_enabled {
        return false;
    }
    if detected_iso != Some("hi") || contains_bengali_script(text) {
        return false;
    }

    let hindi_grammar_markers = [
        " है।", " है.", " हैं।", " हमें ", " करना ", " करेंगे", " करेगा", " नहीं ",
        " सभी को", " और ", " में ", " पर ", " बजे ",
    ];
    let hi_hits = hindi_grammar_markers
        .iter()
        .filter(|m| text.contains(*m))
        .count();

    let bengali_devanagari_stems = [
        "बोंधु", "बोन्धु", "बुन्धु", "बंदूरा", "बंधुरा", "आमादेर", "आमदे", "आमादे",
        "आमरा", "आमर ", "आजके", "क्यामोन", "आचेन", "आछे", "सबाई", "शोबाई",
        "एक दोंग", "एकदोंग", "कोरते", "कोरबो", "कोरे ", "कुरे ", "छी ", "छिलो",
        "हाबे", "होबे", "ताहोले", "शुक्र बार्", "वेब्साकेट", "आर्क्वान", "अमादेर",
        "पाठा", "पाठि", "पठीये", "राते ही", "राते ", "बाफर", "अनिन्दीता", "राजदीट",
        "suprabhatu", "bandhura", "bondhura",
    ];
    let lower = text.to_lowercase();
    let bn_hits = bengali_devanagari_stems
        .iter()
        .filter(|m| text.contains(*m) || lower.contains(*m))
        .count();

    if bn_hits >= 1 && hi_hits == 0 {
        return true;
    }
    if bn_prob >= 0.03 && hi_prob < 0.72 && hi_hits == 0 {
        return true;
    }
    false
}

/// Builds a concise script-preserving prompt (incorporating custom vocabulary hints cleanly)
/// without inventing transcript content. Empty on short neutral English when no custom vocab exists.
pub fn build_whisper_prompt(lang_hint: &str, custom_vocab: &[String]) -> Option<String> {
    let clean_vocab: Vec<&str> = custom_vocab
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 48)
        .take(12)
        .collect();
    let vocab_tail = if clean_vocab.is_empty() {
        "backend API, deployment, timeline, latency".to_string()
    } else {
        clean_vocab.join(", ")
    };

    match lang_hint {
        "bn" => Some(format!(
            "হ্যাঁ, আজকের মিটিংয়ে {} নিয়ে আলোচনা হচ্ছে।",
            vocab_tail
        )),
        "hi" => Some(format!(
            "हाँ, आज की मीटिंग में {} पर चर्चा हो रही है।",
            vocab_tail
        )),
        _ if !clean_vocab.is_empty() => Some(format!("Meeting vocabulary: {}.", vocab_tail)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_full_names_and_iso_codes() {
        assert_eq!(normalize_language_code("English").as_deref(), Some("en"));
        assert_eq!(normalize_language_code("hi").as_deref(), Some("hi"));
        assert_eq!(normalize_language_code("Bengali").as_deref(), Some("bn"));
        assert_eq!(normalize_language_code("unknown"), None);
    }

    #[test]
    fn detects_bengali_transliterated_in_devanagari_without_false_positiving_hindi() {
        let prefs = vec!["en".into(), "hi".into(), "bn".into()];
        // Spoken Bengali erroneously written in Devanagari by Whisper auto-detect
        assert!(looks_like_bengali_in_devanagari(
            "सुप्रभात बोंधुरा आजके आमादेर प्रोजेक्टे डेडलाइन",
            Some("hi"),
            0.29,
            0.07,
            &prefs,
        ));
        assert!(looks_like_bengali_in_devanagari(
            "सुप्रभात बोन्धुरा क्यामोन आचेन सबाई",
            Some("hi"),
            0.57,
            0.02,
            &prefs,
        ));
        // Genuine Hindi must NEVER trigger Bengali re-decode!
        assert!(!looks_like_bengali_in_devanagari(
            "सुप्रभात सभी को आज हमें डेटाबेस माइग्रेशन शाम पांच बजे तक पूरा करना है",
            Some("hi"),
            0.91,
            0.00,
            &prefs,
        ));
        assert!(!looks_like_bengali_in_devanagari(
            "हाँ बिलकुल, कल मौनिंग 10 एम तक Kubernetes deployment कम्पलीट करना है और सुभांकर production logs वेरिफाई करेगा।",
            Some("hi"),
            0.94,
            0.00,
            &prefs,
        ));
    }

    #[test]
    fn builds_script_preserving_prompts_cleanly() {
        let vocab = vec!["Kubernetes".to_string(), "WebSocket".to_string()];
        let p_bn = build_whisper_prompt("bn", &vocab).expect("bn prompt");
        assert!(contains_bengali_script(&p_bn));
        assert!(p_bn.contains("Kubernetes"));

        let p_hi = build_whisper_prompt("hi", &vocab).expect("hi prompt");
        assert!(contains_devanagari_script(&p_hi));
        assert!(p_hi.contains("WebSocket"));

        assert!(build_whisper_prompt("auto", &[]).is_none());
        assert!(build_whisper_prompt("auto", &vocab).unwrap().contains("Kubernetes"));
    }

    #[test]
    fn avoids_flapping_on_short_interjection_and_allows_sustained_switch() {
        let mut tracker = TrackLanguageTracker::default();
        let prefs = vec!["en".into(), "hi".into(), "bn".into()];

        let mut probs1 = HashMap::new();
        probs1.insert("en".into(), 0.91);
        let d1 = tracker.resolve(
            "auto",
            &prefs,
            Some("english"),
            Some(0.91),
            &probs1,
            3400,
            "Let us review the deployment timeline today.",
            Some(0.02),
            0.50,
        );
        assert_eq!(d1.detected_language.as_deref(), Some("en"));

        // Short interjection mis-scored slightly as another language should not flap
        let mut probs2 = HashMap::new();
        probs2.insert("es".into(), 0.56);
        probs2.insert("en".into(), 0.30);
        let d2 = tracker.resolve(
            "auto",
            &prefs,
            Some("es"),
            Some(0.56),
            &probs2,
            900,
            "ok sure",
            Some(0.05),
            0.50,
        );
        assert_eq!(d2.detected_language.as_deref(), Some("en"));

        // Sustained Hindi sentence should switch cleanly
        let mut probs3 = HashMap::new();
        probs3.insert("hi".into(), 0.86);
        probs3.insert("en".into(), 0.08);
        let d3 = tracker.resolve(
            "auto",
            &prefs,
            Some("hindi"),
            Some(0.86),
            &probs3,
            4200,
            "हम कल सुबह दोबारा सिंक करेंगे",
            Some(0.01),
            0.50,
        );
        assert_eq!(d3.detected_language.as_deref(), Some("hi"));
    }

    #[test]
    fn returns_none_unknown_on_low_confidence_or_noisy_clip() {
        let mut tracker = TrackLanguageTracker::default();
        let mut probs = HashMap::new();
        probs.insert("en".into(), 0.31);
        probs.insert("hi".into(), 0.29);
        let d = tracker.resolve(
            "auto",
            &["en".into(), "hi".into(), "bn".into()],
            Some("en"),
            Some(0.31),
            &probs,
            1800,
            "mumble noise",
            Some(0.25),
            0.50,
        );
        assert_eq!(d.detected_language, None);
        assert!(d.is_uncertain);
    }
}
