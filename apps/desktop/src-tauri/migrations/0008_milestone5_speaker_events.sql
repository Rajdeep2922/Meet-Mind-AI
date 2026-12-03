-- Migration 0008: Milestone 5 — Active speaker timeline spans for Google Meet attribution
CREATE TABLE IF NOT EXISTS speaker_activity_spans (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    speaker_id TEXT NOT NULL REFERENCES speakers(id) ON DELETE CASCADE,
    start_offset_ms INTEGER NOT NULL,
    end_offset_ms INTEGER NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_speaker_activity_meeting
    ON speaker_activity_spans(meeting_id, start_offset_ms);
