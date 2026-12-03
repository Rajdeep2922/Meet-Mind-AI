pub mod attendee_repo;
pub mod capture_repo;
pub mod intelligence_repo;
pub mod migrations;
pub mod transcription_repo;

use std::path::Path;
use std::sync::Mutex;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};

fn default_true() -> bool {
    true
}
fn default_vad_threshold() -> f32 {
    0.50
}
fn default_vad_min_speech_ms() -> u32 {
    250
}
fn default_vad_min_silence_ms() -> u32 {
    750
}
fn default_lang_conf_threshold() -> f32 {
    0.50
}
fn default_llm_backend() -> String {
    "cpu".to_string()
}
fn default_llm_context_size() -> u32 {
    4096
}
fn default_llm_gpu_layers() -> i32 {
    0
}

fn default_whisper_backend() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub selected_output_device_id: Option<String>,
    pub selected_input_device_id: Option<String>,
    pub language_mode: String,
    pub preferred_languages: Vec<String>,
    pub report_language: String,
    pub require_consent_ack: bool,
    pub live_whisper_model: String,
    pub final_whisper_model: String,
    pub llm_model: String,
    #[serde(default = "default_true")]
    pub live_transcription_enabled: bool,
    #[serde(default = "default_vad_threshold")]
    pub vad_threshold: f32,
    #[serde(default = "default_vad_min_speech_ms")]
    pub vad_min_speech_ms: u32,
    #[serde(default = "default_vad_min_silence_ms")]
    pub vad_min_silence_ms: u32,
    #[serde(default = "default_lang_conf_threshold")]
    pub language_confidence_threshold: f32,
    #[serde(default = "default_llm_backend")]
    pub llm_backend: String,
    #[serde(default = "default_llm_context_size")]
    pub llm_context_size: u32,
    #[serde(default = "default_llm_gpu_layers")]
    pub llm_gpu_layers: i32,
    #[serde(default = "default_true")]
    pub speaker_diarization_enabled: bool,
    #[serde(default)]
    pub custom_vocabulary: Vec<String>,
    #[serde(default = "default_whisper_backend")]
    pub whisper_backend: String,
    #[serde(default = "default_true")]
    pub translate_to_english: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            selected_output_device_id: None,
            selected_input_device_id: None,
            language_mode: "auto".to_string(),
            preferred_languages: vec!["en".to_string(), "hi".to_string(), "bn".to_string()],
            report_language: "en".to_string(),
            require_consent_ack: true,
            live_whisper_model: "ggml-large-v3-turbo-q5_0".to_string(),
            final_whisper_model: "ggml-large-v3-turbo-q5_0".to_string(),
            llm_model: "qwen2.5-3b-instruct-q4_k_m".to_string(),
            live_transcription_enabled: true,
            vad_threshold: default_vad_threshold(),
            vad_min_speech_ms: default_vad_min_speech_ms(),
            vad_min_silence_ms: default_vad_min_silence_ms(),
            language_confidence_threshold: default_lang_conf_threshold(),
            llm_backend: default_llm_backend(),
            llm_context_size: default_llm_context_size(),
            llm_gpu_layers: default_llm_gpu_layers(),
            speaker_diarization_enabled: true,
            custom_vocabulary: Vec::new(),
            whisper_backend: default_whisper_backend(),
            translate_to_english: true,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseStatus {
    pub schema_version: i64,
    pub journal_mode: String,
    pub foreign_keys_enabled: bool,
    pub busy_timeout_ms: i64,
    pub meeting_count: i64,
    pub pending_job_count: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingSummaryRow {
    pub id: String,
    pub title: String,
    pub platform_hint: Option<String>,
    pub status: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub duration_ms: i64,
    pub report_language: Option<String>,
    pub created_at: String,
}

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open_at(path: &Path) -> AppResult<Self> {
        let mut conn = Connection::open(path)?;
        Self::configure_and_migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let mut conn = Connection::open_in_memory()?;
        Self::configure_and_migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn configure_and_migrate(conn: &mut Connection) -> AppResult<()> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = NORMAL;",
        )?;

        migrations::run_migrations(conn)?;
        Self::seed_default_settings(conn)?;
        Ok(())
    }

    fn seed_default_settings(conn: &Connection) -> AppResult<()> {
        let defaults = AppSettings::default();
        let entries = [
            ("selected_output_device_id", serde_json::to_value(&defaults.selected_output_device_id)?),
            ("selected_input_device_id", serde_json::to_value(&defaults.selected_input_device_id)?),
            ("language_mode", serde_json::to_value(&defaults.language_mode)?),
            ("preferred_languages", serde_json::to_value(&defaults.preferred_languages)?),
            ("report_language", serde_json::to_value(&defaults.report_language)?),
            ("require_consent_ack", serde_json::to_value(defaults.require_consent_ack)?),
            ("live_whisper_model", serde_json::to_value(&defaults.live_whisper_model)?),
            ("final_whisper_model", serde_json::to_value(&defaults.final_whisper_model)?),
            ("llm_model", serde_json::to_value(&defaults.llm_model)?),
            ("live_transcription_enabled", serde_json::to_value(defaults.live_transcription_enabled)?),
            ("vad_threshold", serde_json::to_value(defaults.vad_threshold)?),
            ("vad_min_speech_ms", serde_json::to_value(defaults.vad_min_speech_ms)?),
            ("vad_min_silence_ms", serde_json::to_value(defaults.vad_min_silence_ms)?),
            ("language_confidence_threshold", serde_json::to_value(defaults.language_confidence_threshold)?),
            ("llm_backend", serde_json::to_value(&defaults.llm_backend)?),
            ("llm_context_size", serde_json::to_value(defaults.llm_context_size)?),
            ("llm_gpu_layers", serde_json::to_value(defaults.llm_gpu_layers)?),
            ("speaker_diarization_enabled", serde_json::to_value(defaults.speaker_diarization_enabled)?),
            ("custom_vocabulary", serde_json::to_value(&defaults.custom_vocabulary)?),
            ("whisper_backend", serde_json::to_value(&defaults.whisper_backend)?),
        ];

        let now = Utc::now().to_rfc3339();
        for (key, value) in entries {
            conn.execute(
                "INSERT OR IGNORE INTO settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)",
                params![key, serde_json::to_string(&value)?, now],
            )?;
        }
        Ok(())
    }

    fn lock(&self) -> AppResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| AppError::Platform("Database mutex poisoned".to_string()))
    }

    pub fn status(&self) -> AppResult<DatabaseStatus> {
        let conn = self.lock()?;
        let schema_version: i64 = conn.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )?;
        let journal_mode: String =
            conn.query_row("PRAGMA journal_mode;", [], |row| row.get(0))?;
        let foreign_keys: i64 =
            conn.query_row("PRAGMA foreign_keys;", [], |row| row.get(0))?;
        let busy_timeout_ms: i64 =
            conn.query_row("PRAGMA busy_timeout;", [], |row| row.get(0))?;
        let meeting_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM meetings", [], |row| row.get(0))?;
        let pending_job_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM jobs WHERE status IN ('pending', 'processing', 'retry')",
            [],
            |row| row.get(0),
        )?;

        Ok(DatabaseStatus {
            schema_version,
            journal_mode,
            foreign_keys_enabled: foreign_keys == 1,
            busy_timeout_ms,
            meeting_count,
            pending_job_count,
        })
    }

    pub fn get_settings(&self) -> AppResult<AppSettings> {
        let conn = self.lock()?;
        let mut settings = AppSettings::default();

        let mut stmt = conn.prepare("SELECT key, value_json FROM settings")?;
        let rows = stmt.query_map([], |row| {
            let key: String = row.get(0)?;
            let value_json: String = row.get(1)?;
            Ok((key, value_json))
        })?;

        for row in rows {
            let (key, raw_json) = row?;
            let val: Value = serde_json::from_str(&raw_json)?;
            match key.as_str() {
                "selected_output_device_id" => {
                    settings.selected_output_device_id = serde_json::from_value(val)?;
                }
                "selected_input_device_id" => {
                    settings.selected_input_device_id = serde_json::from_value(val)?;
                }
                "language_mode" => {
                    if let Ok(v) = serde_json::from_value::<String>(val) {
                        settings.language_mode = v;
                    }
                }
                "preferred_languages" => {
                    if let Ok(v) = serde_json::from_value::<Vec<String>>(val) {
                        settings.preferred_languages = v;
                    }
                }
                "report_language" => {
                    if let Ok(v) = serde_json::from_value::<String>(val) {
                        settings.report_language = v;
                    }
                }
                "require_consent_ack" => {
                    if let Ok(v) = serde_json::from_value::<bool>(val) {
                        settings.require_consent_ack = v;
                    }
                }
                "live_whisper_model" => {
                    if let Ok(v) = serde_json::from_value::<String>(val) {
                        settings.live_whisper_model = v;
                    }
                }
                "final_whisper_model" => {
                    if let Ok(v) = serde_json::from_value::<String>(val) {
                        settings.final_whisper_model = v;
                    }
                }
                "llm_model" => {
                    if let Ok(v) = serde_json::from_value::<String>(val) {
                        settings.llm_model = v;
                    }
                }
                "live_transcription_enabled" => {
                    if let Ok(v) = serde_json::from_value::<bool>(val) {
                        settings.live_transcription_enabled = v;
                    }
                }
                "vad_threshold" => {
                    if let Ok(v) = serde_json::from_value::<f32>(val) {
                        settings.vad_threshold = v;
                    }
                }
                "vad_min_speech_ms" => {
                    if let Ok(v) = serde_json::from_value::<u32>(val) {
                        settings.vad_min_speech_ms = v;
                    }
                }
                "vad_min_silence_ms" => {
                    if let Ok(v) = serde_json::from_value::<u32>(val) {
                        settings.vad_min_silence_ms = v;
                    }
                }
                "language_confidence_threshold" => {
                    if let Ok(v) = serde_json::from_value::<f32>(val) {
                        settings.language_confidence_threshold = v;
                    }
                }
                "llm_backend" => {
                    if let Ok(v) = serde_json::from_value::<String>(val) {
                        settings.llm_backend = v;
                    }
                }
                "llm_context_size" => {
                    if let Ok(v) = serde_json::from_value::<u32>(val) {
                        settings.llm_context_size = v;
                    }
                }
                "llm_gpu_layers" => {
                    if let Ok(v) = serde_json::from_value::<i32>(val) {
                        settings.llm_gpu_layers = v;
                    }
                }
                "speaker_diarization_enabled" => {
                    if let Ok(v) = serde_json::from_value::<bool>(val) {
                        settings.speaker_diarization_enabled = v;
                    }
                }
                "custom_vocabulary" => {
                    if let Ok(v) = serde_json::from_value::<Vec<String>>(val) {
                        settings.custom_vocabulary = v;
                    }
                }
                "whisper_backend" => {
                    if let Ok(v) = serde_json::from_value::<String>(val) {
                        settings.whisper_backend = v;
                    }
                }
                "translate_to_english" => {
                    if let Ok(v) = serde_json::from_value::<bool>(val) {
                        settings.translate_to_english = v;
                    }
                }
                _ => {}
            }
        }

        Ok(settings)
    }

    pub fn save_settings(&self, next: &AppSettings) -> AppResult<AppSettings> {
        validate_settings(next)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();

        let entries = [
            ("selected_output_device_id", serde_json::to_string(&next.selected_output_device_id)?),
            ("selected_input_device_id", serde_json::to_string(&next.selected_input_device_id)?),
            ("language_mode", serde_json::to_string(&next.language_mode)?),
            ("preferred_languages", serde_json::to_string(&next.preferred_languages)?),
            ("report_language", serde_json::to_string(&next.report_language)?),
            ("require_consent_ack", serde_json::to_string(&next.require_consent_ack)?),
            ("live_whisper_model", serde_json::to_string(&next.live_whisper_model)?),
            ("final_whisper_model", serde_json::to_string(&next.final_whisper_model)?),
            ("llm_model", serde_json::to_string(&next.llm_model)?),
            ("live_transcription_enabled", serde_json::to_string(&next.live_transcription_enabled)?),
            ("vad_threshold", serde_json::to_string(&next.vad_threshold)?),
            ("vad_min_speech_ms", serde_json::to_string(&next.vad_min_speech_ms)?),
            ("vad_min_silence_ms", serde_json::to_string(&next.vad_min_silence_ms)?),
            ("language_confidence_threshold", serde_json::to_string(&next.language_confidence_threshold)?),
            ("llm_backend", serde_json::to_string(&next.llm_backend)?),
            ("llm_context_size", serde_json::to_string(&next.llm_context_size)?),
            ("llm_gpu_layers", serde_json::to_string(&next.llm_gpu_layers)?),
            ("speaker_diarization_enabled", serde_json::to_string(&next.speaker_diarization_enabled)?),
            ("custom_vocabulary", serde_json::to_string(&next.custom_vocabulary)?),
            ("whisper_backend", serde_json::to_string(&next.whisper_backend)?),
            ("translate_to_english", serde_json::to_string(&next.translate_to_english)?),
        ];

        for (key, value_json) in entries {
            tx.execute(
                "INSERT INTO settings (key, value_json, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET
                   value_json = excluded.value_json,
                   updated_at = excluded.updated_at",
                params![key, value_json, now],
            )?;
        }

        tx.commit()?;
        drop(conn);
        self.get_settings()
    }

    pub fn reset_settings(&self) -> AppResult<AppSettings> {
        self.save_settings(&AppSettings::default())
    }

    pub fn list_meetings(&self, search: Option<&str>) -> AppResult<Vec<MeetingSummaryRow>> {
        let conn = self.lock()?;
        let filter = search.map(str::trim).filter(|s| !s.is_empty());

        let mut results = Vec::new();
        if let Some(term) = filter {
            let pattern = format!("%{}%", term);
            let mut stmt = conn.prepare(
                "SELECT id, title, platform_hint, status, started_at, ended_at, duration_ms, report_language, created_at
                 FROM meetings
                 WHERE title LIKE ?1 OR COALESCE(platform_hint, '') LIKE ?1
                 ORDER BY started_at DESC
                 LIMIT 200",
            )?;
            let rows = stmt.query_map(params![pattern], map_meeting_row)?;
            for row in rows {
                results.push(row?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, title, platform_hint, status, started_at, ended_at, duration_ms, report_language, created_at
                 FROM meetings
                 ORDER BY started_at DESC
                 LIMIT 200",
            )?;
            let rows = stmt.query_map([], map_meeting_row)?;
            for row in rows {
                results.push(row?);
            }
        }

        Ok(results)
    }

    pub fn get_setting_raw(&self, key: &str) -> AppResult<Option<String>> {
        let conn = self.lock()?;
        let val = conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val)
    }
}

fn map_meeting_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MeetingSummaryRow> {
    Ok(MeetingSummaryRow {
        id: row.get(0)?,
        title: row.get(1)?,
        platform_hint: row.get(2)?,
        status: row.get(3)?,
        started_at: row.get(4)?,
        ended_at: row.get(5)?,
        duration_ms: row.get(6)?,
        report_language: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn validate_settings(settings: &AppSettings) -> AppResult<()> {
    if settings.language_mode != "auto" && settings.language_mode != "manual" {
        return Err(AppError::Validation(
            "languageMode must be 'auto' or 'manual'".to_string(),
        ));
    }
    if settings.preferred_languages.is_empty() {
        return Err(AppError::Validation(
            "At least one preferred language must be configured".to_string(),
        ));
    }
    if settings.report_language.trim().is_empty() {
        return Err(AppError::Validation(
            "reportLanguage must not be empty".to_string(),
        ));
    }
    if !(0.10..=0.95).contains(&settings.vad_threshold) {
        return Err(AppError::Validation(
            "vadThreshold must be between 0.10 and 0.95".to_string(),
        ));
    }
    if !(0.10..=0.95).contains(&settings.language_confidence_threshold) {
        return Err(AppError::Validation(
            "languageConfidenceThreshold must be between 0.10 and 0.95".to_string(),
        ));
    }
    if settings.live_whisper_model.ends_with(".en") {
        return Err(AppError::Validation(
            "English-only .en models are not permitted as live default; select a multilingual model.".to_string(),
        ));
    }
    if !matches!(settings.whisper_backend.as_str(), "auto" | "cuda" | "cpu") {
        return Err(AppError::Validation(
            "whisperBackend must be 'auto', 'cuda', or 'cpu'".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_db_path(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!("meetmind_test_{}_{}.db", label, nanos))
    }

    #[test]
    fn initializes_wal_fk_busy_timeout_and_migrations() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let status = db.status().expect("status");

        assert_eq!(status.schema_version, 10);
        assert!(status.foreign_keys_enabled);
        assert_eq!(status.busy_timeout_ms, 5000);
        assert_eq!(status.meeting_count, 0);
        assert_eq!(status.pending_job_count, 0);

        let defaults = db.get_settings().expect("defaults");
        assert_eq!(defaults.live_whisper_model, "ggml-large-v3-turbo-q5_0");
        assert_eq!(defaults.llm_model, "qwen2.5-3b-instruct-q4_k_m");
        assert_eq!(defaults.llm_backend, "cpu");
        assert!(defaults.translate_to_english);
    }

    #[test]
    fn persists_settings_and_reopens_cleanly_on_disk() {
        let path = temp_db_path("reopen");
        {
            let db = Database::open_at(&path).expect("create disk db");
            let status = db.status().expect("status");
            assert_eq!(status.journal_mode.to_lowercase(), "wal");
            assert_eq!(status.schema_version, 10);

            let mut updated = db.get_settings().expect("get defaults");
            updated.language_mode = "manual".to_string();
            updated.preferred_languages = vec!["bn".to_string(), "en".to_string()];
            updated.report_language = "hi".to_string();
            updated.require_consent_ack = false;
            db.save_settings(&updated).expect("save settings");
        }

        {
            let reopened = Database::open_at(&path).expect("reopen disk db");
            let status = reopened.status().expect("status after reopen");
            assert_eq!(status.schema_version, 10);
            assert!(status.foreign_keys_enabled);

            let loaded = reopened.get_settings().expect("load persisted settings");
            assert_eq!(loaded.language_mode, "manual");
            assert_eq!(loaded.preferred_languages, vec!["bn", "en"]);
            assert_eq!(loaded.report_language, "hi");
            assert!(!loaded.require_consent_ack);
        }

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn enforces_foreign_keys_and_multilingual_fts() {
        let db = Database::open_in_memory().expect("open db");
        let conn = db.lock().expect("lock");

        let orphan_track = conn.execute(
            "INSERT INTO audio_tracks (id, meeting_id, track_role, device_id, device_name, sample_rate, channels, sample_format, file_path, status, created_at)
             VALUES ('t1', 'missing_meeting', 'microphone', 'dev1', 'Mic', 48000, 1, 'f32le', 'a.wav', 'finalized', '2026-11-30T00:00:00Z')",
            [],
        );
        assert!(orphan_track.is_err(), "FK constraint must reject orphan audio_track");

        conn.execute(
            "INSERT INTO meetings (id, title, status, started_at, report_language, created_at, updated_at)
             VALUES ('m1', 'Multilingual Sync', 'completed', '2026-11-30T00:00:00Z', 'en', '2026-11-30T00:00:00Z', '2026-11-30T00:00:00Z')",
            [],
        )
        .expect("insert meeting");

        conn.execute(
            "INSERT INTO transcripts (id, meeting_id, pass_type, model_name, language_mode, preferred_languages_json, created_at)
             VALUES ('tr1', 'm1', 'final_refined', 'ggml-small-q5_1', 'auto', '[\"en\",\"hi\",\"bn\"]', '2026-11-30T00:00:00Z')",
            [],
        )
        .expect("insert transcript");

        conn.execute(
            "INSERT INTO segments (id, transcript_id, meeting_id, start_offset_ms, end_offset_ms, text, detected_language, language_confidence, created_at)
             VALUES ('s1', 'tr1', 'm1', 0, 2400, 'আমরা শুক্রবারের মধ্যে release করব', 'bn', 0.89, '2026-11-30T00:00:00Z')",
            [],
        )
        .expect("insert bengali+english segment");

        let fts_hits: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM segments_fts WHERE segments_fts MATCH 'release'",
                [],
                |row| row.get(0),
            )
            .expect("query fts5");
        assert_eq!(fts_hits, 1);
    }
}
