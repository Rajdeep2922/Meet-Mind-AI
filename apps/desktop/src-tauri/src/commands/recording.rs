use tauri::{AppHandle, State};

use crate::audio::recovery::{recover_unfinished_recordings, RecoveryReport};
use crate::audio::session::{RecordingSessionSnapshot, StartRecordingRequest};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[tauri::command]
pub fn start_recording(
    app: AppHandle,
    state: State<'_, AppState>,
    request: StartRecordingRequest,
) -> AppResult<RecordingSessionSnapshot> {
    if state.intelligence.status().active {
        return Err(AppError::Validation(
            "Local LLM intelligence analysis is currently running on GPU/RAM. Wait or cancel analysis before starting live recording & transcription."
                .to_string(),
        ));
    }
    state
        .session
        .start_recording_with_transcription(request, Some(app), Some(&state.transcription))
}

#[tauri::command]
pub fn pause_recording(state: State<'_, AppState>) -> AppResult<RecordingSessionSnapshot> {
    state.session.pause_recording()
}

#[tauri::command]
pub fn resume_recording(state: State<'_, AppState>) -> AppResult<RecordingSessionSnapshot> {
    state.session.resume_recording()
}

#[tauri::command]
pub fn stop_recording(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<RecordingSessionSnapshot> {
    let snap = state.session.stop_recording(Some(app.clone()))?;
    state.transcription.begin_stop_drain(Some(app));
    Ok(snap)
}

#[tauri::command]
pub fn get_recording_status(state: State<'_, AppState>) -> AppResult<RecordingSessionSnapshot> {
    state.session.snapshot()
}

#[tauri::command]
pub fn get_startup_recovery_report(state: State<'_, AppState>) -> AppResult<RecoveryReport> {
    state
        .startup_recovery
        .lock()
        .map(|r| r.clone())
        .map_err(|_| AppError::Platform("Recovery mutex poisoned".to_string()))
}

#[tauri::command]
pub fn run_recovery_scan(state: State<'_, AppState>) -> AppResult<RecoveryReport> {
    let report = recover_unfinished_recordings(&state.db, &state.storage.recordings_dir)?;
    if let Ok(mut guard) = state.startup_recovery.lock() {
        *guard = report.clone();
    }
    Ok(report)
}
