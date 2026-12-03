use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use crate::database::Database;
use crate::error::AppResult;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserAttendeeSessionRow {
    pub id: String,
    pub meeting_id: String,
    pub meet_url: String,
    pub meet_code: String,
    pub chrome_profile_dir: String,
    pub chrome_profile_name: Option<String>,
    pub chrome_profile_email: Option<String>,
    pub call_state: String,
    pub detail_message: Option<String>,
    pub participants: Vec<String>,
    pub joined_at: Option<String>,
    pub ended_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl Database {
    #[allow(clippy::too_many_arguments)]
    pub fn insert_attendee_session(
        &self,
        id: &str,
        meeting_id: &str,
        meet_url: &str,
        meet_code: &str,
        chrome_profile_dir: &str,
        chrome_profile_name: Option<&str>,
        chrome_profile_email: Option<&str>,
    ) -> AppResult<()> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO browser_attendee_sessions (
                id, meeting_id, meet_url, meet_code, chrome_profile_dir,
                chrome_profile_name, chrome_profile_email, call_state,
                participants_json, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'launching', '[]', ?8, ?8)",
            params![
                id,
                meeting_id,
                meet_url,
                meet_code,
                chrome_profile_dir,
                chrome_profile_name,
                chrome_profile_email,
                now
            ],
        )?;
        Ok(())
    }

    pub fn update_attendee_state(
        &self,
        id: &str,
        call_state: &str,
        detail_message: Option<&str>,
        participants: &[String],
    ) -> AppResult<()> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        let participants_json = serde_json::to_string(participants)?;
        let joined_at = if call_state == "joined" {
            Some(now.clone())
        } else {
            None
        };
        let ended_at = if matches!(call_state, "rejected" | "disconnected" | "ended") {
            Some(now.clone())
        } else {
            None
        };

        conn.execute(
            "UPDATE browser_attendee_sessions
             SET call_state = ?2,
                 detail_message = COALESCE(?3, detail_message),
                 participants_json = ?4,
                 joined_at = COALESCE(joined_at, ?5),
                 ended_at = COALESCE(?6, ended_at),
                 updated_at = ?7
             WHERE id = ?1",
            params![
                id,
                call_state,
                detail_message,
                participants_json,
                joined_at,
                ended_at,
                now
            ],
        )?;
        Ok(())
    }

    pub fn get_attendee_session_for_meeting(
        &self,
        meeting_id: &str,
    ) -> AppResult<Option<BrowserAttendeeSessionRow>> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT id, meeting_id, meet_url, meet_code, chrome_profile_dir,
                    chrome_profile_name, chrome_profile_email, call_state,
                    detail_message, participants_json, joined_at, ended_at,
                    created_at, updated_at
             FROM browser_attendee_sessions
             WHERE meeting_id = ?1
             ORDER BY rowid DESC LIMIT 1",
            params![meeting_id],
            |row| {
                let p_json: String = row.get(9)?;
                let participants: Vec<String> =
                    serde_json::from_str(&p_json).unwrap_or_default();
                Ok(BrowserAttendeeSessionRow {
                    id: row.get(0)?,
                    meeting_id: row.get(1)?,
                    meet_url: row.get(2)?,
                    meet_code: row.get(3)?,
                    chrome_profile_dir: row.get(4)?,
                    chrome_profile_name: row.get(5)?,
                    chrome_profile_email: row.get(6)?,
                    call_state: row.get(7)?,
                    detail_message: row.get(8)?,
                    participants,
                    joined_at: row.get(10)?,
                    ended_at: row.get(11)?,
                    created_at: row.get(12)?,
                    updated_at: row.get(13)?,
                })
            },
        )
        .optional()
        .map_err(Into::into)
    }
}
