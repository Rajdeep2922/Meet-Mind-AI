-- MeetMind AI Initial Schema (Milestone 1)
-- Enforces relational integrity, multilingual metadata, durable job tracking, and FTS5 indexing.

CREATE TABLE IF NOT EXISTS meetings (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    platform_hint TEXT NULL,
    status TEXT NOT NULL CHECK (status IN (
        'recording',
        'paused',
        'finalizing',
        'processing',
        'completed',
        'interrupted_recoverable',
        'failed'
    )),
    started_at TEXT NOT NULL,
    ended_at TEXT NULL,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    qpc_origin INTEGER NOT NULL DEFAULT 0,
    qpc_frequency INTEGER NOT NULL DEFAULT 0,
    report_language TEXT NULL,
    consent_acknowledged INTEGER NOT NULL DEFAULT 0 CHECK (consent_acknowledged IN (0, 1)),
    summary_json TEXT NULL,
    error_message TEXT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS audio_tracks (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    track_role TEXT NOT NULL CHECK (track_role IN ('system_loopback', 'microphone')),
    device_id TEXT NOT NULL,
    device_name TEXT NOT NULL,
    sample_rate INTEGER NOT NULL,
    channels INTEGER NOT NULL,
    sample_format TEXT NOT NULL,
    file_path TEXT NOT NULL,
    started_offset_ms INTEGER NOT NULL DEFAULT 0,
    total_frames INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL CHECK (status IN ('active', 'paused', 'disconnected', 'finalized', 'corrupted')),
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS audio_chunks (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    track_id TEXT NOT NULL REFERENCES audio_tracks(id) ON DELETE CASCADE,
    sequence_no INTEGER NOT NULL,
    start_offset_ms INTEGER NOT NULL,
    end_offset_ms INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL,
    sample_rate INTEGER NOT NULL,
    channels INTEGER NOT NULL,
    has_speech INTEGER NULL CHECK (has_speech IN (0, 1)),
    file_path TEXT NOT NULL,
    byte_size INTEGER NOT NULL,
    processing_status TEXT NOT NULL CHECK (processing_status IN (
        'recorded',
        'vad_done',
        'transcribed',
        'skipped_silence',
        'failed'
    )),
    created_at TEXT NOT NULL,
    UNIQUE (track_id, sequence_no)
);

CREATE TABLE IF NOT EXISTS speakers (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    label TEXT NOT NULL,
    display_name TEXT NULL,
    source_role TEXT NOT NULL CHECK (source_role IN ('local_mic', 'remote_system', 'unknown')),
    is_user_confirmed INTEGER NOT NULL DEFAULT 0 CHECK (is_user_confirmed IN (0, 1)),
    embedding_path TEXT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS transcripts (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    pass_type TEXT NOT NULL CHECK (pass_type IN ('live', 'final_refined')),
    model_name TEXT NOT NULL,
    language_mode TEXT NOT NULL DEFAULT 'auto' CHECK (language_mode IN ('auto', 'manual')),
    preferred_languages_json TEXT NULL,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS segments (
    id TEXT PRIMARY KEY,
    transcript_id TEXT NOT NULL REFERENCES transcripts(id) ON DELETE CASCADE,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    track_id TEXT NULL REFERENCES audio_tracks(id) ON DELETE SET NULL,
    chunk_id TEXT NULL REFERENCES audio_chunks(id) ON DELETE SET NULL,
    speaker_id TEXT NULL REFERENCES speakers(id) ON DELETE SET NULL,
    start_offset_ms INTEGER NOT NULL,
    end_offset_ms INTEGER NOT NULL,
    text TEXT NOT NULL,
    detected_language TEXT NULL,
    language_confidence REAL NULL,
    is_language_user_overridden INTEGER NOT NULL DEFAULT 0 CHECK (is_language_user_overridden IN (0, 1)),
    confidence REAL NULL,
    is_echo_bleed_suspected INTEGER NOT NULL DEFAULT 0 CHECK (is_echo_bleed_suspected IN (0, 1)),
    created_at TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS segments_fts USING fts5(
    text,
    content='segments',
    content_rowid='rowid',
    tokenize='unicode61'
);

CREATE TRIGGER IF NOT EXISTS segments_ai AFTER INSERT ON segments BEGIN
    INSERT INTO segments_fts(rowid, text) VALUES (new.rowid, new.text);
END;

CREATE TRIGGER IF NOT EXISTS segments_ad AFTER DELETE ON segments BEGIN
    INSERT INTO segments_fts(segments_fts, rowid, text) VALUES ('delete', old.rowid, old.text);
END;

CREATE TRIGGER IF NOT EXISTS segments_au AFTER UPDATE ON segments BEGIN
    INSERT INTO segments_fts(segments_fts, rowid, text) VALUES ('delete', old.rowid, old.text);
    INSERT INTO segments_fts(rowid, text) VALUES (new.rowid, new.text);
END;

CREATE TABLE IF NOT EXISTS decisions (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('detected', 'confirmed', 'rejected', 'unresolved')),
    confidence REAL NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS action_items (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    description TEXT NOT NULL,
    commitment_type TEXT NOT NULL CHECK (commitment_type IN (
        'explicit_commitment',
        'suggested_task',
        'possible_responsibility',
        'unconfirmed_assignment'
    )),
    assigned_owner TEXT NULL,
    owner_speaker_id TEXT NULL REFERENCES speakers(id) ON DELETE SET NULL,
    due_at TEXT NULL,
    priority TEXT NULL CHECK (priority IN ('low', 'medium', 'high')),
    state TEXT NOT NULL CHECK (state IN (
        'detected',
        'awaiting_confirmation',
        'confirmed',
        'in_progress',
        'completed',
        'overdue',
        'reassigned',
        'cancelled'
    )),
    confidence REAL NULL,
    origin_action_item_id TEXT NULL REFERENCES action_items(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS evidence (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    entity_type TEXT NOT NULL CHECK (entity_type IN ('decision', 'action_item', 'blocker', 'question')),
    entity_id TEXT NOT NULL,
    segment_id TEXT NOT NULL REFERENCES segments(id) ON DELETE CASCADE,
    quote TEXT NOT NULL,
    start_offset_ms INTEGER NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS jobs (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    chunk_id TEXT NULL REFERENCES audio_chunks(id) ON DELETE CASCADE,
    job_type TEXT NOT NULL CHECK (job_type IN (
        'vad',
        'transcribe_live',
        'transcribe_final',
        'diarize',
        'align',
        'extract_intelligence',
        'finalize_audio'
    )),
    dedupe_key TEXT NOT NULL UNIQUE,
    status TEXT NOT NULL CHECK (status IN ('pending', 'processing', 'completed', 'failed', 'retry', 'cancelled')),
    priority INTEGER NOT NULL DEFAULT 100,
    attempts INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL DEFAULT 3,
    payload_json TEXT NULL,
    last_error TEXT NULL,
    scheduled_at TEXT NOT NULL,
    started_at TEXT NULL,
    finished_at TEXT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_tracks_meeting ON audio_tracks(meeting_id, track_role);
CREATE INDEX IF NOT EXISTS idx_chunks_meeting_seq ON audio_chunks(meeting_id, track_id, sequence_no);
CREATE INDEX IF NOT EXISTS idx_segments_meeting_time ON segments(meeting_id, start_offset_ms);
CREATE INDEX IF NOT EXISTS idx_segments_language ON segments(meeting_id, detected_language);
CREATE INDEX IF NOT EXISTS idx_jobs_status_priority ON jobs(status, priority, scheduled_at);
CREATE INDEX IF NOT EXISTS idx_action_items_state_due ON action_items(state, due_at);
CREATE INDEX IF NOT EXISTS idx_evidence_entity ON evidence(entity_type, entity_id);
