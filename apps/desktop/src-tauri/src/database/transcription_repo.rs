use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use uuid::Uuid;

use crate::database::capture_repo::AudioGapRow;
use crate::database::Database;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptRow {
    pub id: String,
    pub meeting_id: String,
    pub pass_type: String,
    pub model_name: String,
    pub language_mode: String,
    pub preferred_languages_json: Option<String>,
    pub is_active: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSegmentDto {
    pub id: String,
    pub transcript_id: String,
    pub meeting_id: String,
    pub track_id: Option<String>,
    pub track_role: Option<String>,
    pub chunk_id: Option<String>,
    pub speaker_id: Option<String>,
    pub speaker_name: Option<String>,
    pub diarization_cluster: Option<String>,
    pub speaker_confidence: String,
    pub speaker_attribution_source: Option<String>,
    pub speaker_evidence_json: Option<String>,
    pub original_speaker_id: Option<String>,
    pub original_speaker_name: Option<String>,
    pub is_speaker_user_corrected: bool,
    pub is_overlapping_speech: bool,
    pub start_offset_ms: i64,
    pub end_offset_ms: i64,
    pub text: String,
    pub raw_text: Option<String>,
    pub detected_language: Option<String>,
    pub language_confidence: Option<f64>,
    pub is_language_user_overridden: bool,
    pub confidence: Option<f64>,
    pub is_gap_interrupted: bool,
    pub vad_probability: Option<f64>,
    pub inference_ms: Option<i64>,
    pub created_at: String,
}

pub struct NewTranscriptSegment<'a> {
    pub id: &'a str,
    pub transcript_id: &'a str,
    pub meeting_id: &'a str,
    pub track_id: Option<&'a str>,
    pub chunk_id: Option<&'a str>,
    pub speaker_id: Option<&'a str>,
    pub speaker_name: Option<&'a str>,
    pub diarization_cluster: Option<&'a str>,
    pub speaker_confidence: &'a str,
    pub speaker_attribution_source: Option<&'a str>,
    pub speaker_evidence_json: Option<&'a str>,
    pub is_overlapping_speech: bool,
    pub start_offset_ms: i64,
    pub end_offset_ms: i64,
    pub text: &'a str,
    pub raw_text: Option<&'a str>,
    pub detected_language: Option<&'a str>,
    pub language_confidence: Option<f64>,
    pub confidence: Option<f64>,
    pub is_gap_interrupted: bool,
    pub vad_probability: Option<f64>,
    pub inference_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerSummaryDto {
    pub id: String,
    pub meeting_id: String,
    pub label: String,
    pub display_name: String,
    pub cluster_label: Option<String>,
    pub source_role: String,
    pub identity_confidence: String,
    pub attribution_source: String,
    pub evidence_json: Option<String>,
    pub total_voiced_ms: i64,
    pub is_user_confirmed: bool,
    pub is_manual_override: bool,
    pub original_display_name: Option<String>,
    pub segment_count: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingParticipantDto {
    pub id: String,
    pub meeting_id: String,
    pub participant_key: String,
    pub display_name: String,
    pub is_self: bool,
    pub is_muted: bool,
    pub is_currently_present: bool,
    pub join_count: i64,
    pub first_seen_offset_ms: i64,
    pub last_seen_offset_ms: i64,
    pub webrtc_track_ids_json: Option<String>,
    pub webrtc_ssrcs_json: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerCorrectionDto {
    pub id: String,
    pub meeting_id: String,
    pub scope: String,
    pub target_speaker_id: Option<String>,
    pub target_segment_id: Option<String>,
    pub previous_speaker_id: Option<String>,
    pub previous_display_name: Option<String>,
    pub previous_confidence: Option<String>,
    pub previous_attribution_source: Option<String>,
    pub new_speaker_id: Option<String>,
    pub new_display_name: String,
    pub affected_segment_count: usize,
    pub is_reverted: bool,
    pub created_at: String,
    pub reverted_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SpeakerWindowCorroboration {
    pub speaker_id: String,
    pub speaker_name: String,
    pub signal_source: Option<String>,
    pub overlap_ratio: f64,
    pub present_remote_count: usize,
}

#[derive(Debug, Clone)]
pub struct PendingChunkForTranscription {
    pub chunk_id: String,
    pub meeting_id: String,
    pub track_id: String,
    pub track_role: String,
    pub sequence_no: i64,
    pub start_offset_ms: i64,
    pub end_offset_ms: i64,
    pub duration_ms: i64,
    pub sample_rate: u32,
    pub channels: u16,
    pub file_path: String,
    pub is_continuous: bool,
    pub gap_before_ms: i64,
    pub gap_reason: Option<String>,
    pub processing_status: String,
}

impl Database {
    /// Creates or retrieves the active live transcript record for a meeting.
    pub fn ensure_live_transcript(
        &self,
        transcript_id: &str,
        meeting_id: &str,
        model_name: &str,
        language_mode: &str,
        preferred_languages: &[String],
    ) -> AppResult<TranscriptRow> {
        let mut conn = self.lock()?;
        if let Some(existing) = conn
            .query_row(
                "SELECT id, meeting_id, pass_type, model_name, language_mode, preferred_languages_json, is_active, created_at
                 FROM transcripts
                 WHERE meeting_id = ?1 AND pass_type = 'live' AND is_active = 1
                 ORDER BY created_at DESC LIMIT 1",
                params![meeting_id],
                map_transcript_row,
            )
            .optional()?
        {
            return Ok(existing);
        }

        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        let pref_json = serde_json::to_string(preferred_languages)?;
        tx.execute(
            "INSERT INTO transcripts (
                id, meeting_id, pass_type, model_name, language_mode, preferred_languages_json, is_active, created_at
             ) VALUES (?1, ?2, 'live', ?3, ?4, ?5, 1, ?6)",
            params![transcript_id, meeting_id, model_name, language_mode, pref_json, now],
        )?;
        tx.commit()?;
        drop(conn);

        let conn = self.lock()?;
        conn.query_row(
            "SELECT id, meeting_id, pass_type, model_name, language_mode, preferred_languages_json, is_active, created_at
             FROM transcripts WHERE id = ?1",
            params![transcript_id],
            map_transcript_row,
        )
        .map_err(AppError::from)
    }

    pub fn list_finalized_chunks_pending_transcription(
        &self,
        meeting_id: &str,
        limit: usize,
    ) -> AppResult<Vec<PendingChunkForTranscription>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT c.id, c.meeting_id, c.track_id, t.track_role, c.sequence_no,
                    c.start_offset_ms, c.end_offset_ms, c.duration_ms,
                    c.sample_rate, c.channels, c.file_path,
                    c.is_continuous, c.gap_before_ms, c.gap_reason, c.processing_status
             FROM audio_chunks c
             JOIN audio_tracks t ON t.id = c.track_id
             WHERE c.meeting_id = ?1
               AND c.finalization_state IN ('finalized', 'recovered')
               AND c.processing_status IN ('recorded', 'vad_done')
               AND NOT EXISTS (
                   SELECT 1 FROM jobs j
                   WHERE j.chunk_id = c.id
                     AND j.job_type = 'transcribe_live'
                     AND j.status IN ('processing', 'completed')
               )
             ORDER BY c.start_offset_ms ASC, c.sequence_no ASC
             LIMIT ?2",
        )?;

        let rows = stmt.query_map(params![meeting_id, limit as i64], |row| {
            Ok(PendingChunkForTranscription {
                chunk_id: row.get(0)?,
                meeting_id: row.get(1)?,
                track_id: row.get(2)?,
                track_role: row.get(3)?,
                sequence_no: row.get(4)?,
                start_offset_ms: row.get(5)?,
                end_offset_ms: row.get(6)?,
                duration_ms: row.get(7)?,
                sample_rate: row.get(8)?,
                channels: row.get(9)?,
                file_path: row.get(10)?,
                is_continuous: row.get::<_, i64>(11)? != 0,
                gap_before_ms: row.get(12)?,
                gap_reason: row.get(13)?,
                processing_status: row.get(14)?,
            })
        })?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn has_gap_in_interval(
        &self,
        meeting_id: &str,
        track_id: &str,
        start_ms: i64,
        end_ms: i64,
    ) -> AppResult<bool> {
        let conn = self.lock()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM audio_gaps
             WHERE meeting_id = ?1 AND track_id = ?2
               AND end_offset_ms >= ?3 AND start_offset_ms <= ?4",
            params![meeting_id, track_id, start_ms, end_ms],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    pub fn list_audio_gaps_for_track(
        &self,
        meeting_id: &str,
        track_id: &str,
    ) -> AppResult<Vec<AudioGapRow>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, meeting_id, track_id, track_role, gap_category, reason, qpc_ticks,
                    start_offset_ms, end_offset_ms, starting_frame_pos, missing_frames,
                    missing_duration_ms, sample_rate, created_at
             FROM audio_gaps
             WHERE meeting_id = ?1 AND track_id = ?2
             ORDER BY start_offset_ms ASC",
        )?;
        let rows = stmt.query_map(params![meeting_id, track_id], |row| {
            Ok(AudioGapRow {
                id: row.get(0)?,
                meeting_id: row.get(1)?,
                track_id: row.get(2)?,
                track_role: row.get(3)?,
                gap_category: row.get(4)?,
                reason: row.get(5)?,
                qpc_ticks: row.get(6)?,
                start_offset_ms: row.get(7)?,
                end_offset_ms: row.get(8)?,
                starting_frame_pos: row.get(9)?,
                missing_frames: row.get(10)?,
                missing_duration_ms: row.get(11)?,
                sample_rate: row.get(12)?,
                created_at: row.get(13)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn set_chunk_processing_status(&self, chunk_id: &str, status: &str) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE audio_chunks SET processing_status = ?1 WHERE id = ?2",
            params![status, chunk_id],
        )?;
        Ok(())
    }

    pub fn upsert_live_transcription_job(
        &self,
        job_id: &str,
        meeting_id: &str,
        chunk_id: &str,
        status: &str,
        last_error: Option<&str>,
    ) -> AppResult<()> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        let dedupe_key = format!("transcribe_live:{}", chunk_id);
        let started_at = if status == "processing" {
            Some(now.clone())
        } else {
            None
        };
        let finished_at = if matches!(status, "completed" | "failed" | "cancelled") {
            Some(now.clone())
        } else {
            None
        };

        conn.execute(
            "INSERT INTO jobs (
                id, meeting_id, chunk_id, job_type, dedupe_key, status, priority,
                attempts, max_attempts, last_error, scheduled_at, started_at, finished_at
             ) VALUES (?1, ?2, ?3, 'transcribe_live', ?4, ?5, 50,
                       CASE WHEN ?5 = 'processing' THEN 1 ELSE 0 END, 3, ?6, ?7, ?8, ?9)
             ON CONFLICT(dedupe_key) DO UPDATE SET
                status = excluded.status,
                attempts = CASE
                    WHEN excluded.status = 'processing' THEN jobs.attempts + 1
                    ELSE jobs.attempts
                END,
                last_error = excluded.last_error,
                started_at = COALESCE(excluded.started_at, jobs.started_at),
                finished_at = excluded.finished_at",
            params![
                job_id,
                meeting_id,
                chunk_id,
                dedupe_key,
                status,
                last_error,
                now,
                started_at,
                finished_at
            ],
        )?;
        Ok(())
    }

    pub fn requeue_interrupted_transcription_work(&self) -> AppResult<usize> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let jobs_reset = tx.execute(
            "UPDATE jobs
             SET status = 'pending', started_at = NULL
             WHERE job_type = 'transcribe_live'
               AND (status IN ('processing', 'retry')
                    OR chunk_id IN (
                        SELECT id FROM audio_chunks
                        WHERE finalization_state IN ('finalized', 'recovered')
                          AND processing_status = 'vad_done'
                    ))",
            [],
        )?;
        let chunks_reset = tx.execute(
            "UPDATE audio_chunks
             SET processing_status = 'recorded'
             WHERE finalization_state IN ('finalized', 'recovered')
               AND processing_status = 'vad_done'",
            [],
        )?;
        tx.commit()?;
        Ok(jobs_reset.max(chunks_reset))
    }

    pub fn ensure_speaker(
        &self,
        meeting_id: &str,
        display_name: &str,
        source_role: &str,
    ) -> AppResult<String> {
        self.ensure_speaker_with_meta(
            meeting_id,
            display_name,
            None,
            source_role,
            "unknown",
            source_role,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ensure_speaker_with_meta(
        &self,
        meeting_id: &str,
        display_name: &str,
        cluster_label: Option<&str>,
        source_role: &str,
        identity_confidence: &str,
        attribution_source: &str,
        evidence_json: Option<&str>,
    ) -> AppResult<String> {
        let clean = display_name.trim();
        let conn = self.lock()?;
        if let Some(existing) = conn
            .query_row(
                "SELECT id FROM speakers
                 WHERE meeting_id = ?1 AND (
                    lower(COALESCE(display_name, label)) = lower(?2)
                    OR (?3 IS NOT NULL AND cluster_label = ?3)
                 )
                 ORDER BY CASE WHEN ?3 IS NOT NULL AND cluster_label = ?3 THEN 0 ELSE 1 END
                 LIMIT 1",
                params![meeting_id, clean, cluster_label],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(existing);
        }

        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let label_val = cluster_label.unwrap_or(clean);
        conn.execute(
            "INSERT INTO speakers (
                id, meeting_id, label, display_name, cluster_label, source_role,
                identity_confidence, attribution_source, evidence_json,
                total_voiced_ms, is_user_confirmed, is_manual_override, original_display_name,
                created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, 0, ?4, ?11, ?11)",
            params![
                id,
                meeting_id,
                label_val,
                clean,
                cluster_label,
                source_role,
                identity_confidence,
                attribution_source,
                evidence_json,
                if identity_confidence == "identified" { 1 } else { 0 },
                now,
            ],
        )?;
        Ok(id)
    }

    /// Resolves or creates a diarization cluster speaker (`Speaker 1`, `Speaker 2`, ...),
    /// respecting any active manual override (`is_manual_override = 1`) so live segments
    /// continue using the user's corrected name (e.g. `Rajdeep`) while preserving `cluster_label`.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_diarization_speaker(
        &self,
        meeting_id: &str,
        cluster_label: &str,
        proposed_name: Option<&str>,
        proposed_confidence: &str,
        proposed_source: &str,
        evidence_json: Option<&str>,
        voiced_delta_ms: i64,
    ) -> AppResult<(String, String, String, String, bool)> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock()?;
        if let Some((id, cur_name, cur_conf, cur_src, is_manual)) = conn
            .query_row(
                "SELECT id, COALESCE(display_name, label), identity_confidence, attribution_source, is_manual_override
                 FROM speakers
                 WHERE meeting_id = ?1 AND cluster_label = ?2
                 LIMIT 1",
                params![meeting_id, cluster_label],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)? != 0,
                    ))
                },
            )
            .optional()?
        {
            if is_manual {
                conn.execute(
                    "UPDATE speakers
                     SET total_voiced_ms = total_voiced_ms + ?1,
                         updated_at = ?2
                     WHERE id = ?3",
                    params![voiced_delta_ms.max(0), now, id],
                )?;
                return Ok((id, cur_name, cur_conf, cur_src, true));
            }

            // Upgrade unknown -> probable/identified if corroborated consistently, OR downgrade on conflict
            let (next_name, next_conf, next_src) = match (proposed_name, proposed_confidence) {
                (Some(pname), pconf) if pconf == "identified" || (pconf == "probable" && cur_conf != "identified") => {
                    if cur_conf == "probable" && !cur_name.eq_ignore_ascii_case(pname) && cur_name != "Unknown participant" {
                        // Two distinct Meet participant names collided on the same voice cluster -> revert honestly to Unknown participant!
                        ("Unknown participant".to_string(), "unknown".to_string(), "acoustic_cluster".to_string())
                    } else {
                        (pname.to_string(), pconf.to_string(), proposed_source.to_string())
                    }
                }
                _ => (cur_name, cur_conf, cur_src),
            };

            conn.execute(
                "UPDATE speakers
                 SET display_name = ?1,
                     identity_confidence = ?2,
                     attribution_source = ?3,
                     evidence_json = COALESCE(?4, evidence_json),
                     total_voiced_ms = total_voiced_ms + ?5,
                     is_user_confirmed = CASE WHEN ?2 = 'identified' THEN 1 ELSE is_user_confirmed END,
                     updated_at = ?6
                 WHERE id = ?7",
                params![
                    next_name,
                    next_conf,
                    next_src,
                    evidence_json,
                    voiced_delta_ms.max(0),
                    now,
                    id
                ],
            )?;
            let _ = conn.execute(
                "UPDATE segments
                 SET speaker_confidence = ?1,
                     speaker_attribution_source = ?2
                 WHERE speaker_id = ?3
                   AND is_speaker_user_corrected = 0",
                params![next_conf, next_src, id],
            );
            return Ok((id, next_name, next_conf, next_src, false));
        }

        let id = Uuid::new_v4().to_string();
        let initial_name = proposed_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Unknown participant")
            .to_string();
        conn.execute(
            "INSERT INTO speakers (
                id, meeting_id, label, display_name, cluster_label, source_role,
                identity_confidence, attribution_source, evidence_json,
                total_voiced_ms, is_user_confirmed, is_manual_override, original_display_name,
                created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?3, 'remote_system', ?5, ?6, ?7, ?8, ?9, 0, ?4, ?10, ?10)",
            params![
                id,
                meeting_id,
                cluster_label,
                initial_name,
                proposed_confidence,
                proposed_source,
                evidence_json,
                voiced_delta_ms.max(0),
                if proposed_confidence == "identified" { 1 } else { 0 },
                now,
            ],
        )?;
        Ok((
            id,
            initial_name,
            proposed_confidence.to_string(),
            proposed_source.to_string(),
            false,
        ))
    }

    pub fn record_speaker_activity(
        &self,
        meeting_id: &str,
        speaker_name: &str,
        source_role: &str,
        offset_ms: i64,
    ) -> AppResult<String> {
        self.record_speaker_activity_with_meta(
            meeting_id,
            speaker_name,
            source_role,
            offset_ms,
            None,
            false,
        )
    }

    pub fn record_speaker_activity_with_meta(
        &self,
        meeting_id: &str,
        speaker_name: &str,
        source_role: &str,
        offset_ms: i64,
        signal_source: Option<&str>,
        is_self: bool,
    ) -> AppResult<String> {
        let speaker_id = self.ensure_speaker_with_meta(
            meeting_id,
            speaker_name,
            None,
            source_role,
            if source_role == "local_mic" { "identified" } else { "probable" },
            if source_role == "local_mic" { "separate_track" } else { "webrtc_corroborated" },
            signal_source,
        )?;
        let conn = self.lock()?;
        let last_open: Option<(String, String)> = conn
            .query_row(
                "SELECT id, speaker_id FROM speaker_activity_spans
                 WHERE meeting_id = ?1 AND end_offset_ms IS NULL
                 ORDER BY start_offset_ms DESC
                 LIMIT 1",
                params![meeting_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;

        if let Some((open_id, open_speaker_id)) = last_open {
            if open_speaker_id == speaker_id {
                return Ok(speaker_id);
            }
            conn.execute(
                "UPDATE speaker_activity_spans SET end_offset_ms = ?1 WHERE id = ?2",
                params![offset_ms.max(0), open_id],
            )?;
        }

        let span_id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO speaker_activity_spans (
                id, meeting_id, speaker_id, start_offset_ms, end_offset_ms, signal_source, is_self, created_at
             ) VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, ?7)",
            params![
                span_id,
                meeting_id,
                speaker_id,
                offset_ms.max(0),
                signal_source,
                if is_self { 1 } else { 0 },
                now,
            ],
        )?;
        Ok(speaker_id)
    }

    pub fn close_open_speaker_span(&self, meeting_id: &str, offset_ms: i64) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE speaker_activity_spans
             SET end_offset_ms = ?1
             WHERE meeting_id = ?2 AND end_offset_ms IS NULL",
            params![offset_ms.max(0), meeting_id],
        )?;
        Ok(())
    }

    pub fn resolve_speaker_for_window(
        &self,
        meeting_id: &str,
        start_ms: i64,
        end_ms: i64,
    ) -> AppResult<Option<(String, String)>> {
        if let Some(corr) = self.resolve_remote_corroboration_for_window(meeting_id, start_ms, end_ms)? {
            return Ok(Some((corr.speaker_id, corr.speaker_name)));
        }
        Ok(None)
    }

    /// Evaluates overlapping non-self Google Meet DOM activity spans and active remote participant count.
    /// Returns `None` if multiple different remote DOM spans collided similarly or no reliable signal exists.
    pub fn resolve_remote_corroboration_for_window(
        &self,
        meeting_id: &str,
        start_ms: i64,
        end_ms: i64,
    ) -> AppResult<Option<SpeakerWindowCorroboration>> {
        let conn = self.lock()?;
        let win_len = (end_ms - start_ms).max(1) as f64;
        let present_remote_count: usize = conn
            .query_row(
                "SELECT COUNT(*) FROM meeting_participants
                 WHERE meeting_id = ?1 AND is_self = 0 AND is_currently_present = 1",
                params![meeting_id],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize;

        let mut stmt = conn.prepare(
            "SELECT sa.speaker_id, COALESCE(sp.display_name, sp.label), sa.start_offset_ms,
                    COALESCE(sa.end_offset_ms, ?3), sa.signal_source
             FROM speaker_activity_spans sa
             JOIN speakers sp ON sp.id = sa.speaker_id
             WHERE sa.meeting_id = ?1
               AND sa.is_self = 0
               AND sp.source_role != 'local_mic'
               AND LOWER(COALESCE(sp.display_name, sp.label)) NOT IN ('work', 'you', 'default', 'unknown participant')
               AND sa.start_offset_ms <= ?3
               AND (sa.end_offset_ms IS NULL OR sa.end_offset_ms >= ?2)
             ORDER BY sa.start_offset_ms ASC",
        )?;

        let mut overlap_by_speaker: std::collections::HashMap<String, (String, i64, Option<String>)> =
            std::collections::HashMap::new();
        let rows = stmt.query_map(params![meeting_id, start_ms - 800, end_ms + 800], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?;

        for row in rows {
            let (sp_id, sp_name, sa_start, sa_end, sig_src) = row?;
            let ov_start = sa_start.max(start_ms - 600);
            let ov_end = sa_end.min(end_ms + 600);
            let ov_ms = (ov_end - ov_start).max(1);
            let entry = overlap_by_speaker
                .entry(sp_id)
                .or_insert_with(|| (sp_name, 0, sig_src.clone()));
            entry.1 += ov_ms;
            if entry.2.is_none() {
                entry.2 = sig_src;
            }
        }

        if overlap_by_speaker.is_empty() {
            // Deterministic 1-on-1 / 2-person call fallback: when exactly 1 non-self remote
            // participant is present on the call roster, remote loopback audio belongs to them.
            if present_remote_count == 1 {
                if let Some(sole_name) = conn
                    .query_row(
                        "SELECT display_name
                         FROM meeting_participants
                         WHERE meeting_id = ?1
                           AND is_self = 0
                           AND is_currently_present = 1
                           AND LOWER(display_name) NOT IN ('work', 'you', 'default', 'unknown participant')
                         LIMIT 1",
                        params![meeting_id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?
                {
                    drop(stmt);
                    drop(conn);
                    let sp_id = self.ensure_speaker_with_meta(
                        meeting_id,
                        &sole_name,
                        None,
                        "remote_system",
                        "identified",
                        "webrtc_corroborated",
                        Some("{\"signal\":\"sole_remote_roster\",\"presentRemoteCount\":1}"),
                    )?;
                    return Ok(Some(SpeakerWindowCorroboration {
                        speaker_id: sp_id,
                        speaker_name: sole_name,
                        signal_source: Some("sole_remote_roster".to_string()),
                        overlap_ratio: 1.0,
                        present_remote_count: 1,
                    }));
                }
            }
            return Ok(None);
        }

        let mut ranked: Vec<(String, String, i64, Option<String>)> = overlap_by_speaker
            .into_iter()
            .map(|(id, (name, ov, src))| (id, name, ov, src))
            .collect();
        ranked.sort_by(|a, b| b.2.cmp(&a.2));

        let (best_id, best_name, best_ov, best_src) = ranked[0].clone();
        let second_ov = ranked.get(1).map(|r| r.2).unwrap_or(0);
        let overlap_ratio = (best_ov as f64 / win_len).clamp(0.0, 1.0);

        // Require clear dominance over any runner-up DOM speaker span
        if second_ov > 0 && (best_ov as f64) < (second_ov as f64) * 1.6 {
            return Ok(None);
        }

        Ok(Some(SpeakerWindowCorroboration {
            speaker_id: best_id,
            speaker_name: best_name,
            signal_source: best_src,
            overlap_ratio,
            present_remote_count,
        }))
    }

    pub fn insert_transcript_segment(
        &self,
        seg: &NewTranscriptSegment<'_>,
        track_role: Option<&str>,
    ) -> AppResult<TranscriptSegmentDto> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO segments (
                id, transcript_id, meeting_id, track_id, chunk_id, speaker_id,
                diarization_cluster, speaker_confidence, speaker_attribution_source,
                speaker_evidence_json, original_speaker_id, original_speaker_name,
                is_speaker_user_corrected, is_overlapping_speech,
                start_offset_ms, end_offset_ms, text, raw_text, detected_language,
                language_confidence, is_language_user_overridden, confidence,
                is_echo_bleed_suspected, is_gap_interrupted, vad_probability, inference_ms, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?6, ?11, 0, ?12, ?13, ?14, ?15, ?16, ?17, ?18, 0, ?19, 0, ?20, ?21, ?22, ?23)",
            params![
                seg.id,
                seg.transcript_id,
                seg.meeting_id,
                seg.track_id,
                seg.chunk_id,
                seg.speaker_id,
                seg.diarization_cluster,
                seg.speaker_confidence,
                seg.speaker_attribution_source,
                seg.speaker_evidence_json,
                seg.speaker_name,
                if seg.is_overlapping_speech { 1 } else { 0 },
                seg.start_offset_ms,
                seg.end_offset_ms,
                seg.text,
                seg.raw_text.unwrap_or(seg.text),
                seg.detected_language,
                seg.language_confidence,
                seg.confidence,
                if seg.is_gap_interrupted { 1 } else { 0 },
                seg.vad_probability,
                seg.inference_ms,
                now,
            ],
        )?;

        Ok(TranscriptSegmentDto {
            id: seg.id.to_string(),
            transcript_id: seg.transcript_id.to_string(),
            meeting_id: seg.meeting_id.to_string(),
            track_id: seg.track_id.map(str::to_string),
            track_role: track_role.map(str::to_string),
            chunk_id: seg.chunk_id.map(str::to_string),
            speaker_id: seg.speaker_id.map(str::to_string),
            speaker_name: seg.speaker_name.map(str::to_string),
            diarization_cluster: seg.diarization_cluster.map(str::to_string),
            speaker_confidence: seg.speaker_confidence.to_string(),
            speaker_attribution_source: seg.speaker_attribution_source.map(str::to_string),
            speaker_evidence_json: seg.speaker_evidence_json.map(str::to_string),
            original_speaker_id: seg.speaker_id.map(str::to_string),
            original_speaker_name: seg.speaker_name.map(str::to_string),
            is_speaker_user_corrected: false,
            is_overlapping_speech: seg.is_overlapping_speech,
            start_offset_ms: seg.start_offset_ms,
            end_offset_ms: seg.end_offset_ms,
            text: seg.text.to_string(),
            raw_text: Some(seg.raw_text.unwrap_or(seg.text).to_string()),
            detected_language: seg.detected_language.map(str::to_string),
            language_confidence: seg.language_confidence,
            is_language_user_overridden: false,
            confidence: seg.confidence,
            is_gap_interrupted: seg.is_gap_interrupted,
            vad_probability: seg.vad_probability,
            inference_ms: seg.inference_ms,
            created_at: now,
        })
    }

    pub fn list_transcript_segments_for_meeting(
        &self,
        meeting_id: &str,
    ) -> AppResult<Vec<TranscriptSegmentDto>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT s.id, s.transcript_id, s.meeting_id, s.track_id, t.track_role, s.chunk_id,
                    s.speaker_id, COALESCE(sp.display_name, sp.label),
                    s.diarization_cluster, s.speaker_confidence, s.speaker_attribution_source,
                    s.speaker_evidence_json, s.original_speaker_id, s.original_speaker_name,
                    s.is_speaker_user_corrected, s.is_overlapping_speech,
                    s.start_offset_ms, s.end_offset_ms, s.text, s.raw_text, s.detected_language,
                    s.language_confidence, s.is_language_user_overridden, s.confidence,
                    s.is_gap_interrupted, s.vad_probability, s.inference_ms, s.created_at
             FROM segments s
             LEFT JOIN audio_tracks t ON t.id = s.track_id
             LEFT JOIN speakers sp ON sp.id = s.speaker_id
             WHERE s.meeting_id = ?1
             ORDER BY s.start_offset_ms ASC, s.created_at ASC",
        )?;

        let rows = stmt.query_map(params![meeting_id], |row| {
            Ok(TranscriptSegmentDto {
                id: row.get(0)?,
                transcript_id: row.get(1)?,
                meeting_id: row.get(2)?,
                track_id: row.get(3)?,
                track_role: row.get(4)?,
                chunk_id: row.get(5)?,
                speaker_id: row.get(6)?,
                speaker_name: row.get(7)?,
                diarization_cluster: row.get(8)?,
                speaker_confidence: row
                    .get::<_, Option<String>>(9)?
                    .unwrap_or_else(|| "unknown".to_string()),
                speaker_attribution_source: row.get(10)?,
                speaker_evidence_json: row.get(11)?,
                original_speaker_id: row.get(12)?,
                original_speaker_name: row.get(13)?,
                is_speaker_user_corrected: row.get::<_, Option<i64>>(14)?.unwrap_or(0) != 0,
                is_overlapping_speech: row.get::<_, Option<i64>>(15)?.unwrap_or(0) != 0,
                start_offset_ms: row.get(16)?,
                end_offset_ms: row.get(17)?,
                text: row.get(18)?,
                raw_text: row.get(19)?,
                detected_language: row.get(20)?,
                language_confidence: row.get(21)?,
                is_language_user_overridden: row.get::<_, i64>(22)? != 0,
                confidence: row.get(23)?,
                is_gap_interrupted: row.get::<_, i64>(24)? != 0,
                vad_probability: row.get(25)?,
                inference_ms: row.get(26)?,
                created_at: row.get(27)?,
            })
        })?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn set_transcript_runtime_telemetry(
        &self,
        transcript_id: &str,
        backend: &str,
        peak_vram_mb: Option<i64>,
    ) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE transcripts SET execution_backend = ?1, peak_vram_mb = COALESCE(?2, peak_vram_mb) WHERE id = ?3",
            params![backend, peak_vram_mb, transcript_id],
        )?;
        Ok(())
    }

    /// Synchronizes current Google Meet DOM / WebRTC participant presence & join/leave counts.
    #[allow(clippy::type_complexity)]
    pub fn sync_meeting_participants(
        &self,
        meeting_id: &str,
        offset_ms: i64,
        present_entries: &[(String, String, bool, bool)], // (participant_key, display_name, is_self, is_muted)
        track_ids: &[String],
        ssrcs: &[u32],
    ) -> AppResult<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        let tracks_json = serde_json::to_string(track_ids)?;
        let ssrcs_json = serde_json::to_string(ssrcs)?;

        // Mark all existing participants absent until confirmed in this snapshot
        let present_keys: std::collections::HashSet<&str> =
            present_entries.iter().map(|(k, _, _, _)| k.as_str()).collect();

        let mut prev_present = std::collections::HashMap::<String, bool>::new();
        {
            let mut stmt = tx.prepare(
                "SELECT participant_key, is_currently_present FROM meeting_participants WHERE meeting_id = ?1",
            )?;
            let rows = stmt.query_map(params![meeting_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0))
            })?;
            for row in rows {
                let (k, pres) = row?;
                prev_present.insert(k, pres);
            }
        }

        for (key, was_pres) in &prev_present {
            if *was_pres && !present_keys.contains(key.as_str()) {
                tx.execute(
                    "UPDATE meeting_participants
                     SET is_currently_present = 0, last_seen_offset_ms = ?1, updated_at = ?2
                     WHERE meeting_id = ?3 AND participant_key = ?4",
                    params![offset_ms.max(0), now, meeting_id, key],
                )?;
            }
        }

        for (key, name, is_self, is_muted) in present_entries {
            match prev_present.get(key) {
                None => {
                    let pid = Uuid::new_v4().to_string();
                    tx.execute(
                        "INSERT INTO meeting_participants (
                            id, meeting_id, participant_key, display_name, is_self, is_muted,
                            is_currently_present, join_count, first_seen_offset_ms, last_seen_offset_ms,
                            webrtc_track_ids_json, webrtc_ssrcs_json, updated_at
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, 1, ?7, ?7, ?8, ?9, ?10)",
                        params![
                            pid,
                            meeting_id,
                            key,
                            name,
                            if *is_self { 1 } else { 0 },
                            if *is_muted { 1 } else { 0 },
                            offset_ms.max(0),
                            tracks_json,
                            ssrcs_json,
                            now,
                        ],
                    )?;
                }
                Some(was_pres) => {
                    let rejoin_inc = if !*was_pres { 1 } else { 0 };
                    tx.execute(
                        "UPDATE meeting_participants
                         SET display_name = ?1,
                             is_self = ?2,
                             is_muted = ?3,
                             is_currently_present = 1,
                             join_count = join_count + ?4,
                             last_seen_offset_ms = ?5,
                             webrtc_track_ids_json = ?6,
                             webrtc_ssrcs_json = ?7,
                             updated_at = ?8
                         WHERE meeting_id = ?9 AND participant_key = ?10",
                        params![
                            name,
                            if *is_self { 1 } else { 0 },
                            if *is_muted { 1 } else { 0 },
                            rejoin_inc,
                            offset_ms.max(0),
                            tracks_json,
                            ssrcs_json,
                            now,
                            meeting_id,
                            key,
                        ],
                    )?;
                }
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn list_meeting_participants(
        &self,
        meeting_id: &str,
    ) -> AppResult<Vec<MeetingParticipantDto>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, meeting_id, participant_key, display_name, is_self, is_muted,
                    is_currently_present, join_count, first_seen_offset_ms, last_seen_offset_ms,
                    webrtc_track_ids_json, webrtc_ssrcs_json
             FROM meeting_participants
             WHERE meeting_id = ?1
             ORDER BY is_self ASC, first_seen_offset_ms ASC, display_name ASC",
        )?;
        let rows = stmt.query_map(params![meeting_id], |r| {
            Ok(MeetingParticipantDto {
                id: r.get(0)?,
                meeting_id: r.get(1)?,
                participant_key: r.get(2)?,
                display_name: r.get(3)?,
                is_self: r.get::<_, i64>(4)? != 0,
                is_muted: r.get::<_, i64>(5)? != 0,
                is_currently_present: r.get::<_, i64>(6)? != 0,
                join_count: r.get(7)?,
                first_seen_offset_ms: r.get(8)?,
                last_seen_offset_ms: r.get(9)?,
                webrtc_track_ids_json: r.get(10)?,
                webrtc_ssrcs_json: r.get(11)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_meeting_speakers(&self, meeting_id: &str) -> AppResult<Vec<SpeakerSummaryDto>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT sp.id, sp.meeting_id, sp.label, COALESCE(sp.display_name, sp.label),
                    sp.cluster_label, sp.source_role, sp.identity_confidence, sp.attribution_source,
                    sp.evidence_json, sp.total_voiced_ms, sp.is_user_confirmed,
                    sp.is_manual_override, sp.original_display_name,
                    (SELECT COUNT(*) FROM segments s WHERE s.speaker_id = sp.id)
             FROM speakers sp
             WHERE sp.meeting_id = ?1
             ORDER BY sp.created_at ASC",
        )?;
        let rows = stmt.query_map(params![meeting_id], |r| {
            Ok(SpeakerSummaryDto {
                id: r.get(0)?,
                meeting_id: r.get(1)?,
                label: r.get(2)?,
                display_name: r.get(3)?,
                cluster_label: r.get(4)?,
                source_role: r.get(5)?,
                identity_confidence: r.get(6)?,
                attribution_source: r.get(7)?,
                evidence_json: r.get(8)?,
                total_voiced_ms: r.get(9)?,
                is_user_confirmed: r.get::<_, i64>(10)? != 0,
                is_manual_override: r.get::<_, i64>(11)? != 0,
                original_display_name: r.get(12)?,
                segment_count: r.get(13)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Manually renames an entire diarized/detected speaker (`Speaker 2 -> Rajdeep`),
    /// persisting cleanly in SQLite while preserving original automatic attribution and full reversibility.
    pub fn assign_speaker_name(
        &self,
        meeting_id: &str,
        speaker_id: &str,
        new_display_name: &str,
    ) -> AppResult<SpeakerCorrectionDto> {
        let clean_name = new_display_name.trim();
        if clean_name.is_empty() {
            return Err(AppError::Validation(
                "Speaker display name must not be empty.".to_string(),
            ));
        }

        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();

        let (prev_name, prev_conf, prev_src, _orig_disp) = tx
            .query_row(
                "SELECT COALESCE(display_name, label), identity_confidence, attribution_source, original_display_name
                 FROM speakers WHERE id = ?1 AND meeting_id = ?2",
                params![speaker_id, meeting_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("Speaker '{}' not found", speaker_id)))?;

        let affected_seg_ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id FROM segments WHERE meeting_id = ?1 AND speaker_id = ?2",
            )?;
            let rows = stmt.query_map(params![meeting_id, speaker_id], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        tx.execute(
            "UPDATE speakers
             SET original_display_name = COALESCE(original_display_name, COALESCE(display_name, label)),
                 display_name = ?1,
                 identity_confidence = 'identified',
                 attribution_source = 'manual_correction',
                 is_user_confirmed = 1,
                 is_manual_override = 1,
                 updated_at = ?2
             WHERE id = ?3",
            params![clean_name, now, speaker_id],
        )?;

        tx.execute(
            "UPDATE segments
             SET original_speaker_id = COALESCE(original_speaker_id, speaker_id),
                 original_speaker_name = COALESCE(original_speaker_name, ?1),
                 speaker_confidence = 'identified',
                 speaker_attribution_source = 'manual_correction',
                 is_speaker_user_corrected = 1
             WHERE meeting_id = ?2 AND speaker_id = ?3",
            params![prev_name, meeting_id, speaker_id],
        )?;

        let corr_id = Uuid::new_v4().to_string();
        let segs_json = serde_json::to_string(&affected_seg_ids)?;
        tx.execute(
            "INSERT INTO speaker_corrections (
                id, meeting_id, scope, target_speaker_id, target_segment_id,
                previous_speaker_id, previous_display_name, previous_confidence, previous_attribution_source,
                new_speaker_id, new_display_name, affected_segment_ids_json, is_reverted, created_at
             ) VALUES (?1, ?2, 'speaker_cluster', ?3, NULL, ?3, ?4, ?5, ?6, ?3, ?7, ?8, 0, ?9)",
            params![
                corr_id,
                meeting_id,
                speaker_id,
                prev_name,
                prev_conf,
                prev_src,
                clean_name,
                segs_json,
                now,
            ],
        )?;

        tx.commit()?;
        Ok(SpeakerCorrectionDto {
            id: corr_id,
            meeting_id: meeting_id.to_string(),
            scope: "speaker_cluster".to_string(),
            target_speaker_id: Some(speaker_id.to_string()),
            target_segment_id: None,
            previous_speaker_id: Some(speaker_id.to_string()),
            previous_display_name: Some(prev_name),
            previous_confidence: Some(prev_conf),
            previous_attribution_source: Some(prev_src),
            new_speaker_id: Some(speaker_id.to_string()),
            new_display_name: clean_name.to_string(),
            affected_segment_count: affected_seg_ids.len(),
            is_reverted: false,
            created_at: now,
            reverted_at: None,
        })
    }

    /// Reassigns a single transcript segment to `new_display_name` (creating/reusing a confirmed speaker row),
    /// preserving original attribution & reversibility.
    pub fn reassign_segment_speaker(
        &self,
        meeting_id: &str,
        segment_id: &str,
        new_display_name: &str,
    ) -> AppResult<SpeakerCorrectionDto> {
        let clean_name = new_display_name.trim();
        if clean_name.is_empty() {
            return Err(AppError::Validation(
                "Speaker display name must not be empty.".to_string(),
            ));
        }

        let target_id = self.ensure_speaker_with_meta(
            meeting_id,
            clean_name,
            None,
            "remote_system",
            "identified",
            "manual_correction",
            None,
        )?;

        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();

        let (prev_sp_id, prev_conf, prev_src, prev_sp_name) = tx
            .query_row(
                "SELECT s.speaker_id, s.speaker_confidence, s.speaker_attribution_source,
                        COALESCE(sp.display_name, sp.label, 'Unknown participant')
                 FROM segments s
                 LEFT JOIN speakers sp ON sp.id = s.speaker_id
                 WHERE s.id = ?1 AND s.meeting_id = ?2",
                params![segment_id, meeting_id],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("Segment '{}' not found", segment_id)))?;

        tx.execute(
            "UPDATE segments
             SET original_speaker_id = COALESCE(original_speaker_id, speaker_id),
                 original_speaker_name = COALESCE(original_speaker_name, ?1),
                 speaker_id = ?2,
                 speaker_confidence = 'identified',
                 speaker_attribution_source = 'manual_correction',
                 is_speaker_user_corrected = 1
             WHERE id = ?3",
            params![prev_sp_name, target_id, segment_id],
        )?;

        tx.execute(
            "UPDATE speakers
             SET display_name = ?1,
                 identity_confidence = 'identified',
                 attribution_source = 'manual_correction',
                 is_user_confirmed = 1,
                 updated_at = ?2
             WHERE id = ?3",
            params![clean_name, now, target_id],
        )?;

        let corr_id = Uuid::new_v4().to_string();
        let segs_json = serde_json::to_string(&vec![segment_id])?;
        tx.execute(
            "INSERT INTO speaker_corrections (
                id, meeting_id, scope, target_speaker_id, target_segment_id,
                previous_speaker_id, previous_display_name, previous_confidence, previous_attribution_source,
                new_speaker_id, new_display_name, affected_segment_ids_json, is_reverted, created_at
             ) VALUES (?1, ?2, 'segment', ?3, ?4, ?5, ?6, ?7, ?8, ?3, ?9, ?10, 0, ?11)",
            params![
                corr_id,
                meeting_id,
                target_id,
                segment_id,
                prev_sp_id,
                prev_sp_name,
                prev_conf,
                prev_src,
                clean_name,
                segs_json,
                now,
            ],
        )?;

        tx.commit()?;
        Ok(SpeakerCorrectionDto {
            id: corr_id,
            meeting_id: meeting_id.to_string(),
            scope: "segment".to_string(),
            target_speaker_id: Some(target_id.clone()),
            target_segment_id: Some(segment_id.to_string()),
            previous_speaker_id: prev_sp_id,
            previous_display_name: Some(prev_sp_name),
            previous_confidence: Some(prev_conf),
            previous_attribution_source: prev_src,
            new_speaker_id: Some(target_id),
            new_display_name: clean_name.to_string(),
            affected_segment_count: 1,
            is_reverted: false,
            created_at: now,
            reverted_at: None,
        })
    }

    /// Reverses a prior manual speaker correction cleanly back to the preserved original attribution.
    pub fn revert_speaker_correction(&self, correction_id: &str) -> AppResult<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();

        let (scope, meeting_id, target_speaker_id, target_segment_id, prev_sp_id, prev_disp, prev_conf, prev_src, segs_json, is_rev) = tx
            .query_row(
                "SELECT scope, meeting_id, target_speaker_id, target_segment_id,
                        previous_speaker_id, previous_display_name, previous_confidence,
                        previous_attribution_source, affected_segment_ids_json, is_reverted
                 FROM speaker_corrections WHERE id = ?1",
                params![correction_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, Option<String>>(7)?,
                        r.get::<_, String>(8)?,
                        r.get::<_, i64>(9)? != 0,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("Correction '{}' not found", correction_id)))?;

        if is_rev {
            return Ok(());
        }

        let restored_conf = prev_conf.unwrap_or_else(|| "unknown".to_string());
        let affected_ids: Vec<String> = serde_json::from_str(&segs_json).unwrap_or_default();

        if scope == "speaker_cluster" {
            if let Some(sp_id) = target_speaker_id {
                let restore_name = prev_disp.as_deref().unwrap_or("Speaker");
                let restore_src = prev_src.as_deref().unwrap_or("acoustic_cluster");
                tx.execute(
                    "UPDATE speakers
                     SET display_name = ?1,
                         identity_confidence = ?2,
                         attribution_source = ?3,
                         is_manual_override = 0,
                         is_user_confirmed = CASE WHEN ?2 = 'identified' THEN 1 ELSE 0 END,
                         updated_at = ?4
                     WHERE id = ?5 AND meeting_id = ?6",
                    params![restore_name, restored_conf, restore_src, now, sp_id, meeting_id],
                )?;
                for sid in &affected_ids {
                    tx.execute(
                        "UPDATE segments
                         SET speaker_id = COALESCE(?1, original_speaker_id, speaker_id),
                             speaker_confidence = ?2,
                             speaker_attribution_source = ?3,
                             is_speaker_user_corrected = 0
                         WHERE id = ?4",
                        params![prev_sp_id, restored_conf, restore_src, sid],
                    )?;
                }
            }
        } else if let Some(seg_id) = target_segment_id {
            let restore_src = prev_src.as_deref().unwrap_or("acoustic_cluster");
            tx.execute(
                "UPDATE segments
                 SET speaker_id = ?1,
                     speaker_confidence = ?2,
                     speaker_attribution_source = ?3,
                     is_speaker_user_corrected = 0
                 WHERE id = ?4",
                params![prev_sp_id, restored_conf, restore_src, seg_id],
            )?;
        }

        tx.execute(
            "UPDATE speaker_corrections SET is_reverted = 1, reverted_at = ?1 WHERE id = ?2",
            params![now, correction_id],
        )?;

        tx.commit()?;
        Ok(())
    }

    pub fn list_speaker_corrections(&self, meeting_id: &str) -> AppResult<Vec<SpeakerCorrectionDto>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, meeting_id, scope, target_speaker_id, target_segment_id,
                    previous_speaker_id, previous_display_name, previous_confidence,
                    previous_attribution_source, new_speaker_id, new_display_name,
                    affected_segment_ids_json, is_reverted, created_at, reverted_at
             FROM speaker_corrections
             WHERE meeting_id = ?1
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![meeting_id], |r| {
            let json_str: String = r.get(11)?;
            let cnt = serde_json::from_str::<Vec<String>>(&json_str)
                .map(|v| v.len())
                .unwrap_or(0);
            Ok(SpeakerCorrectionDto {
                id: r.get(0)?,
                meeting_id: r.get(1)?,
                scope: r.get(2)?,
                target_speaker_id: r.get(3)?,
                target_segment_id: r.get(4)?,
                previous_speaker_id: r.get(5)?,
                previous_display_name: r.get(6)?,
                previous_confidence: r.get(7)?,
                previous_attribution_source: r.get(8)?,
                new_speaker_id: r.get(9)?,
                new_display_name: r.get(10)?,
                affected_segment_count: cnt,
                is_reverted: r.get::<_, i64>(12)? != 0,
                created_at: r.get(13)?,
                reverted_at: r.get(14)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn override_segment_language(
        &self,
        segment_id: &str,
        language: Option<&str>,
    ) -> AppResult<()> {
        let conn = self.lock()?;
        let affected = conn.execute(
            "UPDATE segments
             SET detected_language = ?1, is_language_user_overridden = 1
             WHERE id = ?2",
            params![language, segment_id],
        )?;
        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Transcript segment {} not found",
                segment_id
            )));
        }
        Ok(())
    }

    pub fn requeue_meeting_chunks_for_transcription(&self, meeting_id: &str) -> AppResult<usize> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM segments WHERE meeting_id = ?1",
            params![meeting_id],
        )?;
        tx.execute(
            "DELETE FROM jobs WHERE meeting_id = ?1 AND job_type = 'transcribe_live'",
            params![meeting_id],
        )?;
        let reset = tx.execute(
            "UPDATE audio_chunks SET processing_status = 'recorded'
             WHERE meeting_id = ?1 AND finalization_state IN ('finalized', 'recovered')",
            params![meeting_id],
        )?;
        tx.commit()?;
        Ok(reset)
    }
}

fn map_transcript_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TranscriptRow> {
    Ok(TranscriptRow {
        id: row.get(0)?,
        meeting_id: row.get(1)?,
        pass_type: row.get(2)?,
        model_name: row.get(3)?,
        language_mode: row.get(4)?,
        preferred_languages_json: row.get(5)?,
        is_active: row.get::<_, i64>(6)? != 0,
        created_at: row.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::capture_repo::{
        FinalizeChunkRecord, NewAudioTrackRecord, NewMeetingRecord,
    };

    #[test]
    fn stores_multilingual_and_unknown_segments_with_fts_and_recovery() {
        let db = Database::open_in_memory().expect("db");
        db.create_recording_meeting(&NewMeetingRecord {
            id: "m-tr1",
            title: "Multilingual Live Sync",
            platform_hint: Some("Google Meet"),
            started_at: "2026-11-30T10:00:00Z",
            qpc_origin: 0,
            qpc_frequency: 10_000_000,
            report_language: Some("en"),
            consent_acknowledged: true,
        })
        .expect("meeting");

        db.insert_audio_track(&NewAudioTrackRecord {
            id: "t-mic",
            meeting_id: "m-tr1",
            track_role: "microphone",
            device_id: "mic1",
            device_name: "Built-in Mic",
            sample_rate: 48_000,
            channels: 2,
            sample_format: "f32le",
            file_path: "track_b",
            started_offset_ms: 0,
        })
        .expect("track");

        db.insert_audio_chunk_writing(
            "c1",
            "m-tr1",
            "t-mic",
            0,
            0,
            0,
            Some(0),
            48_000,
            2,
            "c1.wav.part",
        )
        .expect("chunk");
        db.finalize_audio_chunk(&FinalizeChunkRecord {
            id: "c1",
            end_offset_ms: 10_000,
            duration_ms: 10_000,
            qpc_end_ticks: 100_000_000,
            device_pos_end_frames: Some(480_000),
            file_path: "c1.wav",
            byte_size: 3_840_044,
            frame_count: 480_000,
            active_frames: 480_000,
            silent_frames: 0,
            dropped_frames: 0,
            drift_ppm: None,
            finalization_state: "finalized",
        })
        .expect("finalize");

        let tr = db
            .ensure_live_transcript(
                "tr-live-1",
                "m-tr1",
                "ggml-base-q5_1",
                "auto",
                &["en".into(), "hi".into(), "bn".into()],
            )
            .expect("transcript");
        assert_eq!(tr.pass_type, "live");

        db.insert_transcript_segment(
            &NewTranscriptSegment {
                id: "seg-hi",
                transcript_id: &tr.id,
                meeting_id: "m-tr1",
                track_id: Some("t-mic"),
                chunk_id: Some("c1"),
                speaker_id: None,
                speaker_name: None,
                diarization_cluster: None,
                speaker_confidence: "identified",
                speaker_attribution_source: Some("separate_track"),
                speaker_evidence_json: None,
                is_overlapping_speech: false,
                start_offset_ms: 1200,
                end_offset_ms: 4100,
                text: "हम कल deployment करेंगे",
                raw_text: None,
                detected_language: Some("hi"),
                language_confidence: Some(0.91),
                confidence: Some(0.84),
                is_gap_interrupted: false,
                vad_probability: Some(0.88),
                inference_ms: Some(420),
            },
            Some("microphone"),
        )
        .expect("seg-hi");

        db.insert_transcript_segment(
            &NewTranscriptSegment {
                id: "seg-unk",
                transcript_id: &tr.id,
                meeting_id: "m-tr1",
                track_id: Some("t-mic"),
                chunk_id: Some("c1"),
                speaker_id: None,
                speaker_name: None,
                diarization_cluster: None,
                speaker_confidence: "unknown",
                speaker_attribution_source: None,
                speaker_evidence_json: None,
                is_overlapping_speech: false,
                start_offset_ms: 5000,
                end_offset_ms: 6100,
                text: "hmm",
                raw_text: None,
                detected_language: None,
                language_confidence: Some(0.32),
                confidence: Some(0.45),
                is_gap_interrupted: true,
                vad_probability: Some(0.61),
                inference_ms: Some(180),
            },
            Some("microphone"),
        )
        .expect("seg-unk");

        let segs = db
            .list_transcript_segments_for_meeting("m-tr1")
            .expect("list segs");
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].detected_language.as_deref(), Some("hi"));
        assert_eq!(segs[1].detected_language, None);
        assert!(segs[1].is_gap_interrupted);

        db.override_segment_language("seg-unk", Some("bn"))
            .expect("override");
        let after = db
            .list_transcript_segments_for_meeting("m-tr1")
            .expect("list after");
        assert_eq!(after[1].detected_language.as_deref(), Some("bn"));
        assert!(after[1].is_language_user_overridden);

        db.set_chunk_processing_status("c1", "vad_done")
            .expect("vad_done");
        db.upsert_live_transcription_job("j1", "m-tr1", "c1", "retry", Some("deferred"))
            .expect("job retry");
        let requeued = db
            .requeue_interrupted_transcription_work()
            .expect("requeue");
        assert_eq!(requeued, 1);

        let sp_id = db
            .record_speaker_activity("m-tr1", "Subhankar", "remote_system", 1_000)
            .expect("record speaker");
        let resolved = db
            .resolve_speaker_for_window("m-tr1", 1_500, 3_500)
            .expect("resolve speaker");
        assert_eq!(resolved, Some((sp_id, "Subhankar".to_string())));

        // When ambiguous multi-speaker silence/overlap occurs, closing open span prevents wrongly blaming speaker 1
        db.close_open_speaker_span("m-tr1", 4_000)
            .expect("close span");
        assert_eq!(
            db.resolve_speaker_for_window("m-tr1", 6_000, 8_000)
                .expect("resolve gap"),
            None
        );

        let sp2_id = db
            .record_speaker_activity("m-tr1", "Deep Kumar", "remote_system", 9_000)
            .expect("record speaker 2");
        assert_eq!(
            db.resolve_speaker_for_window("m-tr1", 9_500, 11_000)
                .expect("resolve speaker 2"),
            Some((sp2_id, "Deep Kumar".to_string()))
        );
    }

    #[test]
    fn persists_diarization_confidence_and_reversible_manual_correction() {
        let db = Database::open_in_memory().expect("db");
        db.create_recording_meeting(&NewMeetingRecord {
            id: "m-corr",
            title: "Multi Speaker Review",
            platform_hint: Some("Google Meet"),
            started_at: "2026-12-02T10:00:00Z",
            qpc_origin: 0,
            qpc_frequency: 10_000_000,
            report_language: Some("en"),
            consent_acknowledged: true,
        })
        .expect("meeting");

        let tr = db
            .ensure_live_transcript(
                "tr-corr",
                "m-corr",
                "ggml-small-q5_1",
                "auto",
                &["en".into(), "hi".into(), "bn".into()],
            )
            .expect("tr");

        let (sp2_id, sp2_name, sp2_conf, sp2_src, _) = db
            .upsert_diarization_speaker(
                "m-corr",
                "Speaker 2",
                None,
                "unknown",
                "acoustic_cluster",
                Some("{\"cosine\":0.84}"),
                2_400,
            )
            .expect("speaker 2");
        assert_eq!(sp2_name, "Unknown participant");
        assert_eq!(sp2_conf, "unknown");
        assert_eq!(sp2_src, "acoustic_cluster");

        db.insert_transcript_segment(
            &NewTranscriptSegment {
                id: "seg-sp2-a",
                transcript_id: &tr.id,
                meeting_id: "m-corr",
                track_id: None,
                chunk_id: None,
                speaker_id: Some(&sp2_id),
                speaker_name: Some(&sp2_name),
                diarization_cluster: Some("Speaker 2"),
                speaker_confidence: "unknown",
                speaker_attribution_source: Some("acoustic_cluster"),
                speaker_evidence_json: Some("{\"cosine\":0.84}"),
                is_overlapping_speech: false,
                start_offset_ms: 1_000,
                end_offset_ms: 3_400,
                text: "I will handle the API deployment tomorrow.",
                raw_text: Some("I will handle the API deployment tomorrow."),
                detected_language: Some("en"),
                language_confidence: Some(0.95),
                confidence: Some(0.91),
                is_gap_interrupted: false,
                vad_probability: Some(0.89),
                inference_ms: Some(300),
            },
            Some("system_loopback"),
        )
        .expect("seg-a");

        // Manual correction: Unknown participant (voice Speaker 2) -> Rajdeep
        let corr = db
            .assign_speaker_name("m-corr", &sp2_id, "Rajdeep")
            .expect("assign speaker name");
        assert_eq!(corr.affected_segment_count, 1);
        assert_eq!(corr.previous_display_name.as_deref(), Some("Unknown participant"));
        assert_eq!(corr.new_display_name, "Rajdeep");

        let segs_after = db.list_transcript_segments_for_meeting("m-corr").expect("segs");
        assert_eq!(segs_after[0].speaker_name.as_deref(), Some("Rajdeep"));
        assert_eq!(segs_after[0].diarization_cluster.as_deref(), Some("Speaker 2"));
        assert_eq!(segs_after[0].original_speaker_name.as_deref(), Some("Unknown participant"));
        assert_eq!(segs_after[0].speaker_confidence, "identified");
        assert_eq!(
            segs_after[0].speaker_attribution_source.as_deref(),
            Some("manual_correction")
        );
        assert!(segs_after[0].is_speaker_user_corrected);

        // Subsequent cluster reuse inherits manual override cleanly!
        let (_, next_name, next_conf, _, is_manual) = db
            .upsert_diarization_speaker(
                "m-corr",
                "Speaker 2",
                Some("Someone Else"),
                "probable",
                "webrtc_corroborated",
                None,
                1_500,
            )
            .expect("manual sticky");
        assert!(is_manual);
        assert_eq!(next_name, "Rajdeep");
        assert_eq!(next_conf, "identified");

        // Reverting restores original Unknown participant attribution cleanly without losing FTS or evidence
        db.revert_speaker_correction(&corr.id).expect("revert");
        let segs_reverted = db.list_transcript_segments_for_meeting("m-corr").expect("segs");
        assert_eq!(segs_reverted[0].speaker_name.as_deref(), Some("Unknown participant"));
        assert_eq!(segs_reverted[0].speaker_confidence, "unknown");
        assert!(!segs_reverted[0].is_speaker_user_corrected);

        let corrs = db.list_speaker_corrections("m-corr").expect("corrs");
        assert_eq!(corrs.len(), 1);
        assert!(corrs[0].is_reverted);
    }

    #[test]
    fn maps_five_google_meet_participants_without_self_or_chrome_profile_bleed() {
        use crate::database::capture_repo::NewMeetingRecord;

        let db = Database::open_in_memory().expect("db");
        db.create_recording_meeting(&NewMeetingRecord {
            id: "m-5p",
            title: "Five Participant Meet",
            platform_hint: Some("Google Meet (AI Attendee)"),
            started_at: "2026-12-02T12:00:00Z",
            qpc_origin: 0,
            qpc_frequency: 10_000_000,
            report_language: Some("en"),
            consent_acknowledged: true,
        })
        .expect("meeting");

        db.sync_meeting_participants(
            "m-5p",
            1_000,
            &[
                ("p-self".into(), "You".into(), true, true),
                ("p-1".into(), "Rajdeep Singh".into(), false, false),
                ("p-2".into(), "Sachin Kumar".into(), false, true),
                ("p-3".into(), "Rahul Sharma".into(), false, true),
                ("p-4".into(), "Amit Das".into(), false, true),
                ("p-5".into(), "Priya".into(), false, true),
            ],
            &["tr-a".into()],
            &[101, 102, 103],
        )
        .expect("sync participants");

        let roster = db.list_meeting_participants("m-5p").expect("roster");
        assert_eq!(roster.len(), 6);

        // Log muted self span ("You") and bogus "Work" (never remote) + real remote spans
        db.record_speaker_activity_with_meta("m-5p", "You", "local_mic", 2_000, Some("local_mic"), true)
            .unwrap();
        db.record_speaker_activity_with_meta("m-5p", "Rajdeep Singh", "remote_system", 5_000, Some("captions"), false)
            .unwrap();
        db.record_speaker_activity_with_meta("m-5p", "Sachin Kumar", "remote_system", 12_000, Some("tile_ring"), false)
            .unwrap();
        db.record_speaker_activity_with_meta("m-5p", "Rahul Sharma", "remote_system", 20_000, Some("captions"), false)
            .unwrap();
        db.close_open_speaker_span("m-5p", 26_000).unwrap();

        let corr1 = db.resolve_remote_corroboration_for_window("m-5p", 5_200, 9_500).unwrap().expect("corr1");
        assert_eq!(corr1.speaker_name, "Rajdeep Singh");
        let corr2 = db.resolve_remote_corroboration_for_window("m-5p", 12_500, 17_000).unwrap().expect("corr2");
        assert_eq!(corr2.speaker_name, "Sachin Kumar");
        let corr3 = db.resolve_remote_corroboration_for_window("m-5p", 20_200, 25_000).unwrap().expect("corr3");
        assert_eq!(corr3.speaker_name, "Rahul Sharma");

        let (_, name1, conf1, _, _) = db
            .upsert_diarization_speaker("m-5p", "Speaker 1", Some(&corr1.speaker_name), "probable", "webrtc_corroborated", None, 4_000)
            .unwrap();
        assert_eq!(name1, "Rajdeep Singh");
        assert_eq!(conf1, "probable");

        // Subsequent utterance from Speaker 1 without DOM hint keeps enrolled "Rajdeep Singh"!
        let (_, name1_sticky, _, _, _) = db
            .upsert_diarization_speaker("m-5p", "Speaker 1", None, "unknown", "acoustic_cluster", None, 2_000)
            .unwrap();
        assert_eq!(name1_sticky, "Rajdeep Singh");

        // Never return muted self span in 2s..4s window
        assert!(db.resolve_remote_corroboration_for_window("m-5p", 2_000, 4_000).unwrap().is_none());
        // With 5 remote participants and no active DOM span at 40s..45s, never guess a random name
        assert!(db.resolve_remote_corroboration_for_window("m-5p", 40_000, 45_000).unwrap().is_none());

        // Contrast: 2-person call (self Deep Kumar + sole remote Rajdeep Singh) resolves deterministically even without DOM pulse
        db.create_recording_meeting(&NewMeetingRecord {
            id: "m-2p",
            title: "Two Person Meet",
            platform_hint: Some("Google Meet (AI Attendee)"),
            started_at: "2026-12-03T16:00:00Z",
            qpc_origin: 0,
            qpc_frequency: 10_000_000,
            report_language: Some("en"),
            consent_acknowledged: true,
        })
        .expect("meeting 2p");
        db.sync_meeting_participants(
            "m-2p",
            1_000,
            &[
                ("p-self".into(), "Deep Kumar".into(), true, true),
                ("p-raj".into(), "Rajdeep Singh".into(), false, false),
            ],
            &["tr-a".into()],
            &[201],
        )
        .expect("sync 2p");
        let sole = db
            .resolve_remote_corroboration_for_window("m-2p", 51_740, 52_690)
            .unwrap()
            .expect("sole remote");
        assert_eq!(sole.speaker_name, "Rajdeep Singh");
        assert_eq!(sole.present_remote_count, 1);
    }
}
