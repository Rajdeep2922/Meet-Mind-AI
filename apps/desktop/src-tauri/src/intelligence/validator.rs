use std::collections::{HashMap, HashSet};

use serde::Deserialize;

use crate::database::capture_repo::AudioGapRow;
use crate::database::intelligence_repo::{
    ValidatedActionItemInsert, ValidatedBlockerInsert, ValidatedDecisionInsert,
    ValidatedEvidenceInsert, ValidatedQuestionInsert, ValidatedReportPayload,
};
use crate::database::transcription_repo::TranscriptSegmentDto;
use crate::error::{AppError, AppResult};

pub const PROMPT_VERSION: &str = "m4.1.v2";
pub const SCHEMA_VERSION: &str = "1.0";

#[derive(Debug, Clone, Deserialize, Default)]
pub struct RawLlmEvidence {
    #[serde(default)]
    pub segment_id: String,
    #[serde(default)]
    pub quote: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct RawLlmDecision {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub classification: String, // "confirmed" | "proposed" | "unresolved"
    #[serde(default)]
    pub certainty: String,      // "explicit" | "inferred" | "unknown"
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub evidence: Vec<RawLlmEvidence>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct RawLlmActionItem {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub commitment_type: String,
    #[serde(default)]
    pub assigned_owner: Option<String>,
    #[serde(default)]
    pub due_at: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub certainty: String,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub evidence: Vec<RawLlmEvidence>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct RawLlmBlocker {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub certainty: String,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub evidence: Vec<RawLlmEvidence>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct RawLlmFollowupQuestion {
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub context_note: Option<String>,
    #[serde(default)]
    pub priority: String,
    #[serde(default)]
    pub certainty: String,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub evidence: Vec<RawLlmEvidence>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct RawLlmReport {
    #[serde(default)]
    pub executive_summary: String,
    #[serde(default)]
    pub topics: Vec<String>,
    #[serde(default)]
    pub important_points: Vec<String>,
    #[serde(default)]
    pub outcomes: Vec<String>,
    #[serde(default)]
    pub unresolved_questions: Vec<String>,
    #[serde(default)]
    pub decisions: Vec<RawLlmDecision>,
    #[serde(default)]
    pub action_items: Vec<RawLlmActionItem>,
    #[serde(default)]
    pub blockers: Vec<RawLlmBlocker>,
    #[serde(default)]
    pub followup_questions: Vec<RawLlmFollowupQuestion>,
}

/// Strips markdown code fences and extracts the outermost JSON object from LLM text.
pub fn extract_json_object(raw: &str) -> AppResult<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation("Empty response from local LLM".to_string()));
    }
    let start = trimmed
        .find('{')
        .ok_or_else(|| AppError::Validation("No JSON object found in LLM output".to_string()))?;
    let end = trimmed
        .rfind('}')
        .ok_or_else(|| AppError::Validation("Unclosed JSON object in LLM output".to_string()))?;
    if end <= start {
        return Err(AppError::Validation("Malformed JSON braces in LLM output".to_string()));
    }
    Ok(&trimmed[start..=end])
}

pub fn parse_raw_report_json(raw: &str) -> AppResult<RawLlmReport> {
    let json_slice = extract_json_object(raw)?;
    serde_json::from_str::<RawLlmReport>(json_slice)
        .map_err(|e| AppError::Validation(format!("Invalid report JSON schema: {}", e)))
}

/// Converts uncertain/placeholder owner or deadline strings cleanly into `None`.
pub fn sanitize_uncertain_field(raw: Option<&str>) -> Option<String> {
    let val = raw?.trim();
    if val.is_empty() {
        return None;
    }
    let lower = val.to_lowercase();
    let placeholder_tokens = [
        "unknown",
        "unassigned",
        "unspecified",
        "unclear",
        "none",
        "null",
        "n/a",
        "na",
        "tbd",
        "to be determined",
        "someone",
        "anybody",
        "team",
        "everyone",
        "not specified",
        "not mentioned",
        "not stated",
        "no deadline",
        "no owner",
        "অজানা",
        "अज्ञात",
    ];
    if placeholder_tokens.iter().any(|p| lower == *p) {
        return None;
    }
    Some(val.to_string())
}

pub fn normalize_classification(raw: &str) -> &'static str {
    match raw.trim().to_lowercase().as_str() {
        "confirmed" | "agreed" | "approved" | "final" => "confirmed",
        "unresolved" | "open" | "pending" => "unresolved",
        _ => "proposed",
    }
}

pub fn normalize_certainty(raw: &str) -> &'static str {
    match raw.trim().to_lowercase().as_str() {
        "explicit" | "stated" | "confirmed" => "explicit",
        "inferred" | "implied" | "likely" => "inferred",
        _ => "unknown",
    }
}

pub fn normalize_commitment_type(raw: &str, has_owner: bool) -> &'static str {
    match raw.trim().to_lowercase().as_str() {
        "explicit_commitment" | "explicit" | "assigned" => "explicit_commitment",
        "suggested_task" | "suggested" | "proposal" => "suggested_task",
        "possible_responsibility" | "possible" => "possible_responsibility",
        _ => {
            if has_owner {
                "possible_responsibility"
            } else {
                "unconfirmed_assignment"
            }
        }
    }
}

pub fn normalize_priority(raw: Option<&str>) -> Option<String> {
    let v = raw?.trim().to_lowercase();
    match v.as_str() {
        "low" | "medium" | "high" => Some(v),
        _ => None,
    }
}

pub fn normalize_blocker_category(raw: &str) -> &'static str {
    match raw.trim().to_lowercase().as_str() {
        "blocker" | "blocking" => "blocker",
        "dependency" => "dependency",
        "risk" => "risk",
        "delayed_commitment" | "delayed" => "delayed_commitment",
        _ => "unresolved_issue",
    }
}

pub fn normalize_severity(raw: &str) -> &'static str {
    match raw.trim().to_lowercase().as_str() {
        "low" | "medium" | "high" => match raw.trim().to_lowercase().as_str() {
            "low" => "low",
            "medium" => "medium",
            _ => "high",
        },
        _ => "unknown",
    }
}

const WEEKDAY_TABLE: &[(&str, &[&str])] = &[
    ("monday", &["monday", "mon", "সোমবার", "सोमवार"]),
    ("tuesday", &["tuesday", "tue", "tues", "মঙ্গলবার", "मंगलवार"]),
    ("wednesday", &["wednesday", "wed", "বুধবার", "बुधवार"]),
    ("thursday", &["thursday", "thu", "thur", "thurs", "বৃহস্পতিবার", "गुरुवार"]),
    ("friday", &["friday", "fri", "শুক্রবার", "शुक्रवार"]),
    ("saturday", &["saturday", "sat", "শনিবার", "शनिवार"]),
    ("sunday", &["sunday", "sun", "রবিবার", "रविवार"]),
];

const RELATIVE_TIME_TABLE: &[(&str, &[&str])] = &[
    ("tomorrow", &["tomorrow", "আগামীকাল", "কাল", "कल"]),
    ("today", &["today", "আজ", "আজকে", "आज"]),
    ("next week", &["next week", "আগামী সপ্তাহ", "পরের সপ্তাহ", "अगले सप्ताह", "अगले हफ्ते"]),
    ("tonight", &["tonight", "আজ রাতে", "आज रात"]),
    ("eod", &["eod", "end of day"]),
];

fn contains_ascii_word(haystack_lower: &str, word: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = haystack_lower[start..].find(word) {
        let abs = start + pos;
        let before_ok = abs == 0
            || !haystack_lower[..abs]
                .chars()
                .next_back()
                .map(|c| c.is_alphanumeric())
                .unwrap_or(false);
        let after_idx = abs + word.len();
        let after_ok = after_idx >= haystack_lower.len()
            || !haystack_lower[after_idx..]
                .chars()
                .next()
                .map(|c| c.is_alphanumeric())
                .unwrap_or(false);
        if before_ok && after_ok {
            return true;
        }
        start = abs + word.len();
    }
    false
}

fn normalize_digits_to_ascii(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '০'..='৯' => char::from_digit((c as u32) - ('০' as u32), 10).unwrap_or(c),
            '०'..='९' => char::from_digit((c as u32) - ('०' as u32), 10).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn extract_ascii_numbers(text: &str) -> HashSet<String> {
    let norm = normalize_digits_to_ascii(text);
    let mut nums = HashSet::new();
    let mut start: Option<usize> = None;
    for (i, c) in norm.char_indices() {
        if c.is_ascii_digit() {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(s) = start.take() {
            nums.insert(norm[s..i].to_string());
        }
    }
    if let Some(s) = start {
        nums.insert(norm[s..].to_string());
    }
    nums
}

fn number_word_equivalent(n: &str) -> Option<&'static str> {
    match n {
        "0" => Some("zero"),
        "1" => Some("one"),
        "2" => Some("two"),
        "3" => Some("three"),
        "4" => Some("four"),
        "5" => Some("five"),
        "6" => Some("six"),
        "7" => Some("seven"),
        "8" => Some("eight"),
        "9" => Some("nine"),
        "10" => Some("ten"),
        _ => None,
    }
}

/// Checks if any numeric sequence (>=1 digit) in `extracted` is missing from evidence.
fn number_missing_from_evidence(extracted: &str, evidence_texts: &[String]) -> Option<String> {
    let desc_nums = extract_ascii_numbers(extracted);
    if desc_nums.is_empty() {
        return None;
    }
    let combined_raw = evidence_texts.join(" ");
    let combined_norm = normalize_digits_to_ascii(&combined_raw).to_lowercase();
    let ev_nums = extract_ascii_numbers(&combined_norm);

    for n in desc_nums {
        if ev_nums.contains(&n) {
            continue;
        }
        if let Some(word) = number_word_equivalent(&n) {
            if contains_ascii_word(&combined_norm, word) {
                continue;
            }
        }
        return Some(n);
    }
    None
}

fn extract_canonical_weekdays(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    let mut found = Vec::new();
    for (canon, aliases) in WEEKDAY_TABLE {
        let matched = aliases.iter().any(|alias| {
            if alias.is_ascii() {
                contains_ascii_word(&lower, alias)
            } else {
                text.contains(alias)
            }
        });
        if matched {
            found.push(*canon);
        }
    }
    found
}

/// Checks weekdays, Bengali/Hindi calendar terms, and relative deadlines against evidence.
/// Returns (warning_note, is_due_verified).
fn check_dates_and_deadlines(
    text: &str,
    due_at: Option<&str>,
    evidence_texts: &[String],
) -> (Option<String>, bool) {
    let combined_evidence = evidence_texts.join(" ");
    let ev_weekdays = extract_canonical_weekdays(&combined_evidence);

    let mut check_str = text.to_string();
    if let Some(d) = due_at {
        check_str.push(' ');
        check_str.push_str(d);
    }
    let item_weekdays = extract_canonical_weekdays(&check_str);

    // 1. Weekday present in item but absent (even via BN/HI translation) from evidence
    for w in &item_weekdays {
        if !ev_weekdays.contains(w) {
            let msg = if !ev_weekdays.is_empty() {
                format!(
                    "Weekday mismatch: extracted '{}' while transcript evidence mentions '{}' — verify date/day.",
                    w,
                    ev_weekdays.join(", ")
                )
            } else {
                format!(
                    "Weekday '{}' in extracted item is not present in cited evidence — verify date/day.",
                    w
                )
            };
            return (Some(msg), false);
        }
    }

    // 2. If due_at is set, check relative expressions / numbers / date tokens appear in evidence
    if let Some(due) = due_at {
        let due_lower = due.to_lowercase();
        let ev_lower = combined_evidence.to_lowercase();

        let mut matched_relative = false;
        let mut has_relative_keyword = false;
        for (canon, aliases) in RELATIVE_TIME_TABLE {
            if contains_ascii_word(&due_lower, canon) || aliases.iter().any(|a| due.contains(a)) {
                has_relative_keyword = true;
                if aliases.iter().any(|a| {
                    if a.is_ascii() {
                        contains_ascii_word(&ev_lower, a)
                    } else {
                        combined_evidence.contains(a)
                    }
                }) {
                    matched_relative = true;
                }
            }
        }
        if has_relative_keyword && !matched_relative {
            return (
                Some(format!(
                    "Deadline '{}' uses relative timing not found in cited evidence — verify.",
                    due
                )),
                false,
            );
        }

        if let Some(missing_num) = number_missing_from_evidence(due, evidence_texts) {
            return (
                Some(format!(
                    "Deadline '{}' contains number '{}' missing from cited evidence — verify.",
                    due, missing_num
                )),
                false,
            );
        }

        // If due_at had neither weekday nor relative cue nor number, check substring/token overlap
        if item_weekdays.is_empty() && !has_relative_keyword && extract_ascii_numbers(due).is_empty() {
            let ev_norm = normalize_digits_to_ascii(&ev_lower);
            let due_tokens: Vec<&str> = due_lower
                .split(|c: char| !c.is_alphanumeric())
                .filter(|t| t.len() >= 3)
                .collect();
            let token_hit = !due_tokens.is_empty()
                && due_tokens.iter().any(|t| ev_norm.contains(t));
            if !token_hit && !combined_evidence.contains(due.trim()) {
                return (
                    Some(format!(
                        "Deadline '{}' could not be confirmed verbatim in cited evidence — verify.",
                        due
                    )),
                    false,
                );
            }
        }
    }

    (None, due_at.is_some())
}

/// Checks whether `owner` appears in cited evidence text.
fn owner_confirmed_in_evidence(owner: &str, evidence_texts: &[String]) -> bool {
    let trimmed = owner.trim();
    if trimmed.is_empty() {
        return false;
    }
    let combined = evidence_texts.join(" ");
    let combined_lower = combined.to_lowercase();
    let owner_lower = trimmed.to_lowercase();
    if combined_lower.contains(&owner_lower) || combined.contains(trimmed) {
        return true;
    }
    // Also accept matching the first/last token if >= 3 chars (e.g. "Ankit Sharma" -> "Ankit")
    trimmed
        .split_whitespace()
        .filter(|tok| tok.chars().count() >= 3)
        .any(|tok| combined_lower.contains(&tok.to_lowercase()) || combined.contains(tok))
}

fn has_tentative_or_uncommitted_cues(evidence_texts: &[String]) -> bool {
    let combined = evidence_texts.join(" ");
    let lower = combined.to_lowercase();
    if combined.contains('?') || combined.contains('？') {
        return true;
    }
    let tentative = [
        "maybe",
        "perhaps",
        "might",
        "could we",
        "should we",
        "someone should",
        "somebody should",
        "if possible",
        "not sure",
        "haven't decided",
        "pending",
        "debatable",
    ];
    tentative.iter().any(|cue| lower.contains(cue))
}

/// Validates and anchors LLM-extracted JSON strictly against real SQLite segments & audio gaps.
pub fn validate_and_ground_report(
    raw: &RawLlmReport,
    segments: &[TranscriptSegmentDto],
    gaps: &[AudioGapRow],
) -> ValidatedReportPayload {
    let seg_map: HashMap<&str, &TranscriptSegmentDto> =
        segments.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut notes: Vec<String> = Vec::new();

    let mut dropped_ungrounded = 0usize;
    let mut deduped_count = 0usize;

    let ground_evidence = |items: &[RawLlmEvidence]| -> Vec<ValidatedEvidenceInsert> {
        let mut out = Vec::new();
        let mut seen_seg = HashSet::new();
        for ev in items {
            let sid = ev.segment_id.trim();
            if sid.is_empty() || !seen_seg.insert(sid.to_string()) {
                continue;
            }
            if let Some(seg) = seg_map.get(sid) {
                let candidate_quote = ev.quote.trim();
                let safe_quote = if candidate_quote.is_empty()
                    || candidate_quote.chars().count() < 4
                    || (!seg.text.contains(candidate_quote)
                        && !seg
                            .text
                            .to_lowercase()
                            .contains(&candidate_quote.to_lowercase()))
                {
                    seg.text.trim().to_string()
                } else {
                    candidate_quote.to_string()
                };

                out.push(ValidatedEvidenceInsert {
                    segment_id: seg.id.clone(),
                    track_role: seg.track_role.clone(),
                    quote: safe_quote,
                    start_offset_ms: seg.start_offset_ms,
                    end_offset_ms: Some(seg.end_offset_ms),
                });
            }
        }
        out
    };

    let seg_texts_for = |evs: &[ValidatedEvidenceInsert]| -> Vec<String> {
        evs.iter()
            .map(|ev| {
                seg_map
                    .get(ev.segment_id.as_str())
                    .map(|s| s.text.clone())
                    .unwrap_or_else(|| ev.quote.clone())
            })
            .collect()
    };

    // Decisions (deduplicated + strictly requiring real transcript evidence!)
    let mut decisions: Vec<ValidatedDecisionInsert> = Vec::new();
    for d in &raw.decisions {
        let desc = d.description.trim();
        let title = if d.title.trim().is_empty() {
            truncate_title(desc, 64)
        } else {
            d.title.trim().to_string()
        };
        if title.is_empty() && desc.is_empty() {
            continue;
        }
        let evs = ground_evidence(&d.evidence);
        if evs.is_empty() {
            dropped_ungrounded += 1;
            continue;
        }
        if let Some(existing) = decisions
            .iter_mut()
            .find(|ex| jaccard_similar(&ex.description, desc) >= 0.72)
        {
            merge_evidence(&mut existing.evidence, evs);
            deduped_count += 1;
            continue;
        }
        let mut cls = normalize_classification(&d.classification).to_string();
        let mut cert = normalize_certainty(&d.certainty).to_string();
        if cert == "unknown" && cls == "confirmed" {
            cls = "unresolved".to_string();
        }
        let final_desc = if desc.is_empty() {
            d.title.trim().to_string()
        } else {
            desc.to_string()
        };
        let ev_texts = seg_texts_for(&evs);
        let mut flag = false;

        let combined_dec = format!("{} {}", title, final_desc);
        let (date_note, _) = check_dates_and_deadlines(&combined_dec, None, &ev_texts);
        if let Some(msg) = date_note {
            notes.push(format!("Decision '{}': {}", truncate_title(&title, 36), msg));
            flag = true;
            if cert == "explicit" {
                cert = "inferred".to_string();
            }
        }
        if let Some(missing_num) = number_missing_from_evidence(&combined_dec, &ev_texts) {
            notes.push(format!(
                "Decision '{}': numeric value '{}' missing from cited transcript — verify.",
                truncate_title(&title, 36),
                missing_num
            ));
            flag = true;
        }
        if cls == "confirmed" && has_tentative_or_uncommitted_cues(&ev_texts) {
            notes.push(format!(
                "Decision '{}': marked confirmed but cited evidence contains tentative/question phrasing — flagged for review.",
                truncate_title(&title, 36)
            ));
            cls = "proposed".to_string();
            if cert == "explicit" {
                cert = "inferred".to_string();
            }
            flag = true;
        }

        decisions.push(ValidatedDecisionInsert {
            title,
            description: final_desc,
            classification: cls,
            certainty: cert,
            confidence: d.confidence.unwrap_or(0.75).clamp(0.0, 1.0),
            flag_for_review: flag,
            evidence: evs,
        });
    }

    // Action items (strict owner/due uncertainty + dedup + evidence required!)
    let mut action_items: Vec<ValidatedActionItemInsert> = Vec::new();
    for a in &raw.action_items {
        let desc = a.description.trim();
        if desc.is_empty() {
            continue;
        }
        let evs = ground_evidence(&a.evidence);
        if evs.is_empty() {
            dropped_ungrounded += 1;
            continue;
        }
        if let Some(existing) = action_items
            .iter_mut()
            .find(|ex| jaccard_similar(&ex.description, desc) >= 0.72)
        {
            merge_evidence(&mut existing.evidence, evs);
            if existing.assigned_owner.is_none() {
                existing.assigned_owner = sanitize_uncertain_field(a.assigned_owner.as_deref());
                if let Some(ref own) = existing.assigned_owner {
                    let ev_texts = seg_texts_for(&existing.evidence);
                    existing.is_owner_confirmed = owner_confirmed_in_evidence(own, &ev_texts);
                    if !existing.is_owner_confirmed {
                        existing.flag_for_review = true;
                    }
                }
            }
            if existing.due_at.is_none() {
                existing.due_at = sanitize_uncertain_field(a.due_at.as_deref());
                if existing.due_at.is_some() {
                    let ev_texts = seg_texts_for(&existing.evidence);
                    let (due_note, due_ok) =
                        check_dates_and_deadlines(&existing.description, existing.due_at.as_deref(), &ev_texts);
                    existing.is_due_confirmed = due_ok;
                    if let Some(msg) = due_note {
                        notes.push(format!("Action '{}': {}", truncate_title(desc, 36), msg));
                        existing.flag_for_review = true;
                    }
                }
            }
            deduped_count += 1;
            continue;
        }
        let owner = sanitize_uncertain_field(a.assigned_owner.as_deref());
        let due = sanitize_uncertain_field(a.due_at.as_deref());
        let mut commitment_type = normalize_commitment_type(&a.commitment_type, owner.is_some()).to_string();
        let mut cert = normalize_certainty(&a.certainty).to_string();

        let ev_texts = seg_texts_for(&evs);
        let mut flag = false;

        let is_owner_confirmed = if let Some(ref own) = owner {
            if owner_confirmed_in_evidence(own, &ev_texts) {
                true
            } else {
                notes.push(format!(
                    "Action '{}': assigned owner '{}' not explicitly found in cited transcript segment — verify ownership.",
                    truncate_title(desc, 36),
                    own
                ));
                if cert == "explicit" {
                    cert = "inferred".to_string();
                }
                if commitment_type == "explicit_commitment" {
                    commitment_type = "possible_responsibility".to_string();
                }
                flag = true;
                false
            }
        } else {
            false
        };

        let (date_note, is_due_confirmed) =
            check_dates_and_deadlines(desc, due.as_deref(), &ev_texts);
        if let Some(msg) = date_note {
            notes.push(format!("Action '{}': {}", truncate_title(desc, 36), msg));
            if cert == "explicit" {
                cert = "inferred".to_string();
            }
            flag = true;
        }

        if let Some(missing_num) = number_missing_from_evidence(desc, &ev_texts) {
            notes.push(format!(
                "Action '{}': numeric value '{}' missing from cited transcript — verify.",
                truncate_title(desc, 36),
                missing_num
            ));
            flag = true;
        }

        if commitment_type == "explicit_commitment"
            && (owner.is_none() || has_tentative_or_uncommitted_cues(&ev_texts))
        {
            commitment_type = if owner.is_some() {
                "possible_responsibility".to_string()
            } else {
                "suggested_task".to_string()
            };
            if cert == "explicit" {
                cert = "inferred".to_string();
            }
            flag = true;
            notes.push(format!(
                "Action '{}': downgraded from explicit_commitment (unassigned owner or tentative wording in transcript).",
                truncate_title(desc, 36)
            ));
        }

        action_items.push(ValidatedActionItemInsert {
            description: desc.to_string(),
            commitment_type,
            assigned_owner: owner,
            due_at: due,
            priority: normalize_priority(a.priority.as_deref()),
            certainty: cert,
            is_owner_confirmed,
            is_due_confirmed,
            confidence: a.confidence.unwrap_or(0.75).clamp(0.0, 1.0),
            flag_for_review: flag,
            evidence: evs,
        });
    }

    // Blockers & Risks (must have evidence)
    let mut blockers: Vec<ValidatedBlockerInsert> = Vec::new();
    for b in &raw.blockers {
        let desc = b.description.trim();
        let title = if b.title.trim().is_empty() {
            truncate_title(desc, 64)
        } else {
            b.title.trim().to_string()
        };
        if title.is_empty() && desc.is_empty() {
            continue;
        }
        let evs = ground_evidence(&b.evidence);
        if evs.is_empty() {
            dropped_ungrounded += 1;
            continue;
        }
        if blockers
            .iter()
            .any(|ex| jaccard_similar(&ex.description, desc) >= 0.72)
        {
            deduped_count += 1;
            continue;
        }
        let final_desc = if desc.is_empty() {
            b.title.trim().to_string()
        } else {
            desc.to_string()
        };
        let ev_texts = seg_texts_for(&evs);
        let mut flag = false;
        let combined_blk = format!("{} {}", title, final_desc);
        let (date_note, _) = check_dates_and_deadlines(&combined_blk, None, &ev_texts);
        if let Some(msg) = date_note {
            notes.push(format!("Blocker '{}': {}", truncate_title(&title, 36), msg));
            flag = true;
        }
        if let Some(missing_num) = number_missing_from_evidence(&combined_blk, &ev_texts) {
            notes.push(format!(
                "Blocker '{}': numeric value '{}' missing from cited transcript — verify.",
                truncate_title(&title, 36),
                missing_num
            ));
            flag = true;
        }

        blockers.push(ValidatedBlockerInsert {
            title,
            description: final_desc,
            category: normalize_blocker_category(&b.category).to_string(),
            severity: normalize_severity(&b.severity).to_string(),
            certainty: normalize_certainty(&b.certainty).to_string(),
            confidence: b.confidence.unwrap_or(0.72).clamp(0.0, 1.0),
            flag_for_review: flag,
            evidence: evs,
        });
    }

    // Cross-item contradiction detection on shared transcript segments
    let mut unresolved_seg_ids: HashSet<String> = HashSet::new();
    for d in &decisions {
        if d.classification == "unresolved" || d.certainty == "unknown" {
            for ev in &d.evidence {
                unresolved_seg_ids.insert(ev.segment_id.clone());
            }
        }
    }
    for a in &action_items {
        if a.certainty == "unknown" {
            for ev in &a.evidence {
                unresolved_seg_ids.insert(ev.segment_id.clone());
            }
        }
    }
    for b in &blockers {
        if b.certainty == "unknown" {
            for ev in &b.evidence {
                unresolved_seg_ids.insert(ev.segment_id.clone());
            }
        }
    }

    let mut contradiction_count = 0usize;
    let mut flagged_contradiction_segs: HashSet<String> = HashSet::new();
    for d in &mut decisions {
        if d.classification == "confirmed"
            && d.evidence.iter().any(|ev| unresolved_seg_ids.contains(&ev.segment_id))
        {
            d.flag_for_review = true;
            if d.certainty == "explicit" {
                d.certainty = "inferred".to_string();
            }
            for ev in &d.evidence {
                if unresolved_seg_ids.contains(&ev.segment_id) {
                    flagged_contradiction_segs.insert(ev.segment_id.clone());
                }
            }
            contradiction_count += 1;
        }
    }
    if !flagged_contradiction_segs.is_empty() {
        for d in &mut decisions {
            if d.evidence.iter().any(|ev| flagged_contradiction_segs.contains(&ev.segment_id)) {
                d.flag_for_review = true;
            }
        }
        for a in &mut action_items {
            if a.evidence.iter().any(|ev| flagged_contradiction_segs.contains(&ev.segment_id)) {
                a.flag_for_review = true;
            }
        }
        for b in &mut blockers {
            if b.evidence.iter().any(|ev| flagged_contradiction_segs.contains(&ev.segment_id)) {
                b.flag_for_review = true;
            }
        }
        notes.push(format!(
            "Flagged {} potentially contradictory item(s) where confirmed and unresolved/unknown claims cite the same segment.",
            contradiction_count
        ));
    }

    // Follow-up Questions (prefer evidence; keep explicit questions even if unlinked ONLY if clearly raised)
    let mut followup_questions: Vec<ValidatedQuestionInsert> = Vec::new();
    for q in &raw.followup_questions {
        let qt = q.question.trim();
        if qt.is_empty() {
            continue;
        }
        let evs = ground_evidence(&q.evidence);
        if evs.is_empty() {
            dropped_ungrounded += 1;
            continue;
        }
        followup_questions.push(ValidatedQuestionInsert {
            question: qt.to_string(),
            context_note: sanitize_uncertain_field(q.context_note.as_deref()),
            priority: normalize_priority(Some(q.priority.as_str()))
                .unwrap_or_else(|| "medium".to_string()),
            certainty: normalize_certainty(&q.certainty).to_string(),
            confidence: q.confidence.unwrap_or(0.70).clamp(0.0, 1.0),
            evidence: evs,
        });
    }

    let mut gap_limitations = Vec::new();
    for g in gaps {
        if matches!(
            g.gap_category.as_str(),
            "missing_audio" | "device_disconnected" | "capture_failure"
        ) {
            gap_limitations.push(format!(
                "{} missing audio ({} ms) on {} between {} ms and {} ms ({})",
                g.gap_category,
                g.missing_duration_ms,
                g.track_role,
                g.start_offset_ms,
                g.end_offset_ms,
                g.reason
            ));
        }
    }

    if dropped_ungrounded > 0 {
        notes.push(format!(
            "Filtered {} ungrounded item(s) lacking valid transcript segment references.",
            dropped_ungrounded
        ));
    }
    if deduped_count > 0 {
        notes.push(format!(
            "Merged {} duplicate extracted item(s).",
            deduped_count
        ));
    }

    let summary_text = if raw.executive_summary.trim().is_empty() {
        if segments.is_empty() {
            "No transcribed speech segments were available for summary generation.".to_string()
        } else {
            "No concise executive summary returned by model; review extracted items and transcript segments below."
                .to_string()
        }
    } else {
        raw.executive_summary.trim().to_string()
    };

    ValidatedReportPayload {
        executive_summary: summary_text,
        topics: dedup_strings(&raw.topics),
        important_points: dedup_strings(&raw.important_points),
        outcomes: dedup_strings(&raw.outcomes),
        unresolved_questions: dedup_strings(&raw.unresolved_questions),
        gap_limitations,
        decisions,
        action_items,
        blockers,
        followup_questions,
        validation_notes: if notes.is_empty() {
            None
        } else {
            Some(notes.join(" "))
        },
    }
}

fn merge_evidence(target: &mut Vec<ValidatedEvidenceInsert>, extra: Vec<ValidatedEvidenceInsert>) {
    for ev in extra {
        if !target.iter().any(|t| t.segment_id == ev.segment_id) {
            target.push(ev);
        }
    }
}

fn dedup_strings(items: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let t = item.trim();
        if t.is_empty() {
            continue;
        }
        if !out.iter().any(|ex| ex.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    }
    out
}

fn truncate_title(s: &str, max_chars: usize) -> String {
    let clean = s.trim();
    if clean.chars().count() <= max_chars {
        return clean.to_string();
    }
    let prefix: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{}…", prefix.trim_end())
}

pub fn jaccard_similar(a: &str, b: &str) -> f64 {
    let tokenize = |s: &str| -> HashSet<String> {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 2)
            .map(str::to_string)
            .collect()
    };
    let ta = tokenize(a);
    let tb = tokenize(b);
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let inter = ta.intersection(&tb).count() as f64;
    let uni = ta.union(&tb).count() as f64;
    if uni == 0.0 {
        0.0
    } else {
        inter / uni
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_seg(id: &str, start: i64, end: i64, text: &str) -> TranscriptSegmentDto {
        TranscriptSegmentDto {
            id: id.to_string(),
            transcript_id: "tr1".into(),
            meeting_id: "m1".into(),
            track_id: Some("t1".into()),
            track_role: Some("microphone".into()),
            chunk_id: None,
            speaker_id: None,
            speaker_name: None,
            diarization_cluster: None,
            speaker_confidence: "identified".into(),
            speaker_attribution_source: Some("separate_track".into()),
            speaker_evidence_json: None,
            original_speaker_id: None,
            original_speaker_name: None,
            is_speaker_user_corrected: false,
            is_overlapping_speech: false,
            start_offset_ms: start,
            end_offset_ms: end,
            text: text.to_string(),
            raw_text: None,
            detected_language: Some("en".into()),
            language_confidence: Some(0.92),
            is_language_user_overridden: false,
            confidence: Some(0.9),
            is_gap_interrupted: false,
            vad_probability: Some(0.9),
            inference_ms: Some(150),
            created_at: "2026-11-30T10:00:00Z".into(),
        }
    }

    #[test]
    fn rejects_hallucinated_segment_ids_sanitizes_uncertainty_and_dedups() {
        let segs = vec![
            mk_seg("seg-a", 1000, 4000, "We agreed to postpone beta launch until audits finish."),
            mk_seg("seg-b", 4500, 7500, "Someone should run load tests soon."),
        ];

        let raw_json = r#"```json
        {
          "executive_summary": "Beta launch postponed pending audit.",
          "topics": ["Launch", "Launch"],
          "decisions": [
            {
              "title": "Postpone beta launch",
              "description": "Postpone beta launch until audits finish.",
              "classification": "confirmed",
              "certainty": "explicit",
              "confidence": 0.91,
              "evidence": [{"segment_id": "seg-a", "quote": "We agreed to postpone beta launch"}]
            },
            {
              "title": "Fake decision",
              "description": "Approve unlimited budget.",
              "classification": "confirmed",
              "certainty": "explicit",
              "confidence": 0.99,
              "evidence": [{"segment_id": "seg-nonexistent-999", "quote": "fabricated quote"}]
            }
          ],
          "action_items": [
            {
              "description": "Run load tests soon",
              "commitment_type": "suggested_task",
              "assigned_owner": "unknown",
              "due_at": "TBD",
              "priority": "medium",
              "certainty": "explicit",
              "confidence": 0.80,
              "evidence": [{"segment_id": "seg-b", "quote": "Someone should run load tests soon."}]
            },
            {
              "description": "Run load tests",
              "commitment_type": "suggested_task",
              "assigned_owner": "none",
              "due_at": "",
              "priority": "medium",
              "certainty": "explicit",
              "confidence": 0.82,
              "evidence": [{"segment_id": "seg-b", "quote": "Someone should run load tests soon."}]
            }
          ]
        }
        ```"#;

        let parsed = parse_raw_report_json(raw_json).expect("parse json");
        let grounded = validate_and_ground_report(&parsed, &segs, &[]);

        assert_eq!(grounded.topics, vec!["Launch".to_string()]);
        assert_eq!(grounded.decisions.len(), 1, "fabricated segment_id must be rejected");
        assert_eq!(grounded.decisions[0].evidence[0].start_offset_ms, 1000);
        assert_eq!(grounded.action_items.len(), 1, "duplicate action item must merge cleanly");
        assert_eq!(grounded.action_items[0].assigned_owner, None);
        assert_eq!(grounded.action_items[0].due_at, None);
        assert!(grounded.validation_notes.is_some());
    }

    #[test]
    fn flags_weekday_mismatch_unconfirmed_owner_numerics_and_contradictions() {
        let segs = vec![
            mk_seg("seg-bn", 1000, 5000, "বৃহস্পতিবার আমাদের ডিপ্লয়মেন্ট হবে এবং ২টি সার্ভার লাগবে।"),
            mk_seg("seg-bn-ok", 5500, 9000, "অনন্যা শুক্রবার API key আপডেট করবে।"),
            mk_seg("seg-conflict", 9500, 14000, "We are still unsure whether Redis stays enabled or gets disabled."),
        ];

        let raw_json = r#"{
          "executive_summary": "Deployment planned with one open Redis question.",
          "decisions": [
            {
              "title": "Deploy on Tuesday",
              "description": "Deploy 5 servers on Tuesday.",
              "classification": "confirmed",
              "certainty": "explicit",
              "confidence": 0.9,
              "evidence": [{"segment_id": "seg-bn", "quote": "বৃহস্পতিবার আমাদের ডিপ্লয়মেন্ট হবে"}]
            },
            {
              "title": "Keep Redis enabled",
              "description": "Redis stays enabled permanently.",
              "classification": "confirmed",
              "certainty": "explicit",
              "confidence": 0.85,
              "evidence": [{"segment_id": "seg-conflict", "quote": "Redis stays enabled"}]
            },
            {
              "title": "Redis decision still open",
              "description": "Unclear if Redis stays enabled or gets disabled.",
              "classification": "unresolved",
              "certainty": "unknown",
              "confidence": 0.7,
              "evidence": [{"segment_id": "seg-conflict", "quote": "unsure whether Redis stays enabled"}]
            }
          ],
          "action_items": [
            {
              "description": "Update API key on Friday",
              "commitment_type": "explicit_commitment",
              "assigned_owner": "অনন্যা",
              "due_at": "Friday",
              "certainty": "explicit",
              "confidence": 0.9,
              "evidence": [{"segment_id": "seg-bn-ok", "quote": "অনন্যা শুক্রবার API key আপডেট করবে।"}]
            },
            {
              "description": "Prepare backup cluster",
              "commitment_type": "explicit_commitment",
              "assigned_owner": "Rohan",
              "due_at": "Wednesday",
              "certainty": "explicit",
              "confidence": 0.88,
              "evidence": [{"segment_id": "seg-bn", "quote": "২টি সার্ভার লাগবে"}]
            }
          ]
        }"#;

        let parsed = parse_raw_report_json(raw_json).expect("parse json");
        let grounded = validate_and_ground_report(&parsed, &segs, &[]);

        // Decision 0: Bengali Thursday vs extracted Tuesday + numeric 5 vs ২ -> flagged + downgraded
        assert!(grounded.decisions[0].flag_for_review);
        assert_eq!(grounded.decisions[0].certainty, "inferred");

        // Decisions 1 & 2 share seg-conflict (confirmed vs unresolved) -> both flagged
        assert!(grounded.decisions[1].flag_for_review);
        assert!(grounded.decisions[2].flag_for_review);

        // Action 0: "অনন্যা" and "শুক্রবার" (= Friday) match seg-bn-ok -> confirmed and NOT flagged
        assert!(!grounded.action_items[0].flag_for_review);
        assert!(grounded.action_items[0].is_owner_confirmed);
        assert!(grounded.action_items[0].is_due_confirmed);
        assert_eq!(grounded.action_items[0].commitment_type, "explicit_commitment");

        // Action 1: "Rohan" not in seg-bn, "Wednesday" not in seg-bn -> flagged + downgraded
        assert!(grounded.action_items[1].flag_for_review);
        assert!(!grounded.action_items[1].is_owner_confirmed);
        assert!(!grounded.action_items[1].is_due_confirmed);
        assert_eq!(grounded.action_items[1].commitment_type, "possible_responsibility");
        assert_eq!(grounded.action_items[1].certainty, "inferred");
    }
}
