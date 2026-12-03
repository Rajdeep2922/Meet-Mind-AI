use std::sync::{Arc, Mutex};

use crate::attendee::AttendeeManager;
use crate::audio::recovery::RecoveryReport;
use crate::audio::session::SessionManager;
use crate::database::Database;
use crate::intelligence::IntelligenceManager;
use crate::storage::StoragePaths;
use crate::transcription::TranscriptionManager;

pub struct AppState {
    pub db: Arc<Database>,
    pub storage: StoragePaths,
    pub session: SessionManager,
    pub transcription: TranscriptionManager,
    pub intelligence: IntelligenceManager,
    pub attendee: AttendeeManager,
    pub startup_recovery: Mutex<RecoveryReport>,
}
