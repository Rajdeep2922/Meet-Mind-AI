-- Migration 0006: Milestone 4.1 — flag_for_review column
-- Adds a deterministic review flag to decisions, action_items, and meeting_blockers.
-- Set to 1 when validator detects potential date/owner/numeric/contradiction issues
-- that require human verification. Never silently accepted.

ALTER TABLE decisions ADD COLUMN flag_for_review INTEGER NOT NULL DEFAULT 0;
ALTER TABLE action_items ADD COLUMN flag_for_review INTEGER NOT NULL DEFAULT 0;
ALTER TABLE meeting_blockers ADD COLUMN flag_for_review INTEGER NOT NULL DEFAULT 0;
