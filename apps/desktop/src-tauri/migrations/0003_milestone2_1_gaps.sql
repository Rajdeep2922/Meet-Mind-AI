-- MeetMind AI Milestone 2.1 Migration: Separate Gap Representation & Transcription Continuity Metadata

ALTER TABLE audio_chunks ADD COLUMN is_continuous INTEGER NOT NULL DEFAULT 1 CHECK (is_continuous IN (0, 1));
ALTER TABLE audio_chunks ADD COLUMN gap_before_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE audio_chunks ADD COLUMN gap_reason TEXT NULL;

CREATE TABLE IF NOT EXISTS audio_gaps (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    track_id TEXT NOT NULL REFERENCES audio_tracks(id) ON DELETE CASCADE,
    track_role TEXT NOT NULL CHECK (track_role IN ('system_loopback', 'microphone')),
    gap_category TEXT NOT NULL CHECK (gap_category IN (
        'genuine_silence',
        'missing_audio',
        'device_disconnected',
        'capture_failure'
    )),
    reason TEXT NOT NULL,
    qpc_ticks INTEGER NOT NULL,
    start_offset_ms INTEGER NOT NULL,
    end_offset_ms INTEGER NOT NULL,
    starting_frame_pos INTEGER NOT NULL,
    missing_frames INTEGER NOT NULL,
    missing_duration_ms INTEGER NOT NULL,
    sample_rate INTEGER NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_audio_gaps_meeting
    ON audio_gaps(meeting_id, start_offset_ms);
CREATE INDEX IF NOT EXISTS idx_audio_gaps_track
    ON audio_gaps(track_id, start_offset_ms);
