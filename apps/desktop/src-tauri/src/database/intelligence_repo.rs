use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::database::Database;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceRefDto {
    pub id: String,
    pub entity_type: String,
    pub entity_id: String,
    pub segment_id: String,
    pub track_role: Option<String>,
    pub quote: String,
    pub start_offset_ms: i64,
    pub end_offset_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionDto {
    pub id: String,
    pub report_id: String,
    pub meeting_id: String,
    pub title: String,
    pub description: String,
    pub status: String,
    pub classification: String, // "confirmed" | "proposed" | "unresolved"
    pub certainty: String,      // "explicit" | "inferred" | "unknown"
    pub confidence: Option<f64>,
    pub flag_for_review: bool,
    pub evidence: Vec<EvidenceRefDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionItemDto {
    pub id: String,
    pub report_id: String,
    pub meeting_id: String,
    pub description: String,
    pub commitment_type: String, // "explicit_commitment" | "suggested_task" | "possible_responsibility" | "unconfirmed_assignment"
    pub assigned_owner: Option<String>,
    pub due_at: Option<String>,
    pub priority: Option<String>,
    pub state: String,
    pub certainty: String, // "explicit" | "inferred" | "unknown"
    pub is_owner_confirmed: bool,
    pub is_due_confirmed: bool,
    pub confidence: Option<f64>,
    pub flag_for_review: bool,
    pub evidence: Vec<EvidenceRefDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockerDto {
    pub id: String,
    pub report_id: String,
    pub meeting_id: String,
    pub title: String,
    pub description: String,
    pub category: String, // "blocker" | "dependency" | "risk" | "delayed_commitment" | "unresolved_issue"
    pub severity: String, // "low" | "medium" | "high" | "unknown"
    pub certainty: String, // "explicit" | "inferred" | "unknown"
    pub status: String,   // "open" | "mitigated" | "unresolved"
    pub confidence: Option<f64>,
    pub flag_for_review: bool,
    pub evidence: Vec<EvidenceRefDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowupQuestionDto {
    pub id: String,
    pub report_id: String,
    pub meeting_id: String,
    pub question: String,
    pub context_note: Option<String>,
    pub priority: String,
    pub certainty: String, // "explicit" | "inferred" | "unknown"
    pub confidence: Option<f64>,
    pub evidence: Vec<EvidenceRefDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingReportDto {
    pub id: String,
    pub meeting_id: String,
    pub version_no: i64,
    pub status: String,
    pub model_id: String,
    pub backend: String,
    pub prompt_version: String,
    pub schema_version: String,
    pub report_language: String,
    pub executive_summary: Option<String>,
    pub topics: Vec<String>,
    pub important_points: Vec<String>,
    pub outcomes: Vec<String>,
    pub unresolved_questions: Vec<String>,
    pub gap_limitations: Vec<String>,
    pub chunk_count: i64,
    pub inference_ms: Option<i64>,
    pub tokens_generated: Option<i64>,
    pub raw_validation_notes: Option<String>,
    pub error_message: Option<String>,
    pub is_active: bool,
    pub created_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingIntelligenceBundle {
    pub active_report: Option<MeetingReportDto>,
    pub versions: Vec<MeetingReportDto>,
    pub decisions: Vec<DecisionDto>,
    pub action_items: Vec<ActionItemDto>,
    pub blockers: Vec<BlockerDto>,
    pub followup_questions: Vec<FollowupQuestionDto>,
}

#[derive(Debug, Clone)]
pub struct ValidatedEvidenceInsert {
    pub segment_id: String,
    pub track_role: Option<String>,
    pub quote: String,
    pub start_offset_ms: i64,
    pub end_offset_ms: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct ValidatedDecisionInsert {
    pub title: String,
    pub description: String,
    pub classification: String, // "confirmed" | "proposed" | "unresolved"
    pub certainty: String,      // "explicit" | "inferred" | "unknown"
    pub confidence: f64,
    pub flag_for_review: bool,
    pub evidence: Vec<ValidatedEvidenceInsert>,
}

#[derive(Debug, Clone)]
pub struct ValidatedActionItemInsert {
    pub description: String,
    pub commitment_type: String,
    pub assigned_owner: Option<String>,
    pub due_at: Option<String>,
    pub priority: Option<String>,
    pub certainty: String,
    pub is_owner_confirmed: bool,
    pub is_due_confirmed: bool,
    pub confidence: f64,
    pub flag_for_review: bool,
    pub evidence: Vec<ValidatedEvidenceInsert>,
}

#[derive(Debug, Clone)]
pub struct ValidatedBlockerInsert {
    pub title: String,
    pub description: String,
    pub category: String,
    pub severity: String,
    pub certainty: String,
    pub confidence: f64,
    pub flag_for_review: bool,
    pub evidence: Vec<ValidatedEvidenceInsert>,
}

#[derive(Debug, Clone)]
pub struct ValidatedQuestionInsert {
    pub question: String,
    pub context_note: Option<String>,
    pub priority: String,
    pub certainty: String,
    pub confidence: f64,
    pub evidence: Vec<ValidatedEvidenceInsert>,
}

#[derive(Debug, Clone)]
pub struct ValidatedReportPayload {
    pub executive_summary: String,
    pub topics: Vec<String>,
    pub important_points: Vec<String>,
    pub outcomes: Vec<String>,
    pub unresolved_questions: Vec<String>,
    pub gap_limitations: Vec<String>,
    pub decisions: Vec<ValidatedDecisionInsert>,
    pub action_items: Vec<ValidatedActionItemInsert>,
    pub blockers: Vec<ValidatedBlockerInsert>,
    pub followup_questions: Vec<ValidatedQuestionInsert>,
    pub validation_notes: Option<String>,
}

impl Database {
    pub fn create_pending_report(
        &self,
        meeting_id: &str,
        model_id: &str,
        backend: &str,
        prompt_version: &str,
        schema_version: &str,
        report_language: &str,
    ) -> AppResult<MeetingReportDto> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;

        let next_ver: i64 = tx.query_row(
            "SELECT COALESCE(MAX(version_no), 0) + 1 FROM meeting_reports WHERE meeting_id = ?1",
            params![meeting_id],
            |row| row.get(0),
        )?;

        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();

        tx.execute(
            "INSERT INTO meeting_reports (
                id, meeting_id, version_no, status, model_id, backend,
                prompt_version, schema_version, report_language, is_active, created_at
             ) VALUES (?1, ?2, ?3, 'pending', ?4, ?5, ?6, ?7, ?8, 0, ?9)",
            params![
                id,
                meeting_id,
                next_ver,
                model_id,
                backend,
                prompt_version,
                schema_version,
                report_language,
                now
            ],
        )?;

        tx.execute(
            "INSERT INTO jobs (
                id, meeting_id, chunk_id, job_type, dedupe_key, status, priority,
                attempts, max_attempts, scheduled_at
             ) VALUES (?1, ?2, NULL, 'extract_intelligence', ?3, 'pending', 80, 0, 2, ?4)",
            params![
                format!("job-intel-{}", id),
                meeting_id,
                format!("extract_intelligence:{}", id),
                now
            ],
        )?;

        tx.commit()?;
        drop(conn);
        self.get_meeting_report(&id)
    }

    pub fn mark_report_processing(&self, report_id: &str, chunk_count: i64) -> AppResult<()> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE meeting_reports SET status = 'processing', chunk_count = ?2 WHERE id = ?1",
            params![report_id, chunk_count],
        )?;
        conn.execute(
            "UPDATE jobs SET status = 'processing', attempts = attempts + 1, started_at = ?2
             WHERE dedupe_key = ?1",
            params![format!("extract_intelligence:{}", report_id), now],
        )?;
        Ok(())
    }

    pub fn fail_or_cancel_report(
        &self,
        report_id: &str,
        status: &str,
        error_message: Option<&str>,
    ) -> AppResult<()> {
        if status != "failed" && status != "cancelled" {
            return Err(AppError::Validation(
                "Terminal failure status must be 'failed' or 'cancelled'".to_string(),
            ));
        }
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE meeting_reports SET status = ?2, error_message = ?3, completed_at = ?4 WHERE id = ?1",
            params![report_id, status, error_message, now],
        )?;
        conn.execute(
            "UPDATE jobs SET status = ?2, last_error = ?3, finished_at = ?4
             WHERE dedupe_key = ?1",
            params![
                format!("extract_intelligence:{}", report_id),
                status,
                error_message,
                now
            ],
        )?;
        Ok(())
    }

    /// Commits a validated structured report atomically without overwriting any prior active
    /// completed reports until every item & evidence reference succeeds cleanly.
    pub fn commit_completed_report(
        &self,
        report_id: &str,
        meeting_id: &str,
        payload: &ValidatedReportPayload,
        inference_ms: i64,
        tokens_generated: i64,
    ) -> AppResult<MeetingReportDto> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();

        // Demote older completed reports ONLY inside this committing transaction
        tx.execute(
            "UPDATE meeting_reports SET is_active = 0 WHERE meeting_id = ?1 AND id != ?2",
            params![meeting_id, report_id],
        )?;

        tx.execute(
            "UPDATE meeting_reports
             SET status = 'completed',
                 executive_summary = ?2,
                 topics_json = ?3,
                 important_points_json = ?4,
                 outcomes_json = ?5,
                 unresolved_questions_json = ?6,
                 gap_limitations_json = ?7,
                 inference_ms = ?8,
                 tokens_generated = ?9,
                 raw_validation_notes = ?10,
                 is_active = 1,
                 completed_at = ?11
             WHERE id = ?1",
            params![
                report_id,
                payload.executive_summary,
                serde_json::to_string(&payload.topics)?,
                serde_json::to_string(&payload.important_points)?,
                serde_json::to_string(&payload.outcomes)?,
                serde_json::to_string(&payload.unresolved_questions)?,
                serde_json::to_string(&payload.gap_limitations)?,
                inference_ms,
                tokens_generated,
                payload.validation_notes,
                now,
            ],
        )?;

        for d in &payload.decisions {
            let dec_id = Uuid::new_v4().to_string();
            let compat_status = match d.classification.as_str() {
                "confirmed" => "confirmed",
                "unresolved" => "unresolved",
                _ => "detected",
            };
            tx.execute(
                "INSERT INTO decisions (
                    id, meeting_id, report_id, title, description, status, classification, certainty, confidence, flag_for_review, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    dec_id,
                    meeting_id,
                    report_id,
                    d.title,
                    d.description,
                    compat_status,
                    d.classification,
                    d.certainty,
                    d.confidence,
                    d.flag_for_review as i32,
                    now
                ],
            )?;
            insert_evidence_rows(&tx, meeting_id, report_id, "decision", &dec_id, &d.evidence, &now)?;
        }

        for a in &payload.action_items {
            let action_id = Uuid::new_v4().to_string();
            let compat_state = match a.commitment_type.as_str() {
                "explicit_commitment" => "confirmed",
                "suggested_task" => "detected",
                _ => "awaiting_confirmation",
            };
            let is_owner_conf = if a.assigned_owner.is_some() && a.is_owner_confirmed { 1 } else { 0 };
            let is_due_conf = if a.due_at.is_some() && a.is_due_confirmed { 1 } else { 0 };
            tx.execute(
                "INSERT INTO action_items (
                    id, meeting_id, report_id, description, commitment_type, assigned_owner,
                    due_at, priority, state, certainty, is_owner_confirmed, is_due_confirmed,
                    confidence, flag_for_review, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?15)",
                params![
                    action_id,
                    meeting_id,
                    report_id,
                    a.description,
                    a.commitment_type,
                    a.assigned_owner,
                    a.due_at,
                    a.priority,
                    compat_state,
                    a.certainty,
                    is_owner_conf,
                    is_due_conf,
                    a.confidence,
                    a.flag_for_review as i32,
                    now
                ],
            )?;
            insert_evidence_rows(
                &tx,
                meeting_id,
                report_id,
                "action_item",
                &action_id,
                &a.evidence,
                &now,
            )?;
        }

        for b in &payload.blockers {
            let blk_id = Uuid::new_v4().to_string();
            let status = if b.certainty == "unknown" {
                "unresolved"
            } else {
                "open"
            };
            tx.execute(
                "INSERT INTO meeting_blockers (
                    id, report_id, meeting_id, title, description, category, severity, certainty, status, confidence, flag_for_review, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    blk_id,
                    report_id,
                    meeting_id,
                    b.title,
                    b.description,
                    b.category,
                    b.severity,
                    b.certainty,
                    status,
                    b.confidence,
                    b.flag_for_review as i32,
                    now
                ],
            )?;
            insert_evidence_rows(&tx, meeting_id, report_id, "blocker", &blk_id, &b.evidence, &now)?;
        }

        for q in &payload.followup_questions {
            let q_id = Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO meeting_followup_questions (
                    id, report_id, meeting_id, question, context_note, priority, certainty, confidence, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    q_id,
                    report_id,
                    meeting_id,
                    q.question,
                    q.context_note,
                    q.priority,
                    q.certainty,
                    q.confidence,
                    now
                ],
            )?;
            insert_evidence_rows(&tx, meeting_id, report_id, "question", &q_id, &q.evidence, &now)?;
        }

        tx.execute(
            "UPDATE jobs SET status = 'completed', finished_at = ?2 WHERE dedupe_key = ?1",
            params![format!("extract_intelligence:{}", report_id), now],
        )?;

        tx.commit()?;
        drop(conn);
        self.get_meeting_report(report_id)
    }

    pub fn get_meeting_report(&self, report_id: &str) -> AppResult<MeetingReportDto> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT id, meeting_id, version_no, status, model_id, backend,
                    prompt_version, schema_version, report_language, executive_summary,
                    topics_json, important_points_json, outcomes_json, unresolved_questions_json,
                    gap_limitations_json, chunk_count, inference_ms, tokens_generated,
                    raw_validation_notes, error_message, is_active, created_at, completed_at
             FROM meeting_reports WHERE id = ?1",
            params![report_id],
            map_report_row,
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("Meeting report {} not found", report_id)))
    }

    pub fn get_meeting_intelligence(
        &self,
        meeting_id: &str,
        preferred_report_id: Option<&str>,
    ) -> AppResult<MeetingIntelligenceBundle> {
        let conn = self.lock()?;

        let mut ver_stmt = conn.prepare(
            "SELECT id, meeting_id, version_no, status, model_id, backend,
                    prompt_version, schema_version, report_language, executive_summary,
                    topics_json, important_points_json, outcomes_json, unresolved_questions_json,
                    gap_limitations_json, chunk_count, inference_ms, tokens_generated,
                    raw_validation_notes, error_message, is_active, created_at, completed_at
             FROM meeting_reports
             WHERE meeting_id = ?1
             ORDER BY version_no DESC",
        )?;
        let versions = ver_stmt
            .query_map(params![meeting_id], map_report_row)?
            .collect::<Result<Vec<_>, _>>()?;

        let selected = if let Some(pid) = preferred_report_id {
            versions.iter().find(|r| r.id == pid).cloned()
        } else {
            versions
                .iter()
                .find(|r| r.is_active)
                .cloned()
                .or_else(|| versions.first().cloned())
        };

        let Some(active_report) = selected else {
            return Ok(MeetingIntelligenceBundle {
                active_report: None,
                versions,
                decisions: Vec::new(),
                action_items: Vec::new(),
                blockers: Vec::new(),
                followup_questions: Vec::new(),
            });
        };

        let ev_rows = load_evidence_for_report(&conn, &active_report.id)?;

        let mut dec_stmt = conn.prepare(
            "SELECT id, report_id, meeting_id, title, description, status, classification, certainty, confidence, flag_for_review
             FROM decisions WHERE report_id = ?1 ORDER BY rowid ASC",
        )?;
        let decisions = dec_stmt
            .query_map(params![&active_report.id], |row| {
                let id: String = row.get(0)?;
                Ok(DecisionDto {
                    evidence: ev_rows_for(&ev_rows, "decision", &id),
                    id,
                    report_id: row.get(1)?,
                    meeting_id: row.get(2)?,
                    title: row.get(3)?,
                    description: row.get(4)?,
                    status: row.get(5)?,
                    classification: row.get(6)?,
                    certainty: row.get(7)?,
                    confidence: row.get(8)?,
                    flag_for_review: row.get::<_, i64>(9)? != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut act_stmt = conn.prepare(
            "SELECT id, report_id, meeting_id, description, commitment_type, assigned_owner,
                    due_at, priority, state, certainty, is_owner_confirmed, is_due_confirmed, confidence, flag_for_review
             FROM action_items WHERE report_id = ?1 ORDER BY rowid ASC",
        )?;
        let action_items = act_stmt
            .query_map(params![&active_report.id], |row| {
                let id: String = row.get(0)?;
                Ok(ActionItemDto {
                    evidence: ev_rows_for(&ev_rows, "action_item", &id),
                    id,
                    report_id: row.get(1)?,
                    meeting_id: row.get(2)?,
                    description: row.get(3)?,
                    commitment_type: row.get(4)?,
                    assigned_owner: row.get(5)?,
                    due_at: row.get(6)?,
                    priority: row.get(7)?,
                    state: row.get(8)?,
                    certainty: row.get(9)?,
                    is_owner_confirmed: row.get::<_, i64>(10)? != 0,
                    is_due_confirmed: row.get::<_, i64>(11)? != 0,
                    confidence: row.get(12)?,
                    flag_for_review: row.get::<_, i64>(13)? != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut blk_stmt = conn.prepare(
            "SELECT id, report_id, meeting_id, title, description, category, severity, certainty, status, confidence, flag_for_review
             FROM meeting_blockers WHERE report_id = ?1 ORDER BY rowid ASC",
        )?;
        let blockers = blk_stmt
            .query_map(params![&active_report.id], |row| {
                let id: String = row.get(0)?;
                Ok(BlockerDto {
                    evidence: ev_rows_for(&ev_rows, "blocker", &id),
                    id,
                    report_id: row.get(1)?,
                    meeting_id: row.get(2)?,
                    title: row.get(3)?,
                    description: row.get(4)?,
                    category: row.get(5)?,
                    severity: row.get(6)?,
                    certainty: row.get(7)?,
                    status: row.get(8)?,
                    confidence: row.get(9)?,
                    flag_for_review: row.get::<_, i64>(10)? != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut q_stmt = conn.prepare(
            "SELECT id, report_id, meeting_id, question, context_note, priority, certainty, confidence
             FROM meeting_followup_questions WHERE report_id = ?1 ORDER BY rowid ASC",
        )?;
        let followup_questions = q_stmt
            .query_map(params![&active_report.id], |row| {
                let id: String = row.get(0)?;
                Ok(FollowupQuestionDto {
                    evidence: ev_rows_for(&ev_rows, "question", &id),
                    id,
                    report_id: row.get(1)?,
                    meeting_id: row.get(2)?,
                    question: row.get(3)?,
                    context_note: row.get(4)?,
                    priority: row.get(5)?,
                    certainty: row.get(6)?,
                    confidence: row.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(MeetingIntelligenceBundle {
            active_report: Some(active_report),
            versions,
            decisions,
            action_items,
            blockers,
            followup_questions,
        })
    }

    pub fn recover_interrupted_intelligence_jobs(&self) -> AppResult<usize> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        let reports_recovered = tx.execute(
            "UPDATE meeting_reports
             SET status = 'failed',
                 error_message = 'Analysis interrupted before completion (app closed or crashed); safe to retry.',
                 completed_at = ?1
             WHERE status IN ('pending', 'processing')",
            params![now],
        )?;
        tx.execute(
            "UPDATE jobs
             SET status = 'failed',
                 last_error = 'Interrupted before completion; retry from meeting inspector.',
                 finished_at = ?1
             WHERE job_type = 'extract_intelligence' AND status IN ('pending', 'processing')",
            params![now],
        )?;
        tx.commit()?;
        Ok(reports_recovered)
    }
}

fn insert_evidence_rows(
    tx: &rusqlite::Transaction<'_>,
    meeting_id: &str,
    report_id: &str,
    entity_type: &str,
    entity_id: &str,
    evidence: &[ValidatedEvidenceInsert],
    now: &str,
) -> AppResult<()> {
    for ev in evidence {
        let ev_id = Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO evidence (
                id, meeting_id, report_id, entity_type, entity_id, segment_id,
                track_role, quote, start_offset_ms, end_offset_ms, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                ev_id,
                meeting_id,
                report_id,
                entity_type,
                entity_id,
                ev.segment_id,
                ev.track_role,
                ev.quote,
                ev.start_offset_ms,
                ev.end_offset_ms,
                now,
            ],
        )?;
    }
    Ok(())
}

fn load_evidence_for_report(
    conn: &rusqlite::Connection,
    report_id: &str,
) -> AppResult<Vec<EvidenceRefDto>> {
    let mut stmt = conn.prepare(
        "SELECT id, entity_type, entity_id, segment_id, track_role, quote, start_offset_ms, end_offset_ms
         FROM evidence
         WHERE report_id = ?1
         ORDER BY start_offset_ms ASC, rowid ASC",
    )?;
    let rows = stmt
        .query_map(params![report_id], |row| {
            Ok(EvidenceRefDto {
                id: row.get(0)?,
                entity_type: row.get(1)?,
                entity_id: row.get(2)?,
                segment_id: row.get(3)?,
                track_role: row.get(4)?,
                quote: row.get(5)?,
                start_offset_ms: row.get(6)?,
                end_offset_ms: row.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn ev_rows_for(all: &[EvidenceRefDto], entity_type: &str, entity_id: &str) -> Vec<EvidenceRefDto> {
    all.iter()
        .filter(|e| e.entity_type == entity_type && e.entity_id == entity_id)
        .cloned()
        .collect()
}

fn parse_string_vec(raw: Option<String>) -> Vec<String> {
    raw.and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default()
}

fn map_report_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MeetingReportDto> {
    Ok(MeetingReportDto {
        id: row.get(0)?,
        meeting_id: row.get(1)?,
        version_no: row.get(2)?,
        status: row.get(3)?,
        model_id: row.get(4)?,
        backend: row.get(5)?,
        prompt_version: row.get(6)?,
        schema_version: row.get(7)?,
        report_language: row.get(8)?,
        executive_summary: row.get(9)?,
        topics: parse_string_vec(row.get(10)?),
        important_points: parse_string_vec(row.get(11)?),
        outcomes: parse_string_vec(row.get(12)?),
        unresolved_questions: parse_string_vec(row.get(13)?),
        gap_limitations: parse_string_vec(row.get(14)?),
        chunk_count: row.get(15)?,
        inference_ms: row.get(16)?,
        tokens_generated: row.get(17)?,
        raw_validation_notes: row.get(18)?,
        error_message: row.get(19)?,
        is_active: row.get::<_, i64>(20)? != 0,
        created_at: row.get(21)?,
        completed_at: row.get(22)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::capture_repo::NewMeetingRecord;
    use crate::database::transcription_repo::NewTranscriptSegment;

    #[test]
    fn persists_versioned_reports_evidence_fk_and_recovery() {
        let db = Database::open_in_memory().expect("db");
        db.create_recording_meeting(&NewMeetingRecord {
            id: "m-int1",
            title: "Architecture Signoff",
            platform_hint: Some("Google Meet"),
            started_at: "2026-11-30T10:00:00Z",
            qpc_origin: 0,
            qpc_frequency: 10_000_000,
            report_language: Some("en"),
            consent_acknowledged: true,
        })
        .expect("meeting");

        let tr = db
            .ensure_live_transcript(
                "tr-1",
                "m-int1",
                "ggml-tiny-q5_1",
                "auto",
                &["en".into()],
            )
            .expect("tr");

        let seg = db
            .insert_transcript_segment(
                &NewTranscriptSegment {
                    id: "seg-1",
                    transcript_id: &tr.id,
                    meeting_id: "m-int1",
                    track_id: None,
                    chunk_id: None,
                    speaker_id: None,
                    speaker_name: None,
                    diarization_cluster: None,
                    speaker_confidence: "unknown",
                    speaker_attribution_source: None,
                    speaker_evidence_json: None,
                    is_overlapping_speech: false,
                    start_offset_ms: 1000,
                    end_offset_ms: 4200,
                    text: "We decided to freeze schema v5 today. Someone needs to verify backups later.",
                    raw_text: None,
                    detected_language: Some("en"),
                    language_confidence: Some(0.95),
                    confidence: Some(0.90),
                    is_gap_interrupted: false,
                    vad_probability: Some(0.92),
                    inference_ms: Some(120),
                },
                Some("microphone"),
            )
            .expect("seg");

        let r1 = db
            .create_pending_report(
                "m-int1",
                "qwen2.5-3b-instruct-q4_k_m",
                "cpu",
                "v1",
                "1.0",
                "en",
            )
            .expect("r1");
        assert_eq!(r1.version_no, 1);
        db.mark_report_processing(&r1.id, 1).expect("processing");

        let payload = ValidatedReportPayload {
            executive_summary: "Schema v5 frozen with unowned backup verification.".to_string(),
            topics: vec!["Database migration".into()],
            important_points: vec!["Schema v5 approved.".into()],
            outcomes: vec!["Release unblocked.".into()],
            unresolved_questions: vec!["Who owns backup verification?".into()],
            gap_limitations: Vec::new(),
            decisions: vec![ValidatedDecisionInsert {
                title: "Freeze schema v5".into(),
                description: "Freeze schema v5 today.".into(),
                classification: "confirmed".into(),
                certainty: "explicit".into(),
                confidence: 0.92,
                flag_for_review: false,
                evidence: vec![ValidatedEvidenceInsert {
                    segment_id: seg.id.clone(),
                    track_role: Some("microphone".into()),
                    quote: "We decided to freeze schema v5 today.".into(),
                    start_offset_ms: 1000,
                    end_offset_ms: Some(4200),
                }],
            }],
            action_items: vec![ValidatedActionItemInsert {
                description: "Verify backups".into(),
                commitment_type: "unconfirmed_assignment".into(),
                assigned_owner: None,
                due_at: None,
                priority: Some("medium".into()),
                certainty: "explicit".into(),
                is_owner_confirmed: false,
                is_due_confirmed: false,
                confidence: 0.78,
                flag_for_review: false,
                evidence: vec![ValidatedEvidenceInsert {
                    segment_id: seg.id.clone(),
                    track_role: Some("microphone".into()),
                    quote: "Someone needs to verify backups later.".into(),
                    start_offset_ms: 1000,
                    end_offset_ms: Some(4200),
                }],
            }],
            blockers: Vec::new(),
            followup_questions: Vec::new(),
            validation_notes: None,
        };

        db.commit_completed_report(&r1.id, "m-int1", &payload, 1450, 220)
            .expect("commit r1");

        // Second report that fails MUST NOT overwrite active r1!
        let r2 = db
            .create_pending_report(
                "m-int1",
                "qwen2.5-1.5b-instruct-q4_k_m",
                "cpu",
                "v1",
                "1.0",
                "en",
            )
            .expect("r2");
        assert_eq!(r2.version_no, 2);
        db.fail_or_cancel_report(&r2.id, "failed", Some("Simulated timeout"))
            .expect("fail r2");

        let bundle = db
            .get_meeting_intelligence("m-int1", None)
            .expect("bundle");
        assert_eq!(bundle.versions.len(), 2);
        assert_eq!(bundle.active_report.as_ref().unwrap().id, r1.id);
        assert_eq!(bundle.decisions.len(), 1);
        assert_eq!(bundle.action_items.len(), 1);
        assert_eq!(bundle.action_items[0].assigned_owner, None);
        assert_eq!(bundle.action_items[0].due_at, None);
        assert_eq!(bundle.decisions[0].evidence[0].segment_id, seg.id);

        // Interrupted recovery test on pending report v3
        let r3 = db
            .create_pending_report("m-int1", "qwen2.5-3b-instruct-q4_k_m", "cpu", "v1", "1.0", "en")
            .expect("r3");
        db.mark_report_processing(&r3.id, 1).expect("proc r3");
        let rec_count = db
            .recover_interrupted_intelligence_jobs()
            .expect("recover");
        assert_eq!(rec_count, 1);
        assert_eq!(db.get_meeting_report(&r3.id).unwrap().status, "failed");
    }
}
