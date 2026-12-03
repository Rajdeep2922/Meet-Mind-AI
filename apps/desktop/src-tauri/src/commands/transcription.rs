use tauri::{AppHandle, State};

use crate::database::transcription_repo::{
    MeetingParticipantDto, SpeakerCorrectionDto, SpeakerSummaryDto, TranscriptSegmentDto,
};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::transcription::models::{download_model_asset, ModelReadinessReport};
use crate::transcription::LiveTranscriptionSnapshot;

#[tauri::command]
pub fn get_transcription_readiness(state: State<'_, AppState>) -> AppResult<ModelReadinessReport> {
    let settings = state.db.get_settings()?;
    Ok(state.transcription.readiness(&settings))
}

#[tauri::command]
pub fn get_transcription_status(state: State<'_, AppState>) -> AppResult<LiveTranscriptionSnapshot> {
    Ok(state.transcription.snapshot())
}

#[tauri::command]
pub fn list_meeting_segments(
    state: State<'_, AppState>,
    meeting_id: String,
) -> AppResult<Vec<TranscriptSegmentDto>> {
    state.db.list_transcript_segments_for_meeting(&meeting_id)
}

#[tauri::command]
pub fn override_segment_language(
    state: State<'_, AppState>,
    segment_id: String,
    language: Option<String>,
) -> AppResult<()> {
    state
        .db
        .override_segment_language(&segment_id, language.as_deref())
}

#[tauri::command]
pub fn transcribe_recorded_meeting(
    app: AppHandle,
    state: State<'_, AppState>,
    meeting_id: String,
    reprocess_from_scratch: bool,
) -> AppResult<LiveTranscriptionSnapshot> {
    if state.intelligence.status().active {
        return Err(AppError::Validation(
            "Local LLM intelligence analysis is currently using GPU memory. Cancel or wait for it to finish before starting Whisper transcription."
                .to_string(),
        ));
    }
    let settings = state.db.get_settings()?;
    state.transcription.transcribe_recorded_meeting(
        &meeting_id,
        &settings,
        reprocess_from_scratch,
        Some(app),
    )
}

#[tauri::command]
pub fn list_meeting_speakers(
    state: State<'_, AppState>,
    meeting_id: String,
) -> AppResult<Vec<SpeakerSummaryDto>> {
    state.db.list_meeting_speakers(&meeting_id)
}

#[tauri::command]
pub fn list_meeting_participants(
    state: State<'_, AppState>,
    meeting_id: String,
) -> AppResult<Vec<MeetingParticipantDto>> {
    state.db.list_meeting_participants(&meeting_id)
}

#[tauri::command]
pub fn list_speaker_corrections(
    state: State<'_, AppState>,
    meeting_id: String,
) -> AppResult<Vec<SpeakerCorrectionDto>> {
    state.db.list_speaker_corrections(&meeting_id)
}

#[tauri::command]
pub fn assign_speaker_name(
    state: State<'_, AppState>,
    meeting_id: String,
    speaker_id: String,
    new_display_name: String,
) -> AppResult<SpeakerCorrectionDto> {
    state
        .db
        .assign_speaker_name(&meeting_id, &speaker_id, &new_display_name)
}

#[tauri::command]
pub fn reassign_segment_speaker(
    state: State<'_, AppState>,
    meeting_id: String,
    segment_id: String,
    new_display_name: String,
) -> AppResult<SpeakerCorrectionDto> {
    state
        .db
        .reassign_segment_speaker(&meeting_id, &segment_id, &new_display_name)
}

#[tauri::command]
pub fn revert_speaker_correction(
    state: State<'_, AppState>,
    correction_id: String,
) -> AppResult<()> {
    state.db.revert_speaker_correction(&correction_id)
}

#[tauri::command]
pub fn download_transcription_model(
    state: State<'_, AppState>,
    asset_id: String,
) -> AppResult<String> {
    let path = download_model_asset(&state.storage, &asset_id)?;
    Ok(path.to_string_lossy().to_string())
}
