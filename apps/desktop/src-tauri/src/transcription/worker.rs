use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, Receiver, Sender, TrySendError};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::database::transcription_repo::{
    NewTranscriptSegment, PendingChunkForTranscription,
};
use crate::database::{AppSettings, Database};
use crate::error::{AppError, AppResult};
use crate::hardware::{query_live_gpu_usage, query_process_working_set_mb};
use crate::storage::StoragePaths;
use crate::transcription::diarization::{
    SpeakerDiarizer, SpeakerEmbeddingModel, MIN_EMBEDDING_SAMPLES,
    RELIABLE_CENTROID_UPDATE_SAMPLES,
};
use crate::transcription::language::{
    build_whisper_prompt, contains_bengali_script, looks_like_bengali_in_devanagari,
    normalize_language_code, TrackLanguageTracker,
};
use crate::transcription::models::resolve_whisper_cpu_fallback_exe;
use crate::transcription::resampler::{
    read_wav_as_mono_f32, Mono16kResampler, TARGET_SAMPLE_RATE,
};
use crate::transcription::translator::LocalEnglishTranslator;
use crate::transcription::vad::{segment_vad_probabilities, SileroVad, VadConfig, VAD_FRAME_SAMPLES};
use crate::transcription::whisper_sidecar::WhisperSidecar;
use crate::transcription::{ChunkReadySignal, LiveTranscriptionSnapshot};

pub const CHUNK_SIGNAL_QUEUE_CAPACITY: usize = 64;
pub const SPEECH_WINDOW_QUEUE_CAPACITY: usize = 32;
pub const MAX_CARRYOVER_SAMPLES: usize = 8 * TARGET_SAMPLE_RATE as usize; // 8s @ 16kHz (~512 KB)

#[derive(Debug, Clone)]
struct VoicedWindow {
    meeting_id: String,
    transcript_id: String,
    track_id: String,
    track_role: String,
    chunk_id: String,
    start_offset_ms: i64,
    clamp_min_ms: i64,
    clamp_max_ms: i64,
    samples_16k: Vec<f32>,
    vad_mean_prob: f32,
    is_gap_interrupted: bool,
    enqueued_at: Instant,
}

#[derive(Debug, Clone)]
struct TrackCursor {
    end_offset_ms: i64,
}

struct CarryoverTail {
    chunk_id: String,
    start_offset_ms: i64,
    end_offset_ms: i64,
    samples_16k: Vec<f32>,
    frame_probs: Vec<f32>,
    is_gap_interrupted: bool,
}

struct TrackPipelineState {
    resampler: Option<Mono16kResampler>,
    vad: SileroVad,
    last_chunk: Option<TrackCursor>,
    carryover: Option<CarryoverTail>,
}

pub struct ActiveTranscriptionRun {
    stop_requested: Arc<AtomicBool>,
    active_pid: Arc<AtomicU32>,
    snapshot: Arc<Mutex<LiveTranscriptionSnapshot>>,
    scheduler_handle: Option<JoinHandle<()>>,
    inference_handle: Option<JoinHandle<()>>,
}

impl ActiveTranscriptionRun {
    pub fn snapshot(&self) -> LiveTranscriptionSnapshot {
        self.snapshot
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    pub fn stop_and_drain(mut self, flush_carryover_and_wait: bool) -> LiveTranscriptionSnapshot {
        self.stop_requested.store(true, Ordering::SeqCst);
        if flush_carryover_and_wait {
            if let Some(h) = self.scheduler_handle.take() {
                let _ = h.join();
            }
            if let Some(h) = self.inference_handle.take() {
                let _ = h.join();
            }
        } else {
            let pid = self.active_pid.swap(0, Ordering::SeqCst);
            if pid != 0 {
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("taskkill")
                        .args(["/PID", &pid.to_string(), "/T", "/F"])
                        .creation_flags(0x0800_0000)
                        .output();
                }
            }
            if let Some(h) = self.scheduler_handle.take() {
                let _ = h.join();
            }
            if let Some(h) = self.inference_handle.take() {
                let _ = h.join();
            }
        }
        self.snapshot()
    }
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_transcription_pipeline(
    db: Arc<Database>,
    storage: StoragePaths,
    meeting_id: String,
    settings: AppSettings,
    whisper_server_exe: PathBuf,
    whisper_model_path: PathBuf,
    silero_vad_path: PathBuf,
    speaker_embedding_path: Option<PathBuf>,
    signal_rx: Receiver<ChunkReadySignal>,
    app_handle: Option<AppHandle>,
) -> AppResult<ActiveTranscriptionRun> {
    let initial_backend = if whisper_server_exe
        .to_string_lossy()
        .to_lowercase()
        .contains("cuda")
    {
        "cuda"
    } else {
        "cpu"
    };
    let transcript_row = db.ensure_live_transcript(
        &Uuid::new_v4().to_string(),
        &meeting_id,
        &settings.live_whisper_model,
        &settings.language_mode,
        &settings.preferred_languages,
    )?;
    let _ = db.set_transcript_runtime_telemetry(&transcript_row.id, initial_backend, None);

    let initial_snap = LiveTranscriptionSnapshot {
        enabled: true,
        state: "starting".to_string(),
        meeting_id: Some(meeting_id.clone()),
        transcript_id: Some(transcript_row.id.clone()),
        model_name: Some(settings.live_whisper_model.clone()),
        execution_backend: Some(initial_backend.to_string()),
        diarization_active: settings.speaker_diarization_enabled && speaker_embedding_path.is_some(),
        language_mode: settings.language_mode.clone(),
        preferred_languages: settings.preferred_languages.clone(),
        ..Default::default()
    };
    let snapshot = Arc::new(Mutex::new(initial_snap.clone()));
    emit_status(&app_handle, &initial_snap);

    let stop_requested = Arc::new(AtomicBool::new(false));
    let active_pid = Arc::new(AtomicU32::new(0));
    let (window_tx, window_rx) = bounded::<VoicedWindow>(SPEECH_WINDOW_QUEUE_CAPACITY);

    let vad_cfg = VadConfig {
        speech_threshold: settings.vad_threshold,
        release_threshold: (settings.vad_threshold - 0.15).max(0.20),
        min_speech_ms: settings.vad_min_speech_ms,
        min_silence_ms: settings.vad_min_silence_ms,
        ..VadConfig::default()
    };

    let sched_db = db.clone();
    let sched_meeting = meeting_id.clone();
    let sched_transcript = transcript_row.id.clone();
    let sched_stop = stop_requested.clone();
    let sched_snap = snapshot.clone();
    let sched_app = app_handle.clone();
    let sched_vad_path = silero_vad_path.clone();

    let scheduler_handle = thread::Builder::new()
        .name("mm-transcribe-sched".to_string())
        .spawn(move || {
            run_scheduler_loop(
                sched_db,
                sched_meeting,
                sched_transcript,
                sched_vad_path,
                vad_cfg,
                signal_rx,
                window_tx,
                sched_stop,
                sched_snap,
                sched_app,
            );
        })
        .map_err(|e| AppError::Platform(format!("Failed spawning transcription scheduler: {}", e)))?;

    let inf_db = db;
    let inf_snap = snapshot.clone();
    let inf_stop = stop_requested.clone();
    let inf_pid = active_pid.clone();
    let inf_app = app_handle;

    let inference_handle = thread::Builder::new()
        .name("mm-whisper-worker".to_string())
        .spawn(move || {
            run_inference_loop(
                inf_db,
                storage,
                whisper_server_exe,
                whisper_model_path,
                speaker_embedding_path,
                settings,
                window_rx,
                inf_stop,
                inf_pid,
                inf_snap,
                inf_app,
            );
        })
        .map_err(|e| AppError::Platform(format!("Failed spawning Whisper inference thread: {}", e)))?;

    Ok(ActiveTranscriptionRun {
        stop_requested,
        active_pid,
        snapshot,
        scheduler_handle: Some(scheduler_handle),
        inference_handle: Some(inference_handle),
    })
}

#[allow(clippy::too_many_arguments)]
fn run_scheduler_loop(
    db: Arc<Database>,
    meeting_id: String,
    transcript_id: String,
    vad_model_path: PathBuf,
    vad_cfg: VadConfig,
    signal_rx: Receiver<ChunkReadySignal>,
    window_tx: Sender<VoicedWindow>,
    stop_requested: Arc<AtomicBool>,
    snapshot: Arc<Mutex<LiveTranscriptionSnapshot>>,
    app_handle: Option<AppHandle>,
) {
    let mut track_states: HashMap<String, TrackPipelineState> = HashMap::new();

    loop {
        // Wake immediately on finalized chunk signal, or sweep SQLite every 500 ms
        match signal_rx.recv_timeout(Duration::from_millis(500)) {
            Ok(_) => {
                while signal_rx.try_recv().is_ok() {}
            }
            Err(_) => {}
        }

        let pending = match db.list_finalized_chunks_pending_transcription(&meeting_id, 12) {
            Ok(list) => list,
            Err(err) => {
                update_snapshot_error(&snapshot, &app_handle, format!("DB poll failed: {}", err));
                if stop_requested.load(Ordering::SeqCst) {
                    break;
                }
                continue;
            }
        };

        for chunk in pending {
            process_single_chunk(
                &db,
                &transcript_id,
                &vad_model_path,
                &vad_cfg,
                &mut track_states,
                &chunk,
                &window_tx,
                &snapshot,
                &app_handle,
            );
        }

        if stop_requested.load(Ordering::SeqCst) {
            // Do one final sweep for chunks finalized right before stop
            if let Ok(tail_chunks) = db.list_finalized_chunks_pending_transcription(&meeting_id, 64) {
                for chunk in tail_chunks {
                    process_single_chunk(
                        &db,
                        &transcript_id,
                        &vad_model_path,
                        &vad_cfg,
                        &mut track_states,
                        &chunk,
                        &window_tx,
                        &snapshot,
                        &app_handle,
                    );
                }
            }
            flush_all_carryovers(
                &db,
                &meeting_id,
                &transcript_id,
                &mut track_states,
                &window_tx,
                &snapshot,
                &app_handle,
            );
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn process_single_chunk(
    db: &Database,
    transcript_id: &str,
    vad_model_path: &PathBuf,
    vad_cfg: &VadConfig,
    track_states: &mut HashMap<String, TrackPipelineState>,
    chunk: &PendingChunkForTranscription,
    window_tx: &Sender<VoicedWindow>,
    snapshot: &Arc<Mutex<LiveTranscriptionSnapshot>>,
    app_handle: &Option<AppHandle>,
) {
    let job_id = format!("job-live-{}", chunk.chunk_id);
    let _ = db.upsert_live_transcription_job(
        &job_id,
        &chunk.meeting_id,
        &chunk.chunk_id,
        "processing",
        None,
    );

    if !track_states.contains_key(&chunk.track_id) {
        match SileroVad::from_file(vad_model_path) {
            Ok(vad) => {
                track_states.insert(
                    chunk.track_id.clone(),
                    TrackPipelineState {
                        resampler: None,
                        vad,
                        last_chunk: None,
                        carryover: None,
                    },
                );
            }
            Err(err) => {
                let msg = format!("Silero VAD load failure: {}", err);
                let _ = db.set_chunk_processing_status(&chunk.chunk_id, "failed");
                let _ = db.upsert_live_transcription_job(
                    &job_id,
                    &chunk.meeting_id,
                    &chunk.chunk_id,
                    "failed",
                    Some(&msg),
                );
                update_snapshot_error(snapshot, app_handle, msg);
                return;
            }
        }
    }

    let state = track_states.get_mut(&chunk.track_id).expect("inserted above");
    let continuous = are_chunks_continuous(state.last_chunk.as_ref(), chunk, db);

    if !continuous {
        // Flush previous track carryover cleanly BEFORE touching new post-gap chunk
        if let Some(carry) = state.carryover.take() {
            let max_prob = carry.frame_probs.iter().copied().fold(0.0f32, f32::max);
            let mean_prob = if carry.frame_probs.is_empty() {
                0.5
            } else {
                carry.frame_probs.iter().sum::<f32>() / carry.frame_probs.len() as f32
            };
            if max_prob >= vad_cfg.speech_threshold {
                let win = VoicedWindow {
                    meeting_id: chunk.meeting_id.clone(),
                    transcript_id: transcript_id.to_string(),
                    track_id: chunk.track_id.clone(),
                    track_role: chunk.track_role.clone(),
                    chunk_id: carry.chunk_id,
                    start_offset_ms: carry.start_offset_ms,
                    clamp_min_ms: carry.start_offset_ms,
                    clamp_max_ms: carry.end_offset_ms,
                    samples_16k: carry.samples_16k,
                    vad_mean_prob: mean_prob,
                    is_gap_interrupted: true,
                    enqueued_at: Instant::now(),
                };
                let _ = try_enqueue_window(db, None, window_tx, win, snapshot, app_handle);
            }
        }
        state.vad.reset();
        if let Some(res) = state.resampler.as_mut() {
            res.reset();
        }
    }

    let wav_path = PathBuf::from(&chunk.file_path);
    let decoded = match read_wav_as_mono_f32(&wav_path) {
        Ok(d) => d,
        Err(err) => {
            let msg = format!("Chunk WAV read failed: {}", err);
            let _ = db.set_chunk_processing_status(&chunk.chunk_id, "failed");
            let _ = db.upsert_live_transcription_job(
                &job_id,
                &chunk.meeting_id,
                &chunk.chunk_id,
                "failed",
                Some(&msg),
            );
            update_snapshot_error(snapshot, app_handle, msg);
            return;
        }
    };

    if decoded.mono_samples.is_empty() {
        let _ = db.set_chunk_processing_status(&chunk.chunk_id, "skipped_silence");
        let _ = db.upsert_live_transcription_job(
            &job_id,
            &chunk.meeting_id,
            &chunk.chunk_id,
            "completed",
            None,
        );
        state.last_chunk = Some(TrackCursor {
            end_offset_ms: chunk.end_offset_ms,
        });
        increment_processed_chunk(snapshot, window_tx.len(), app_handle);
        return;
    }

    let needs_new_resampler = state
        .resampler
        .as_ref()
        .is_none_or(|r| r.input_rate() != decoded.sample_rate);
    if needs_new_resampler {
        match Mono16kResampler::new(decoded.sample_rate) {
            Ok(r) => state.resampler = Some(r),
            Err(err) => {
                let msg = format!("Resampler init failed: {}", err);
                let _ = db.set_chunk_processing_status(&chunk.chunk_id, "failed");
                let _ = db.upsert_live_transcription_job(
                    &job_id,
                    &chunk.meeting_id,
                    &chunk.chunk_id,
                    "failed",
                    Some(&msg),
                );
                update_snapshot_error(snapshot, app_handle, msg);
                return;
            }
        }
    }

    let mono_16k = match state
        .resampler
        .as_mut()
        .unwrap()
        .resample_mono(&decoded.mono_samples)
    {
        Ok(s) => s,
        Err(err) => {
            let msg = format!("Resample failed: {}", err);
            let _ = db.set_chunk_processing_status(&chunk.chunk_id, "failed");
            let _ = db.upsert_live_transcription_job(
                &job_id,
                &chunk.meeting_id,
                &chunk.chunk_id,
                "failed",
                Some(&msg),
            );
            update_snapshot_error(snapshot, app_handle, msg);
            return;
        }
    };

    let curr_probs = match state.vad.score_samples_16k(&mono_16k) {
        Ok(p) => p,
        Err(err) => {
            let msg = format!("Silero VAD scoring failed: {}", err);
            let _ = db.set_chunk_processing_status(&chunk.chunk_id, "failed");
            let _ = db.upsert_live_transcription_job(
                &job_id,
                &chunk.meeting_id,
                &chunk.chunk_id,
                "failed",
                Some(&msg),
            );
            update_snapshot_error(snapshot, app_handle, msg);
            return;
        }
    };

    let carry = state.carryover.take();
    let (combined_samples, combined_probs, combined_start_ms, gap_interrupted_flag) =
        if let Some(c) = carry {
            let mut samples = Vec::with_capacity(c.samples_16k.len() + mono_16k.len());
            samples.extend_from_slice(&c.samples_16k);
            samples.extend_from_slice(&mono_16k);

            let mut probs = Vec::with_capacity(c.frame_probs.len() + curr_probs.len());
            probs.extend_from_slice(&c.frame_probs);
            probs.extend_from_slice(&curr_probs);
            (samples, probs, c.start_offset_ms, c.is_gap_interrupted)
        } else {
            let gap_flag = state.last_chunk.is_some() && !continuous
                || !chunk.is_continuous
                || chunk.gap_before_ms > 0
                || chunk.gap_reason.is_some();
            (mono_16k, curr_probs, chunk.start_offset_ms, gap_flag)
        };

    let spans = segment_vad_probabilities(
        &combined_probs,
        combined_samples.len(),
        VAD_FRAME_SAMPLES,
        TARGET_SAMPLE_RATE,
        vad_cfg,
    );

    let mut deferred_any = false;
    for (idx, span) in spans.iter().enumerate() {
        let span_len = span.end_sample.saturating_sub(span.start_sample);
        if span_len == 0 {
            continue;
        }
        let span_start_ms =
            combined_start_ms + ((span.start_sample as i64 * 1_000) / TARGET_SAMPLE_RATE as i64);
        let span_end_ms =
            combined_start_ms + ((span.end_sample as i64 * 1_000) / TARGET_SAMPLE_RATE as i64);

        // Hold open tail across continuous chunk boundary (up to 8s cap) so sentences aren't chopped mid-word
        if span.open_at_end && span_len <= MAX_CARRYOVER_SAMPLES {
            let frame_start = span.start_sample / VAD_FRAME_SAMPLES;
            let frame_end = (span.end_sample.div_ceil(VAD_FRAME_SAMPLES)).min(combined_probs.len());
            state.carryover = Some(CarryoverTail {
                chunk_id: chunk.chunk_id.clone(),
                start_offset_ms: span_start_ms,
                end_offset_ms: chunk.end_offset_ms,
                samples_16k: combined_samples[span.start_sample..span.end_sample].to_vec(),
                frame_probs: combined_probs[frame_start..frame_end].to_vec(),
                is_gap_interrupted: idx == 0 && gap_interrupted_flag,
            });
            continue;
        }

        let win = VoicedWindow {
            meeting_id: chunk.meeting_id.clone(),
            transcript_id: transcript_id.to_string(),
            track_id: chunk.track_id.clone(),
            track_role: chunk.track_role.clone(),
            chunk_id: chunk.chunk_id.clone(),
            start_offset_ms: span_start_ms,
            clamp_min_ms: combined_start_ms,
            clamp_max_ms: span_end_ms.min(chunk.end_offset_ms),
            samples_16k: combined_samples[span.start_sample..span.end_sample].to_vec(),
            vad_mean_prob: span.mean_prob,
            is_gap_interrupted: idx == 0 && gap_interrupted_flag,
            enqueued_at: Instant::now(),
        };

        if !try_enqueue_window(
            db,
            Some((&job_id, chunk)),
            window_tx,
            win,
            snapshot,
            app_handle,
        ) {
            deferred_any = true;
            break;
        }
    }

    if !deferred_any {
        if spans.is_empty() {
            let _ = db.set_chunk_processing_status(&chunk.chunk_id, "skipped_silence");
            let _ = db.upsert_live_transcription_job(
                &job_id,
                &chunk.meeting_id,
                &chunk.chunk_id,
                "completed",
                None,
            );
        } else {
            let _ = db.set_chunk_processing_status(&chunk.chunk_id, "vad_done");
            // Note: jobs.status stays 'processing' until InferenceThread completes Whisper inference!
        }
    }

    state.last_chunk = Some(TrackCursor {
        end_offset_ms: chunk.end_offset_ms,
    });
    increment_processed_chunk(snapshot, window_tx.len(), app_handle);
}

fn flush_all_carryovers(
    db: &Database,
    meeting_id: &str,
    transcript_id: &str,
    track_states: &mut HashMap<String, TrackPipelineState>,
    window_tx: &Sender<VoicedWindow>,
    snapshot: &Arc<Mutex<LiveTranscriptionSnapshot>>,
    app_handle: &Option<AppHandle>,
) {
    for (track_id, state) in track_states.iter_mut() {
        if let Some(carry) = state.carryover.take() {
            let mean_prob = if carry.frame_probs.is_empty() {
                0.5
            } else {
                carry.frame_probs.iter().sum::<f32>() / carry.frame_probs.len() as f32
            };
            let track_role = db
                .get_meeting_detail(meeting_id)
                .ok()
                .and_then(|d| {
                    d.tracks
                        .into_iter()
                        .find(|t| &t.id == track_id)
                        .map(|t| t.track_role)
                })
                .unwrap_or_else(|| "microphone".to_string());

            let win = VoicedWindow {
                meeting_id: meeting_id.to_string(),
                transcript_id: transcript_id.to_string(),
                track_id: track_id.clone(),
                track_role,
                chunk_id: carry.chunk_id,
                start_offset_ms: carry.start_offset_ms,
                clamp_min_ms: carry.start_offset_ms,
                clamp_max_ms: carry.end_offset_ms,
                samples_16k: carry.samples_16k,
                vad_mean_prob: mean_prob,
                is_gap_interrupted: carry.is_gap_interrupted,
                enqueued_at: Instant::now(),
            };
            let _ = try_enqueue_window(db, None, window_tx, win, snapshot, app_handle);
        }
    }
}

fn try_enqueue_window(
    db: &Database,
    chunk_meta: Option<(&str, &PendingChunkForTranscription)>,
    window_tx: &Sender<VoicedWindow>,
    win: VoicedWindow,
    snapshot: &Arc<Mutex<LiveTranscriptionSnapshot>>,
    app_handle: &Option<AppHandle>,
) -> bool {
    match window_tx.try_send(win) {
        Ok(()) => {
            if let Ok(mut s) = snapshot.lock() {
                s.queued_windows = window_tx.len();
                if s.state == "delayed" && s.queued_windows < SPEECH_WINDOW_QUEUE_CAPACITY / 2 {
                    s.state = "active".to_string();
                    s.warning = None;
                }
                emit_status(app_handle, &s);
            }
            true
        }
        Err(TrySendError::Full(_)) => {
            if let Some((job_id, chunk)) = chunk_meta {
                let _ = db.set_chunk_processing_status(&chunk.chunk_id, "recorded");
                let _ = db.upsert_live_transcription_job(
                    job_id,
                    &chunk.meeting_id,
                    &chunk.chunk_id,
                    "retry",
                    Some("Live transcription queue full; deferred without dropping audio."),
                );
            }
            if let Ok(mut s) = snapshot.lock() {
                s.state = "delayed".to_string();
                s.queued_windows = window_tx.len();
                s.deferred_chunks += 1;
                s.dropped_live_windows += 1;
                s.warning = Some(
                    "Live transcription queue reached bounded capacity; recording continues safely and remaining chunks will catch up."
                        .to_string(),
                );
                emit_status(app_handle, &s);
            }
            false
        }
        Err(TrySendError::Disconnected(_)) => false,
    }
}

/// Checks strict gap-aware continuity invariants between two chunks on the same track.
pub fn are_chunks_continuous_meta(
    prev_end_ms: Option<i64>,
    curr_is_continuous: bool,
    curr_gap_before_ms: i64,
    curr_gap_reason: Option<&str>,
    curr_start_offset_ms: i64,
) -> bool {
    let Some(p_end) = prev_end_ms else {
        return false;
    };
    if !curr_is_continuous || curr_gap_before_ms > 0 || curr_gap_reason.is_some() {
        return false;
    }
    (curr_start_offset_ms - p_end).abs() <= 20
}

fn are_chunks_continuous(
    prev: Option<&TrackCursor>,
    curr: &PendingChunkForTranscription,
    db: &Database,
) -> bool {
    let prev_end = prev.map(|p| p.end_offset_ms);
    if !are_chunks_continuous_meta(
        prev_end,
        curr.is_continuous,
        curr.gap_before_ms,
        curr.gap_reason.as_deref(),
        curr.start_offset_ms,
    ) {
        return false;
    }
    if let Some(p) = prev {
        if db
            .has_gap_in_interval(&curr.meeting_id, &curr.track_id, p.end_offset_ms, curr.start_offset_ms)
            .unwrap_or(true)
        {
            return false;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn run_inference_loop(
    db: Arc<Database>,
    storage: StoragePaths,
    server_exe: PathBuf,
    model_path: PathBuf,
    speaker_embedding_path: Option<PathBuf>,
    settings: AppSettings,
    window_rx: Receiver<VoicedWindow>,
    stop_requested: Arc<AtomicBool>,
    active_pid: Arc<AtomicU32>,
    snapshot: Arc<Mutex<LiveTranscriptionSnapshot>>,
    app_handle: Option<AppHandle>,
) {
    let sidecar_threads = num_cpus_capped();
    let mut sidecar = match WhisperSidecar::start_tracked(
        server_exe.clone(),
        model_path.clone(),
        sidecar_threads,
        Some(active_pid.clone()),
    ) {
        Ok(sc) => sc,
        Err(err) => {
            let cpu_fallback = server_exe
                .ancestors()
                .nth(3)
                .map(|root| root.join("engines").join("whisper").join("Release").join("whisper-server.exe"))
                .filter(|p| p.is_file() && *p != server_exe)
                .or_else(|| {
                    let fake_storage = crate::storage::StoragePaths {
                        data_root: server_exe.parent().unwrap_or(&server_exe).to_path_buf(),
                        db_path: PathBuf::new(),
                        recordings_dir: PathBuf::new(),
                        models_dir: PathBuf::new(),
                    };
                    resolve_whisper_cpu_fallback_exe(&fake_storage).filter(|p| *p != server_exe)
                });
            if let Some(fb) = cpu_fallback {
                match WhisperSidecar::start_tracked(fb, model_path.clone(), sidecar_threads, Some(active_pid.clone())) {
                    Ok(sc) => {
                        if let Ok(mut s) = snapshot.lock() {
                            s.execution_backend = Some("cpu".to_string());
                            s.warning = Some(format!(
                                "CUDA whisper-server failed to start ({}); fell back to CPU.",
                                err
                            ));
                            emit_status(&app_handle, &s);
                        }
                        sc
                    }
                    Err(fb_err) => {
                        update_snapshot_error(
                            &snapshot,
                            &app_handle,
                            format!("Could not start whisper-server sidecar: {} (CPU fallback failed: {})", err, fb_err),
                        );
                        return;
                    }
                }
            } else {
                update_snapshot_error(
                    &snapshot,
                    &app_handle,
                    format!("Could not start whisper-server sidecar: {}", err),
                );
                return;
            }
        }
    };

    let mut spk_model: Option<SpeakerEmbeddingModel> = if settings.speaker_diarization_enabled {
        speaker_embedding_path
            .as_deref()
            .and_then(|p| SpeakerEmbeddingModel::from_file(p).ok())
    } else {
        None
    };
    let mut diarizer = SpeakerDiarizer::new(0.62);
    let mut translator: Option<LocalEnglishTranslator> = if settings.translate_to_english {
        Some(LocalEnglishTranslator::new(storage, &settings.llm_backend))
    } else {
        None
    };

    if let Ok(mut s) = snapshot.lock() {
        s.state = "active".to_string();
        s.last_error = None;
        s.execution_backend = Some(sidecar.active_backend().to_string());
        s.diarization_active = spk_model.is_some();
        s.active_vram_mb = query_live_gpu_usage().map(|g| g.vram_used_mb);
        s.process_ram_mb = sidecar.child_pid().and_then(query_process_working_set_mb);
        emit_status(&app_handle, &s);
    }

    let mut trackers: HashMap<String, TrackLanguageTracker> = HashMap::new();
    let mut total_audio_ms: f64 = 0.0;
    let mut total_inf_ms: f64 = 0.0;

    let language_hint = if settings.language_mode == "manual" {
        settings
            .preferred_languages
            .first()
            .map(String::as_str)
            .unwrap_or("auto")
            .to_string()
    } else {
        "auto".to_string()
    };

    let base_prompt = if language_hint == "auto" {
        build_whisper_prompt("auto", &settings.custom_vocabulary)
    } else {
        build_whisper_prompt(&language_hint, &settings.custom_vocabulary)
    };

    loop {
        match window_rx.recv_timeout(Duration::from_millis(250)) {
            Ok(win) => {
                let queue_delay_ms = win.enqueued_at.elapsed().as_millis() as i64;
                let voiced_duration_ms =
                    ((win.samples_16k.len() as i64) * 1_000) / TARGET_SAMPLE_RATE as i64;
                if voiced_duration_ms < 200 {
                    continue;
                }

                let mut first_attempt = sidecar.infer_samples_16k_with_prompt(
                    &win.samples_16k,
                    &language_hint,
                    base_prompt.as_deref(),
                );
                if first_attempt.is_err() && sidecar.active_backend() == "cuda" {
                    let fake_storage = crate::storage::StoragePaths {
                        data_root: server_exe.parent().unwrap_or(&server_exe).to_path_buf(),
                        db_path: PathBuf::new(),
                        recordings_dir: PathBuf::new(),
                        models_dir: PathBuf::new(),
                    };
                    if let Some(cpu_exe) = server_exe
                        .ancestors()
                        .nth(3)
                        .map(|r| r.join("engines").join("whisper").join("Release").join("whisper-server.exe"))
                        .filter(|p| p.is_file() && *p != server_exe)
                        .or_else(|| resolve_whisper_cpu_fallback_exe(&fake_storage).filter(|p| *p != server_exe))
                    {
                        sidecar.stop();
                        if let Ok(cpu_sc) = WhisperSidecar::start_tracked(cpu_exe, model_path.clone(), sidecar_threads, Some(active_pid.clone())) {
                            sidecar = cpu_sc;
                            if let Ok(mut s) = snapshot.lock() {
                                s.execution_backend = Some("cpu".to_string());
                                s.warning = Some("CUDA whisper inference failed; switched cleanly to CPU fallback.".to_string());
                                emit_status(&app_handle, &s);
                            }
                            first_attempt = sidecar.infer_samples_16k_with_prompt(
                                &win.samples_16k,
                                &language_hint,
                                base_prompt.as_deref(),
                            );
                        }
                    }
                }

                let infer_res = first_attempt.map(|mut out| {
                    if language_hint == "auto" {
                        let det_iso = out
                            .detected_language
                            .as_deref()
                            .and_then(normalize_language_code);
                        let hi_prob = out
                            .language_probabilities
                            .iter()
                            .filter(|(k, _)| normalize_language_code(k).as_deref() == Some("hi"))
                            .map(|(_, &p)| p)
                            .reduce(f32::max)
                            .unwrap_or(0.0);
                        let bn_prob = out
                            .language_probabilities
                            .iter()
                            .filter(|(k, _)| normalize_language_code(k).as_deref() == Some("bn"))
                            .map(|(_, &p)| p)
                            .reduce(f32::max)
                            .unwrap_or(0.0);

                        if looks_like_bengali_in_devanagari(
                            &out.full_text,
                            det_iso.as_deref(),
                            hi_prob,
                            bn_prob,
                            &settings.preferred_languages,
                        ) {
                            let bn_prompt = build_whisper_prompt("bn", &settings.custom_vocabulary);
                            if let Ok(mut bn_out) = sidecar.infer_samples_16k_with_prompt(
                                &win.samples_16k,
                                "bn",
                                bn_prompt.as_deref(),
                            ) {
                                if contains_bengali_script(&bn_out.full_text)
                                    && !clean_whisper_text(&bn_out.full_text).is_empty()
                                {
                                    bn_out.detected_language = Some("bn".to_string());
                                    bn_out.detected_language_probability = Some(
                                        bn_out.detected_language_probability.unwrap_or(0.82).max(0.78),
                                    );
                                    bn_out.language_probabilities.clear();
                                    bn_out.language_probabilities.insert("bn".to_string(), 0.82);
                                    out = bn_out;
                                    return out;
                                }
                            }
                        }

                        let in_preferred = det_iso.as_ref().is_some_and(|code| {
                            settings
                                .preferred_languages
                                .iter()
                                .any(|p| p.eq_ignore_ascii_case(code))
                        });
                        let low_conf = out
                            .detected_language_probability
                            .is_none_or(|p| p < settings.language_confidence_threshold);
                        if !in_preferred || low_conf {
                            let best_pref_from_probs = settings
                                .preferred_languages
                                .iter()
                                .filter_map(|p| normalize_language_code(p))
                                .filter_map(|code| {
                                    out.language_probabilities
                                        .iter()
                                        .filter(|(k, _)| {
                                            normalize_language_code(k).as_deref() == Some(code.as_str())
                                        })
                                        .map(|(_, &prob)| prob)
                                        .reduce(f32::max)
                                        .map(|prob| (code, prob))
                                })
                                .filter(|(_, prob)| *prob >= 0.15)
                                .max_by(|a, b| a.1.total_cmp(&b.1))
                                .map(|(c, _)| c);

                            let primary = best_pref_from_probs
                                .or_else(|| {
                                    trackers
                                        .get(&win.track_id)
                                        .and_then(|tr| tr.active_language())
                                        .and_then(|act| {
                                            if settings.preferred_languages.iter().any(|p| p.eq_ignore_ascii_case(act)) {
                                                Some(act.to_string())
                                            } else {
                                                None
                                            }
                                        })
                                })
                                .or_else(|| {
                                    settings
                                        .preferred_languages
                                        .first()
                                        .and_then(|p| normalize_language_code(p))
                                })
                                .unwrap_or_else(|| "en".to_string());

                            let retry_prompt = build_whisper_prompt(&primary, &settings.custom_vocabulary);
                            if let Ok(mut refined) = sidecar.infer_samples_16k_with_prompt(
                                &win.samples_16k,
                                &primary,
                                retry_prompt.as_deref(),
                            ) {
                                refined.detected_language = Some(primary);
                                refined.detected_language_probability = Some(
                                    refined.detected_language_probability.unwrap_or(0.85).max(0.75),
                                );
                                refined.language_probabilities.retain(|k, _| {
                                    normalize_language_code(k).is_some_and(|code| {
                                        settings
                                            .preferred_languages
                                            .iter()
                                            .any(|p| p.eq_ignore_ascii_case(&code))
                                    })
                                });
                                out = refined;
                            }
                        }
                    }
                    out
                });

                match infer_res {
                    Ok(out) => {
                        total_audio_ms += voiced_duration_ms as f64;
                        total_inf_ms += out.inference_ms as f64;

                        let tracker = trackers.entry(win.track_id.clone()).or_default();
                        if win.is_gap_interrupted {
                            tracker.reset();
                        }

                        if out.segments.is_empty() {
                            let cleaned = strip_prompt_echo(
                                &clean_whisper_text(&out.full_text),
                                base_prompt.as_deref(),
                            );
                            if !cleaned.is_empty() {
                                let decision = tracker.resolve(
                                    &settings.language_mode,
                                    &settings.preferred_languages,
                                    out.detected_language.as_deref(),
                                    out.detected_language_probability,
                                    &out.language_probabilities,
                                    voiced_duration_ms,
                                    &cleaned,
                                    None,
                                    settings.language_confidence_threshold,
                                );
                                let spk = resolve_window_speaker_attribution(
                                    &db,
                                    &win,
                                    win.start_offset_ms,
                                    win.clamp_max_ms,
                                    &win.samples_16k,
                                    &mut spk_model,
                                    &mut diarizer,
                                );
                                let final_text = if let Some(ref mut tr) = translator {
                                    tr.translate_if_needed(&cleaned, decision.detected_language.as_deref()).0
                                } else {
                                    cleaned.clone()
                                };
                                persist_and_emit_segment(
                                    &db,
                                    &win,
                                    win.start_offset_ms,
                                    win.clamp_max_ms,
                                    &final_text,
                                    &cleaned,
                                    &spk,
                                    decision.detected_language.as_deref(),
                                    Some(decision.language_confidence as f64),
                                    None,
                                    out.inference_ms,
                                    win.is_gap_interrupted,
                                    &snapshot,
                                    &app_handle,
                                );
                            }
                        } else {
                            for (seg_idx, wseg) in out.segments.iter().enumerate() {
                                let cleaned = strip_prompt_echo(
                                    &clean_whisper_text(&wseg.text),
                                    base_prompt.as_deref(),
                                );
                                if cleaned.is_empty() {
                                    continue;
                                }
                                let seg_start = (win.start_offset_ms
                                    + (wseg.start * 1_000.0).round() as i64)
                                    .clamp(win.clamp_min_ms, win.clamp_max_ms);
                                let seg_end = (win.start_offset_ms
                                    + (wseg.end * 1_000.0).round() as i64)
                                    .clamp(seg_start + 50, win.clamp_max_ms.max(seg_start + 50));

                                let rel_start = ((wseg.start.max(0.0) * TARGET_SAMPLE_RATE as f64)
                                    .round() as usize)
                                    .min(win.samples_16k.len());
                                let rel_end = ((wseg.end.max(wseg.start) * TARGET_SAMPLE_RATE as f64)
                                    .round() as usize)
                                    .min(win.samples_16k.len());
                                // For tiny <1.2s Whisper sub-segments within a multi-segment window, expand context
                                // up to +/- 0.8s (or full window if <=2.4s) so speaker embeddings never fracture into micro-clusters.
                                let seg_slice = if rel_end.saturating_sub(rel_start) >= 19_200 {
                                    &win.samples_16k[rel_start..rel_end]
                                } else if win.samples_16k.len() <= 38_400 {
                                    &win.samples_16k[..]
                                } else {
                                    let exp_start = rel_start.saturating_sub(12_800);
                                    let exp_end = (rel_end + 12_800).min(win.samples_16k.len());
                                    &win.samples_16k[exp_start..exp_end]
                                };

                                let decision = tracker.resolve(
                                    &settings.language_mode,
                                    &settings.preferred_languages,
                                    out.detected_language.as_deref(),
                                    out.detected_language_probability,
                                    &out.language_probabilities,
                                    (seg_end - seg_start).max(voiced_duration_ms / out.segments.len() as i64),
                                    &cleaned,
                                    wseg.no_speech_prob.map(|v| v as f32),
                                    settings.language_confidence_threshold,
                                );

                                let conf = wseg
                                    .avg_logprob
                                    .map(|lp| lp.exp().clamp(0.0, 1.0));
                                let win_gap_flag = seg_idx == 0 && win.is_gap_interrupted;
                                let spk = resolve_window_speaker_attribution(
                                    &db,
                                    &win,
                                    seg_start,
                                    seg_end,
                                    seg_slice,
                                    &mut spk_model,
                                    &mut diarizer,
                                );
                                let final_text = if let Some(ref mut tr) = translator {
                                    tr.translate_if_needed(&cleaned, decision.detected_language.as_deref()).0
                                } else {
                                    cleaned.clone()
                                };
                                persist_and_emit_segment(
                                    &db,
                                    &win,
                                    seg_start,
                                    seg_end,
                                    &final_text,
                                    &cleaned,
                                    &spk,
                                    decision.detected_language.as_deref(),
                                    Some(decision.language_confidence as f64),
                                    conf,
                                    out.inference_ms,
                                    win_gap_flag,
                                    &snapshot,
                                    &app_handle,
                                );
                            }
                        }

                        let job_id = format!("job-live-{}", win.chunk_id);
                        let _ = db.upsert_live_transcription_job(
                            &job_id,
                            &win.meeting_id,
                            &win.chunk_id,
                            "completed",
                            None,
                        );
                        let live_gpu = query_live_gpu_usage();
                        let live_ram = sidecar.child_pid().and_then(query_process_working_set_mb);
                        let _ = db.set_transcript_runtime_telemetry(
                            &win.transcript_id,
                            sidecar.active_backend(),
                            live_gpu.as_ref().map(|g| g.vram_used_mb as i64),
                        );

                        if let Ok(mut s) = snapshot.lock() {
                            s.last_inference_ms = Some(out.inference_ms);
                            s.processing_delay_ms = queue_delay_ms + out.inference_ms;
                            s.queued_windows = window_rx.len();
                            s.execution_backend = Some(sidecar.active_backend().to_string());
                            s.diarization_active = spk_model.is_some();
                            s.detected_speaker_count = diarizer.cluster_count();
                            s.active_vram_mb = live_gpu.map(|g| g.vram_used_mb);
                            s.process_ram_mb = live_ram;
                            s.avg_rtf = if total_audio_ms > 0.0 {
                                Some(((total_inf_ms / total_audio_ms) * 1000.0).round() / 1000.0)
                            } else {
                                None
                            };
                            if s.state == "starting" || s.state == "delayed" {
                                s.state = "active".to_string();
                            }
                            emit_status(&app_handle, &s);
                        }
                    }
                    Err(err) => {
                        update_snapshot_error(
                            &snapshot,
                            &app_handle,
                            format!("Whisper inference failed: {}", err),
                        );
                    }
                }
            }
            Err(_) => {
                if stop_requested.load(Ordering::SeqCst) && window_rx.is_empty() {
                    break;
                }
            }
        }
    }

    if let Some(ref mut tr) = translator {
        tr.shutdown();
    }
    sidecar.stop();
    if let Ok(mut s) = snapshot.lock() {
        s.state = "idle".to_string();
        s.queued_windows = 0;
        emit_status(&app_handle, &s);
    }
}

struct ResolvedSpeakerAttribution {
    speaker_id: Option<String>,
    speaker_name: Option<String>,
    diarization_cluster: Option<String>,
    confidence: &'static str,
    attribution_source: &'static str,
    evidence_json: Option<String>,
    is_overlapping: bool,
}

fn resolve_window_speaker_attribution(
    db: &Database,
    win: &VoicedWindow,
    start_ms: i64,
    end_ms: i64,
    seg_samples_16k: &[f32],
    spk_model: &mut Option<SpeakerEmbeddingModel>,
    diarizer: &mut SpeakerDiarizer,
) -> ResolvedSpeakerAttribution {
    let seg_dur_ms = (end_ms - start_ms).max(0);
    if win.track_role == "microphone" {
        let sp_id = db
            .ensure_speaker_with_meta(
                &win.meeting_id,
                "You (Microphone)",
                None,
                "local_mic",
                "identified",
                "separate_track",
                Some("{\"trackRole\":\"microphone\"}"),
            )
            .ok();
        return ResolvedSpeakerAttribution {
            speaker_id: sp_id,
            speaker_name: Some("You (Microphone)".to_string()),
            diarization_cluster: None,
            confidence: "identified",
            attribution_source: "separate_track",
            evidence_json: Some("{\"trackRole\":\"microphone\"}".to_string()),
            is_overlapping: false,
        };
    }

    let corr = db
        .resolve_remote_corroboration_for_window(&win.meeting_id, start_ms, end_ms)
        .ok()
        .flatten();

    if let Some(ref mut model) = spk_model {
        if seg_samples_16k.len() >= MIN_EMBEDDING_SAMPLES {
            if let Ok(emb) = model.extract_embedding(seg_samples_16k) {
                let assign = diarizer.assign(
                    &emb,
                    seg_samples_16k.len(),
                    RELIABLE_CENTROID_UPDATE_SAMPLES,
                );
                let evidence = serde_json::json!({
                    "clusterLabel": assign.cluster_label,
                    "cosineSimilarity": (assign.cosine_similarity * 1000.0).round() / 1000.0,
                    "runnerUpSimilarity": assign.runner_up_similarity.map(|v| (v * 1000.0).round() / 1000.0),
                    "overlappingAmbiguous": assign.is_overlapping_ambiguous,
                    "presentRemoteCount": corr.as_ref().map(|c| c.present_remote_count),
                    "domParticipant": corr.as_ref().map(|c| c.speaker_name.as_str()),
                    "domOverlapRatio": corr.as_ref().map(|c| (c.overlap_ratio * 100.0).round() / 100.0),
                    "domSignalSource": corr.as_ref().and_then(|c| c.signal_source.as_deref()),
                })
                .to_string();

                if assign.is_overlapping_ambiguous
                    && corr.as_ref().is_none_or(|c| c.present_remote_count > 1)
                {
                    let sp_id = db
                        .ensure_speaker_with_meta(
                            &win.meeting_id,
                            "Unknown participant",
                            None,
                            "remote_system",
                            "unmatched",
                            "unmatched",
                            Some(&evidence),
                        )
                        .ok();
                    return ResolvedSpeakerAttribution {
                        speaker_id: sp_id,
                        speaker_name: Some("Unknown participant".to_string()),
                        diarization_cluster: None,
                        confidence: "unmatched",
                        attribution_source: "unmatched",
                        evidence_json: Some(evidence),
                        is_overlapping: true,
                    };
                }

                let (proposed_name, proposed_conf, proposed_src): (Option<&str>, &str, &str) =
                    match corr.as_ref() {
                        Some(c) if c.present_remote_count <= 1 && c.overlap_ratio >= 0.25 => {
                            (Some(c.speaker_name.as_str()), "identified", "webrtc_corroborated")
                        }
                        Some(c)
                            if c.overlap_ratio >= 0.30
                                && matches!(
                                    c.signal_source.as_deref(),
                                    Some("captions" | "single_unmuted" | "tile_ring" | "pulse" | "one_on_one" | "sole_remote_roster")
                                ) =>
                        {
                            (Some(c.speaker_name.as_str()), "probable", "webrtc_corroborated")
                        }
                        _ => (None, "unknown", "acoustic_cluster"),
                    };

                if let Ok((sp_id, resolved_name, resolved_conf, resolved_src, _)) = db
                    .upsert_diarization_speaker(
                        &win.meeting_id,
                        &assign.cluster_label,
                        proposed_name,
                        proposed_conf,
                        proposed_src,
                        Some(&evidence),
                        seg_dur_ms,
                    )
                {
                    let leaked_conf: &'static str = match resolved_conf.as_str() {
                        "identified" => "identified",
                        "probable" => "probable",
                        "unmatched" => "unmatched",
                        _ => "unknown",
                    };
                    let leaked_src: &'static str = match resolved_src.as_str() {
                        "separate_track" => "separate_track",
                        "webrtc_corroborated" => "webrtc_corroborated",
                        "manual_correction" => "manual_correction",
                        "unmatched" => "unmatched",
                        _ => "acoustic_cluster",
                    };
                    return ResolvedSpeakerAttribution {
                        speaker_id: Some(sp_id),
                        speaker_name: Some(resolved_name),
                        diarization_cluster: Some(assign.cluster_label),
                        confidence: leaked_conf,
                        attribution_source: leaked_src,
                        evidence_json: Some(evidence),
                        is_overlapping: assign.is_overlapping_ambiguous,
                    };
                }
            }
        }
    }

    if let Some(c) = corr {
        let conf = if c.present_remote_count <= 1 && c.overlap_ratio >= 0.45 {
            "identified"
        } else {
            "probable"
        };
        let ev = serde_json::json!({
            "presentRemoteCount": c.present_remote_count,
            "domParticipant": c.speaker_name,
            "domOverlapRatio": (c.overlap_ratio * 100.0).round() / 100.0,
            "domSignalSource": c.signal_source,
            "note": "short_or_no_embedding_fallback"
        })
        .to_string();
        return ResolvedSpeakerAttribution {
            speaker_id: Some(c.speaker_id),
            speaker_name: Some(c.speaker_name),
            diarization_cluster: None,
            confidence: conf,
            attribution_source: "webrtc_corroborated",
            evidence_json: Some(ev),
            is_overlapping: false,
        };
    }

    let sp_id = db
        .ensure_speaker_with_meta(
            &win.meeting_id,
            "Unknown participant",
            None,
            "remote_system",
            "unmatched",
            "unmatched",
            None,
        )
        .ok();
    ResolvedSpeakerAttribution {
        speaker_id: sp_id,
        speaker_name: Some("Unknown participant".to_string()),
        diarization_cluster: None,
        confidence: "unmatched",
        attribution_source: "unmatched",
        evidence_json: None,
        is_overlapping: false,
    }
}

fn strip_prompt_echo(cleaned: &str, prompt: Option<&str>) -> String {
    let mut text = if let Some(p) = prompt.map(str::trim).filter(|s| !s.is_empty()) {
        if cleaned.eq_ignore_ascii_case(p) {
            return String::new();
        } else if cleaned.starts_with(p) {
            cleaned[p.len()..].trim().to_string()
        } else {
            cleaned.to_string()
        }
    } else {
        cleaned.to_string()
    };

    // Collapse severe Whisper short-segment repetition loops (e.g. "I agree. I agree. I agree. I agree.")
    let sentences: Vec<&str> = text
        .split_inclusive(&['.', '!', '?', '।'][..])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if sentences.len() >= 4 {
        let mut deduped: Vec<&str> = Vec::with_capacity(sentences.len());
        let mut repeat_run = 0usize;
        for s in sentences {
            if deduped.last().is_some_and(|prev| prev.eq_ignore_ascii_case(s)) {
                repeat_run += 1;
                if repeat_run < 2 {
                    deduped.push(s);
                }
            } else {
                repeat_run = 0;
                deduped.push(s);
            }
        }
        text = deduped.join(" ");
    }
    text
}

#[allow(clippy::too_many_arguments)]
fn persist_and_emit_segment(
    db: &Database,
    win: &VoicedWindow,
    start_ms: i64,
    end_ms: i64,
    text: &str,
    raw_text: &str,
    spk: &ResolvedSpeakerAttribution,
    detected_language: Option<&str>,
    language_confidence: Option<f64>,
    confidence: Option<f64>,
    inference_ms: i64,
    is_gap_interrupted: bool,
    snapshot: &Arc<Mutex<LiveTranscriptionSnapshot>>,
    app_handle: &Option<AppHandle>,
) {
    let seg_id = Uuid::new_v4().to_string();
    let rec = NewTranscriptSegment {
        id: &seg_id,
        transcript_id: &win.transcript_id,
        meeting_id: &win.meeting_id,
        track_id: Some(&win.track_id),
        chunk_id: Some(&win.chunk_id),
        speaker_id: spk.speaker_id.as_deref(),
        speaker_name: spk.speaker_name.as_deref(),
        diarization_cluster: spk.diarization_cluster.as_deref(),
        speaker_confidence: spk.confidence,
        speaker_attribution_source: Some(spk.attribution_source),
        speaker_evidence_json: spk.evidence_json.as_deref(),
        is_overlapping_speech: spk.is_overlapping,
        start_offset_ms: start_ms,
        end_offset_ms: end_ms,
        text,
        raw_text: Some(raw_text),
        detected_language,
        language_confidence,
        confidence,
        is_gap_interrupted,
        vad_probability: Some(win.vad_mean_prob as f64),
        inference_ms: Some(inference_ms),
    };

    if let Ok(dto) = db.insert_transcript_segment(&rec, Some(&win.track_role)) {
        let _ = db.set_chunk_processing_status(&win.chunk_id, "transcribed");
        if let Ok(mut s) = snapshot.lock() {
            s.emitted_segments += 1;
        }
        if let Some(app) = app_handle {
            let _ = app.emit("transcription://segment", &dto);
        }
    }
}

pub fn clean_whisper_text(raw: &str) -> String {
    let cleaned_unicode: String = raw.chars().filter(|&c| c != '\u{FFFD}').collect();
    let trimmed = cleaned_unicode.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_lowercase();
    let non_speech_markers = [
        "[blank_audio]",
        "(blank audio)",
        "[silence]",
        "(silence)",
        "[music]",
        "(music)",
        "[applause]",
        "[laughter]",
        "[inaudible]",
        "(inaudible)",
    ];
    if non_speech_markers.iter().any(|m| lower == *m) {
        return String::new();
    }
    // Strip pure bracketed/parenthesized Whisper stage/language hallucinations like "[SPEAKING SPANISH]" or "(Speaking foreign language)"
    if (trimmed.starts_with('[') && trimmed.ends_with(']') && !trimmed[1..trimmed.len() - 1].contains('['))
        || (trimmed.starts_with('(') && trimmed.ends_with(')') && !trimmed[1..trimmed.len() - 1].contains('('))
    {
        return String::new();
    }
    if !trimmed.chars().any(|c| c.is_alphanumeric()) {
        return String::new();
    }
    trimmed.to_string()
}

fn num_cpus_capped() -> usize {
    std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(2, 6))
        .unwrap_or(4)
}

fn increment_processed_chunk(
    snapshot: &Arc<Mutex<LiveTranscriptionSnapshot>>,
    queued: usize,
    app_handle: &Option<AppHandle>,
) {
    if let Ok(mut s) = snapshot.lock() {
        s.processed_chunks += 1;
        s.queued_windows = queued;
        emit_status(app_handle, &s);
    }
}

fn update_snapshot_error(
    snapshot: &Arc<Mutex<LiveTranscriptionSnapshot>>,
    app_handle: &Option<AppHandle>,
    err: String,
) {
    if let Ok(mut s) = snapshot.lock() {
        s.state = "degraded".to_string();
        s.last_error = Some(err.clone());
        s.warning = Some(err);
        emit_status(app_handle, &s);
    }
}

fn emit_status(app_handle: &Option<AppHandle>, snap: &LiveTranscriptionSnapshot) {
    if let Some(app) = app_handle {
        let _ = app.emit("transcription://status", snap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_chunk_coalescing_across_missing_or_disconnected_gaps() {
        // Continuous adjacent 10s chunks
        assert!(are_chunks_continuous_meta(Some(10_000), true, 0, None, 10_000));
        assert!(are_chunks_continuous_meta(Some(10_000), true, 0, None, 10_012));

        // Explicit discontinuity / gap_before_ms / gap_reason -> NEVER merge!
        assert!(!are_chunks_continuous_meta(Some(10_000), false, 0, None, 10_000));
        assert!(!are_chunks_continuous_meta(
            Some(10_000),
            false,
            320,
            Some("missing_audio"),
            10_320
        ));
        assert!(!are_chunks_continuous_meta(
            Some(10_000),
            true,
            0,
            Some("device_disconnected"),
            10_000
        ));
        // Unexplained timeline jump > 20ms -> NEVER merge!
        assert!(!are_chunks_continuous_meta(Some(10_000), true, 0, None, 10_250));
    }

    #[test]
    fn filters_blank_audio_tokens_while_preserving_multilingual_text() {
        assert_eq!(clean_whisper_text("[BLANK_AUDIO]"), "");
        assert_eq!(clean_whisper_text("[SPEAKING SPANISH]"), "");
        assert_eq!(clean_whisper_text("(Speaking foreign language)"), "");
        assert_eq!(clean_whisper_text("..."), "");
        assert_eq!(clean_whisper_text("  नमस्ते team  "), "नमस्ते team");
        assert_eq!(clean_whisper_text("আজকের মিটিং শুরু করি"), "আজকের মিটিং শুরু করি");
    }

    #[test]
    fn scheduler_blocks_coalescing_when_audio_gap_row_exists() {
        use crate::database::capture_repo::{NewAudioGapRecord, NewAudioTrackRecord, NewMeetingRecord};

        let db = Database::open_in_memory().expect("db");
        db.create_recording_meeting(&NewMeetingRecord {
            id: "m-g",
            title: "Gap Guard",
            platform_hint: None,
            started_at: "2026-11-30T00:00:00Z",
            qpc_origin: 0,
            qpc_frequency: 10_000_000,
            report_language: None,
            consent_acknowledged: true,
        })
        .expect("meeting");
        db.insert_audio_track(&NewAudioTrackRecord {
            id: "t-a",
            meeting_id: "m-g",
            track_role: "system_loopback",
            device_id: "spk",
            device_name: "Speakers",
            sample_rate: 48_000,
            channels: 2,
            sample_format: "f32le",
            file_path: "track_a",
            started_offset_ms: 0,
        })
        .expect("track");
        db.insert_audio_gap(&NewAudioGapRecord {
            id: "gap-1",
            meeting_id: "m-g",
            track_id: "t-a",
            track_role: "system_loopback",
            gap_category: "missing_audio",
            reason: "buffer_overrun",
            qpc_ticks: 100_000_000,
            start_offset_ms: 10_000,
            end_offset_ms: 10_005,
            starting_frame_pos: 480_000,
            missing_frames: 240,
            missing_duration_ms: 5,
            sample_rate: 48_000,
        })
        .expect("gap");

        let cursor = TrackCursor { end_offset_ms: 10_000 };
        let next_chunk = PendingChunkForTranscription {
            chunk_id: "c2".to_string(),
            meeting_id: "m-g".to_string(),
            track_id: "t-a".to_string(),
            track_role: "system_loopback".to_string(),
            sequence_no: 1,
            start_offset_ms: 10_005,
            end_offset_ms: 20_005,
            duration_ms: 10_000,
            sample_rate: 48_000,
            channels: 2,
            file_path: "c2.wav".to_string(),
            is_continuous: true,
            gap_before_ms: 0,
            gap_reason: None,
            processing_status: "recorded".to_string(),
        };

        assert!(
            !are_chunks_continuous(Some(&cursor), &next_chunk, &db),
            "Even if timing offset delta <= 20ms, an overlapping audio_gaps record must prevent chunk merging"
        );
    }

    #[test]
    #[ignore = "Full CUDA + ONNX end-to-end multilingual & diarization benchmark; run explicitly with --ignored"]
    fn end_to_end_upgraded_multilingual_diarization_benchmark() {
        use crate::database::capture_repo::{
            FinalizeChunkRecord, NewAudioTrackRecord, NewMeetingRecord,
        };
        use crate::storage::StoragePaths;
        use crate::transcription::models::{
            resolve_silero_vad_path, resolve_speaker_embedding_path,
            resolve_whisper_model_path, resolve_whisper_server_for_backend,
        };

        let root = PathBuf::from(r"d:\Meet-Mind-AI");
        let storage = StoragePaths {
            data_root: root.clone(),
            db_path: PathBuf::new(),
            recordings_dir: PathBuf::new(),
            models_dir: root.join("models"),
        };

        let fixtures_dir = PathBuf::from(
            r"C:\Users\monut\.gemini\antigravity\brain\46ddcd4b-0efb-43c1-a49a-58ccb9ce12bd\scratch\bench\fixtures",
        );
        if !fixtures_dir.is_dir() {
            return;
        }

        let (server_exe, backend) =
            resolve_whisper_server_for_backend(&storage, "cuda").expect("whisper server");
        assert_eq!(backend, "cuda");
        let model_path = resolve_whisper_model_path(&storage, "ggml-large-v3-turbo-q5_0")
            .expect("large-v3-turbo");
        let vad_path = resolve_silero_vad_path(&storage).expect("silero");
        let spk_path = resolve_speaker_embedding_path(&storage).expect("cam++");

        let mut settings = AppSettings::default();
        settings.live_whisper_model = "ggml-large-v3-turbo-q5_0".to_string();
        settings.whisper_backend = "cuda".to_string();
        settings.llm_backend = "cuda".to_string();
        settings.speaker_diarization_enabled = true;
        settings.custom_vocabulary = vec![
            "Kubernetes".into(),
            "WebSocket".into(),
            "Qwen".into(),
            "Rajdeep".into(),
            "Subhankar".into(),
            "Anindita".into(),
        ];

        // 1) Run single-language + code-switched cases sequentially as standalone chunks
        let single_cases = [
            "en_tech",
            "hi_native",
            "bn_native",
            "en_hi_mix",
            "en_bn_mix",
            "bn_short",
            "en_bn_mix_male",
        ];
        let mut bench_rows = Vec::new();
        for case_id in single_cases {
            let wav = fixtures_dir.join(format!("{}.wav", case_id));
            let db = Arc::new(Database::open_in_memory().expect("db"));
            let mid = format!("m-{}", case_id);
            db.create_recording_meeting(&NewMeetingRecord {
                id: &mid,
                title: case_id,
                platform_hint: Some("Benchmark"),
                started_at: "2026-12-02T10:00:00Z",
                qpc_origin: 0,
                qpc_frequency: 10_000_000,
                report_language: Some("en"),
                consent_acknowledged: true,
            })
            .unwrap();
            let tid = format!("t-{}", case_id);
            db.insert_audio_track(&NewAudioTrackRecord {
                id: &tid,
                meeting_id: &mid,
                track_role: "system_loopback",
                device_id: "spk",
                device_name: "Speakers",
                sample_rate: 16_000,
                channels: 1,
                sample_format: "i16le",
                file_path: "track_a",
                started_offset_ms: 0,
            })
            .unwrap();
            let cid = format!("c-{}", case_id);
            let meta = std::fs::metadata(&wav).unwrap();
            let samples = ((meta.len() - 44) / 2) as i64;
            let dur_ms = (samples * 1_000) / 16_000;
            db.insert_audio_chunk_writing(
                &cid,
                &mid,
                &tid,
                0,
                0,
                0,
                Some(0),
                16_000,
                1,
                &wav.to_string_lossy(),
            )
            .unwrap();
            db.finalize_audio_chunk(&FinalizeChunkRecord {
                id: &cid,
                end_offset_ms: dur_ms,
                duration_ms: dur_ms,
                qpc_end_ticks: dur_ms * 10_000,
                device_pos_end_frames: Some(samples as u64),
                file_path: &wav.to_string_lossy(),
                byte_size: meta.len(),
                frame_count: samples as u64,
                active_frames: samples as u64,
                silent_frames: 0,
                dropped_frames: 0,
                drift_ppm: None,
                finalization_state: "finalized",
            })
            .unwrap();

            let (tx, rx) = crossbeam_channel::bounded(16);
            let run = spawn_transcription_pipeline(
                db.clone(),
                storage.clone(),
                mid.clone(),
                settings.clone(),
                server_exe.clone(),
                model_path.clone(),
                vad_path.clone(),
                Some(spk_path.clone()),
                rx,
                None,
            )
            .unwrap();
            let _ = tx.send(ChunkReadySignal {
                chunk_id: cid,
                track_id: tid,
                sequence_no: 0,
            });
            drop(tx);
            let snap = run.stop_and_drain(true);
            let segs = db.list_transcript_segments_for_meeting(&mid).unwrap();
            let joined: String = segs.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ");
            let langs: Vec<String> = segs
                .iter()
                .map(|s| s.detected_language.clone().unwrap_or_else(|| "none".into()))
                .collect();
            let total_inf: i64 = segs.iter().filter_map(|s| s.inference_ms).sum();
            eprintln!(
                "RUST_UPGRADED case={} dur_ms={} inf_ms={} backend={:?} vram={:?}MB ram={:?}MB langs={:?} text={}",
                case_id, dur_ms, total_inf, snap.execution_backend, snap.active_vram_mb, snap.process_ram_mb, langs, joined
            );
            bench_rows.push(serde_json::json!({
                "case_id": case_id,
                "duration_ms": dur_ms,
                "inference_ms": total_inf,
                "backend": snap.execution_backend,
                "vram_mb": snap.active_vram_mb,
                "ram_mb": snap.process_ram_mb,
                "langs": langs,
                "text": joined,
                "segments": segs,
            }));
        }

        // 2) Run 7-turn multi-speaker meeting through pipeline & verify diarization + manual correction
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let mid = "m-multi5";
        db.create_recording_meeting(&NewMeetingRecord {
            id: mid,
            title: "Multi Speaker Benchmark",
            platform_hint: Some("Benchmark"),
            started_at: "2026-12-02T10:00:00Z",
            qpc_origin: 0,
            qpc_frequency: 10_000_000,
            report_language: Some("en"),
            consent_acknowledged: true,
        })
        .unwrap();
        db.insert_audio_track(&NewAudioTrackRecord {
            id: "t-m5",
            meeting_id: mid,
            track_role: "system_loopback",
            device_id: "spk",
            device_name: "Speakers",
            sample_rate: 16_000,
            channels: 1,
            sample_format: "i16le",
            file_path: "track_a",
            started_offset_ms: 0,
        })
        .unwrap();

        let mut offset = 0i64;
        for turn_idx in 0..7 {
            let wav = fixtures_dir.join(format!("turn_{}.wav", turn_idx));
            let meta = std::fs::metadata(&wav).unwrap();
            let samples = ((meta.len() - 44) / 2) as i64;
            let dur_ms = (samples * 1_000) / 16_000;
            let cid = format!("c-turn-{}", turn_idx);
            db.insert_audio_chunk_writing(
                &cid,
                mid,
                "t-m5",
                turn_idx as i64,
                offset,
                offset * 10_000,
                Some(offset as u64 * 16),
                16_000,
                1,
                &wav.to_string_lossy(),
            )
            .unwrap();
            db.finalize_audio_chunk(&FinalizeChunkRecord {
                id: &cid,
                end_offset_ms: offset + dur_ms,
                duration_ms: dur_ms,
                qpc_end_ticks: (offset + dur_ms) * 10_000,
                device_pos_end_frames: Some((offset + dur_ms) as u64 * 16),
                file_path: &wav.to_string_lossy(),
                byte_size: meta.len(),
                frame_count: samples as u64,
                active_frames: samples as u64,
                silent_frames: 0,
                dropped_frames: 0,
                drift_ppm: None,
                finalization_state: "finalized",
            })
            .unwrap();
            offset += dur_ms + 700; // 700ms gap between turns matches conversation pauses
        }

        let (tx, rx) = crossbeam_channel::bounded(32);
        let run = spawn_transcription_pipeline(
            db.clone(),
            storage.clone(),
            mid.to_string(),
            settings.clone(),
            server_exe,
            model_path,
            vad_path,
            Some(spk_path),
            rx,
            None,
        )
        .unwrap();
        for turn_idx in 0..7 {
            let _ = tx.send(ChunkReadySignal {
                chunk_id: format!("c-turn-{}", turn_idx),
                track_id: "t-m5".to_string(),
                sequence_no: turn_idx as i64,
            });
        }
        drop(tx);
        let m5_snap = run.stop_and_drain(true);
        let m5_segs = db.list_transcript_segments_for_meeting(mid).unwrap();
        let m5_spks = db.list_meeting_speakers(mid).unwrap();
        eprintln!(
            "MULTI5_RESULT speakers={} segs={} diar_active={}",
            m5_spks.len(),
            m5_segs.len(),
            m5_snap.diarization_active
        );
        for s in &m5_segs {
            eprintln!(
                "  SEG [{}..{}] speaker={:?} cluster={:?} conf={} src={} lang={:?} | {}",
                s.start_offset_ms,
                s.end_offset_ms,
                s.speaker_name,
                s.diarization_cluster,
                s.speaker_confidence,
                s.speaker_attribution_source.as_deref().unwrap_or("-"),
                s.detected_language,
                s.text
            );
        }
        let cluster_spks: Vec<_> = m5_spks
            .iter()
            .filter(|s| s.cluster_label.is_some())
            .collect();
        assert!(
            cluster_spks.len() >= 3 && cluster_spks.len() <= 5,
            "Expected 3..5 internal diarization clusters, got {}: {:?}",
            cluster_spks.len(),
            cluster_spks
        );
        assert!(m5_segs.iter().all(|s| s.speaker_confidence == "unknown" || s.speaker_confidence == "unmatched"));
        assert!(
            m5_segs.iter().all(|s| s.speaker_name.as_deref() == Some("Unknown participant")),
            "Normal user-facing labels must be Unknown participant until Meet roster corroborates a real name"
        );
        assert!(
            m5_segs.iter().all(|s| !crate::transcription::translator::contains_indic_script(&s.text)),
            "User-facing transcript segments must all be translated into English without Indic script"
        );

        // Save JSON output for Python WER/CER table calculation
        let out_path = PathBuf::from(
            r"C:\Users\monut\.gemini\antigravity\brain\46ddcd4b-0efb-43c1-a49a-58ccb9ce12bd\scratch\bench\upgraded_rust_results.json",
        );
        std::fs::write(
            &out_path,
            serde_json::to_string_pretty(&serde_json::json!({
                "single": bench_rows,
                "multi5_speakers": m5_spks,
                "multi5_segments": m5_segs,
            }))
            .unwrap(),
        )
        .unwrap();
    }
}
