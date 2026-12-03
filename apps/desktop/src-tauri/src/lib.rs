pub mod attendee;
pub mod audio;
pub mod commands;
pub mod database;
pub mod devices;
pub mod error;
pub mod hardware;
pub mod intelligence;
pub mod state;
pub mod storage;
pub mod transcription;

use std::sync::{Arc, Mutex};

use tauri::Manager;

use crate::attendee::AttendeeManager;
use crate::audio::recovery::recover_unfinished_recordings;
use crate::audio::session::SessionManager;
use crate::database::Database;
use crate::intelligence::IntelligenceManager;
use crate::state::AppState;
use crate::storage::StoragePaths;
use crate::transcription::TranscriptionManager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let app_data_dir = app.path().app_data_dir()?;
            let storage = StoragePaths::initialize(app_data_dir)?;
            let db = Arc::new(Database::open_at(&storage.db_path)?);
            let recovery_report = recover_unfinished_recordings(&db, &storage.recordings_dir)?;
            let session = SessionManager::new(db.clone(), storage.clone());
            let transcription = TranscriptionManager::new(db.clone(), storage.clone());
            let intelligence = IntelligenceManager::new(db.clone(), storage.clone());
            let attendee = AttendeeManager::new(db.clone(), storage.clone());

            app.manage(AppState {
                db,
                storage,
                session,
                transcription,
                intelligence,
                attendee,
                startup_recovery: Mutex::new(recovery_report),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::get_app_overview,
            commands::settings::get_settings,
            commands::settings::save_settings,
            commands::settings::reset_settings,
            commands::meetings::list_meetings,
            commands::meetings::get_meeting_detail,
            commands::meetings::inspect_meeting_audio,
            commands::meetings::read_chunk_audio,
            commands::meetings::delete_meeting,
            commands::hardware::get_hardware_profile,
            commands::devices::list_audio_devices,
            commands::recording::start_recording,
            commands::recording::pause_recording,
            commands::recording::resume_recording,
            commands::recording::stop_recording,
            commands::recording::get_recording_status,
            commands::recording::get_startup_recovery_report,
            commands::recording::run_recovery_scan,
            commands::transcription::get_transcription_readiness,
            commands::transcription::get_transcription_status,
            commands::transcription::list_meeting_segments,
            commands::transcription::override_segment_language,
            commands::transcription::transcribe_recorded_meeting,
            commands::transcription::download_transcription_model,
            commands::transcription::list_meeting_speakers,
            commands::transcription::list_meeting_participants,
            commands::transcription::list_speaker_corrections,
            commands::transcription::assign_speaker_name,
            commands::transcription::reassign_segment_speaker,
            commands::transcription::revert_speaker_correction,
            commands::intelligence::get_intelligence_readiness,
            commands::intelligence::get_intelligence_status,
            commands::intelligence::get_meeting_intelligence,
            commands::intelligence::generate_meeting_intelligence,
            commands::intelligence::cancel_meeting_intelligence,
            commands::intelligence::download_llm_model,
            commands::intelligence::cancel_llm_download,
            commands::attendee::get_chrome_attendee_environment,
            commands::attendee::get_attendee_status,
            commands::attendee::join_google_meet,
            commands::attendee::leave_google_meet,
        ])
        .build(tauri::generate_context!())
        .expect("error while building MeetMind AI")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(state) = app_handle.try_state::<AppState>() {
                    if let Ok(snap) = state.session.snapshot() {
                        if snap.active {
                            let _ = state.session.stop_recording(None);
                        }
                    }
                    if state.attendee.snapshot().active {
                        let _ = state.attendee.leave_or_stop(None, &state.transcription);
                    }
                    let _ = state.transcription.stop_and_drain();
                    state.intelligence.shutdown();
                    state.attendee.shutdown();
                }
            }
        });
}
