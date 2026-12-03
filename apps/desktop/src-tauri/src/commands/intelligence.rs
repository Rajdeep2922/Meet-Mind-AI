use tauri::{AppHandle, State};

use crate::database::intelligence_repo::{MeetingIntelligenceBundle, MeetingReportDto};
use crate::error::AppResult;
use crate::intelligence::models::IntelligenceReadinessReport;
use crate::intelligence::IntelligenceJobStatus;
use crate::state::AppState;

#[tauri::command]
pub fn get_intelligence_readiness(
    state: State<'_, AppState>,
) -> AppResult<IntelligenceReadinessReport> {
    let settings = state.db.get_settings()?;
    Ok(state.intelligence.readiness(&settings))
}

#[tauri::command]
pub fn get_intelligence_status(state: State<'_, AppState>) -> AppResult<IntelligenceJobStatus> {
    Ok(state.intelligence.status())
}

#[tauri::command]
pub fn get_meeting_intelligence(
    state: State<'_, AppState>,
    meeting_id: String,
    report_id: Option<String>,
) -> AppResult<MeetingIntelligenceBundle> {
    state
        .intelligence
        .get_bundle(&meeting_id, report_id.as_deref())
}

#[tauri::command]
pub fn generate_meeting_intelligence(
    app: AppHandle,
    state: State<'_, AppState>,
    meeting_id: String,
    model_id: Option<String>,
    report_language: Option<String>,
) -> AppResult<MeetingReportDto> {
    let settings = state.db.get_settings()?;
    state.intelligence.start_analysis(
        meeting_id,
        model_id,
        report_language,
        &settings,
        Some(&state.transcription),
        Some(app),
    )
}

#[tauri::command]
pub fn cancel_meeting_intelligence(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<IntelligenceJobStatus> {
    state.intelligence.cancel_active(Some(app))
}

#[tauri::command]
pub fn download_llm_model(
    app: AppHandle,
    state: State<'_, AppState>,
    asset_id: String,
) -> AppResult<String> {
    let p = state.intelligence.downloads.download_gguf_with_progress(
        &state.storage,
        &asset_id,
        Some(&app),
    )?;
    Ok(p.to_string_lossy().to_string())
}

#[tauri::command]
pub fn cancel_llm_download(state: State<'_, AppState>, asset_id: String) -> AppResult<bool> {
    Ok(state.intelligence.downloads.cancel(&asset_id))
}
