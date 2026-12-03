use serde::Serialize;
use tauri::State;

use crate::database::DatabaseStatus;
use crate::error::AppResult;
use crate::state::AppState;
use crate::storage::StorageSummary;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppOverview {
    pub app_name: String,
    pub version: String,
    pub milestone: String,
    pub database: DatabaseStatus,
    pub storage: StorageSummary,
}

#[tauri::command]
pub fn get_app_overview(state: State<'_, AppState>) -> AppResult<AppOverview> {
    let database = state.db.status()?;
    let storage = state.storage.summary();

    Ok(AppOverview {
        app_name: "MeetMind AI".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        milestone: "Milestone 1 — Desktop Foundation".to_string(),
        database,
        storage,
    })
}
