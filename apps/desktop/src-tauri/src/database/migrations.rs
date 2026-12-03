use chrono::Utc;
use rusqlite::{params, Connection};

use crate::error::AppResult;

pub struct Migration {
    pub version: i64,
    pub name: &'static str,
    pub sql: &'static str,
}

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "0001_initial",
        sql: include_str!("../../migrations/0001_initial.sql"),
    },
    Migration {
        version: 2,
        name: "0002_milestone2_capture",
        sql: include_str!("../../migrations/0002_milestone2_capture.sql"),
    },
    Migration {
        version: 3,
        name: "0003_milestone2_1_gaps",
        sql: include_str!("../../migrations/0003_milestone2_1_gaps.sql"),
    },
    Migration {
        version: 4,
        name: "0004_milestone3_transcription",
        sql: include_str!("../../migrations/0004_milestone3_transcription.sql"),
    },
    Migration {
        version: 5,
        name: "0005_milestone4_intelligence",
        sql: include_str!("../../migrations/0005_milestone4_intelligence.sql"),
    },
    Migration {
        version: 6,
        name: "0006_milestone4_1_flag_for_review",
        sql: include_str!("../../migrations/0006_milestone4_1_flag_for_review.sql"),
    },
    Migration {
        version: 7,
        name: "0007_milestone5_attendee",
        sql: include_str!("../../migrations/0007_milestone5_attendee.sql"),
    },
    Migration {
        version: 8,
        name: "0008_milestone5_speaker_events",
        sql: include_str!("../../migrations/0008_milestone5_speaker_events.sql"),
    },
    Migration {
        version: 9,
        name: "0009_speaker_diarization_and_corrections",
        sql: include_str!("../../migrations/0009_speaker_diarization_and_corrections.sql"),
    },
    Migration {
        version: 10,
        name: "0010_english_transcripts_and_turbo_defaults",
        sql: include_str!("../../migrations/0010_english_transcripts_and_turbo_defaults.sql"),
    },
];

pub fn run_migrations(conn: &mut Connection) -> AppResult<i64> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            applied_at TEXT NOT NULL
        );",
    )?;

    let current_version: i64 = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;

    let mut latest = current_version;
    for migration in MIGRATIONS {
        if migration.version > current_version {
            let tx = conn.transaction()?;
            tx.execute_batch(migration.sql)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
                params![migration.version, migration.name, Utc::now().to_rfc3339()],
            )?;
            tx.commit()?;
            latest = migration.version;
        }
    }

    Ok(latest)
}
