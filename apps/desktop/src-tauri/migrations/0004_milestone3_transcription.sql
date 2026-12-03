-- MeetMind AI Milestone 3 Migration
-- Live transcription metadata, gap interruption markers, and segment query indexes.

ALTER TABLE segments ADD COLUMN is_gap_interrupted INTEGER NOT NULL DEFAULT 0;
ALTER TABLE segments ADD COLUMN vad_probability REAL;
ALTER TABLE segments ADD COLUMN inference_ms INTEGER;

CREATE INDEX IF NOT EXISTS idx_segments_meeting_time
    ON segments(meeting_id, start_offset_ms, end_offset_ms);

CREATE INDEX IF NOT EXISTS idx_segments_transcript_chunk
    ON segments(transcript_id, chunk_id);
