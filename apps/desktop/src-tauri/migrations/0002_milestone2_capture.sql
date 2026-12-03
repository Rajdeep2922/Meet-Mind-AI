-- MeetMind AI Milestone 2 Migration: Dual-Stream Capture Telemetry, Sync, and Recovery

ALTER TABLE audio_tracks ADD COLUMN dropped_packets INTEGER NOT NULL DEFAULT 0;
ALTER TABLE audio_tracks ADD COLUMN buffer_overruns INTEGER NOT NULL DEFAULT 0;
ALTER TABLE audio_tracks ADD COLUMN silent_frames INTEGER NOT NULL DEFAULT 0;
ALTER TABLE audio_tracks ADD COLUMN estimated_drift_ppm REAL NULL;
ALTER TABLE audio_tracks ADD COLUMN ended_offset_ms INTEGER NULL;

ALTER TABLE audio_chunks ADD COLUMN qpc_start_ticks INTEGER NOT NULL DEFAULT 0;
ALTER TABLE audio_chunks ADD COLUMN qpc_end_ticks INTEGER NOT NULL DEFAULT 0;
ALTER TABLE audio_chunks ADD COLUMN device_pos_start_frames INTEGER NULL;
ALTER TABLE audio_chunks ADD COLUMN device_pos_end_frames INTEGER NULL;
ALTER TABLE audio_chunks ADD COLUMN frame_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE audio_chunks ADD COLUMN active_frames INTEGER NOT NULL DEFAULT 0;
ALTER TABLE audio_chunks ADD COLUMN silent_frames INTEGER NOT NULL DEFAULT 0;
ALTER TABLE audio_chunks ADD COLUMN dropped_frames INTEGER NOT NULL DEFAULT 0;
ALTER TABLE audio_chunks ADD COLUMN drift_ppm REAL NULL;
ALTER TABLE audio_chunks ADD COLUMN finalization_state TEXT NOT NULL DEFAULT 'writing'
    CHECK (finalization_state IN ('writing', 'finalized', 'recovered', 'corrupted'));

CREATE TABLE IF NOT EXISTS track_timeline_events (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    track_id TEXT NULL REFERENCES audio_tracks(id) ON DELETE CASCADE,
    track_role TEXT NOT NULL CHECK (track_role IN ('system_loopback', 'microphone', 'session')),
    event_type TEXT NOT NULL CHECK (event_type IN (
        'started',
        'paused',
        'resumed',
        'stopped',
        'loopback_idle',
        'wasapi_silent_flag',
        'discontinuity',
        'buffer_overrun',
        'device_disconnected',
        'device_reconnected',
        'default_device_changed',
        'format_changed',
        'bluetooth_profile_change',
        'capture_error',
        'crash_recovered'
    )),
    start_offset_ms INTEGER NOT NULL,
    end_offset_ms INTEGER NULL,
    qpc_ticks INTEGER NOT NULL,
    device_id TEXT NULL,
    details_json TEXT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_timeline_events_meeting
    ON track_timeline_events(meeting_id, start_offset_ms);
CREATE INDEX IF NOT EXISTS idx_chunks_finalization
    ON audio_chunks(meeting_id, finalization_state);
