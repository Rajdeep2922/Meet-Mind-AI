-- MeetMind AI Milestone 4 Migration
-- Post-meeting evidence-backed intelligence reports, blockers, follow-up questions,
-- versioned report metadata, and evidence references.

CREATE TABLE IF NOT EXISTS meeting_reports (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    version_no INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL CHECK (status IN ('pending', 'processing', 'completed', 'failed', 'cancelled')),
    model_id TEXT NOT NULL,
    backend TEXT NOT NULL,
    prompt_version TEXT NOT NULL,
    schema_version TEXT NOT NULL,
    report_language TEXT NOT NULL DEFAULT 'en',
    executive_summary TEXT NULL,
    topics_json TEXT NULL,
    important_points_json TEXT NULL,
    outcomes_json TEXT NULL,
    unresolved_questions_json TEXT NULL,
    gap_limitations_json TEXT NULL,
    chunk_count INTEGER NOT NULL DEFAULT 0,
    inference_ms INTEGER NULL,
    tokens_generated INTEGER NULL,
    raw_validation_notes TEXT NULL,
    error_message TEXT NULL,
    is_active INTEGER NOT NULL DEFAULT 0 CHECK (is_active IN (0, 1)),
    created_at TEXT NOT NULL,
    completed_at TEXT NULL
);

CREATE INDEX IF NOT EXISTS idx_meeting_reports_meeting ON meeting_reports(meeting_id, version_no DESC);
CREATE INDEX IF NOT EXISTS idx_meeting_reports_active ON meeting_reports(meeting_id, is_active);

CREATE TABLE IF NOT EXISTS meeting_blockers (
    id TEXT PRIMARY KEY,
    report_id TEXT NOT NULL REFERENCES meeting_reports(id) ON DELETE CASCADE,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    category TEXT NOT NULL CHECK (category IN ('blocker', 'dependency', 'risk', 'delayed_commitment', 'unresolved_issue')),
    severity TEXT NOT NULL DEFAULT 'unknown' CHECK (severity IN ('low', 'medium', 'high', 'unknown')),
    certainty TEXT NOT NULL DEFAULT 'explicit' CHECK (certainty IN ('explicit', 'inferred', 'unknown')),
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'mitigated', 'unresolved')),
    confidence REAL NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_blockers_report ON meeting_blockers(report_id, meeting_id);

CREATE TABLE IF NOT EXISTS meeting_followup_questions (
    id TEXT PRIMARY KEY,
    report_id TEXT NOT NULL REFERENCES meeting_reports(id) ON DELETE CASCADE,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    question TEXT NOT NULL,
    context_note TEXT NULL,
    priority TEXT NOT NULL DEFAULT 'medium' CHECK (priority IN ('low', 'medium', 'high')),
    certainty TEXT NOT NULL DEFAULT 'explicit' CHECK (certainty IN ('explicit', 'inferred', 'unknown')),
    confidence REAL NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_followups_report ON meeting_followup_questions(report_id, meeting_id);

ALTER TABLE decisions ADD COLUMN report_id TEXT NULL REFERENCES meeting_reports(id) ON DELETE CASCADE;
ALTER TABLE decisions ADD COLUMN classification TEXT NOT NULL DEFAULT 'proposed' CHECK (classification IN ('confirmed', 'proposed', 'unresolved'));
ALTER TABLE decisions ADD COLUMN certainty TEXT NOT NULL DEFAULT 'explicit' CHECK (certainty IN ('explicit', 'inferred', 'unknown'));

ALTER TABLE action_items ADD COLUMN report_id TEXT NULL REFERENCES meeting_reports(id) ON DELETE CASCADE;
ALTER TABLE action_items ADD COLUMN certainty TEXT NOT NULL DEFAULT 'explicit' CHECK (certainty IN ('explicit', 'inferred', 'unknown'));
ALTER TABLE action_items ADD COLUMN is_owner_confirmed INTEGER NOT NULL DEFAULT 0 CHECK (is_owner_confirmed IN (0, 1));
ALTER TABLE action_items ADD COLUMN is_due_confirmed INTEGER NOT NULL DEFAULT 0 CHECK (is_due_confirmed IN (0, 1));

ALTER TABLE evidence ADD COLUMN report_id TEXT NULL REFERENCES meeting_reports(id) ON DELETE CASCADE;
ALTER TABLE evidence ADD COLUMN track_role TEXT NULL;
ALTER TABLE evidence ADD COLUMN end_offset_ms INTEGER NULL;

CREATE INDEX IF NOT EXISTS idx_decisions_report ON decisions(report_id, meeting_id);
CREATE INDEX IF NOT EXISTS idx_action_items_report ON action_items(report_id, meeting_id);
CREATE INDEX IF NOT EXISTS idx_evidence_report ON evidence(report_id, entity_type, entity_id);
