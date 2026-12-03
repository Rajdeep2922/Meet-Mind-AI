use std::sync::atomic::{AtomicBool, Ordering};

use crate::database::capture_repo::AudioGapRow;
use crate::database::intelligence_repo::ValidatedReportPayload;
use crate::database::transcription_repo::TranscriptSegmentDto;
use crate::error::AppResult;
use crate::intelligence::llama_sidecar::LlamaSidecar;
use crate::intelligence::validator::{
    parse_raw_report_json, validate_and_ground_report, RawLlmActionItem, RawLlmBlocker,
    RawLlmDecision, RawLlmFollowupQuestion, RawLlmReport,
};

pub const SINGLE_PASS_CHAR_LIMIT: usize = 6_500;
pub const MAP_CHUNK_CHAR_LIMIT: usize = 4_200;
pub const MAP_CHUNK_OVERLAP_SEGMENTS: usize = 2;

#[derive(Debug, Clone)]
pub struct AnalysisExecutionMetrics {
    pub chunk_count: usize,
    pub total_inference_ms: i64,
    pub total_tokens_generated: i64,
}

pub fn format_segment_line(seg: &TranscriptSegmentDto) -> String {
    let track = match seg.track_role.as_deref() {
        Some("microphone") => "Track B (Mic)",
        Some("system_loopback") => "Track A (System)",
        _ => "Audio",
    };
    let speaker = seg
        .speaker_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| match seg.speaker_confidence.as_str() {
            "probable" => format!(" | Speaker: {} (probable)", s),
            "unknown" => format!(" | Speaker: {} (diarized)", s),
            "unmatched" => format!(" | Speaker: {} (unmatched)", s),
            _ => format!(" | Speaker: {}", s),
        })
        .unwrap_or_default();
    let lang = seg.detected_language.as_deref().unwrap_or("unknown");
    let gap_note = if seg.is_gap_interrupted {
        " | POST_GAP"
    } else {
        ""
    };
    format!(
        "[SEG_ID={} | {}ms..{}ms{} | {} | lang={}{}] {}",
        seg.id,
        seg.start_offset_ms,
        seg.end_offset_ms,
        speaker,
        track,
        lang,
        gap_note,
        seg.text.trim().replace('\n', " ")
    )
}

/// Splits long transcripts chronologically into bounded chunks with small boundary overlap
/// so early commitments never fall out of context.
pub fn partition_transcript_chunks(segments: &[TranscriptSegmentDto], max_chars: usize) -> Vec<Vec<TranscriptSegmentDto>> {
    if segments.is_empty() {
        return Vec::new();
    }
    let mut chunks: Vec<Vec<TranscriptSegmentDto>> = Vec::new();
    let mut idx = 0usize;

    while idx < segments.len() {
        let start_idx = idx;
        let mut cur_chunk = Vec::new();
        let mut cur_len = 0usize;

        while idx < segments.len() {
            let line_len = format_segment_line(&segments[idx]).len() + 1;
            if !cur_chunk.is_empty() && cur_len + line_len > max_chars {
                break;
            }
            cur_len += line_len;
            cur_chunk.push(segments[idx].clone());
            idx += 1;
        }

        chunks.push(cur_chunk);
        if idx >= segments.len() {
            break;
        }
        // Step back by bounded overlap only if we made net forward progress
        let stepped = idx.saturating_sub(start_idx);
        if stepped > MAP_CHUNK_OVERLAP_SEGMENTS {
            idx -= MAP_CHUNK_OVERLAP_SEGMENTS;
        }
    }

    chunks
}

fn system_prompt(report_language: &str) -> String {
    format!(
        "You are MeetMind AI, a strictly grounded post-meeting analyst.\n\
         Extract structured meeting intelligence ONLY from the provided transcript lines.\n\
         Target report language code: '{lang}'. Keep quoted evidence in the original spoken language/script.\n\
         MANDATORY GROUNDING RULES:\n\
         1. Return ONLY valid JSON matching the requested schema. No prose outside JSON.\n\
         2. Every decision, action item, blocker, and followup question MUST cite >= 1 exact SEG_ID from the input in `evidence: [{{\"segment_id\": \"...\", \"quote\": \"...\"}}]`.\n\
         3. NEVER invent owners, deadlines, speaker names, decisions, quotes, numbers, or timestamps.\n\
         4. If no person is explicitly named as owner, set \"assigned_owner\": null. If no deadline is explicitly stated, set \"due_at\": null.\n\
         5. Distinguish confirmed vs proposed vs unresolved decisions, and explicit commitments vs suggested tasks vs follow-up questions.\n\
         6. Preserve multilingual facts (English, Hindi, Bengali, mixed code-switched) accurately without fabricating commitments.\n\
         7. Bengali calendar terms: সোমবার=Monday, মঙ্গলবার=Tuesday, বুধবার=Wednesday, বৃহস্পতিবার=Thursday, শুক্রবার=Friday, শনিবার=Saturday, রবিবার=Sunday, আগামীকাল=tomorrow, আজ=today. Never translate or shift weekdays or proper nouns incorrectly.\n\
         8. Hindi calendar terms: सोमवार=Monday, मंगलवार=Tuesday, बुधवार=Wednesday, गुरुवार=Thursday, शुक्रवार=Friday, शनिवार=Saturday, रविवार=Sunday, कल=tomorrow/yesterday, आज=today. Keep exact day/person names as spoken.",
        lang = report_language
    )
}

const REPORT_JSON_SKELETON: &str = r#"{
  "executive_summary": "concise 2-4 sentence summary",
  "topics": ["topic 1"],
  "important_points": ["point 1"],
  "outcomes": ["outcome 1"],
  "unresolved_questions": ["question 1"],
  "decisions": [
    {
      "title": "short title",
      "description": "what was decided or proposed",
      "classification": "confirmed | proposed | unresolved",
      "certainty": "explicit | inferred | unknown",
      "confidence": 0.0,
      "evidence": [{"segment_id": "EXACT_SEG_ID", "quote": "exact quote from segment"}]
    }
  ],
  "action_items": [
    {
      "description": "specific action task",
      "commitment_type": "explicit_commitment | suggested_task | possible_responsibility | unconfirmed_assignment",
      "assigned_owner": null,
      "due_at": null,
      "priority": "low | medium | high",
      "certainty": "explicit | inferred | unknown",
      "confidence": 0.0,
      "evidence": [{"segment_id": "EXACT_SEG_ID", "quote": "exact quote from segment"}]
    }
  ],
  "blockers": [
    {
      "title": "short risk or blocker",
      "description": "details grounded in transcript",
      "category": "blocker | dependency | risk | delayed_commitment | unresolved_issue",
      "severity": "low | medium | high | unknown",
      "certainty": "explicit | inferred | unknown",
      "confidence": 0.0,
      "evidence": [{"segment_id": "EXACT_SEG_ID", "quote": "exact quote from segment"}]
    }
  ],
  "followup_questions": [
    {
      "question": "question needing clarification",
      "context_note": null,
      "priority": "low | medium | high",
      "certainty": "explicit | inferred | unknown",
      "confidence": 0.0,
      "evidence": [{"segment_id": "EXACT_SEG_ID", "quote": "exact quote from segment"}]
    }
  ]
}"#;

pub fn analyze_transcript_with_sidecar(
    sidecar: &mut LlamaSidecar,
    meeting_title: &str,
    segments: &[TranscriptSegmentDto],
    gaps: &[AudioGapRow],
    report_language: &str,
    max_tokens: u32,
    cancel_flag: Option<&AtomicBool>,
) -> AppResult<(ValidatedReportPayload, AnalysisExecutionMetrics)> {
    let sys = system_prompt(report_language);

    let full_lines: Vec<String> = segments.iter().map(format_segment_line).collect();
    let total_chars: usize = full_lines.iter().map(|l| l.len() + 1).sum();

    let mut total_inf_ms: i64 = 0;
    let mut total_tokens: i64 = 0;

    if total_chars <= SINGLE_PASS_CHAR_LIMIT {
        let user_prompt = format!(
            "Meeting Title: {}\nTranscript ({} segments):\n{}\n\nProduce valid JSON strictly following:\n{}",
            meeting_title,
            segments.len(),
            full_lines.join("\n"),
            REPORT_JSON_SKELETON
        );
        let (raw_report, inf_ms, toks) =
            call_with_bounded_repair(sidecar, &sys, &user_prompt, max_tokens, cancel_flag)?;
        total_inf_ms += inf_ms;
        total_tokens += toks;

        let validated = validate_and_ground_report(&raw_report, segments, gaps);
        return Ok((
            validated,
            AnalysisExecutionMetrics {
                chunk_count: 1,
                total_inference_ms: total_inf_ms,
                total_tokens_generated: total_tokens,
            },
        ));
    }

    // Hierarchical Map-Reduce for medium & long transcripts preserving original SEG_IDs
    let chunks = partition_transcript_chunks(segments, MAP_CHUNK_CHAR_LIMIT);
    let chunk_count = chunks.len();

    let mut chunk_summaries: Vec<String> = Vec::new();
    let mut agg_topics: Vec<String> = Vec::new();
    let mut agg_points: Vec<String> = Vec::new();
    let mut agg_outcomes: Vec<String> = Vec::new();
    let mut agg_unresolved: Vec<String> = Vec::new();
    let mut agg_decisions: Vec<RawLlmDecision> = Vec::new();
    let mut agg_actions: Vec<RawLlmActionItem> = Vec::new();
    let mut agg_blockers: Vec<RawLlmBlocker> = Vec::new();
    let mut agg_followups: Vec<RawLlmFollowupQuestion> = Vec::new();

    for (idx, chunk_segs) in chunks.iter().enumerate() {
        if cancel_flag.is_some_and(|c| c.load(Ordering::SeqCst)) {
            return Err(crate::error::AppError::Validation(
                "Analysis cancelled by user".to_string(),
            ));
        }

        let chunk_text: String = chunk_segs
            .iter()
            .map(format_segment_line)
            .collect::<Vec<_>>()
            .join("\n");

        let map_prompt = format!(
            "Meeting: {} (Part {} of {})\nExtract facts and items from THIS segment slice ONLY, keeping exact SEG_ID citations:\n{}\n\nOutput valid JSON matching:\n{}",
            meeting_title,
            idx + 1,
            chunk_count,
            chunk_text,
            REPORT_JSON_SKELETON
        );

        let (part, inf_ms, toks) =
            call_with_bounded_repair(sidecar, &sys, &map_prompt, max_tokens.min(900), cancel_flag)?;
        total_inf_ms += inf_ms;
        total_tokens += toks;

        if !part.executive_summary.trim().is_empty() {
            chunk_summaries.push(format!("[Part {}] {}", idx + 1, part.executive_summary.trim()));
        }
        agg_topics.extend(part.topics);
        agg_points.extend(part.important_points);
        agg_outcomes.extend(part.outcomes);
        agg_unresolved.extend(part.unresolved_questions);
        agg_decisions.extend(part.decisions);
        agg_actions.extend(part.action_items);
        agg_blockers.extend(part.blockers);
        agg_followups.extend(part.followup_questions);
    }

    // Reduce stage: synthesize concise top-level narrative & merged topics/outcomes while preserving verified item/evidence lists
    let reduce_prompt = format!(
        "Meeting: {}\nSynthesize these {} chronological meeting parts into ONE concise non-repetitive executive_summary, topics, important_points, outcomes, and unresolved_questions in language '{}'.\n\
         Leave decisions/action_items/blockers/followup_questions arrays empty here (preserving original SEG_IDs in SQLite).\n\nParts:\n{}\n\nKey points:\n{}\n\nOutcomes:\n{}\n\nReturn JSON with executive_summary, topics, important_points, outcomes, unresolved_questions.",
        meeting_title,
        chunk_count,
        report_language,
        chunk_summaries.join("\n"),
        agg_points.join("; "),
        agg_outcomes.join("; ")
    );

    let (reduced_narrative, red_ms, red_toks) =
        call_with_bounded_repair(sidecar, &sys, &reduce_prompt, 700, cancel_flag)?;
    total_inf_ms += red_ms;
    total_tokens += red_toks;

    let combined_raw = RawLlmReport {
        executive_summary: if reduced_narrative.executive_summary.trim().is_empty() {
            chunk_summaries.join(" ")
        } else {
            reduced_narrative.executive_summary
        },
        topics: if reduced_narrative.topics.is_empty() {
            agg_topics
        } else {
            reduced_narrative.topics
        },
        important_points: if reduced_narrative.important_points.is_empty() {
            agg_points
        } else {
            reduced_narrative.important_points
        },
        outcomes: if reduced_narrative.outcomes.is_empty() {
            agg_outcomes
        } else {
            reduced_narrative.outcomes
        },
        unresolved_questions: if reduced_narrative.unresolved_questions.is_empty() {
            agg_unresolved
        } else {
            reduced_narrative.unresolved_questions
        },
        decisions: agg_decisions,
        action_items: agg_actions,
        blockers: agg_blockers,
        followup_questions: agg_followups,
    };

    let validated = validate_and_ground_report(&combined_raw, segments, gaps);
    Ok((
        validated,
        AnalysisExecutionMetrics {
            chunk_count,
            total_inference_ms: total_inf_ms,
            total_tokens_generated: total_tokens,
        },
    ))
}

fn call_with_bounded_repair(
    sidecar: &mut LlamaSidecar,
    sys_prompt: &str,
    user_prompt: &str,
    max_tokens: u32,
    cancel_flag: Option<&AtomicBool>,
) -> AppResult<(RawLlmReport, i64, i64)> {
    let first = sidecar.chat_json(sys_prompt, user_prompt, max_tokens, cancel_flag)?;
    let mut total_ms = first.inference_ms;
    let mut total_toks = first.completion_tokens;

    match parse_raw_report_json(&first.content) {
        Ok(parsed) => Ok((parsed, total_ms, total_toks)),
        Err(parse_err) => {
            // Capped to strictly 1 JSON repair attempt to prevent runaway inference
            let repair_prompt = format!(
                "Your previous output could not be parsed as valid JSON ({}). Fix ONLY the formatting and return ONE valid JSON object adhering to the schema. Broken output:\n{}",
                parse_err,
                first.content.chars().take(2400).collect::<String>()
            );
            let retry = sidecar.chat_json(
                "Return ONLY valid JSON fixing syntax errors. Do not invent facts.",
                &repair_prompt,
                max_tokens,
                cancel_flag,
            )?;
            total_ms += retry.inference_ms;
            total_toks += retry.completion_tokens;
            let parsed = parse_raw_report_json(&retry.content)?;
            Ok((parsed, total_ms, total_toks))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_seg(i: usize) -> TranscriptSegmentDto {
        TranscriptSegmentDto {
            id: format!("seg-{}", i),
            transcript_id: "tr1".into(),
            meeting_id: "m1".into(),
            track_id: None,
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
            start_offset_ms: (i as i64) * 5_000,
            end_offset_ms: (i as i64 + 1) * 5_000,
            text: format!("Discussion point number {} covering project delivery timelines and risk mitigation.", i),
            raw_text: None,
            detected_language: Some("en".into()),
            language_confidence: Some(0.95),
            is_language_user_overridden: false,
            confidence: Some(0.92),
            is_gap_interrupted: false,
            vad_probability: Some(0.9),
            inference_ms: Some(120),
            created_at: "2026-11-30T10:00:00Z".into(),
        }
    }

    #[test]
    fn partitions_long_transcript_with_overlap_preserving_early_and_late_segments() {
        let segs: Vec<TranscriptSegmentDto> = (0..75).map(mk_seg).collect();
        let chunks = partition_transcript_chunks(&segs, MAP_CHUNK_CHAR_LIMIT);
        assert!(chunks.len() >= 2, "75 segments must partition cleanly into multiple chunks");
        assert_eq!(chunks.first().unwrap().first().unwrap().id, "seg-0");
        assert_eq!(chunks.last().unwrap().last().unwrap().id, "seg-74");

        // Verify boundary overlap keeps contiguous context across consecutive chunks
        let c0_last_id = &chunks[0].last().unwrap().id;
        assert!(chunks[1].iter().any(|s| &s.id == c0_last_id));
    }
}
