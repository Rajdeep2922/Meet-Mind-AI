-- Migration 0007: Milestone 5 — Google Meet AI Attendee browser session metadata
-- Tracks Meet URL, chosen existing Chrome profile (zero credentials stored), and honest call states.

CREATE TABLE IF NOT EXISTS browser_attendee_sessions (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    meet_url TEXT NOT NULL,
    meet_code TEXT NOT NULL,
    chrome_profile_dir TEXT NOT NULL,
    chrome_profile_name TEXT NULL,
    chrome_profile_email TEXT NULL,
    call_state TEXT NOT NULL,
    detail_message TEXT NULL,
    participants_json TEXT NOT NULL DEFAULT '[]',
    joined_at TEXT NULL,
    ended_at TEXT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_attendee_meeting ON browser_attendee_sessions(meeting_id);
