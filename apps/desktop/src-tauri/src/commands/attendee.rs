use tauri::{AppHandle, State};

use crate::attendee::chrome::{discover_chrome_environment, ChromeDiscoveryReport};
use crate::attendee::{AttendeeSessionSnapshot, JoinMeetRequest};
use crate::error::AppError;
use crate::state::AppState;

#[tauri::command]
pub fn get_chrome_attendee_environment(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> ChromeDiscoveryReport {
    state.attendee.bind_app_handle(app_handle);
    discover_chrome_environment()
}

#[tauri::command]
pub fn get_attendee_status(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> AttendeeSessionSnapshot {
    state.attendee.bind_app_handle(app_handle);
    state.attendee.snapshot()
}

#[tauri::command]
pub fn join_google_meet(
    req: JoinMeetRequest,
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> Result<AttendeeSessionSnapshot, AppError> {
    if let Ok(snap) = state.session.snapshot() {
        if snap.active {
            return Err(AppError::Validation(
                "Stop active local WASAPI capture before joining with AI Attendee.".to_string(),
            ));
        }
    }
    if state.intelligence.status().active {
        return Err(AppError::Validation(
            "Local LLM intelligence analysis is currently running on GPU/RAM. Wait or cancel analysis before starting Google Meet AI Attendee."
                .to_string(),
        ));
    }
    state
        .attendee
        .join_meeting(req, Some(app_handle), &state.transcription)
}

#[tauri::command]
pub fn leave_google_meet(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> Result<AttendeeSessionSnapshot, AppError> {
    let mut snap = state
        .attendee
        .leave_or_stop(Some(app_handle.clone()), &state.transcription)?;

    if let Some(ref meeting_id) = snap.meeting_id {
        let has_segments = state
            .db
            .list_transcript_segments_for_meeting(meeting_id)
            .map(|segs| segs.iter().any(|s| !s.text.trim().is_empty()))
            .unwrap_or(false);
        if has_segments {
            if let Ok(settings) = state.db.get_settings() {
                if state
                    .intelligence
                    .start_analysis(
                        meeting_id.clone(),
                        None,
                        None,
                        &settings,
                        Some(&state.transcription),
                        Some(app_handle),
                    )
                    .is_ok()
                {
                    snap.detail_message = Some(
                        "Attendee session finalized and automatic local AI notes generation started."
                            .to_string(),
                    );
                }
            }
        }
    }

    Ok(snap)
}
