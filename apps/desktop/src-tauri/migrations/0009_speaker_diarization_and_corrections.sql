-- Migration 0009: Real speaker diarization, explicit identity confidence states,
-- Meet participant metadata, raw ASR preservation, and reversible speaker corrections.

ALTER TABLE speakers ADD COLUMN cluster_label TEXT;
ALTER TABLE speakers ADD COLUMN identity_confidence TEXT NOT NULL DEFAULT 'unknown';
ALTER TABLE speakers ADD COLUMN attribution_source TEXT NOT NULL DEFAULT 'unknown';
ALTER TABLE speakers ADD COLUMN evidence_json TEXT;
ALTER TABLE speakers ADD COLUMN total_voiced_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE speakers ADD COLUMN is_manual_override INTEGER NOT NULL DEFAULT 0;
ALTER TABLE speakers ADD COLUMN original_display_name TEXT;
ALTER TABLE speakers ADD COLUMN updated_at TEXT;

ALTER TABLE segments ADD COLUMN raw_text TEXT;
ALTER TABLE segments ADD COLUMN diarization_cluster TEXT;
ALTER TABLE segments ADD COLUMN speaker_confidence TEXT NOT NULL DEFAULT 'unknown';
ALTER TABLE segments ADD COLUMN speaker_attribution_source TEXT;
ALTER TABLE segments ADD COLUMN speaker_evidence_json TEXT;
ALTER TABLE segments ADD COLUMN original_speaker_id TEXT REFERENCES speakers(id) ON DELETE SET NULL;
ALTER TABLE segments ADD COLUMN original_speaker_name TEXT;
ALTER TABLE segments ADD COLUMN is_speaker_user_corrected INTEGER NOT NULL DEFAULT 0;
ALTER TABLE segments ADD COLUMN is_overlapping_speech INTEGER NOT NULL DEFAULT 0;

ALTER TABLE transcripts ADD COLUMN execution_backend TEXT;
ALTER TABLE transcripts ADD COLUMN peak_vram_mb INTEGER;

ALTER TABLE speaker_activity_spans ADD COLUMN signal_source TEXT;
ALTER TABLE speaker_activity_spans ADD COLUMN is_self INTEGER NOT NULL DEFAULT 0;

CREATE TABLE IF NOT EXISTS meeting_participants (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    participant_key TEXT NOT NULL,
    display_name TEXT NOT NULL,
    is_self INTEGER NOT NULL DEFAULT 0,
    is_muted INTEGER NOT NULL DEFAULT 1,
    is_currently_present INTEGER NOT NULL DEFAULT 1,
    join_count INTEGER NOT NULL DEFAULT 1,
    first_seen_offset_ms INTEGER NOT NULL DEFAULT 0,
    last_seen_offset_ms INTEGER NOT NULL DEFAULT 0,
    webrtc_track_ids_json TEXT,
    webrtc_ssrcs_json TEXT,
    updated_at TEXT NOT NULL,
    UNIQUE(meeting_id, participant_key)
);

CREATE INDEX IF NOT EXISTS idx_meeting_participants_meeting
    ON meeting_participants(meeting_id, is_currently_present);

CREATE TABLE IF NOT EXISTS speaker_corrections (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK(scope IN ('speaker_cluster', 'segment')),
    target_speaker_id TEXT REFERENCES speakers(id) ON DELETE SET NULL,
    target_segment_id TEXT REFERENCES segments(id) ON DELETE CASCADE,
    previous_speaker_id TEXT REFERENCES speakers(id) ON DELETE SET NULL,
    previous_display_name TEXT,
    previous_confidence TEXT,
    previous_attribution_source TEXT,
    new_speaker_id TEXT REFERENCES speakers(id) ON DELETE SET NULL,
    new_display_name TEXT NOT NULL,
    affected_segment_ids_json TEXT NOT NULL,
    is_reverted INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    reverted_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_speaker_corrections_meeting
    ON speaker_corrections(meeting_id, is_reverted, created_at DESC);
