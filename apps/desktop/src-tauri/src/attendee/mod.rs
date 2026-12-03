pub mod chrome;
pub mod ws_bridge;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use chrono::Utc;
use crossbeam_channel::{unbounded, Receiver, Sender};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::attendee::chrome::{
    normalize_meet_url, open_meet_in_chrome_profile,
};
use crate::attendee::ws_bridge::{
    BridgeInboundEvent, BridgeOutboundMsg, WsBridgeHandle, ATTENDEE_WS_PORT,
};
use crate::audio::clock::SessionClock;
use crate::audio::event_worker::TimelineEventWorker;
use crate::audio::ring_writer::{BoundedDiskWriter, DiskWriterMsg};
use crate::audio::wasapi_capture::{
    TrackCaptureWorker, TrackLiveSnapshot, TrackRole, TrackWorkerConfig,
};
use crate::database::capture_repo::NewMeetingRecord;
use crate::database::Database;
use crate::error::{AppError, AppResult};
use crate::storage::StoragePaths;
use crate::transcription::resampler::{Mono16kResampler, TARGET_SAMPLE_RATE};
use crate::transcription::TranscriptionManager;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinMeetRequest {
    pub title: Option<String>,
    pub meet_url: String,
    pub chrome_profile_dir: String,
    pub chrome_profile_name: Option<String>,
    pub chrome_profile_email: Option<String>,
    pub report_language: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttendeeSessionSnapshot {
    pub active: bool,
    pub bridge_listening: bool,
    pub bridge_error: Option<String>,
    pub extension_connected: bool,
    pub meeting_id: Option<String>,
    pub attendee_session_id: Option<String>,
    pub meet_url: Option<String>,
    pub meet_code: Option<String>,
    pub chrome_profile_dir: Option<String>,
    pub chrome_profile_name: Option<String>,
    pub chrome_profile_email: Option<String>,
    pub call_state: String, // "idle" | "launching" | "loading" | "prejoin" | "waiting_for_admission" | "joined" | "rejected" | "disconnected"
    pub detail_message: Option<String>,
    pub participants: Vec<String>,
    pub current_speaker: Option<String>,
    pub remote_track_mode: String,
    pub webrtc_ssrc_count: usize,
    pub mic_muted: bool,
    pub camera_off: bool,
    pub audio_packets_received: u64,
    pub total_frames_written: u64,
    pub audio_rms: f32,
    pub elapsed_ms: i64,
}

impl Default for AttendeeSessionSnapshot {
    fn default() -> Self {
        Self {
            active: false,
            bridge_listening: false,
            bridge_error: None,
            extension_connected: false,
            meeting_id: None,
            attendee_session_id: None,
            meet_url: None,
            meet_code: None,
            chrome_profile_dir: None,
            chrome_profile_name: None,
            chrome_profile_email: None,
            call_state: "idle".to_string(),
            detail_message: None,
            participants: Vec::new(),
            current_speaker: None,
            remote_track_mode: "mixed_wasapi_loopback".to_string(),
            webrtc_ssrc_count: 0,
            mic_muted: true,
            camera_off: true,
            audio_packets_received: 0,
            total_frames_written: 0,
            audio_rms: 0.0,
            elapsed_ms: 0,
        }
    }
}

struct WasapiAttendeeCapture {
    track_a_worker: TrackCaptureWorker,
    track_a_snap: Arc<Mutex<TrackLiveSnapshot>>,
    event_worker: TimelineEventWorker,
}

struct ActiveAttendeeRun {
    meeting_id: String,
    attendee_session_id: String,
    track_id: String,
    clock: SessionClock,
    writer: Option<BoundedDiskWriter>,
    wasapi: Option<WasapiAttendeeCapture>,
    frames_written: Arc<std::sync::atomic::AtomicU64>,
}

pub struct AttendeeManager {
    db: Arc<Database>,
    storage: StoragePaths,
    bridge: Option<WsBridgeHandle>,
    active_run: Arc<Mutex<Option<ActiveAttendeeRun>>>,
    snapshot: Arc<Mutex<AttendeeSessionSnapshot>>,
    app_handle_slot: Arc<Mutex<Option<AppHandle>>>,
    shutdown_flag: Arc<AtomicBool>,
    consumer_handle: Mutex<Option<JoinHandle<()>>>,
}

impl AttendeeManager {
    pub fn new(db: Arc<Database>, storage: StoragePaths) -> Self {
        let (in_tx, in_rx): (Sender<BridgeInboundEvent>, Receiver<BridgeInboundEvent>) = unbounded();
        let bridge = WsBridgeHandle::start(ATTENDEE_WS_PORT, in_tx).ok();

        let active_run = Arc::new(Mutex::new(None));
        let snapshot = Arc::new(Mutex::new(AttendeeSessionSnapshot::default()));
        let app_handle_slot = Arc::new(Mutex::new(None));
        let shutdown_flag = Arc::new(AtomicBool::new(false));

        let db_c = db.clone();
        let active_c = active_run.clone();
        let snap_c = snapshot.clone();
        let app_c = app_handle_slot.clone();
        let stop_c = shutdown_flag.clone();

        let consumer_handle = thread::Builder::new()
            .name("mm-attendee-loop".to_string())
            .spawn(move || {
                run_event_consumer(in_rx, db_c, active_c, snap_c, app_c, stop_c);
            })
            .ok();

        Self {
            db,
            storage,
            bridge,
            active_run,
            snapshot,
            app_handle_slot,
            shutdown_flag,
            consumer_handle: Mutex::new(consumer_handle),
        }
    }

    pub fn bind_app_handle(&self, app_handle: AppHandle) {
        if let Ok(mut g) = self.app_handle_slot.lock() {
            *g = Some(app_handle);
        }
    }

    pub fn snapshot(&self) -> AttendeeSessionSnapshot {
        let listening = self
            .bridge
            .as_ref()
            .is_some_and(WsBridgeHandle::is_listening);
        let bridge_err = self
            .bridge
            .as_ref()
            .and_then(WsBridgeHandle::last_error);
        let ext_ok = self
            .bridge
            .as_ref()
            .is_some_and(WsBridgeHandle::is_extension_connected);
        if let Ok(mut g) = self.snapshot.lock() {
            g.bridge_listening = listening;
            g.bridge_error = bridge_err;
            g.extension_connected = ext_ok;
            if g.active {
                if let Ok(run_g) = self.active_run.lock() {
                    if let Some(ref run) = *run_g {
                        g.elapsed_ms = run.clock.offset_ms_from_qpc(SessionClock::now_qpc_ticks());
                    }
                }
            }
            return g.clone();
        }
        AttendeeSessionSnapshot::default()
    }

    pub fn join_meeting(
        &self,
        req: JoinMeetRequest,
        app_handle: Option<AppHandle>,
        transcription: &TranscriptionManager,
    ) -> AppResult<AttendeeSessionSnapshot> {
        if let Some(ref ah) = app_handle {
            self.bind_app_handle(ah.clone());
        }

        let (canonical_url, meet_code) = normalize_meet_url(&req.meet_url)?;
        if req.chrome_profile_dir.trim().is_empty() {
            return Err(AppError::Validation(
                "Select a logged-in Chrome profile before joining.".to_string(),
            ));
        }

        {
            let g = self
                .active_run
                .lock()
                .map_err(|_| AppError::Platform("Attendee mutex poisoned".to_string()))?;
            if g.is_some() {
                return Err(AppError::Validation(
                    "An AI Attendee session is already active. Leave or stop it first.".to_string(),
                ));
            }
        }

        let settings = self.db.get_settings()?;
        let meeting_id = Uuid::new_v4().to_string();
        let attendee_session_id = Uuid::new_v4().to_string();
        let track_id = Uuid::new_v4().to_string();
        let started_at = Utc::now().to_rfc3339();
        let clock = SessionClock::start_now();

        let title = req
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Google Meet ({})", meet_code));

        let report_lang = req
            .report_language
            .clone()
            .unwrap_or_else(|| settings.report_language.clone());

        self.db.create_recording_meeting(&NewMeetingRecord {
            id: &meeting_id,
            title: &title,
            platform_hint: Some("Google Meet (AI Attendee)"),
            started_at: &started_at,
            qpc_origin: clock.qpc_origin,
            qpc_frequency: clock.qpc_frequency,
            report_language: Some(&report_lang),
            consent_acknowledged: true,
        })?;

        self.db.insert_attendee_session(
            &attendee_session_id,
            &meeting_id,
            &canonical_url,
            &meet_code,
            req.chrome_profile_dir.trim(),
            req.chrome_profile_name.as_deref(),
            req.chrome_profile_email.as_deref(),
        )?;

        let meeting_dir = self.storage.recordings_dir.join(&meeting_id);
        std::fs::create_dir_all(&meeting_dir)?;

        let track_a_snap = Arc::new(Mutex::new({
            let mut s = TrackLiveSnapshot::disabled(TrackRole::SystemLoopback);
            s.enabled = true;
            s.status = "starting".to_string();
            s.device_name = "Initializing Windows output loopback...".to_string();
            s
        }));

        let event_worker = TimelineEventWorker::spawn(self.db.clone())?;
        let event_handle = event_worker.handle();
        let chunk_notify_tx =
            transcription.start_for_meeting(&meeting_id, &settings, app_handle.clone());

        let track_a_worker = TrackCaptureWorker::spawn(TrackWorkerConfig {
            db: self.db.clone(),
            events: event_handle,
            meeting_id: meeting_id.clone(),
            track_dir: meeting_dir.join("track_a"),
            role: TrackRole::SystemLoopback,
            pinned_device_id: settings.selected_output_device_id.clone(),
            clock,
            snapshot: track_a_snap.clone(),
            chunk_notify_tx,
        })?;

        if let Some(ref bridge) = self.bridge {
            bridge.set_armed(BridgeOutboundMsg::ArmSession {
                meeting_id: meeting_id.clone(),
                target_meet_code: meet_code.clone(),
                auto_join: true,
                mute_mic: true,
                camera_off: true,
                // Never pass OS Chrome profile label (e.g. "Work") as Meet speaker name!
                self_name: None,
            });
        }

        // Open Meet inside the user's chosen existing Chrome profile
        open_meet_in_chrome_profile(&req.chrome_profile_dir, &canonical_url)?;

        let frames_written = Arc::new(std::sync::atomic::AtomicU64::new(0));
        if let Ok(mut g) = self.active_run.lock() {
            *g = Some(ActiveAttendeeRun {
                meeting_id: meeting_id.clone(),
                attendee_session_id: attendee_session_id.clone(),
                track_id,
                clock,
                writer: None,
                wasapi: Some(WasapiAttendeeCapture {
                    track_a_worker,
                    track_a_snap,
                    event_worker,
                }),
                frames_written,
            });
        }

        let listening = self
            .bridge
            .as_ref()
            .is_some_and(WsBridgeHandle::is_listening);
        let bridge_err = self
            .bridge
            .as_ref()
            .and_then(WsBridgeHandle::last_error);
        let ext_ok = self
            .bridge
            .as_ref()
            .is_some_and(WsBridgeHandle::is_extension_connected);
        let next_snap = AttendeeSessionSnapshot {
            active: true,
            bridge_listening: listening,
            bridge_error: bridge_err,
            extension_connected: ext_ok,
            meeting_id: Some(meeting_id),
            attendee_session_id: Some(attendee_session_id),
            meet_url: Some(canonical_url),
            meet_code: Some(meet_code),
            chrome_profile_dir: Some(req.chrome_profile_dir),
            chrome_profile_name: req.chrome_profile_name,
            chrome_profile_email: req.chrome_profile_email,
            call_state: "launching".to_string(),
            detail_message: Some(if ext_ok {
                "Opened Google Meet in your Chrome profile; waiting for Meet tab...".to_string()
            } else {
                "Opened Google Meet in Chrome. Load the MeetMind Chrome Extension if not installed yet."
                    .to_string()
            }),
            participants: Vec::new(),
            current_speaker: None,
            remote_track_mode: "mixed_wasapi_loopback".to_string(),
            webrtc_ssrc_count: 0,
            mic_muted: true,
            camera_off: true,
            audio_packets_received: 0,
            total_frames_written: 0,
            audio_rms: 0.0,
            elapsed_ms: 0,
        };

        if let Ok(mut sg) = self.snapshot.lock() {
            *sg = next_snap.clone();
        }
        emit_attendee_snapshot(&app_handle, &next_snap);
        Ok(next_snap)
    }

    pub fn leave_or_stop(
        &self,
        app_handle: Option<AppHandle>,
        transcription: &TranscriptionManager,
    ) -> AppResult<AttendeeSessionSnapshot> {
        if let Some(ref bridge) = self.bridge {
            bridge.disarm();
        }

        let taken = self
            .active_run
            .lock()
            .map_err(|_| AppError::Platform("Attendee mutex poisoned".to_string()))?
            .take();

        if let Some(run) = taken {
            let duration_ms = run.clock.offset_ms_from_qpc(SessionClock::now_qpc_ticks());
            if let Some(wasapi) = run.wasapi {
                wasapi.track_a_worker.stop_and_join();
                wasapi.event_worker.stop_and_join();
            } else if let Some(writer) = run.writer {
                let frames = run.frames_written.load(Ordering::SeqCst);
                let _ = writer.stop_and_join();
                let _ = self.db.update_audio_track_stats(
                    &run.track_id,
                    "finalized",
                    Some(duration_ms),
                    frames,
                    duration_ms,
                    0,
                    0,
                    0,
                    None,
                );
            }
            let _ = self.db.update_attendee_state(
                &run.attendee_session_id,
                "disconnected",
                Some("Session stopped by user in MeetMind."),
                &[],
            );
            let ended_at = Utc::now().to_rfc3339();
            let _ = self.db.update_meeting_status(
                &run.meeting_id,
                "completed",
                Some(&ended_at),
                Some(duration_ms),
                None,
            );

            transcription.stop_and_drain();
        }

        let listening = self
            .bridge
            .as_ref()
            .is_some_and(WsBridgeHandle::is_listening);
        let bridge_err = self
            .bridge
            .as_ref()
            .and_then(WsBridgeHandle::last_error);
        let ext_ok = self
            .bridge
            .as_ref()
            .is_some_and(WsBridgeHandle::is_extension_connected);
        let final_snap = AttendeeSessionSnapshot {
            active: false,
            bridge_listening: listening,
            bridge_error: bridge_err,
            extension_connected: ext_ok,
            call_state: "idle".to_string(),
            detail_message: Some("Attendee session finalized and saved to Meeting History.".to_string()),
            ..Default::default()
        };
        if let Ok(mut sg) = self.snapshot.lock() {
            let last_mid = sg.meeting_id.clone();
            *sg = AttendeeSessionSnapshot {
                meeting_id: last_mid,
                ..final_snap.clone()
            };
        }
        let out = self.snapshot();
        emit_attendee_snapshot(&app_handle, &out);
        Ok(out)
    }

    pub fn shutdown(&self) {
        self.shutdown_flag.store(true, Ordering::SeqCst);
        if let Some(ref bridge) = self.bridge {
            bridge.disarm();
            bridge.shutdown();
        }
        if let Ok(mut g) = self.consumer_handle.lock() {
            if let Some(h) = g.take() {
                let _ = h.join();
            }
        }
    }
}

impl Drop for AttendeeManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_event_consumer(
    rx: Receiver<BridgeInboundEvent>,
    db: Arc<Database>,
    active_run: Arc<Mutex<Option<ActiveAttendeeRun>>>,
    snapshot: Arc<Mutex<AttendeeSessionSnapshot>>,
    app_handle_slot: Arc<Mutex<Option<AppHandle>>>,
    shutdown: Arc<AtomicBool>,
) {
    let mut active_resampler: Option<(u32, Mono16kResampler)> = None;
    let mut audio_cursor_frames: u64 = 0;

    while !shutdown.load(Ordering::SeqCst) {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(ev) => match ev {
                BridgeInboundEvent::ExtensionConnected => {
                    if let Ok(mut s) = snapshot.lock() {
                        s.extension_connected = true;
                        let ah = app_handle_slot.lock().ok().and_then(|g| g.clone());
                        emit_attendee_snapshot(&ah, &s);
                    }
                }
                BridgeInboundEvent::ExtensionDisconnected => {
                    if let Ok(mut s) = snapshot.lock() {
                        s.extension_connected = false;
                        let ah = app_handle_slot.lock().ok().and_then(|g| g.clone());
                        emit_attendee_snapshot(&ah, &s);
                    }
                }
                BridgeInboundEvent::MeetState {
                    meeting_id,
                    state,
                    detail,
                    participants,
                    active_speaker,
                    participant_entries,
                    speaker_source,
                    local_mic_unmuted,
                    webrtc_track_ids,
                    webrtc_ssrcs,
                } => {
                    let mut should_emit = false;
                    let mut resolved_speaker = active_speaker
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);

                    let synced_entries: Vec<(String, String, bool, bool)> = if !participant_entries.is_empty() {
                        participant_entries
                            .iter()
                            .filter(|e| !e.name.trim().is_empty())
                            .map(|e| {
                                let k = if e.key.trim().is_empty() {
                                    e.name.trim().to_lowercase()
                                } else {
                                    e.key.trim().to_string()
                                };
                                (k, e.name.trim().to_string(), e.is_self, e.is_muted)
                            })
                            .collect()
                    } else {
                        participants
                            .iter()
                            .filter(|n| !n.trim().is_empty())
                            .map(|n| (n.trim().to_lowercase(), n.trim().to_string(), false, false))
                            .collect()
                    };

                    let sp_is_self = speaker_source.as_deref() == Some("local_mic")
                        || resolved_speaker.as_deref().is_some_and(|sp| {
                            synced_entries
                                .iter()
                                .any(|(_, name, is_self, _)| *is_self && name.eq_ignore_ascii_case(sp))
                                || sp.eq_ignore_ascii_case("you")
                                || sp.eq_ignore_ascii_case("work")
                        });
                    if sp_is_self && !local_mic_unmuted {
                        resolved_speaker = None;
                    }
                    // Also ignore synthetic/unknown source when mic wasn't corroborated by DOM
                    if speaker_source.as_deref() == Some("local_mic") {
                        resolved_speaker = None;
                    }

                    let mut track_mode_label = "mixed_wasapi_loopback".to_string();
                    if let Ok(run_g) = active_run.lock() {
                        if let Some(ref run) = *run_g {
                            if run.meeting_id == meeting_id {
                                track_mode_label = if run.writer.is_some() {
                                    "webrtc_track_processor".to_string()
                                } else {
                                    "mixed_wasapi_loopback".to_string()
                                };
                                let _ = db.update_attendee_state(
                                    &run.attendee_session_id,
                                    &state,
                                    detail.as_deref(),
                                    &participants,
                                );
                                if state == "joined" {
                                    let off_ms = run
                                        .clock
                                        .offset_ms_from_qpc(SessionClock::now_qpc_ticks());
                                    if !synced_entries.is_empty() {
                                        let _ = db.sync_meeting_participants(
                                            &run.meeting_id,
                                            off_ms,
                                            &synced_entries,
                                            &webrtc_track_ids,
                                            &webrtc_ssrcs,
                                        );
                                    }
                                    if let Some(ref sp_name) = resolved_speaker {
                                        let _ = db.record_speaker_activity_with_meta(
                                            &run.meeting_id,
                                            sp_name,
                                            if sp_is_self { "local_mic" } else { "remote_system" },
                                            off_ms,
                                            speaker_source.as_deref(),
                                            sp_is_self,
                                        );
                                    } else {
                                        let _ = db.close_open_speaker_span(
                                            &run.meeting_id,
                                            off_ms,
                                        );
                                    }
                                }
                                should_emit = true;
                            }
                        }
                    }
                    if should_emit {
                        if let Ok(mut s) = snapshot.lock() {
                            s.call_state = state;
                            if detail.is_some() {
                                s.detail_message = detail;
                            }
                            s.participants = participants;
                            s.current_speaker = resolved_speaker;
                            s.remote_track_mode = track_mode_label;
                            s.webrtc_ssrc_count = webrtc_ssrcs.len();
                            s.mic_muted = !local_mic_unmuted;
                            let ah = app_handle_slot.lock().ok().and_then(|g| g.clone());
                            emit_attendee_snapshot(&ah, &s);
                        }
                    }
                }
                BridgeInboundEvent::PcmAudio {
                    sample_rate,
                    rms,
                    pcm_i16le,
                } => {
                    let converted_i16le = if sample_rate == TARGET_SAMPLE_RATE || sample_rate == 0 {
                        pcm_i16le
                    } else {
                        // Fallback pure-Rust rubato resample if browser AudioContext ignored 16 kHz hint
                        if active_resampler
                            .as_ref()
                            .is_none_or(|(sr, _)| *sr != sample_rate)
                        {
                            active_resampler = Mono16kResampler::new(sample_rate)
                                .ok()
                                .map(|r| (sample_rate, r));
                        }
                        if let Some((_, ref mut resampler)) = active_resampler {
                            let f32_samples: Vec<f32> = pcm_i16le
                                .chunks_exact(2)
                                .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                                .collect();
                            if let Ok(out_16k) = resampler.resample_mono(&f32_samples) {
                                let mut out_bytes = Vec::with_capacity(out_16k.len() * 2);
                                for s in out_16k {
                                    let clamped = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                                    out_bytes.extend_from_slice(&clamped.to_le_bytes());
                                }
                                out_bytes
                            } else {
                                Vec::new()
                            }
                        } else {
                            pcm_i16le
                        }
                    };

                    if converted_i16le.is_empty() {
                        continue;
                    }
                    let frame_count = (converted_i16le.len() / 2) as u64;
                    let mut total_after = 0u64;
                    let mut elapsed_now = 0i64;

                    if let Ok(run_g) = active_run.lock() {
                        if let Some(ref run) = *run_g {
                            if let Some(ref writer) = run.writer {
                                let start_ms = ((audio_cursor_frames * 1_000)
                                    / TARGET_SAMPLE_RATE as u64)
                                    as i64;
                                let end_ms = (((audio_cursor_frames + frame_count) * 1_000)
                                    / TARGET_SAMPLE_RATE as u64)
                                    as i64;
                                let qpc_now = SessionClock::now_qpc_ticks();
                                let _ = writer.try_push(DiskWriterMsg::Frames {
                                    bytes: converted_i16le,
                                    frames: frame_count,
                                    start_offset_ms: start_ms,
                                    end_offset_ms: end_ms,
                                    qpc_start_ticks: qpc_now,
                                    qpc_end_ticks: qpc_now,
                                    device_pos_start: audio_cursor_frames,
                                    device_pos_end: audio_cursor_frames + frame_count,
                                    is_silent_flag: rms < 0.0005,
                                    dropped_frames: 0,
                                    drift_ppm: None,
                                    gap_before_ms: 0,
                                    gap_reason: None,
                                });
                                audio_cursor_frames += frame_count;
                                total_after = run
                                    .frames_written
                                    .fetch_add(frame_count, Ordering::SeqCst)
                                    + frame_count;
                                elapsed_now =
                                    run.clock.offset_ms_from_qpc(SessionClock::now_qpc_ticks());
                            } else {
                                // Native WASAPI loopback handles live audio capture for Chrome sessions.
                                continue;
                            }
                        } else {
                            audio_cursor_frames = 0;
                            continue;
                        }
                    }

                    if let Ok(mut s) = snapshot.lock() {
                        s.audio_packets_received += 1;
                        s.total_frames_written = total_after;
                        s.audio_rms = rms;
                        s.elapsed_ms = elapsed_now;
                        if s.audio_packets_received % 4 == 1 {
                            let ah = app_handle_slot.lock().ok().and_then(|g| g.clone());
                            emit_attendee_snapshot(&ah, &s);
                        }
                    }
                }
            },
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                if let Ok(run_g) = active_run.lock() {
                    if let Some(ref run) = *run_g {
                        if let Some(ref wasapi) = run.wasapi {
                            if let Ok(ts) = wasapi.track_a_snap.lock() {
                                let elapsed_now =
                                    run.clock.offset_ms_from_qpc(SessionClock::now_qpc_ticks());
                                let frames_now = ts.total_frames;
                                let rms_now = ts.level_rms;
                                drop(ts);
                                if let Ok(mut s) = snapshot.lock() {
                                    if frames_now > s.total_frames_written {
                                        s.audio_packets_received += 1;
                                    }
                                    s.total_frames_written = frames_now;
                                    s.audio_rms = rms_now;
                                    s.elapsed_ms = elapsed_now;
                                    let ah = app_handle_slot.lock().ok().and_then(|g| g.clone());
                                    emit_attendee_snapshot(&ah, &s);
                                }
                            }
                        }
                    }
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn emit_attendee_snapshot(app_handle: &Option<AppHandle>, snap: &AttendeeSessionSnapshot) {
    if let Some(app) = app_handle {
        let _ = app.emit("attendee://status", snap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::wav::{WavFormatSpec, WavSampleFormat};
    use crate::database::capture_repo::NewAudioTrackRecord;
    use std::fs;
    use std::sync::atomic::AtomicU64;
    use tungstenite::client::IntoClientRequest;
    use tungstenite::{connect, Message};

    #[test]
    #[ignore = "End-to-end Whisper integration test; run explicitly with --ignored"]
    fn end_to_end_chrome_pcm_to_whisper_transcript() {
        let pcm_path = std::env::var("MEETMIND_TEST_PCM_PATH")
            .expect("Set MEETMIND_TEST_PCM_PATH to a 16kHz i16le PCM capture file");
        let pcm_bytes = fs::read(&pcm_path).expect("read PCM file");
        assert!(pcm_bytes.len() >= 32_000, "PCM input too short");

        let temp_root = std::env::temp_dir().join(format!("mm_e2e_{}", Uuid::new_v4()));
        let storage = StoragePaths::initialize(temp_root.clone()).expect("storage");
        let db = Arc::new(Database::open_at(&storage.db_path).expect("db"));
        let settings = db.get_settings().expect("settings");
        let transcription = TranscriptionManager::new(db.clone(), storage.clone());

        let (in_tx, in_rx) = unbounded();
        let bridge = WsBridgeHandle::start(47892, in_tx).expect("ws bridge");
        let active_run = Arc::new(Mutex::new(None));
        let snapshot = Arc::new(Mutex::new(AttendeeSessionSnapshot::default()));
        let app_handle_slot = Arc::new(Mutex::new(None));
        let shutdown_flag = Arc::new(AtomicBool::new(false));

        let consumer = {
            let db_c = db.clone();
            let active_c = active_run.clone();
            let snap_c = snapshot.clone();
            let app_c = app_handle_slot.clone();
            let stop_c = shutdown_flag.clone();
            thread::spawn(move || {
                run_event_consumer(in_rx, db_c, active_c, snap_c, app_c, stop_c);
            })
        };

        let meeting_id = Uuid::new_v4().to_string();
        let attendee_id = Uuid::new_v4().to_string();
        let track_id = Uuid::new_v4().to_string();
        let clock = SessionClock::start_now();
        let started_at = Utc::now().to_rfc3339();

        db.create_recording_meeting(&NewMeetingRecord {
            id: &meeting_id,
            title: "Attendee E2E Speech Test",
            platform_hint: Some("Google Meet (AI Attendee)"),
            started_at: &started_at,
            qpc_origin: clock.qpc_origin,
            qpc_frequency: clock.qpc_frequency,
            report_language: Some("en"),
            consent_acknowledged: true,
        })
        .expect("meeting");
        db.insert_attendee_session(
            &attendee_id,
            &meeting_id,
            "https://meet.google.com/abc-defg-hij",
            "abc-defg-hij",
            "Default",
            Some("Work"),
            Some("work@example.com"),
        )
        .expect("attendee");
        let track_rel = format!("{}/track_a", meeting_id);
        db.insert_audio_track(&NewAudioTrackRecord {
            id: &track_id,
            meeting_id: &meeting_id,
            track_role: "system_loopback",
            device_id: "chrome-meet-remote",
            device_name: "Chrome WebRTC Test",
            sample_rate: TARGET_SAMPLE_RATE,
            channels: 1,
            sample_format: "i16le",
            file_path: &track_rel,
            started_offset_ms: 0,
        })
        .expect("track");

        let chunk_notify_tx = transcription.start_for_meeting(&meeting_id, &settings, None);
        let chunk_dir = storage.recordings_dir.join(&meeting_id).join("track_a");
        let writer = BoundedDiskWriter::spawn_with_notifier(
            db.clone(),
            meeting_id.clone(),
            track_id.clone(),
            chunk_dir,
            WavFormatSpec {
                sample_format: WavSampleFormat::Pcm16,
                sample_rate: TARGET_SAMPLE_RATE,
                channels: 1,
            },
            0,
            chunk_notify_tx,
        )
        .expect("writer");

        let frames_written = Arc::new(AtomicU64::new(0));
        *active_run.lock().unwrap() = Some(ActiveAttendeeRun {
            meeting_id: meeting_id.clone(),
            attendee_session_id: attendee_id.clone(),
            track_id: track_id.clone(),
            clock,
            writer: Some(writer),
            wasapi: None,
            frames_written: frames_written.clone(),
        });

        let mut req = "ws://127.0.0.1:47892".into_client_request().unwrap();
        req.headers_mut().insert(
            "Origin",
            "chrome-extension://kjaejghemolhnnfmnjjgoeaekhfldoom"
                .parse()
                .unwrap(),
        );
        let (mut client, _) = connect(req).expect("ws connect");
        client
            .send(Message::Text(
                format!(
                    r#"{{"type":"meet_state","meetingId":"{}","state":"joined","detail":"Test call","participants":["Speaker"]}}"#,
                    meeting_id
                )
                .into(),
            ))
            .expect("send state");

        // Stream Chrome-captured 16 kHz PCM in 100 ms packets plus 1.5s silence tail so VAD closes cleanly.
        for chunk in pcm_bytes.chunks(3200) {
            let mut sum_sq = 0.0f64;
            let mut count = 0usize;
            for c in chunk.chunks_exact(2) {
                let s = i16::from_le_bytes([c[0], c[1]]) as f64 / 32768.0;
                sum_sq += s * s;
                count += 1;
            }
            let rms = if count > 0 {
                (sum_sq / count as f64).sqrt() as f32
            } else {
                0.0
            };
            let mut frame = Vec::with_capacity(8 + chunk.len());
            frame.extend_from_slice(&16000u32.to_le_bytes());
            frame.extend_from_slice(&rms.to_le_bytes());
            frame.extend_from_slice(chunk);
            client.send(Message::Binary(frame.into())).expect("send pcm");
        }
        for _ in 0..15 {
            let mut frame = Vec::with_capacity(8 + 3200);
            frame.extend_from_slice(&16000u32.to_le_bytes());
            frame.extend_from_slice(&0.0f32.to_le_bytes());
            frame.extend_from_slice(&vec![0u8; 3200]);
            client
                .send(Message::Binary(frame.into()))
                .expect("send tail silence");
        }
        thread::sleep(Duration::from_millis(500));

        let _ = client.close(None);
        bridge.shutdown();
        shutdown_flag.store(true, Ordering::SeqCst);
        let _ = consumer.join();

        let taken = active_run.lock().unwrap().take().unwrap();
        if let Some(w) = taken.writer {
            let _ = w.stop_and_join();
        }
        let trans_snap = transcription.stop_and_drain();
        let segments = db
            .list_transcript_segments_for_meeting(&meeting_id)
            .expect("segments");

        println!(
            "TRANSCRIBE_SNAP: state={} processed_chunks={} err={:?}",
            trans_snap.state, trans_snap.processed_chunks, trans_snap.last_error
        );
        for seg in &segments {
            println!("SEG [{}-{}ms] lang={:?} text={:?}", seg.start_offset_ms, seg.end_offset_ms, seg.detected_language, seg.text);
        }
        let _ = fs::remove_dir_all(&temp_root);
        assert!(!segments.is_empty(), "Expected non-empty Whisper transcript segments");
    }
}
