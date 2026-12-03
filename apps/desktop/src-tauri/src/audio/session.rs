use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::Utc;
use crossbeam_channel::{bounded, Sender};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::audio::clock::SessionClock;
use crate::audio::event_worker::TimelineEventWorker;
use crate::audio::notifier::DeviceWatchEvent;
use crate::audio::wasapi_capture::{
    TrackCaptureWorker, TrackControlMsg, TrackLiveSnapshot, TrackRole, TrackWorkerConfig,
};
use crate::database::capture_repo::NewMeetingRecord;
use crate::database::Database;
use crate::error::{AppError, AppResult};
use crate::storage::StoragePaths;
use crate::transcription::TranscriptionManager;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartRecordingRequest {
    pub title: String,
    pub platform_hint: Option<String>,
    pub capture_mode: String, // "both" | "system_only" | "mic_only"
    pub output_device_id: Option<String>,
    pub input_device_id: Option<String>,
    pub consent_acknowledged: bool,
    pub report_language: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingSessionSnapshot {
    pub active: bool,
    pub meeting_id: Option<String>,
    pub title: Option<String>,
    pub capture_mode: String,
    pub status: String, // "idle" | "recording" | "paused" | "stopping"
    pub elapsed_ms: i64,
    pub free_disk_gb: f64,
    pub disk_warning: Option<String>,
    pub track_a: TrackLiveSnapshot,
    pub track_b: TrackLiveSnapshot,
}

impl Default for RecordingSessionSnapshot {
    fn default() -> Self {
        Self {
            active: false,
            meeting_id: None,
            title: None,
            capture_mode: "both".to_string(),
            status: "idle".to_string(),
            elapsed_ms: 0,
            free_disk_gb: 0.0,
            disk_warning: None,
            track_a: TrackLiveSnapshot::disabled(TrackRole::SystemLoopback),
            track_b: TrackLiveSnapshot::disabled(TrackRole::Microphone),
        }
    }
}

struct SessionTiming {
    status: String,
    clock: SessionClock,
    accumulated_active_ms: i64,
    last_resumed_qpc: i64,
}

impl SessionTiming {
    fn current_elapsed_ms(&self) -> i64 {
        if self.status == "recording" {
            let now_qpc = SessionClock::now_qpc_ticks();
            let delta = ((now_qpc.saturating_sub(self.last_resumed_qpc) as i128 * 1_000)
                / (self.clock.qpc_frequency as i128)) as i64;
            self.accumulated_active_ms + delta.max(0)
        } else {
            self.accumulated_active_ms
        }
    }
}

struct ActiveSession {
    meeting_id: String,
    title: String,
    capture_mode: String,
    timing: Arc<Mutex<SessionTiming>>,
    track_a_snap: Arc<Mutex<TrackLiveSnapshot>>,
    track_b_snap: Arc<Mutex<TrackLiveSnapshot>>,
    track_a_worker: Option<TrackCaptureWorker>,
    track_b_worker: Option<TrackCaptureWorker>,
    event_worker: Option<TimelineEventWorker>,
    stop_flag: Arc<AtomicBool>,
    monitor_handle: Option<JoinHandle<()>>,
}

pub struct SessionManager {
    db: Arc<Database>,
    storage: StoragePaths,
    active: Mutex<Option<ActiveSession>>,
}

impl SessionManager {
    pub fn new(db: Arc<Database>, storage: StoragePaths) -> Self {
        Self {
            db,
            storage,
            active: Mutex::new(None),
        }
    }

    pub fn start_recording(
        &self,
        req: StartRecordingRequest,
        app_handle: Option<AppHandle>,
    ) -> AppResult<RecordingSessionSnapshot> {
        self.start_recording_with_transcription(req, app_handle, None)
    }

    pub fn start_recording_with_transcription(
        &self,
        req: StartRecordingRequest,
        app_handle: Option<AppHandle>,
        transcription: Option<&TranscriptionManager>,
    ) -> AppResult<RecordingSessionSnapshot> {
        let mut guard = self
            .active
            .lock()
            .map_err(|_| AppError::Platform("Session mutex poisoned".to_string()))?;

        if guard.is_some() {
            return Err(AppError::Validation(
                "A recording session is already active.".to_string(),
            ));
        }

        let title = req.title.trim();
        if title.is_empty() {
            return Err(AppError::Validation(
                "Meeting title cannot be empty.".to_string(),
            ));
        }

        let settings = self.db.get_settings()?;
        if settings.require_consent_ack && !req.consent_acknowledged {
            return Err(AppError::Validation(
                "Participant consent reminder must be acknowledged before recording.".to_string(),
            ));
        }

        let (enable_a, enable_b) = match req.capture_mode.as_str() {
            "both" => (true, true),
            "system_only" => (true, false),
            "mic_only" => (false, true),
            _ => {
                return Err(AppError::Validation(
                    "captureMode must be 'both', 'system_only', or 'mic_only'".to_string(),
                ));
            }
        };

        let free_gb = free_disk_space_gb(&self.storage.recordings_dir);
        if free_gb > 0.0 && free_gb < 0.25 {
            return Err(AppError::Validation(format!(
                "Insufficient disk space ({:.2} GB free). At least 0.25 GB required to start recording.",
                free_gb
            )));
        }

        let meeting_id = Uuid::new_v4().to_string();
        let clock = SessionClock::start_now();
        let started_at = Utc::now().to_rfc3339();
        let meeting_dir = self.storage.recordings_dir.join(&meeting_id);
        std::fs::create_dir_all(&meeting_dir)?;

        self.db.create_recording_meeting(&NewMeetingRecord {
            id: &meeting_id,
            title,
            platform_hint: req.platform_hint.as_deref().filter(|s| !s.trim().is_empty()),
            started_at: &started_at,
            qpc_origin: clock.qpc_origin,
            qpc_frequency: clock.qpc_frequency,
            report_language: req.report_language.as_deref(),
            consent_acknowledged: req.consent_acknowledged,
        })?;

        let track_a_snap = Arc::new(Mutex::new(if enable_a {
            let mut s = TrackLiveSnapshot::disabled(TrackRole::SystemLoopback);
            s.enabled = true;
            s.status = "starting".to_string();
            s.device_name = "Initializing loopback...".to_string();
            s
        } else {
            TrackLiveSnapshot::disabled(TrackRole::SystemLoopback)
        }));

        let track_b_snap = Arc::new(Mutex::new(if enable_b {
            let mut s = TrackLiveSnapshot::disabled(TrackRole::Microphone);
            s.enabled = true;
            s.status = "starting".to_string();
            s.device_name = "Initializing microphone...".to_string();
            s
        } else {
            TrackLiveSnapshot::disabled(TrackRole::Microphone)
        }));

        let event_worker = TimelineEventWorker::spawn(self.db.clone())?;
        let event_handle = event_worker.handle();

        let chunk_notify_tx = transcription
            .and_then(|tm| tm.start_for_meeting(&meeting_id, &settings, app_handle.clone()));

        let track_a_worker = if enable_a {
            Some(TrackCaptureWorker::spawn(TrackWorkerConfig {
                db: self.db.clone(),
                events: event_handle.clone(),
                meeting_id: meeting_id.clone(),
                track_dir: meeting_dir.join("track_a"),
                role: TrackRole::SystemLoopback,
                pinned_device_id: req.output_device_id.clone(),
                clock,
                snapshot: track_a_snap.clone(),
                chunk_notify_tx: chunk_notify_tx.clone(),
            })?)
        } else {
            None
        };

        let track_b_worker = if enable_b {
            Some(TrackCaptureWorker::spawn(TrackWorkerConfig {
                db: self.db.clone(),
                events: event_handle,
                meeting_id: meeting_id.clone(),
                track_dir: meeting_dir.join("track_b"),
                role: TrackRole::Microphone,
                pinned_device_id: req.input_device_id.clone(),
                clock,
                snapshot: track_b_snap.clone(),
                chunk_notify_tx,
            })?)
        } else {
            None
        };

        let timing = Arc::new(Mutex::new(SessionTiming {
            status: "recording".to_string(),
            clock,
            accumulated_active_ms: 0,
            last_resumed_qpc: clock.qpc_origin,
        }));

        let stop_flag = Arc::new(AtomicBool::new(false));
        let tx_a = track_a_worker.as_ref().map(|w| w.sender());
        let tx_b = track_b_worker.as_ref().map(|w| w.sender());

        let monitor_handle = spawn_monitor_thread(MonitorArgs {
            stop_flag: stop_flag.clone(),
            recordings_dir: self.storage.recordings_dir.clone(),
            meeting_id: meeting_id.clone(),
            title: title.to_string(),
            capture_mode: req.capture_mode.clone(),
            timing: timing.clone(),
            track_a_snap: track_a_snap.clone(),
            track_b_snap: track_b_snap.clone(),
            tx_a,
            tx_b,
            app_handle,
        });

        let session = ActiveSession {
            meeting_id,
            title: title.to_string(),
            capture_mode: req.capture_mode,
            timing,
            track_a_snap,
            track_b_snap,
            track_a_worker,
            track_b_worker,
            event_worker: Some(event_worker),
            stop_flag,
            monitor_handle: Some(monitor_handle),
        };

        let snapshot = build_snapshot(&session, &self.storage.recordings_dir, free_gb);
        *guard = Some(session);
        Ok(snapshot)
    }

    pub fn pause_recording(&self) -> AppResult<RecordingSessionSnapshot> {
        let guard = self
            .active
            .lock()
            .map_err(|_| AppError::Platform("Session mutex poisoned".to_string()))?;
        let session = guard
            .as_ref()
            .ok_or_else(|| AppError::Validation("No active recording session.".to_string()))?;

        {
            let mut t = session
                .timing
                .lock()
                .map_err(|_| AppError::Platform("Timing mutex poisoned".to_string()))?;
            if t.status != "recording" {
                return Err(AppError::Validation(
                    "Recording is not currently running.".to_string(),
                ));
            }
            t.accumulated_active_ms = t.current_elapsed_ms();
            t.status = "paused".to_string();
        }

        if let Some(w) = session.track_a_worker.as_ref() {
            w.send_control(TrackControlMsg::Pause);
        }
        if let Some(w) = session.track_b_worker.as_ref() {
            w.send_control(TrackControlMsg::Pause);
        }

        self.db
            .update_meeting_status(&session.meeting_id, "paused", None, None, None)?;

        let free_gb = free_disk_space_gb(&self.storage.recordings_dir);
        Ok(build_snapshot(session, &self.storage.recordings_dir, free_gb))
    }

    pub fn resume_recording(&self) -> AppResult<RecordingSessionSnapshot> {
        let guard = self
            .active
            .lock()
            .map_err(|_| AppError::Platform("Session mutex poisoned".to_string()))?;
        let session = guard
            .as_ref()
            .ok_or_else(|| AppError::Validation("No active recording session.".to_string()))?;

        {
            let mut t = session
                .timing
                .lock()
                .map_err(|_| AppError::Platform("Timing mutex poisoned".to_string()))?;
            if t.status != "paused" {
                return Err(AppError::Validation(
                    "Recording is not currently paused.".to_string(),
                ));
            }
            t.last_resumed_qpc = SessionClock::now_qpc_ticks();
            t.status = "recording".to_string();
        }

        if let Some(w) = session.track_a_worker.as_ref() {
            w.send_control(TrackControlMsg::Resume);
        }
        if let Some(w) = session.track_b_worker.as_ref() {
            w.send_control(TrackControlMsg::Resume);
        }

        self.db
            .update_meeting_status(&session.meeting_id, "recording", None, None, None)?;

        let free_gb = free_disk_space_gb(&self.storage.recordings_dir);
        Ok(build_snapshot(session, &self.storage.recordings_dir, free_gb))
    }

    pub fn stop_recording(
        &self,
        app_handle: Option<AppHandle>,
    ) -> AppResult<RecordingSessionSnapshot> {
        let mut session = {
            let mut guard = self
                .active
                .lock()
                .map_err(|_| AppError::Platform("Session mutex poisoned".to_string()))?;
            guard
                .take()
                .ok_or_else(|| AppError::Validation("No active recording session.".to_string()))?
        };

        let final_elapsed_ms = session
            .timing
            .lock()
            .map(|t| t.current_elapsed_ms())
            .unwrap_or(0);

        let _ = self.db.update_meeting_status(
            &session.meeting_id,
            "finalizing",
            None,
            Some(final_elapsed_ms),
            None,
        );

        session.stop_flag.store(true, Ordering::SeqCst);
        if let Some(h) = session.monitor_handle.take() {
            let _ = h.join();
        }
        if let Some(w) = session.track_a_worker.take() {
            w.stop_and_join();
        }
        if let Some(w) = session.track_b_worker.take() {
            w.stop_and_join();
        }
        if let Some(ew) = session.event_worker.take() {
            ew.stop_and_join();
        }

        let chunk_max_ms = self.db.recompute_meeting_duration(&session.meeting_id)?;
        let recorded_dur = final_elapsed_ms.max(chunk_max_ms);
        let ended_at = Utc::now().to_rfc3339();
        self.db.update_meeting_status(
            &session.meeting_id,
            "completed",
            Some(&ended_at),
            Some(recorded_dur),
            None,
        )?;

        let free_gb = free_disk_space_gb(&self.storage.recordings_dir);
        let final_snap = RecordingSessionSnapshot {
            active: false,
            meeting_id: Some(session.meeting_id),
            title: Some(session.title),
            capture_mode: session.capture_mode,
            status: "idle".to_string(),
            elapsed_ms: recorded_dur,
            free_disk_gb: (free_gb * 100.0).round() / 100.0,
            disk_warning: disk_warning_for_gb(free_gb),
            track_a: session
                .track_a_snap
                .lock()
                .map(|s| s.clone())
                .unwrap_or_else(|_| TrackLiveSnapshot::disabled(TrackRole::SystemLoopback)),
            track_b: session
                .track_b_snap
                .lock()
                .map(|s| s.clone())
                .unwrap_or_else(|_| TrackLiveSnapshot::disabled(TrackRole::Microphone)),
        };

        if let Some(app) = app_handle {
            let _ = app.emit("recording://status", &final_snap);
        }

        Ok(final_snap)
    }

    pub fn snapshot(&self) -> AppResult<RecordingSessionSnapshot> {
        let guard = self
            .active
            .lock()
            .map_err(|_| AppError::Platform("Session mutex poisoned".to_string()))?;
        let free_gb = free_disk_space_gb(&self.storage.recordings_dir);

        if let Some(session) = guard.as_ref() {
            Ok(build_snapshot(session, &self.storage.recordings_dir, free_gb))
        } else {
            Ok(RecordingSessionSnapshot {
                free_disk_gb: (free_gb * 100.0).round() / 100.0,
                disk_warning: disk_warning_for_gb(free_gb),
                ..Default::default()
            })
        }
    }
}

impl Drop for SessionManager {
    fn drop(&mut self) {
        let has_active = self.active.lock().map(|g| g.is_some()).unwrap_or(false);
        if has_active {
            let _ = self.stop_recording(None);
        }
    }
}

fn build_snapshot(
    session: &ActiveSession,
    _recordings_dir: &Path,
    free_gb: f64,
) -> RecordingSessionSnapshot {
    let (status, elapsed_ms) = session
        .timing
        .lock()
        .map(|t| (t.status.clone(), t.current_elapsed_ms()))
        .unwrap_or_else(|_| ("recording".to_string(), 0));

    let track_a = session
        .track_a_snap
        .lock()
        .map(|s| s.clone())
        .unwrap_or_else(|_| TrackLiveSnapshot::disabled(TrackRole::SystemLoopback));
    let track_b = session
        .track_b_snap
        .lock()
        .map(|s| s.clone())
        .unwrap_or_else(|_| TrackLiveSnapshot::disabled(TrackRole::Microphone));

    RecordingSessionSnapshot {
        active: true,
        meeting_id: Some(session.meeting_id.clone()),
        title: Some(session.title.clone()),
        capture_mode: session.capture_mode.clone(),
        status,
        elapsed_ms,
        free_disk_gb: (free_gb * 100.0).round() / 100.0,
        disk_warning: disk_warning_for_gb(free_gb),
        track_a,
        track_b,
    }
}

fn disk_warning_for_gb(free_gb: f64) -> Option<String> {
    if free_gb > 0.0 && free_gb < 2.0 {
        Some(format!(
            "Low free disk space ({:.2} GB remaining on storage volume).",
            free_gb
        ))
    } else {
        None
    }
}

struct MonitorArgs {
    stop_flag: Arc<AtomicBool>,
    recordings_dir: PathBuf,
    meeting_id: String,
    title: String,
    capture_mode: String,
    timing: Arc<Mutex<SessionTiming>>,
    track_a_snap: Arc<Mutex<TrackLiveSnapshot>>,
    track_b_snap: Arc<Mutex<TrackLiveSnapshot>>,
    tx_a: Option<Sender<TrackControlMsg>>,
    tx_b: Option<Sender<TrackControlMsg>>,
    app_handle: Option<AppHandle>,
}

fn spawn_monitor_thread(args: MonitorArgs) -> JoinHandle<()> {
    thread::Builder::new()
        .name("meetmind-session-monitor".to_string())
        .spawn(move || {
            let (watch_tx, watch_rx) = bounded::<DeviceWatchEvent>(64);

            #[cfg(windows)]
            let (_com_guard, _reg_guard) = init_windows_notifier(watch_tx);
            #[cfg(not(windows))]
            let _ = watch_tx;

            let mut last_disk_check = Instant::now() - Duration::from_secs(10);
            let mut cached_free_gb = free_disk_space_gb(&args.recordings_dir);

            while !args.stop_flag.load(Ordering::Relaxed) {
                while let Ok(evt) = watch_rx.try_recv() {
                    if let Some(tx) = args.tx_a.as_ref() {
                        let _ = tx.try_send(TrackControlMsg::Watch(evt.clone()));
                    }
                    if let Some(tx) = args.tx_b.as_ref() {
                        let _ = tx.try_send(TrackControlMsg::Watch(evt));
                    }
                }

                if last_disk_check.elapsed() >= Duration::from_secs(5) {
                    cached_free_gb = free_disk_space_gb(&args.recordings_dir);
                    last_disk_check = Instant::now();
                }

                if let Some(app) = args.app_handle.as_ref() {
                    let (status, elapsed_ms) = args
                        .timing
                        .lock()
                        .map(|t| (t.status.clone(), t.current_elapsed_ms()))
                        .unwrap_or_else(|_| ("recording".to_string(), 0));
                    let track_a = args
                        .track_a_snap
                        .lock()
                        .map(|s| s.clone())
                        .unwrap_or_else(|_| TrackLiveSnapshot::disabled(TrackRole::SystemLoopback));
                    let track_b = args
                        .track_b_snap
                        .lock()
                        .map(|s| s.clone())
                        .unwrap_or_else(|_| TrackLiveSnapshot::disabled(TrackRole::Microphone));

                    let snap = RecordingSessionSnapshot {
                        active: true,
                        meeting_id: Some(args.meeting_id.clone()),
                        title: Some(args.title.clone()),
                        capture_mode: args.capture_mode.clone(),
                        status,
                        elapsed_ms,
                        free_disk_gb: (cached_free_gb * 100.0).round() / 100.0,
                        disk_warning: disk_warning_for_gb(cached_free_gb),
                        track_a,
                        track_b,
                    };
                    let _ = app.emit("recording://status", &snap);
                }

                thread::sleep(Duration::from_millis(100));
            }
        })
        .expect("spawn session monitor")
}

#[cfg(windows)]
struct MonitorComGuard(bool);
#[cfg(windows)]
impl Drop for MonitorComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(windows)]
fn init_windows_notifier(
    watch_tx: Sender<DeviceWatchEvent>,
) -> (
    MonitorComGuard,
    Option<crate::audio::notifier::win::NotificationRegistration>,
) {
    use windows::Win32::Foundation::{S_FALSE, S_OK};
    use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let com_guard = MonitorComGuard(hr == S_OK || hr == S_FALSE);

    let reg = unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .ok()
        .and_then(|enumr| {
            crate::audio::notifier::win::NotificationRegistration::register(enumr, watch_tx).ok()
        });

    (com_guard, reg)
}

pub fn free_disk_space_gb(path: &Path) -> f64 {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let path_str = path.to_string_lossy();
        let wide: Vec<u16> = path_str.encode_utf16().chain(std::iter::once(0)).collect();
        let mut free_bytes: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), None, None, Some(&mut free_bytes)).is_ok()
        };
        if ok {
            return (free_bytes as f64) / (1024.0 * 1024.0 * 1024.0);
        }
    }
    let _ = path;
    0.0
}
