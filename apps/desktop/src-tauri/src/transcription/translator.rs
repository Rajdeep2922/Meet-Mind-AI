use std::path::PathBuf;

use crate::error::{AppError, AppResult};
use crate::hardware::query_live_gpu_usage;
use crate::intelligence::llama_sidecar::LlamaSidecar;
use crate::intelligence::models::{resolve_llama_server_exe, resolve_llm_model_path};
use crate::storage::StoragePaths;

const TRANSLATOR_SYSTEM_PROMPT: &str = "You are a literal meeting transcript translator. Output ONLY the exact English translation with no intro, explanation, or surrounding quotes.\n\
Rules:\n\
1. Preserve every speaker/person name cleanly in standard Latin spelling.\n\
2. Keep every English technical term, product name, number, date, deadline, and AM/PM time accurate.\n\
3. Translate Hindi, Bengali, or mixed Hinglish/Banglish (including words written in Latin script) into natural English.\n\
4. Never invent missing facts or alter the speaker's intended commitment.";

const ROMANIZED_INDIC_MARKERS: &[&str] = &[
    "kar",
    "kardate",
    "karna",
    "karo",
    "kijiye",
    "karenge",
    "karega",
    "dete",
    "kora",
    "kore",
    "korte",
    "korbo",
    "korche",
    "koro",
    "korlam",
    "hobe",
    "hocche",
    "hai",
    "nahi",
    "nhi",
    "haan",
    "bhi",
    "aaj",
    "ajke",
    "kal",
    "kalke",
    "subah",
    "raat",
    "shaam",
    "baje",
    "mera",
    "hamara",
    "hum",
    "tum",
    "amra",
    "ami",
    "tumi",
    "bhalo",
    "ache",
    "accha",
    "theek",
    "bhai",
    "usko",
    "isko",
    "pehle",
    "baad",
    "tak",
    "abhi",
    "batao",
    "bhejo",
    "bhej",
    "dega",
    "debo",
    "liye",
    "kotha",
    "shesh",
    "porjonto",
    "chilo",
    "niye",
    "diye",
];

pub fn contains_indic_script(text: &str) -> bool {
    text.chars().any(|c| {
        let u = c as u32;
        (0x0900..=0x097F).contains(&u) // Devanagari
            || (0x0980..=0x09FF).contains(&u) // Bengali
            || (0x0A00..=0x0D7F).contains(&u) // Other Indic blocks
    })
}

pub fn contains_non_latin_script(text: &str) -> bool {
    text.chars().any(|c| {
        !c.is_ascii()
            && c.is_alphabetic()
            && !matches!(
                c,
                'á' | 'à' | 'â' | 'ä' | 'é' | 'è' | 'ê' | 'ë' | 'í' | 'ì' | 'î' | 'ï'
                    | 'ó' | 'ò' | 'ô' | 'ö' | 'ú' | 'ù' | 'û' | 'ü' | 'ñ' | 'ç'
            )
    })
}

pub fn looks_like_romanized_indic(text: &str) -> bool {
    let mut hits = 0usize;
    for raw in text.split(|c: char| !c.is_alphabetic()) {
        if raw.len() < 3 {
            continue;
        }
        let lower = raw.to_ascii_lowercase();
        if ROMANIZED_INDIC_MARKERS.contains(&lower.as_str()) {
            hits += 1;
            if hits >= 2 {
                return true;
            }
        }
    }
    false
}

/// Decides whether Whisper text must pass through local English translation.
/// Pure natural English returns `false` so English sentences pass through untouched.
pub fn needs_english_translation(text: &str, detected_language: Option<&str>) -> bool {
    let clean = text.trim();
    if clean.is_empty() {
        return false;
    }
    if contains_indic_script(clean) || contains_non_latin_script(clean) {
        return true;
    }
    if looks_like_romanized_indic(clean) {
        return true;
    }
    match detected_language.map(|s| s.trim().to_ascii_lowercase()) {
        Some(ref l) if l == "en" || l == "english" => false,
        Some(ref l) if !l.is_empty() && l != "unknown" => true,
        _ => false,
    }
}

pub fn clean_translation_output(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for prefix in [
        "Sure, here is the translation:",
        "Here is the translation:",
        "Here is the English translation:",
        "Translation:",
        "English:",
    ] {
        if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
            s = s[prefix.len()..].trim().to_string();
        }
    }
    if (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
        || (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
    {
        s = s[1..s.len() - 1].trim().to_string();
    }
    s
}

pub struct LocalEnglishTranslator {
    storage: StoragePaths,
    preferred_backend: String,
    model_path: Option<PathBuf>,
    model_id: String,
    sidecar: Option<LlamaSidecar>,
    actual_backend: Option<String>,
    disabled: bool,
}

impl LocalEnglishTranslator {
    pub fn new(storage: StoragePaths, preferred_backend: &str) -> Self {
        let (model_id, model_path) =
            if let Some(p) = resolve_llm_model_path(&storage, "qwen2.5-3b-instruct-q4_k_m") {
                ("qwen2.5-3b-instruct-q4_k_m".to_string(), Some(p))
            } else if let Some(p) = resolve_llm_model_path(&storage, "qwen2.5-1.5b-instruct-q4_k_m") {
                ("qwen2.5-1.5b-instruct-q4_k_m".to_string(), Some(p))
            } else {
                ("missing".to_string(), None)
            };

        Self {
            storage,
            preferred_backend: preferred_backend.to_string(),
            model_path,
            model_id,
            sidecar: None,
            actual_backend: None,
            disabled: false,
        }
    }

    pub fn backend(&self) -> Option<&str> {
        self.actual_backend.as_deref()
    }

    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    fn ensure_started(&mut self) -> AppResult<()> {
        if self.sidecar.is_some() {
            return Ok(());
        }
        if self.disabled {
            return Err(AppError::Platform(
                "Local translator disabled after failed initialization".to_string(),
            ));
        }
        let Some(ref model_path) = self.model_path else {
            self.disabled = true;
            return Err(AppError::NotFound(
                "No local Qwen2.5 GGUF model installed for English translation.".to_string(),
            ));
        };

        let threads = std::thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(2, 6))
            .unwrap_or(4);

        let prefer_cuda = self.preferred_backend.eq_ignore_ascii_case("cuda")
            || self.preferred_backend.eq_ignore_ascii_case("auto");

        // Respect GTX 1650 4 GB VRAM headroom dynamically
        let (backend_req, gpu_layers) = if prefer_cuda {
            if let Some(gpu) = query_live_gpu_usage() {
                let free_vram = gpu.vram_total_mb.saturating_sub(gpu.vram_used_mb);
                if self.model_id.contains("1.5b") && free_vram >= 1_250 {
                    ("cuda", 99)
                } else if free_vram >= 2_100 {
                    ("cuda", 99)
                } else if free_vram >= 1_350 {
                    ("cuda", 22)
                } else {
                    ("cpu", 0)
                }
            } else {
                ("cuda", 99)
            }
        } else {
            ("cpu", 0)
        };

        let (server_exe, actual_backend) = resolve_llama_server_exe(&self.storage, backend_req)
            .ok_or_else(|| AppError::NotFound("llama-server.exe not found for translation".to_string()))?;
        let gpu_l = if actual_backend == "cpu" { 0 } else { gpu_layers };

        match LlamaSidecar::start(
            server_exe,
            model_path.clone(),
            512,
            threads,
            gpu_l,
            None,
            None,
        ) {
            Ok(sc) => {
                self.actual_backend = Some(actual_backend);
                self.sidecar = Some(sc);
                Ok(())
            }
            Err(first_err) if actual_backend != "cpu" => {
                // Safe CPU fallback if concurrent VRAM contention rejected CUDA boot
                if let Some((cpu_exe, _)) = resolve_llama_server_exe(&self.storage, "cpu") {
                    match LlamaSidecar::start(
                        cpu_exe,
                        model_path.clone(),
                        512,
                        threads,
                        0,
                        None,
                        None,
                    ) {
                        Ok(sc) => {
                            self.actual_backend = Some("cpu".to_string());
                            self.sidecar = Some(sc);
                            return Ok(());
                        }
                        Err(cpu_err) => {
                            self.disabled = true;
                            return Err(cpu_err);
                        }
                    }
                }
                self.disabled = true;
                Err(first_err)
            }
            Err(e) => {
                self.disabled = true;
                Err(e)
            }
        }
    }

    pub fn translate_if_needed(
        &mut self,
        text: &str,
        detected_language: Option<&str>,
    ) -> (String, bool) {
        if !needs_english_translation(text, detected_language) {
            return (text.to_string(), false);
        }
        if self.ensure_started().is_err() {
            return (fallback_non_english_placeholder(text, detected_language), false);
        }
        let lang_hint = detected_language.unwrap_or("Hindi/Bengali/mixed");
        let user_prompt = format!("Source ({}): {}", lang_hint, text.trim());
        if let Some(ref mut sc) = self.sidecar {
            if let Ok(res) = sc.chat_plain(TRANSLATOR_SYSTEM_PROMPT, &user_prompt, 180, 0.0, None)
            {
                let cleaned = clean_translation_output(&res.content);
                if !cleaned.is_empty() && !contains_indic_script(&cleaned) {
                    return (cleaned, true);
                }
            }
        }
        (fallback_non_english_placeholder(text, detected_language), false)
    }

    pub fn shutdown(&mut self) {
        if let Some(mut sc) = self.sidecar.take() {
            sc.stop();
        }
        self.actual_backend = None;
    }
}

impl Drop for LocalEnglishTranslator {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn fallback_non_english_placeholder(text: &str, detected_language: Option<&str>) -> String {
    if contains_indic_script(text) || contains_non_latin_script(text) {
        format!(
            "[Unclear {} speech — translation unavailable; re-run post-meeting batch pass]",
            detected_language.unwrap_or("non-English")
        )
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_clean_english_and_flags_hindi_bengali_and_hinglish() {
        assert!(!needs_english_translation(
            "Today we reduced API P95 latency to 42 ms.",
            Some("en")
        ));
        assert!(needs_english_translation(
            "आज हमें database migration शाम 5 बजे तक पूरा करना है।",
            Some("hi")
        ));
        assert!(needs_english_translation(
            "আজকে আমাদের প্রজেক্ট শেষ হবে।",
            Some("bn")
        ));
        assert!(needs_english_translation(
            "So Rajdeep, task board pe bhi usko is respect me update kar dete.",
            Some("en")
        ));
    }

    #[test]
    fn cleans_llm_translation_wrappers_faithfully() {
        assert_eq!(
            clean_translation_output("Sure, here is the translation:\n\"Today we finish at 5 PM.\""),
            "Today we finish at 5 PM."
        );
    }
}
