use std::path::Path;

use tauri::ipc::Response;
use tauri::State;

use crate::audio::recovery::{inspect_meeting_audio as inspect_audio, MeetingAudioInspection};
use crate::database::capture_repo::MeetingDetail;
use crate::database::MeetingSummaryRow;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[tauri::command]
pub fn list_meetings(
    state: State<'_, AppState>,
    search: Option<String>,
) -> AppResult<Vec<MeetingSummaryRow>> {
    state.db.list_meetings(search.as_deref())
}

#[tauri::command]
pub fn get_meeting_detail(
    state: State<'_, AppState>,
    meeting_id: String,
) -> AppResult<MeetingDetail> {
    state.db.get_meeting_detail(&meeting_id)
}

#[tauri::command]
pub fn inspect_meeting_audio(
    state: State<'_, AppState>,
    meeting_id: String,
) -> AppResult<MeetingAudioInspection> {
    inspect_audio(&state.db, &meeting_id)
}

#[tauri::command]
pub fn read_chunk_audio(state: State<'_, AppState>, chunk_id: String) -> AppResult<Response> {
    let file_path = state.db.get_chunk_file_path(&chunk_id)?;
    let path = Path::new(&file_path);
    if !path.starts_with(&state.storage.recordings_dir) {
        return Err(AppError::Validation(
            "Chunk path outside managed recordings directory.".to_string(),
        ));
    }
    let bytes = std::fs::read(path)?;
    Ok(Response::new(bytes))
}

#[tauri::command]
pub fn delete_meeting(state: State<'_, AppState>, meeting_id: String) -> AppResult<()> {
    if let Ok(snap) = state.session.snapshot() {
        if snap.active && snap.meeting_id.as_deref() == Some(meeting_id.as_str()) {
            return Err(AppError::Validation(
                "Cannot delete a meeting while it is actively recording.".to_string(),
            ));
        }
    }
    state.db.delete_meeting(&meeting_id)?;
    let meeting_dir = state.storage.recordings_dir.join(&meeting_id);
    if meeting_dir.exists() {
        let _ = std::fs::remove_dir_all(meeting_dir);
    }
    Ok(())
}
