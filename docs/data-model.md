# MeetMind AI — Relational Data Model

> **Engine**: SQLite (WAL mode, `PRAGMA foreign_keys = ON`)  
> **Storage Rule**: Audio binaries are **never** stored as BLOBs in SQLite. Disk file paths and integrity metadata live in SQLite; raw audio files live under the user's configured data directory (recommended on `D:\` given ~744 GiB free vs ~127 GiB on `C:\`).

---

## 1. Entity Relationship Overview

```text
meetings (1) ──< audio_tracks (N) ──< audio_chunks (N)
   │                                        │
   ├──< speakers (N)                        └──< jobs (N) [polymorphic target / FK]
   │
   ├──< transcripts (1..N) ──< segments (N) <── evidence (N) ──> decisions / action_items
   │
   ├──< decisions (N)
   │
   ├──< action_items (N) ──< commitment_events (N) [Milestone 6]
   │
   └──< browser_sessions (N) ──> browser_accounts (1) [Milestone 5]
```

---

## 2. Core Tables

### `schema_migrations`
Tracks applied SQL migrations deterministically.
- `version` INTEGER PRIMARY KEY
- `name` TEXT NOT NULL
- `applied_at` TEXT NOT NULL (ISO-8601 UTC)

### `meetings`
Represents a single user-initiated recording/intelligence session.
- `id` TEXT PRIMARY KEY (UUIDv4)
- `title` TEXT NOT NULL
- `platform_hint` TEXT NULL (optional user tag, e.g., `Google Meet`, `Zoom`, `Manual`)
- `status` TEXT NOT NULL (`recording` | `paused` | `finalizing` | `processing` | `completed` | `interrupted_recoverable` | `failed`)
- `started_at` TEXT NOT NULL (ISO-8601 UTC)
- `ended_at` TEXT NULL
- `duration_ms` INTEGER NOT NULL DEFAULT 0
- `qpc_origin` INTEGER NOT NULL (Windows `QueryPerformanceCounter` tick at session start)
- `qpc_frequency` INTEGER NOT NULL (`QueryPerformanceFrequency` ticks/sec)
- `report_language` TEXT NULL (ISO 639-1 language code selected by user for generated summaries/reports, e.g., `en`, `hi`, `bn`; `NULL` = use default preference / dominant detected language)
- `consent_acknowledged` INTEGER NOT NULL DEFAULT 0 (boolean `0/1`)
- `summary_json` TEXT NULL (structured executive summary, topics, problems, next steps in `report_language`)
- `error_message` TEXT NULL
- `created_at` TEXT NOT NULL
- `updated_at` TEXT NOT NULL

### `audio_tracks`
Represents Track A (system loopback) and Track B (microphone) per meeting.
- `id` TEXT PRIMARY KEY (UUIDv4)
- `meeting_id` TEXT NOT NULL REFERENCES `meetings(id)` ON DELETE CASCADE
- `track_role` TEXT NOT NULL (`system_loopback` | `microphone`)
- `device_id` TEXT NOT NULL (Windows MMDevice endpoint ID)
- `device_name` TEXT NOT NULL
- `sample_rate` INTEGER NOT NULL
- `channels` INTEGER NOT NULL
- `sample_format` TEXT NOT NULL (e.g., `f32le` | `i16le`)
- `file_path` TEXT NOT NULL (relative to recordings root or canonical path)
- `total_frames` INTEGER NOT NULL DEFAULT 0
- `duration_ms` INTEGER NOT NULL DEFAULT 0
- `status` TEXT NOT NULL (`active` | `paused` | `disconnected` | `finalized` | `corrupted`)
- `created_at` TEXT NOT NULL
- `UNIQUE(meeting_id, track_role)` *(or multiple tracks if user switches device mid-meeting, ordered by `started_offset_ms` — recommended: allow multiple tracks per role with `started_offset_ms` so mid-meeting device swaps preserve original sample rate cleanly!)*

> **Design Decision**: Allowing multiple `audio_tracks` rows per `(meeting_id, track_role)` with `started_offset_ms` (removing the strict `UNIQUE(meeting_id, track_role)` constraint) makes mid-meeting microphone or output device switches lossless without forcing risky on-the-fly resampling inside the WAV writer.

### `audio_chunks`
Fixed/VAD-bounded audio segments persisted to disk for durable live and post-meeting processing.
- `id` TEXT PRIMARY KEY (deterministic or UUIDv4)
- `meeting_id` TEXT NOT NULL REFERENCES `meetings(id)` ON DELETE CASCADE
- `track_id` TEXT NOT NULL REFERENCES `audio_tracks(id)` ON DELETE CASCADE
- `sequence_no` INTEGER NOT NULL
- `start_offset_ms` INTEGER NOT NULL (relative to `meetings.qpc_origin`)
- `end_offset_ms` INTEGER NOT NULL
- `duration_ms` INTEGER NOT NULL
- `sample_rate` INTEGER NOT NULL
- `channels` INTEGER NOT NULL
- `has_speech` INTEGER NULL (`NULL` = VAD pending, `0` = silence, `1` = speech detected)
- `file_path` TEXT NOT NULL
- `byte_size` INTEGER NOT NULL
- `processing_status` TEXT NOT NULL (`recorded` | `vad_done` | `transcribed` | `skipped_silence` | `failed`)
- `created_at` TEXT NOT NULL
- `UNIQUE(track_id, sequence_no)` *(prevents duplicate chunk registration/processing)*

### `speakers`
Meeting-scoped speaker identities.
- `id` TEXT PRIMARY KEY (UUIDv4)
- `meeting_id` TEXT NOT NULL REFERENCES `meetings(id)` ON DELETE CASCADE
- `label` TEXT NOT NULL (e.g., `You (Microphone)`, `Speaker 1`, `Speaker 2`)
- `display_name` TEXT NULL (user-assigned name; never auto-invented by AI)
- `source_role` TEXT NOT NULL (`local_mic` | `remote_system` | `unknown`)
- `is_user_confirmed` INTEGER NOT NULL DEFAULT 0
- `embedding_path` TEXT NULL (optional vector file on disk for cross-chunk clustering)
- `created_at` TEXT NOT NULL

### `transcripts`
Tracks live vs refined post-meeting transcript passes and language configuration.
- `id` TEXT PRIMARY KEY (UUIDv4)
- `meeting_id` TEXT NOT NULL REFERENCES `meetings(id)` ON DELETE CASCADE
- `pass_type` TEXT NOT NULL (`live` | `final_refined`)
- `model_name` TEXT NOT NULL (e.g., `ggml-base-q5_1`, `ggml-small-q5_1`)
- `language_mode` TEXT NOT NULL DEFAULT `'auto'` (`auto` | `manual`)
- `preferred_languages_json` TEXT NULL (optional JSON array of ISO 639-1 codes, e.g., `'["en","hi","bn"]'`, or single manual language)
- `is_active` INTEGER NOT NULL DEFAULT 1
- `created_at` TEXT NOT NULL

### `segments`
Chronologically aligned transcript utterances preserving original spoken language (never auto-translated).
- `id` TEXT PRIMARY KEY (UUIDv4)
- `transcript_id` TEXT NOT NULL REFERENCES `transcripts(id)` ON DELETE CASCADE
- `meeting_id` TEXT NOT NULL REFERENCES `meetings(id)` ON DELETE CASCADE
- `track_id` TEXT NULL REFERENCES `audio_tracks(id)` ON DELETE SET NULL
- `chunk_id` TEXT NULL REFERENCES `audio_chunks(id)` ON DELETE SET NULL
- `speaker_id` TEXT NULL REFERENCES `speakers(id)` ON DELETE SET NULL
- `start_offset_ms` INTEGER NOT NULL
- `end_offset_ms` INTEGER NOT NULL
- `text` TEXT NOT NULL (original spoken transcript text; never auto-translated)
- `detected_language` TEXT NULL (ISO 639-1 code e.g. `en`, `hi`, `bn`, or `NULL` when uncertain/unknown)
- `language_confidence` REAL NULL (`0.0` to `1.0`, or `NULL` if unavailable / not applicable)
- `is_language_user_overridden` INTEGER NOT NULL DEFAULT 0 (boolean `0/1` when user manually corrects language)
- `confidence` REAL NULL
- `is_echo_bleed_suspected` INTEGER NOT NULL DEFAULT 0
- `created_at` TEXT NOT NULL

### `decisions`
Structured decisions extracted with mandatory evidence links.
- `id` TEXT PRIMARY KEY (UUIDv4)
- `meeting_id` TEXT NOT NULL REFERENCES `meetings(id)` ON DELETE CASCADE
- `title` TEXT NOT NULL
- `description` TEXT NOT NULL
- `status` TEXT NOT NULL (`detected` | `confirmed` | `rejected` | `unresolved`)
- `confidence` REAL NULL
- `created_at` TEXT NOT NULL

### `action_items`
Extracted tasks and commitments with full state machine support.
- `id` TEXT PRIMARY KEY (UUIDv4)
- `meeting_id` TEXT NOT NULL REFERENCES `meetings(id)` ON DELETE CASCADE
- `description` TEXT NOT NULL
- `commitment_type` TEXT NOT NULL (`explicit_commitment` | `suggested_task` | `possible_responsibility` | `unconfirmed_assignment`)
- `assigned_owner` TEXT NULL (explicitly stated or user-assigned; NULL if unknown)
- `owner_speaker_id` TEXT NULL REFERENCES `speakers(id)` ON DELETE SET NULL
- `due_at` TEXT NULL (ISO-8601 date/timestamp ONLY if explicitly stated; otherwise NULL)
- `priority` TEXT NULL (`low` | `medium` | `high` | NULL)
- `state` TEXT NOT NULL (`detected` | `awaiting_confirmation` | `confirmed` | `in_progress` | `completed` | `overdue` | `reassigned` | `cancelled`)
- `confidence` REAL NULL
- `origin_action_item_id` TEXT NULL REFERENCES `action_items(id)` ON DELETE SET NULL *(Milestone 6 cross-meeting lineage)*
- `created_at` TEXT NOT NULL
- `updated_at` TEXT NOT NULL

### `evidence`
Links any `decision`, `action_item`, `blocker`, or `unresolved_question` back to exact transcript segments.
- `id` TEXT PRIMARY KEY (UUIDv4)
- `meeting_id` TEXT NOT NULL REFERENCES `meetings(id)` ON DELETE CASCADE
- `entity_type` TEXT NOT NULL (`decision` | `action_item` | `blocker` | `question`)
- `entity_id` TEXT NOT NULL
- `segment_id` TEXT NOT NULL REFERENCES `segments(id)` ON DELETE CASCADE
- `quote` TEXT NOT NULL
- `start_offset_ms` INTEGER NOT NULL
- `created_at` TEXT NOT NULL

### `jobs`
Persistent, crash-recoverable work queue for audio & AI processing.
- `id` TEXT PRIMARY KEY (UUIDv4)
- `meeting_id` TEXT NOT NULL REFERENCES `meetings(id)` ON DELETE CASCADE
- `chunk_id` TEXT NULL REFERENCES `audio_chunks(id)` ON DELETE CASCADE
- `job_type` TEXT NOT NULL (`vad` | `transcribe_live` | `transcribe_final` | `diarize` | `align` | `extract_intelligence` | `finalize_audio`)
- `dedupe_key` TEXT NOT NULL UNIQUE (e.g., `transcribe_live:<chunk_id>`)
- `status` TEXT NOT NULL (`pending` | `processing` | `completed` | `failed` | `retry` | `cancelled`)
- `priority` INTEGER NOT NULL DEFAULT 100
- `attempts` INTEGER NOT NULL DEFAULT 0
- `max_attempts` INTEGER NOT NULL DEFAULT 3
- `payload_json` TEXT NULL
- `last_error` TEXT NULL
- `scheduled_at` TEXT NOT NULL
- `started_at` TEXT NULL
- `finished_at` TEXT NULL

### `settings`
Separated application configuration (non-sensitive preferences & model/device selections).
- `key` TEXT PRIMARY KEY
- `value_json` TEXT NOT NULL
- `updated_at` TEXT NOT NULL

---

## 3. Essential Indexes & FTS

- `CREATE INDEX idx_chunks_meeting_seq ON audio_chunks(meeting_id, track_id, sequence_no);`
- `CREATE INDEX idx_segments_meeting_time ON segments(meeting_id, start_offset_ms);`
- `CREATE INDEX idx_segments_language ON segments(meeting_id, detected_language);`
- `CREATE INDEX idx_jobs_status_priority ON jobs(status, priority, scheduled_at);`
- `CREATE INDEX idx_action_items_state_due ON action_items(state, due_at);`
- `CREATE INDEX idx_evidence_entity ON evidence(entity_type, entity_id);`
- **Full-Text Search**: `segments_fts` (`CREATE VIRTUAL TABLE segments_fts USING fts5(text, content='segments', content_rowid='rowid', tokenize='unicode61')`) for offline UTF-8 keyword search across English, Hindi (Devanagari), and Bengali scripts (tokenization behavior on Indic matras/combining marks to be verified in Milestone 4 tests).
- **Migrations**: All schema changes—including adding multilingual columns (`language_mode`, `preferred_languages_json`, `detected_language`, `language_confidence`, `is_language_user_overridden`, `report_language`)—must be shipped as deterministic numbered SQL migrations (`0001_initial.sql`, ..., `0009_speaker_diarization_and_corrections.sql`).

---

## 4. Migration 0009 Additions (Speaker Diarization, Identity Confidence & Audit)

- **`speakers` extensions**: `cluster_label`, `identity_confidence` (`identified` | `probable` | `unknown` | `unmatched`), `attribution_source`, `evidence_json`, `embedding_json`, `total_voiced_ms`, `is_manual_override`, `original_display_name`.
- **`segments` extensions**: `raw_text`, `diarization_cluster`, `speaker_confidence`, `speaker_attribution_source`, `speaker_evidence_json`, `original_speaker_id`, `original_speaker_name`, `is_speaker_user_corrected`, `is_overlapping_speech`.
- **`transcripts` & `speaker_activity_spans` extensions**: `transcripts.execution_backend`, `transcripts.peak_vram_mb`; `speaker_activity_spans.signal_source`, `speaker_activity_spans.is_self`.
- **`meeting_participants` table**: Stores Google Meet participant identity (`participant_key`, `display_name`, `is_self`, `is_muted`, `is_currently_present`, `join_count`, `first_seen_offset_ms`, `last_seen_offset_ms`, `webrtc_track_ids_json`, `webrtc_ssrcs_json`).
- **`speaker_corrections` table**: Immutable audit log for cluster-wide and single-segment manual corrections (`scope`, `target_speaker_id`, `target_segment_id`, `previous_display_name`, `previous_confidence`, `new_display_name`, `affected_segment_count`, `is_reverted`, `created_at`, `reverted_at`).
- **`settings` extensions**: `speaker_diarization_enabled`, `custom_vocabulary`, `whisper_backend` (`auto` | `cuda` | `cpu`).
