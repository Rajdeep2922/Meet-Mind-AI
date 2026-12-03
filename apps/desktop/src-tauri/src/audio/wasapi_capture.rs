use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use crossbeam_channel::{bounded, Sender};
use serde::Serialize;

use crate::audio::clock::SessionClock;
use crate::audio::event_worker::TimelineEventHandle;
use crate::audio::notifier::DeviceWatchEvent;
use crate::database::Database;
use crate::error::{AppError, AppResult};
use crate::transcription::ChunkReadySignal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackRole {
    SystemLoopback,
    Microphone,
}

impl TrackRole {
    pub fn db_str(self) -> &'static str {
        match self {
            TrackRole::SystemLoopback => "system_loopback",
            TrackRole::Microphone => "microphone",
        }
    }

    pub fn subdir(self) -> &'static str {
        match self {
            TrackRole::SystemLoopback => "track_a",
            TrackRole::Microphone => "track_b",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackLiveSnapshot {
    pub enabled: bool,
    pub track_role: String,
    pub status: String,
    pub device_id: Option<String>,
    pub device_name: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: String,
    pub is_bluetooth_hfp: bool,
    pub level_rms: f32,
    pub level_peak: f32,
    pub level_db: f32,
    pub total_frames: u64,
    pub active_frames: u64,
    pub silent_frames: u64,
    pub dropped_packets: u64,
    pub buffer_overruns: u64,
    pub reconnections: u32,
    pub format_changes: u32,
    pub estimated_drift_ppm: Option<f64>,
    pub drift_ms: f64,
    pub warning: Option<String>,
    pub last_error: Option<String>,
}

impl TrackLiveSnapshot {
    pub fn disabled(role: TrackRole) -> Self {
        Self {
            enabled: false,
            track_role: role.db_str().to_string(),
            status: "disabled".to_string(),
            device_id: None,
            device_name: "Disabled".to_string(),
            sample_rate: 0,
            channels: 0,
            sample_format: String::new(),
            is_bluetooth_hfp: false,
            level_rms: 0.0,
            level_peak: 0.0,
            level_db: -96.0,
            total_frames: 0,
            active_frames: 0,
            silent_frames: 0,
            dropped_packets: 0,
            buffer_overruns: 0,
            reconnections: 0,
            format_changes: 0,
            estimated_drift_ppm: None,
            drift_ms: 0.0,
            warning: None,
            last_error: None,
        }
    }
}

pub enum TrackControlMsg {
    Pause,
    Resume,
    Stop,
    Watch(DeviceWatchEvent),
}

pub struct TrackWorkerConfig {
    pub db: Arc<Database>,
    pub events: TimelineEventHandle,
    pub meeting_id: String,
    pub track_dir: PathBuf,
    pub role: TrackRole,
    pub pinned_device_id: Option<String>,
    pub clock: SessionClock,
    pub snapshot: Arc<Mutex<TrackLiveSnapshot>>,
    pub chunk_notify_tx: Option<Sender<ChunkReadySignal>>,
}

pub struct TrackCaptureWorker {
    control_tx: Sender<TrackControlMsg>,
    handle: Option<JoinHandle<()>>,
}

impl TrackCaptureWorker {
    pub fn spawn(cfg: TrackWorkerConfig) -> AppResult<Self> {
        let (control_tx, control_rx) = bounded::<TrackControlMsg>(64);
        let role_name = cfg.role.subdir();
        let handle = thread::Builder::new()
            .name(format!("meetmind-wasapi-{}", role_name))
            .spawn(move || {
                #[cfg(windows)]
                win::run_wasapi_track_loop(cfg, control_rx);
                #[cfg(not(windows))]
                let _ = (cfg, control_rx);
            })
            .map_err(|e| AppError::Platform(format!("Failed to spawn capture thread: {}", e)))?;

        Ok(Self {
            control_tx,
            handle: Some(handle),
        })
    }

    pub fn sender(&self) -> Sender<TrackControlMsg> {
        self.control_tx.clone()
    }

    pub fn send_control(&self, msg: TrackControlMsg) {
        let _ = self.control_tx.try_send(msg);
    }

    pub fn stop_and_join(mut self) {
        let _ = self.control_tx.send(TrackControlMsg::Stop);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::ptr::addr_of;
    use std::time::{Duration, Instant};

    use crossbeam_channel::Receiver;
    use uuid::Uuid;
    use windows::core::{GUID, PCWSTR, PWSTR};
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Foundation::{
        CloseHandle, HANDLE, RPC_E_CHANGED_MODE, S_FALSE, S_OK, WAIT_OBJECT_0,
    };
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IAudioClock, IMMDevice,
        IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY,
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
        WAVEFORMATEXTENSIBLE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED, STGM_READ,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    use crate::audio::clock::{DriftTracker, SessionClock};
    use crate::audio::notifier::DeviceWatchEvent;
    use crate::audio::ring_writer::{BoundedDiskWriter, DiskWriterMsg};
    use crate::audio::wav::{WavFormatSpec, WavSampleFormat};
    use crate::database::capture_repo::NewAudioTrackRecord;

    use super::{TrackControlMsg, TrackRole, TrackWorkerConfig};

    const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
        GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct EventGuard(HANDLE);
    impl Drop for EventGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    #[derive(Clone)]
    enum InputConvertMode {
        DirectFloat32,
        DirectPcm16,
        Pcm24ToFloat32,
        Pcm32ToFloat32,
    }

    struct CoalescedGap {
        qpc_ticks: i64,
        start_offset_ms: i64,
        end_offset_ms: i64,
        starting_frame_pos: u64,
        missing_frames: u64,
    }

    struct ActiveEndpointStream {
        track_id: String,
        device_id: String,
        device_name: String,
        is_bluetooth_hfp: bool,
        spec: WavFormatSpec,
        convert_mode: InputConvertMode,
        raw_block_align: u16,
        audio_client: IAudioClient,
        capture_client: IAudioCaptureClient,
        _audio_clock: Option<IAudioClock>,
        event_handle: Option<EventGuard>,
        writer: BoundedDiskWriter,
        drift: DriftTracker,
        total_frames: u64,
        active_frames: u64,
        silent_frames: u64,
        dropped_packets: u64,
        buffer_overruns: u64,
        in_idle: bool,
        idle_start_offset_ms: i64,
        idle_start_qpc: i64,
        idle_last_device_pos: u64,
        idle_last_packet_instant: Instant,
        silent_run: Option<CoalescedGap>,
        overrun_run: Option<CoalescedGap>,
        pending_chunk_gap: Option<(i64, String)>,
        started: bool,
    }

    fn flush_overrun_run(st: &mut ActiveEndpointStream, cfg: &TrackWorkerConfig) {
        if let Some(gap) = st.overrun_run.take() {
            let missing_ms = st.spec.duration_ms_for_frames(gap.missing_frames);
            let details = format!(
                "{{\"reason\":\"bounded_queue_full\",\"startingFramePos\":{},\"missingFrames\":{},\"missingDurationMs\":{},\"sampleRate\":{}}}",
                gap.starting_frame_pos, gap.missing_frames, missing_ms, st.spec.sample_rate
            );
            cfg.events.record_event(
                &cfg.meeting_id,
                Some(&st.track_id),
                cfg.role.db_str(),
                "buffer_overrun",
                gap.start_offset_ms,
                Some(gap.end_offset_ms),
                gap.qpc_ticks,
                Some(&st.device_id),
                Some(&details),
            );
            cfg.events.record_gap(
                &cfg.meeting_id,
                &st.track_id,
                cfg.role.db_str(),
                "missing_audio",
                "bounded_queue_full",
                gap.qpc_ticks,
                gap.start_offset_ms,
                gap.end_offset_ms,
                gap.starting_frame_pos,
                gap.missing_frames,
                missing_ms,
                st.spec.sample_rate,
            );
            // Roll chunk so pre-overrun and post-overrun audio never live in one continuous file
            st.writer.try_roll_chunk();
            st.pending_chunk_gap = Some((missing_ms, "buffer_overrun".to_string()));
        }
    }

    fn flush_silent_run(st: &mut ActiveEndpointStream, cfg: &TrackWorkerConfig) {
        if let Some(gap) = st.silent_run.take() {
            let dur_ms = st.spec.duration_ms_for_frames(gap.missing_frames);
            cfg.events.record_event(
                &cfg.meeting_id,
                Some(&st.track_id),
                cfg.role.db_str(),
                "wasapi_silent_flag",
                gap.start_offset_ms,
                Some(gap.end_offset_ms),
                gap.qpc_ticks,
                Some(&st.device_id),
                Some(&format!("{{\"silentFrames\":{}}}", gap.missing_frames)),
            );
            cfg.events.record_gap(
                &cfg.meeting_id,
                &st.track_id,
                cfg.role.db_str(),
                "genuine_silence",
                "wasapi_silent_flag",
                gap.qpc_ticks,
                gap.start_offset_ms,
                gap.end_offset_ms,
                gap.starting_frame_pos,
                gap.missing_frames,
                dur_ms,
                st.spec.sample_rate,
            );
        }
    }

    fn close_stream_cleanly(
        mut stream: ActiveEndpointStream,
        cfg: &TrackWorkerConfig,
        final_status: &str,
    ) {
        flush_overrun_run(&mut stream, cfg);
        flush_silent_run(&mut stream, cfg);

        let ActiveEndpointStream {
            track_id,
            device_id,
            spec,
            audio_client,
            writer,
            drift,
            total_frames,
            silent_frames,
            dropped_packets,
            buffer_overruns,
            in_idle,
            idle_start_offset_ms,
            idle_start_qpc,
            idle_last_device_pos,
            started,
            ..
        } = stream;

        if started {
            unsafe {
                let _ = audio_client.Stop();
            }
        }
        let now_qpc = SessionClock::now_qpc_ticks();
        let end_ms = cfg.clock.offset_ms_from_qpc(now_qpc);

        if in_idle {
            let idle_dur = (end_ms - idle_start_offset_ms).max(0);
            cfg.events.record_event(
                &cfg.meeting_id,
                Some(&track_id),
                cfg.role.db_str(),
                "loopback_idle",
                idle_start_offset_ms,
                Some(end_ms),
                idle_start_qpc,
                Some(&device_id),
                None,
            );
            cfg.events.record_gap(
                &cfg.meeting_id,
                &track_id,
                cfg.role.db_str(),
                "genuine_silence",
                "wasapi_loopback_idle",
                idle_start_qpc,
                idle_start_offset_ms,
                end_ms,
                idle_last_device_pos,
                0,
                idle_dur,
                spec.sample_rate,
            );
        }

        writer.stop_and_join();
        let duration_ms = spec.duration_ms_for_frames(total_frames);
        let _ = cfg.db.update_audio_track_stats(
            &track_id,
            final_status,
            Some(end_ms),
            total_frames,
            duration_ms,
            dropped_packets,
            buffer_overruns,
            silent_frames,
            drift.last_drift_ppm(),
        );
    }

    pub fn run_wasapi_track_loop(cfg: TrackWorkerConfig, control_rx: Receiver<TrackControlMsg>) {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let should_uninit = hr == S_OK || hr == S_FALSE;
        if hr != S_OK && hr != S_FALSE && hr != RPC_E_CHANGED_MODE {
            update_snapshot_error(&cfg, "error", format!("COM initialization failed: {:?}", hr));
            return;
        }
        let _com_guard = ComGuard(should_uninit);

        let enumerator: IMMDeviceEnumerator =
            match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
                Ok(e) => e,
                Err(e) => {
                    update_snapshot_error(&cfg, "error", format!("MMDeviceEnumerator failed: {}", e));
                    return;
                }
            };

        let mut paused = false;
        let mut stop_requested = false;
        let mut active: Option<ActiveEndpointStream> = None;
        let mut reconnections: u32 = 0;
        let mut format_changes: u32 = 0;
        let mut last_spec: Option<(u32, u16, bool)> = None;
        let mut next_sequence: i64 = 1;
        let mut last_reconnect_attempt = Instant::now() - Duration::from_secs(5);

        while !stop_requested {
            // Drain control / notification messages first
            while let Ok(msg) = control_rx.try_recv() {
                match msg {
                    TrackControlMsg::Stop => {
                        stop_requested = true;
                        break;
                    }
                    TrackControlMsg::Pause => {
                        if !paused {
                            paused = true;
                            if let Some(st) = active.take() {
                                st.writer.roll_chunk();
                                let now_qpc = SessionClock::now_qpc_ticks();
                                let off_ms = cfg.clock.offset_ms_from_qpc(now_qpc);
                                cfg.events.record_event(
                                    &cfg.meeting_id,
                                    Some(&st.track_id),
                                    cfg.role.db_str(),
                                    "paused",
                                    off_ms,
                                    None,
                                    now_qpc,
                                    Some(&st.device_id),
                                    None,
                                );
                                close_stream_cleanly(st, &cfg, "paused");
                            }
                            if let Ok(mut snap) = cfg.snapshot.lock() {
                                snap.status = "paused".to_string();
                                snap.level_rms = 0.0;
                                snap.level_peak = 0.0;
                                snap.level_db = -96.0;
                            }
                        }
                    }
                    TrackControlMsg::Resume => {
                        if paused {
                            paused = false;
                            let now_qpc = SessionClock::now_qpc_ticks();
                            let off_ms = cfg.clock.offset_ms_from_qpc(now_qpc);
                            cfg.events.record_event(
                                &cfg.meeting_id,
                                None,
                                cfg.role.db_str(),
                                "resumed",
                                off_ms,
                                None,
                                now_qpc,
                                None,
                                None,
                            );
                            last_reconnect_attempt = Instant::now() - Duration::from_secs(5);
                        }
                    }
                    TrackControlMsg::Watch(evt) => match evt {
                        DeviceWatchEvent::DeviceStateChanged {
                            device_id,
                            is_active,
                        } => {
                            if let Some(st) = active.as_ref() {
                                if !is_active && st.device_id == device_id {
                                    let st = active.take().unwrap();
                                    record_disconnect(&cfg, &st, "Endpoint became inactive or unplugged");
                                    close_stream_cleanly(st, &cfg, "disconnected");
                                    reconnections += 1;
                                }
                            } else if is_active {
                                last_reconnect_attempt = Instant::now() - Duration::from_secs(5);
                            }
                        }
                        DeviceWatchEvent::DefaultDeviceChanged {
                            is_output,
                            new_device_id,
                        } => {
                            let matches_role = matches!(
                                (cfg.role, is_output),
                                (TrackRole::SystemLoopback, true) | (TrackRole::Microphone, false)
                            );
                            if matches_role && cfg.pinned_device_id.is_none() {
                                let should_switch = match (&active, &new_device_id) {
                                    (Some(st), Some(new_id)) => st.device_id != *new_id,
                                    (Some(_), None) => true,
                                    (None, _) => true,
                                };
                                if should_switch {
                                    if let Some(st) = active.take() {
                                        let now_qpc = SessionClock::now_qpc_ticks();
                                        let off_ms = cfg.clock.offset_ms_from_qpc(now_qpc);
                                        cfg.events.record_event(
                                            &cfg.meeting_id,
                                            Some(&st.track_id),
                                            cfg.role.db_str(),
                                            "default_device_changed",
                                            off_ms,
                                            None,
                                            now_qpc,
                                            new_device_id.as_deref(),
                                            None,
                                        );
                                        close_stream_cleanly(st, &cfg, "finalized");
                                        reconnections += 1;
                                    }
                                    last_reconnect_attempt = Instant::now() - Duration::from_secs(5);
                                }
                            }
                        }
                        DeviceWatchEvent::PropertyChanged { device_id } => {
                            if let Some(st) = active.as_ref() {
                                if st.device_id == device_id {
                                    if let Ok((new_spec, _, _, new_hfp)) =
                                        inspect_endpoint_format(&enumerator, &device_id)
                                    {
                                        if new_spec != st.spec || new_hfp != st.is_bluetooth_hfp {
                                            let st = active.take().unwrap();
                                            format_changes += 1;
                                            let now_qpc = SessionClock::now_qpc_ticks();
                                            let off_ms = cfg.clock.offset_ms_from_qpc(now_qpc);
                                            let evt_type = if new_hfp != st.is_bluetooth_hfp {
                                                "bluetooth_profile_change"
                                            } else {
                                                "format_changed"
                                            };
                                            cfg.events.record_event(
                                                &cfg.meeting_id,
                                                Some(&st.track_id),
                                                cfg.role.db_str(),
                                                evt_type,
                                                off_ms,
                                                None,
                                                now_qpc,
                                                Some(&st.device_id),
                                                Some(&format!(
                                                    "{{\"oldRate\":{},\"newRate\":{},\"oldCh\":{},\"newCh\":{}}}",
                                                    st.spec.sample_rate,
                                                    new_spec.sample_rate,
                                                    st.spec.channels,
                                                    new_spec.channels
                                                )),
                                            );
                                            close_stream_cleanly(st, &cfg, "finalized");
                                            last_reconnect_attempt = Instant::now() - Duration::from_secs(5);
                                        }
                                    }
                                }
                            }
                        }
                    },
                }
            }

            if stop_requested {
                break;
            }

            if paused {
                std::thread::sleep(Duration::from_millis(40));
                continue;
            }

            // Acquire/reconnect stream if none active
            if active.is_none() {
                if last_reconnect_attempt.elapsed() < Duration::from_millis(450) {
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }
                last_reconnect_attempt = Instant::now();

                match open_active_stream(&enumerator, &cfg, next_sequence) {
                    Ok(st) => {
                        next_sequence += 10_000; // Clean spacing across reconnects
                        let cur_tuple = (
                            st.spec.sample_rate,
                            st.spec.channels,
                            st.is_bluetooth_hfp,
                        );
                        if let Some(prev) = last_spec {
                            if prev != cur_tuple {
                                format_changes += 1;
                            }
                        }
                        last_spec = Some(cur_tuple);

                        let now_qpc = SessionClock::now_qpc_ticks();
                        let off_ms = cfg.clock.offset_ms_from_qpc(now_qpc);
                        let event_name = if reconnections > 0 {
                            "device_reconnected"
                        } else {
                            "started"
                        };
                        cfg.events.record_event(
                            &cfg.meeting_id,
                            Some(&st.track_id),
                            cfg.role.db_str(),
                            event_name,
                            off_ms,
                            None,
                            now_qpc,
                            Some(&st.device_id),
                            None,
                        );

                        if let Ok(mut snap) = cfg.snapshot.lock() {
                            snap.status = "active".to_string();
                            snap.device_id = Some(st.device_id.clone());
                            snap.device_name = st.device_name.clone();
                            snap.sample_rate = st.spec.sample_rate;
                            snap.channels = st.spec.channels;
                            snap.sample_format = st.spec.sample_format.as_str().to_string();
                            snap.is_bluetooth_hfp = st.is_bluetooth_hfp;
                            snap.reconnections = reconnections;
                            snap.format_changes = format_changes;
                            snap.last_error = None;
                            snap.warning = if st.is_bluetooth_hfp {
                                Some("Bluetooth Hands-Free (HFP) active: narrowband mono capture.".to_string())
                            } else {
                                None
                            };
                        }
                        active = Some(st);
                    }
                    Err(err_msg) => {
                        update_snapshot_error(&cfg, "reconnecting", err_msg);
                        continue;
                    }
                }
            }

            // Capture loop step on active stream
            if let Some(st) = active.as_mut() {
                if let Some(ev) = st.event_handle.as_ref() {
                    let wait_res = unsafe { WaitForSingleObject(ev.0, 40) };
                    if wait_res != WAIT_OBJECT_0 {
                        // Timeout or spurious wake: still drain any queued packets
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(10));
                }

                match drain_packets(st, &cfg) {
                    Ok(()) => {}
                    Err(e) => {
                        let broken = active.take().unwrap();
                        record_disconnect(&cfg, &broken, &e);
                        close_stream_cleanly(broken, &cfg, "disconnected");
                        reconnections += 1;
                    }
                }
            }
        }

        if let Some(st) = active.take() {
            let now_qpc = SessionClock::now_qpc_ticks();
            let off_ms = cfg.clock.offset_ms_from_qpc(now_qpc);
            cfg.events.record_event(
                &cfg.meeting_id,
                Some(&st.track_id),
                cfg.role.db_str(),
                "stopped",
                off_ms,
                None,
                now_qpc,
                Some(&st.device_id),
                None,
            );
            close_stream_cleanly(st, &cfg, "finalized");
        }

        if let Ok(mut snap) = cfg.snapshot.lock() {
            snap.status = "stopped".to_string();
            snap.level_rms = 0.0;
            snap.level_peak = 0.0;
            snap.level_db = -96.0;
        }
    }

    fn record_disconnect(cfg: &TrackWorkerConfig, st: &ActiveEndpointStream, reason: &str) {
        let now_qpc = SessionClock::now_qpc_ticks();
        let off_ms = cfg.clock.offset_ms_from_qpc(now_qpc);
        cfg.events.record_event(
            &cfg.meeting_id,
            Some(&st.track_id),
            cfg.role.db_str(),
            "device_disconnected",
            off_ms,
            None,
            now_qpc,
            Some(&st.device_id),
            Some(&format!("{{\"reason\":{}}}", serde_json::json!(reason))),
        );
        cfg.events.record_gap(
            &cfg.meeting_id,
            &st.track_id,
            cfg.role.db_str(),
            "device_disconnected",
            reason,
            now_qpc,
            off_ms,
            off_ms,
            st.total_frames,
            0,
            0,
            st.spec.sample_rate,
        );
        update_snapshot_error(cfg, "disconnected", reason.to_string());
    }

    fn update_snapshot_error(cfg: &TrackWorkerConfig, status: &str, msg: String) {
        if let Ok(mut snap) = cfg.snapshot.lock() {
            snap.status = status.to_string();
            snap.level_rms = 0.0;
            snap.level_peak = 0.0;
            snap.level_db = -96.0;
            snap.warning = Some(msg.clone());
            snap.last_error = Some(msg);
        }
    }

    fn open_active_stream(
        enumerator: &IMMDeviceEnumerator,
        cfg: &TrackWorkerConfig,
        initial_sequence: i64,
    ) -> Result<ActiveEndpointStream, String> {
        let flow = match cfg.role {
            TrackRole::SystemLoopback => eRender,
            TrackRole::Microphone => eCapture,
        };

        let device: IMMDevice = if let Some(pinned) = cfg.pinned_device_id.as_deref() {
            let wide: Vec<u16> = pinned.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe { enumerator.GetDevice(PCWSTR(wide.as_ptr())) }
                .map_err(|e| format!("Selected audio device unavailable ({})", e))?
        } else {
            unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }
                .map_err(|e| format!("No default audio device available ({})", e))?
        };

        let device_id = read_device_id(&device).ok_or("Failed to read audio endpoint ID")?;
        let device_name = read_friendly_name(&device);

        let audio_client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
            .map_err(|e| format!("Failed to activate IAudioClient: {}", e))?;

        let (spec, convert_mode, raw_block_align, is_bluetooth_hfp) =
            parse_mix_format(&audio_client, &device_name)?;

        let mut flags = match cfg.role {
            TrackRole::SystemLoopback => AUDCLNT_STREAMFLAGS_LOOPBACK,
            TrackRole::Microphone => AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        };

        // 200 ms shared-mode ring buffer in 100-ns units
        let buffer_duration_100ns: i64 = 2_000_000;
        let fmt_ptr: *mut WAVEFORMATEX = unsafe { audio_client.GetMixFormat() }
            .map_err(|e| format!("GetMixFormat failed: {}", e))?;

        let init_res = unsafe {
            audio_client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                buffer_duration_100ns,
                0,
                fmt_ptr,
                None,
            )
        };
        unsafe { CoTaskMemFree(Some(fmt_ptr as *const c_void)) };

        // Fallback for drivers rejecting EVENTCALLBACK on capture
        let mut event_handle = None;
        if let Err(err) = init_res {
            if cfg.role == TrackRole::Microphone {
                flags = 0;
                let fmt_ptr2 = unsafe { audio_client.GetMixFormat() }
                    .map_err(|e| format!("GetMixFormat retry failed: {}", e))?;
                let retry = unsafe {
                    audio_client.Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        flags,
                        buffer_duration_100ns,
                        0,
                        fmt_ptr2,
                        None,
                    )
                };
                unsafe { CoTaskMemFree(Some(fmt_ptr2 as *const c_void)) };
                retry.map_err(|e| format!("IAudioClient::Initialize failed: {}", e))?;
            } else {
                return Err(format!("IAudioClient::Initialize (loopback) failed: {}", err));
            }
        } else if cfg.role == TrackRole::Microphone {
            let h = unsafe { CreateEventW(None, false, false, None) }
                .map_err(|e| format!("CreateEventW failed: {}", e))?;
            unsafe { audio_client.SetEventHandle(h) }
                .map_err(|e| format!("SetEventHandle failed: {}", e))?;
            event_handle = Some(EventGuard(h));
        }

        let capture_client: IAudioCaptureClient = unsafe { audio_client.GetService() }
            .map_err(|e| format!("GetService<IAudioCaptureClient> failed: {}", e))?;
        let audio_clock: Option<IAudioClock> = unsafe { audio_client.GetService() }.ok();

        let track_id = Uuid::new_v4().to_string();
        let now_qpc = SessionClock::now_qpc_ticks();
        let started_offset_ms = cfg.clock.offset_ms_from_qpc(now_qpc);
        let dir_str = cfg.track_dir.to_string_lossy().to_string();

        cfg.db
            .insert_audio_track(&NewAudioTrackRecord {
                id: &track_id,
                meeting_id: &cfg.meeting_id,
                track_role: cfg.role.db_str(),
                device_id: &device_id,
                device_name: &device_name,
                sample_rate: spec.sample_rate,
                channels: spec.channels,
                sample_format: spec.sample_format.as_str(),
                file_path: &dir_str,
                started_offset_ms,
            })
            .map_err(|e| format!("Database insert_audio_track failed: {}", e))?;

        let writer = BoundedDiskWriter::spawn_with_notifier(
            cfg.db.clone(),
            cfg.meeting_id.clone(),
            track_id.clone(),
            cfg.track_dir.clone(),
            spec,
            initial_sequence,
            cfg.chunk_notify_tx.clone(),
        )
        .map_err(|e| format!("Disk writer spawn failed: {}", e))?;

        unsafe { audio_client.Start() }
            .map_err(|e| format!("IAudioClient::Start failed: {}", e))?;

        Ok(ActiveEndpointStream {
            track_id,
            device_id,
            device_name,
            is_bluetooth_hfp,
            spec,
            convert_mode,
            raw_block_align,
            audio_client,
            capture_client,
            _audio_clock: audio_clock,
            event_handle,
            writer,
            drift: DriftTracker::new(spec.sample_rate),
            total_frames: 0,
            active_frames: 0,
            silent_frames: 0,
            dropped_packets: 0,
            buffer_overruns: 0,
            in_idle: false,
            idle_start_offset_ms: 0,
            idle_start_qpc: 0,
            idle_last_device_pos: 0,
            idle_last_packet_instant: Instant::now(),
            silent_run: None,
            overrun_run: None,
            pending_chunk_gap: None,
            started: true,
        })
    }

    fn drain_packets(
        st: &mut ActiveEndpointStream,
        cfg: &TrackWorkerConfig,
    ) -> Result<(), String> {
        let mut had_any_packet = false;

        loop {
            let packet_frames = match unsafe { st.capture_client.GetNextPacketSize() } {
                Ok(n) => n,
                Err(e) => {
                    if e.code() == AUDCLNT_E_DEVICE_INVALIDATED {
                        return Err("Audio device disconnected (AUDCLNT_E_DEVICE_INVALIDATED)".to_string());
                    }
                    return Err(format!("GetNextPacketSize failed: {}", e));
                }
            };

            if packet_frames == 0 {
                break;
            }
            had_any_packet = true;

            if st.in_idle {
                st.in_idle = false;
                let now_qpc = SessionClock::now_qpc_ticks();
                let end_idle_ms = cfg.clock.offset_ms_from_qpc(now_qpc);
                let idle_dur_ms = (end_idle_ms - st.idle_start_offset_ms).max(0);
                cfg.events.record_event(
                    &cfg.meeting_id,
                    Some(&st.track_id),
                    cfg.role.db_str(),
                    "loopback_idle",
                    st.idle_start_offset_ms,
                    Some(end_idle_ms),
                    st.idle_start_qpc,
                    Some(&st.device_id),
                    None,
                );
                cfg.events.record_gap(
                    &cfg.meeting_id,
                    &st.track_id,
                    cfg.role.db_str(),
                    "genuine_silence",
                    "wasapi_loopback_idle",
                    st.idle_start_qpc,
                    st.idle_start_offset_ms,
                    end_idle_ms,
                    st.idle_last_device_pos,
                    0,
                    idle_dur_ms,
                    st.spec.sample_rate,
                );
                st.pending_chunk_gap = Some((idle_dur_ms, "loopback_idle".to_string()));
            }
            st.idle_last_packet_instant = Instant::now();

            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut frames_read: u32 = 0;
            let mut flags: u32 = 0;
            let mut device_pos: u64 = 0;
            let mut qpc_100ns: u64 = 0;

            if let Err(e) = unsafe {
                st.capture_client.GetBuffer(
                    &mut data_ptr,
                    &mut frames_read,
                    &mut flags,
                    Some(&mut device_pos),
                    Some(&mut qpc_100ns),
                )
            } {
                if e.code() == AUDCLNT_E_DEVICE_INVALIDATED {
                    return Err("Audio device invalidated during GetBuffer".to_string());
                }
                return Err(format!("GetBuffer failed: {}", e));
            }

            let is_silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
            let is_discontinuity =
                (flags & (AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32)) != 0;

            let now_qpc = SessionClock::now_qpc_ticks();
            let start_offset_ms = if qpc_100ns > 0 {
                cfg.clock.offset_ms_from_wasapi_100ns(qpc_100ns)
            } else {
                cfg.clock.offset_ms_from_qpc(now_qpc)
            };
            let frames_u64 = frames_read as u64;
            let pkt_dur_ms = st.spec.duration_ms_for_frames(frames_u64);
            let end_offset_ms = start_offset_ms + pkt_dur_ms;

            let drift_ppm = st.drift.observe(device_pos, qpc_100ns, is_discontinuity);

            // Windows WASAPI commonly flags DATA_DISCONTINUITY on the initial packet (total_frames == 0).
            if is_discontinuity && st.total_frames > 0 {
                st.dropped_packets += 1;
                flush_overrun_run(st, cfg);
                st.writer.try_roll_chunk();
                cfg.events.record_event(
                    &cfg.meeting_id,
                    Some(&st.track_id),
                    cfg.role.db_str(),
                    "discontinuity",
                    start_offset_ms,
                    Some(end_offset_ms),
                    now_qpc,
                    Some(&st.device_id),
                    Some(&format!("{{\"startingFramePos\":{}}}", device_pos)),
                );
                cfg.events.record_gap(
                    &cfg.meeting_id,
                    &st.track_id,
                    cfg.role.db_str(),
                    "missing_audio",
                    "wasapi_data_discontinuity",
                    now_qpc,
                    start_offset_ms,
                    end_offset_ms,
                    device_pos,
                    0,
                    0,
                    st.spec.sample_rate,
                );
                st.pending_chunk_gap = Some((0, "discontinuity".to_string()));
            }

            let out_bytes_len = (frames_read as usize) * (st.spec.block_align() as usize);
            let mut out_bytes = st.writer.acquire_buffer(out_bytes_len);
            let (rms, peak) = if is_silent || data_ptr.is_null() {
                out_bytes.resize(out_bytes_len, 0u8);
                (0.0f32, 0.0f32)
            } else {
                let raw_len = (frames_read as usize) * (st.raw_block_align as usize);
                let raw_slice = unsafe { std::slice::from_raw_parts(data_ptr, raw_len) };
                convert_and_meter_into(raw_slice, &st.convert_mode, &mut out_bytes)
            };

            unsafe {
                let _ = st.capture_client.ReleaseBuffer(frames_read);
            }

            st.total_frames += frames_u64;
            st.idle_last_device_pos = device_pos + frames_u64;
            if is_silent {
                st.silent_frames += frames_u64;
                if let Some(run) = st.silent_run.as_mut() {
                    run.end_offset_ms = end_offset_ms;
                    run.missing_frames += frames_u64;
                } else {
                    st.silent_run = Some(CoalescedGap {
                        qpc_ticks: now_qpc,
                        start_offset_ms,
                        end_offset_ms,
                        starting_frame_pos: device_pos,
                        missing_frames: frames_u64,
                    });
                }
            } else {
                st.active_frames += frames_u64;
                flush_silent_run(st, cfg);
            }

            // If a prior overrun run finished, emit its coalesced gap record and roll chunk before pushing new audio
            if st.overrun_run.is_some() {
                let pending_gap = st.overrun_run.as_ref().map(|g| {
                    (
                        st.spec.duration_ms_for_frames(g.missing_frames),
                        "buffer_overrun".to_string(),
                    )
                });
                let (gb_ms, gb_reason) = pending_gap.unwrap_or((0, "buffer_overrun".to_string()));

                // First probe if the queue has recovered without losing out_bytes on Full
                // by attempting push of RollChunk first:
                st.writer.try_roll_chunk();
                let push_res = st.writer.try_push(DiskWriterMsg::Frames {
                    bytes: out_bytes,
                    frames: frames_u64,
                    start_offset_ms,
                    end_offset_ms,
                    qpc_start_ticks: now_qpc,
                    qpc_end_ticks: now_qpc,
                    device_pos_start: device_pos,
                    device_pos_end: device_pos + frames_u64,
                    is_silent_flag: is_silent,
                    dropped_frames: 0,
                    drift_ppm,
                    gap_before_ms: gb_ms,
                    gap_reason: Some(gb_reason),
                });
                if push_res.is_ok() {
                    // Queue accepted post-overrun packet; record exact closed gap without losing event!
                    if let Some(gap) = st.overrun_run.take() {
                        let missing_ms = st.spec.duration_ms_for_frames(gap.missing_frames);
                        let details = format!(
                            "{{\"reason\":\"bounded_queue_full\",\"startingFramePos\":{},\"missingFrames\":{},\"missingDurationMs\":{},\"sampleRate\":{}}}",
                            gap.starting_frame_pos, gap.missing_frames, missing_ms, st.spec.sample_rate
                        );
                        cfg.events.record_event(
                            &cfg.meeting_id,
                            Some(&st.track_id),
                            cfg.role.db_str(),
                            "buffer_overrun",
                            gap.start_offset_ms,
                            Some(gap.end_offset_ms),
                            gap.qpc_ticks,
                            Some(&st.device_id),
                            Some(&details),
                        );
                        cfg.events.record_gap(
                            &cfg.meeting_id,
                            &st.track_id,
                            cfg.role.db_str(),
                            "missing_audio",
                            "bounded_queue_full",
                            gap.qpc_ticks,
                            gap.start_offset_ms,
                            gap.end_offset_ms,
                            gap.starting_frame_pos,
                            gap.missing_frames,
                            missing_ms,
                            st.spec.sample_rate,
                        );
                    }
                    st.pending_chunk_gap = None;
                } else {
                    st.buffer_overruns += 1;
                    if let Some(gap) = st.overrun_run.as_mut() {
                        gap.end_offset_ms = end_offset_ms;
                        gap.missing_frames += frames_u64;
                    }
                }
            } else {
                let (gap_before_ms, gap_reason) = st
                    .pending_chunk_gap
                    .take()
                    .map(|(m, r)| (m, Some(r)))
                    .unwrap_or((0, None));

                let push_res = st.writer.try_push(DiskWriterMsg::Frames {
                    bytes: out_bytes,
                    frames: frames_u64,
                    start_offset_ms,
                    end_offset_ms,
                    qpc_start_ticks: now_qpc,
                    qpc_end_ticks: now_qpc,
                    device_pos_start: device_pos,
                    device_pos_end: device_pos + frames_u64,
                    is_silent_flag: is_silent,
                    dropped_frames: 0,
                    drift_ppm,
                    gap_before_ms,
                    gap_reason,
                });

                if push_res.is_err() {
                    st.buffer_overruns += 1;
                    st.overrun_run = Some(CoalescedGap {
                        qpc_ticks: now_qpc,
                        start_offset_ms,
                        end_offset_ms,
                        starting_frame_pos: device_pos,
                        missing_frames: frames_u64,
                    });
                }
            }

            if let Ok(mut snap) = cfg.snapshot.lock() {
                snap.status = "active".to_string();
                snap.level_rms = rms;
                snap.level_peak = peak;
                snap.level_db = if rms > 1e-6 {
                    20.0 * rms.log10()
                } else {
                    -96.0
                };
                snap.total_frames = st.total_frames;
                snap.active_frames = st.active_frames;
                snap.silent_frames = st.silent_frames;
                snap.dropped_packets = st.dropped_packets;
                snap.buffer_overruns = st.buffer_overruns;
                snap.estimated_drift_ppm = drift_ppm;
                snap.drift_ms = st.drift.last_drift_ms();
            }
        }

        // Loopback idle detection (> 500ms with zero WASAPI packets while healthy)
        if !had_any_packet
            && cfg.role == TrackRole::SystemLoopback
            && !st.in_idle
            && st.idle_last_packet_instant.elapsed() >= Duration::from_millis(500)
        {
            st.in_idle = true;
            st.idle_start_qpc = SessionClock::now_qpc_ticks();
            st.idle_start_offset_ms = cfg.clock.offset_ms_from_qpc(st.idle_start_qpc);
            st.writer.try_roll_chunk();
            if let Ok(mut snap) = cfg.snapshot.lock() {
                snap.status = "idle".to_string();
                snap.level_rms = 0.0;
                snap.level_peak = 0.0;
                snap.level_db = -96.0;
            }
        }

        Ok(())
    }

    fn convert_and_meter_into(
        raw: &[u8],
        mode: &InputConvertMode,
        out: &mut Vec<u8>,
    ) -> (f32, f32) {
        let mut sum_sq: f64 = 0.0;
        let mut peak: f32 = 0.0;
        let mut sample_count: usize = 0;

        match mode {
            InputConvertMode::DirectFloat32 => {
                for chunk in raw.chunks_exact(4) {
                    let s = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                    let abs = s.abs();
                    if abs > peak {
                        peak = abs;
                    }
                    sum_sq += (s as f64) * (s as f64);
                    sample_count += 1;
                }
                out.extend_from_slice(raw);
            }
            InputConvertMode::DirectPcm16 => {
                for chunk in raw.chunks_exact(2) {
                    let s = (i16::from_le_bytes([chunk[0], chunk[1]]) as f32) / 32768.0;
                    let abs = s.abs();
                    if abs > peak {
                        peak = abs;
                    }
                    sum_sq += (s as f64) * (s as f64);
                    sample_count += 1;
                }
                out.extend_from_slice(raw);
            }
            InputConvertMode::Pcm24ToFloat32 => {
                out.reserve((raw.len() / 3) * 4);
                for chunk in raw.chunks_exact(3) {
                    let val = ((chunk[2] as i32) << 24 | (chunk[1] as i32) << 16 | (chunk[0] as i32) << 8) >> 8;
                    let s = (val as f32) / 8_388_608.0;
                    out.extend_from_slice(&s.to_le_bytes());
                    let abs = s.abs();
                    if abs > peak {
                        peak = abs;
                    }
                    sum_sq += (s as f64) * (s as f64);
                    sample_count += 1;
                }
            }
            InputConvertMode::Pcm32ToFloat32 => {
                out.reserve(raw.len());
                for chunk in raw.chunks_exact(4) {
                    let val = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                    let s = (val as f32) / 2_147_483_648.0;
                    out.extend_from_slice(&s.to_le_bytes());
                    let abs = s.abs();
                    if abs > peak {
                        peak = abs;
                    }
                    sum_sq += (s as f64) * (s as f64);
                    sample_count += 1;
                }
            }
        }

        let rms = if sample_count > 0 {
            (sum_sq / (sample_count as f64)).sqrt() as f32
        } else {
            0.0
        };
        (rms.min(1.0), peak.min(1.0))
    }

    fn inspect_endpoint_format(
        enumerator: &IMMDeviceEnumerator,
        device_id: &str,
    ) -> Result<(WavFormatSpec, InputConvertMode, u16, bool), String> {
        let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
        let device = unsafe { enumerator.GetDevice(PCWSTR(wide.as_ptr())) }
            .map_err(|e| format!("GetDevice failed: {}", e))?;
        let name = read_friendly_name(&device);
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
            .map_err(|e| format!("Activate failed: {}", e))?;
        parse_mix_format(&client, &name)
    }

    fn parse_mix_format(
        audio_client: &IAudioClient,
        device_name: &str,
    ) -> Result<(WavFormatSpec, InputConvertMode, u16, bool), String> {
        let fmt_ptr: *mut WAVEFORMATEX = unsafe { audio_client.GetMixFormat() }
            .map_err(|e| format!("GetMixFormat failed: {}", e))?;
        if fmt_ptr.is_null() {
            return Err("GetMixFormat returned null".to_string());
        }

        let (format_tag, channels, sample_rate, bits_per_sample, block_align, sub_format) = unsafe {
            let tag = addr_of!((*fmt_ptr).wFormatTag).read_unaligned();
            let ch = addr_of!((*fmt_ptr).nChannels).read_unaligned();
            let sr = addr_of!((*fmt_ptr).nSamplesPerSec).read_unaligned();
            let bps = addr_of!((*fmt_ptr).wBitsPerSample).read_unaligned();
            let ba = addr_of!((*fmt_ptr).nBlockAlign).read_unaligned();
            let sub = if tag == 0xFFFE {
                let ext = fmt_ptr as *const WAVEFORMATEXTENSIBLE;
                Some(addr_of!((*ext).SubFormat).read_unaligned())
            } else {
                None
            };
            CoTaskMemFree(Some(fmt_ptr as *const c_void));
            (tag, ch, sr, bps, ba, sub)
        };

        let (sample_format, convert_mode) = match (format_tag, sub_format, bits_per_sample) {
            (3, _, 32) => (WavSampleFormat::Float32, InputConvertMode::DirectFloat32),
            (1, _, 16) => (WavSampleFormat::Pcm16, InputConvertMode::DirectPcm16),
            (1, _, 24) => (WavSampleFormat::Float32, InputConvertMode::Pcm24ToFloat32),
            (1, _, 32) => (WavSampleFormat::Float32, InputConvertMode::Pcm32ToFloat32),
            (0xFFFE, Some(sub), 32) if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT => {
                (WavSampleFormat::Float32, InputConvertMode::DirectFloat32)
            }
            (0xFFFE, Some(sub), 16) if sub == KSDATAFORMAT_SUBTYPE_PCM => {
                (WavSampleFormat::Pcm16, InputConvertMode::DirectPcm16)
            }
            (0xFFFE, Some(sub), 24) if sub == KSDATAFORMAT_SUBTYPE_PCM => {
                (WavSampleFormat::Float32, InputConvertMode::Pcm24ToFloat32)
            }
            (0xFFFE, Some(sub), 32) if sub == KSDATAFORMAT_SUBTYPE_PCM => {
                (WavSampleFormat::Float32, InputConvertMode::Pcm32ToFloat32)
            }
            _ => {
                return Err(format!(
                    "Unsupported endpoint mix format: tag=0x{:X}, bps={}, sr={}, ch={}",
                    format_tag, bits_per_sample, sample_rate, channels
                ));
            }
        };

        let lower = device_name.to_lowercase();
        let is_bluetooth_hfp = lower.contains("hands-free")
            || lower.contains("ag audio")
            || (sample_rate <= 16_000 && channels == 1);

        Ok((
            WavFormatSpec {
                sample_format,
                sample_rate,
                channels,
            },
            convert_mode,
            block_align,
            is_bluetooth_hfp,
        ))
    }

    fn read_device_id(device: &IMMDevice) -> Option<String> {
        let id_ptr: PWSTR = unsafe { device.GetId() }.ok()?;
        let id_str = unsafe { id_ptr.to_string() }.ok();
        unsafe { CoTaskMemFree(Some(id_ptr.0 as *const c_void)) };
        id_str
    }

    fn read_friendly_name(device: &IMMDevice) -> String {
        let Ok(store) = (unsafe { device.OpenPropertyStore(STGM_READ) }) else {
            return "Unknown Audio Device".to_string();
        };
        let Ok(prop) = (unsafe { store.GetValue(&PKEY_Device_FriendlyName) }) else {
            return "Unknown Audio Device".to_string();
        };
        let text = prop.to_string();
        if text.trim().is_empty() {
            "Unknown Audio Device".to_string()
        } else {
            text
        }
    }
}
