pub mod context;
pub mod llama_sidecar;
pub mod models;
pub mod validator;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::database::intelligence_repo::{MeetingIntelligenceBundle, MeetingReportDto};
use crate::database::{AppSettings, Database};
use crate::error::{AppError, AppResult};
use crate::intelligence::context::analyze_transcript_with_sidecar;
use crate::intelligence::llama_sidecar::LlamaSidecar;
use crate::intelligence::models::{
    inspect_intelligence_readiness, resolve_llama_server_exe, resolve_llm_model_path,
    verify_gguf_integrity, IntelligenceReadinessReport, LlmDownloadCoordinator,
};
use crate::intelligence::validator::{PROMPT_VERSION, SCHEMA_VERSION};
use crate::storage::StoragePaths;
use crate::transcription::TranscriptionManager;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelligenceJobStatus {
    pub active: bool,
    pub meeting_id: Option<String>,
    pub report_id: Option<String>,
    pub state: String, // "idle" | "unloading_whisper" | "loading_model" | "analyzing" | "saving" | "completed" | "failed" | "cancelled"
    pub progress_message: Option<String>,
    pub version_no: Option<i64>,
    pub error: Option<String>,
    pub execution_backend: Option<String>,
    pub active_vram_mb: Option<u64>,
    pub process_ram_mb: Option<u64>,
}

impl Default for IntelligenceJobStatus {
    fn default() -> Self {
        Self {
            active: false,
            meeting_id: None,
            report_id: None,
            state: "idle".to_string(),
            progress_message: None,
            version_no: None,
            error: None,
            execution_backend: None,
            active_vram_mb: None,
            process_ram_mb: None,
        }
    }
}

struct RunningAnalysis {
    meeting_id: String,
    report_id: String,
    cancel_flag: Arc<AtomicBool>,
    active_pid: Arc<AtomicU32>,
    handle: Option<JoinHandle<()>>,
}

fn force_kill_pid(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .output();
    }
}

pub struct IntelligenceManager {
    db: Arc<Database>,
    storage: StoragePaths,
    running: Arc<Mutex<Option<RunningAnalysis>>>,
    status: Arc<Mutex<IntelligenceJobStatus>>,
    pub downloads: Arc<LlmDownloadCoordinator>,
}

impl IntelligenceManager {
    pub fn new(db: Arc<Database>, storage: StoragePaths) -> Self {
        Self {
            db,
            storage,
            running: Arc::new(Mutex::new(None)),
            status: Arc::new(Mutex::new(IntelligenceJobStatus::default())),
            downloads: Arc::new(LlmDownloadCoordinator::default()),
        }
    }

    pub fn readiness(&self, settings: &AppSettings) -> IntelligenceReadinessReport {
        inspect_intelligence_readiness(&self.storage, &settings.llm_model, &settings.llm_backend)
    }

    pub fn status(&self) -> IntelligenceJobStatus {
        self.status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    pub fn cancel_active(&self, app_handle: Option<AppHandle>) -> AppResult<IntelligenceJobStatus> {
        let report_info = {
            let guard = self
                .running
                .lock()
                .map_err(|_| AppError::Platform("Intelligence mutex poisoned".to_string()))?;
            guard.as_ref().map(|r| {
                r.cancel_flag.store(true, Ordering::SeqCst);
                let pid = r.active_pid.swap(0, Ordering::SeqCst);
                (r.meeting_id.clone(), r.report_id.clone(), pid)
            })
        };

        if let Some((mid, rid, pid)) = report_info {
            force_kill_pid(pid);
            update_job_status(
                &self.status,
                &app_handle,
                IntelligenceJobStatus {
                    active: true,
                    meeting_id: Some(mid),
                    report_id: Some(rid),
                    state: "cancelled".to_string(),
                    progress_message: Some("Cancelling local LLM analysis and unloading sidecar...".to_string()),
                    version_no: None,
                    error: None,
                    execution_backend: None,
                    active_vram_mb: None,
                    process_ram_mb: None,
                },
            );
        }
        Ok(self.status())
    }

    /// Starts bounded, sequential post-meeting intelligence extraction cleanly in a background thread.
    /// Ensures any running live Whisper process is unloaded first so 8 GB RAM stays safe.
    pub fn start_analysis(
        &self,
        meeting_id: String,
        model_override: Option<String>,
        report_language_override: Option<String>,
        settings: &AppSettings,
        transcription: Option<&TranscriptionManager>,
        app_handle: Option<AppHandle>,
    ) -> AppResult<MeetingReportDto> {
        {
            let mut guard = self
                .running
                .lock()
                .map_err(|_| AppError::Platform("Intelligence mutex poisoned".to_string()))?;
            if let Some(ref active) = *guard {
                if active
                    .handle
                    .as_ref()
                    .is_some_and(|h| !h.is_finished())
                {
                    return Err(AppError::Validation(
                        "An intelligence analysis job is already running. Cancel or wait for completion."
                            .to_string(),
                    ));
                }
            }
            *guard = None;
        }

        let detail = self.db.get_meeting_detail(&meeting_id)?;
        if detail.meeting.status == "recording" || detail.meeting.status == "paused" {
            return Err(AppError::Validation(
                "Stop active recording before running post-meeting intelligence analysis."
                    .to_string(),
            ));
        }

        if detail.segments.is_empty() {
            return Err(AppError::Validation(
                "No transcript segments available for this meeting yet. Run 'Transcribe Pending Audio' first."
                    .to_string(),
            ));
        }

        let chosen_model = model_override
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| settings.llm_model.clone());
        let chosen_lang = report_language_override
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| settings.report_language.clone());

        let (server_exe, actual_backend) =
            resolve_llama_server_exe(&self.storage, &settings.llm_backend).ok_or_else(|| {
                AppError::NotFound(
                    "llama-server.exe not found under engines/llama/. Place CPU/Vulkan binary to enable local intelligence."
                        .to_string(),
                )
            })?;

        let model_path = resolve_llm_model_path(&self.storage, &chosen_model).ok_or_else(|| {
            AppError::NotFound(format!(
                "LLM weights for '{}' not found under models/. Download them cleanly in Settings -> AI Models.",
                chosen_model
            ))
        })?;
        verify_gguf_integrity(&model_path)?;

        // Ensure live Whisper sidecar is completely unloaded BEFORE spawning llama-server on 8 GB RAM
        if let Some(tm) = transcription {
            update_job_status(
                &self.status,
                &app_handle,
                IntelligenceJobStatus {
                    active: true,
                    meeting_id: Some(meeting_id.clone()),
                    report_id: None,
                    state: "unloading_whisper".to_string(),
                    progress_message: Some("Ensuring live Whisper worker is unloaded to free RAM...".to_string()),
                    version_no: None,
                    error: None,
                    execution_backend: Some(actual_backend.clone()),
                    active_vram_mb: crate::hardware::query_live_gpu_usage().map(|g| g.vram_used_mb),
                    process_ram_mb: None,
                },
            );
            let _ = tm.stop_and_drain();
        }

        let pending_report = self.db.create_pending_report(
            &meeting_id,
            &chosen_model,
            &actual_backend,
            PROMPT_VERSION,
            SCHEMA_VERSION,
            &chosen_lang,
        )?;

        let cancel_flag = Arc::new(AtomicBool::new(false));
        let active_pid = Arc::new(AtomicU32::new(0));
        let db = self.db.clone();
        let status_arc = self.status.clone();
        let running_arc = self.running.clone();
        let report_id = pending_report.id.clone();
        let ver_no = pending_report.version_no;
        let meeting_title = detail.meeting.title.clone();
        let segments = detail.segments;
        let gaps = detail.audio_gaps;
        let ctx_size = settings.llm_context_size;
        let gpu_layers = if matches!(actual_backend.as_str(), "cuda" | "vulkan") {
            if settings.llm_gpu_layers > 0 {
                settings.llm_gpu_layers
            } else {
                99
            }
        } else {
            0
        };
        let cpu_fallback_exe = if actual_backend != "cpu" {
            resolve_llama_server_exe(&self.storage, "cpu").map(|(p, _)| p)
        } else {
            None
        };

        let cancel_clone = cancel_flag.clone();
        let pid_clone = active_pid.clone();
        let mid_clone = meeting_id.clone();
        let rid_clone = report_id.clone();
        let app_clone = app_handle.clone();

        let handle = thread::Builder::new()
            .name("mm-llama-intel".to_string())
            .spawn(move || {
                let threads = std::thread::available_parallelism()
                    .map(|n| (n.get() / 2).clamp(2, 6))
                    .unwrap_or(4);

                update_job_status(
                    &status_arc,
                    &app_clone,
                    IntelligenceJobStatus {
                        active: true,
                        meeting_id: Some(mid_clone.clone()),
                        report_id: Some(rid_clone.clone()),
                        state: "loading_model".to_string(),
                        progress_message: Some(format!(
                            "Loading {} ({} backend)...",
                            chosen_model, actual_backend
                        )),
                        version_no: Some(ver_no),
                        error: None,
                        execution_backend: Some(actual_backend.clone()),
                        active_vram_mb: crate::hardware::query_live_gpu_usage().map(|g| g.vram_used_mb),
                        process_ram_mb: None,
                    },
                );

                let mut sidecar = match LlamaSidecar::start(
                    server_exe,
                    model_path.clone(),
                    ctx_size,
                    threads,
                    gpu_layers,
                    Some(&cancel_clone),
                    Some(pid_clone.clone()),
                ) {
                    Ok(sc) => sc,
                    Err(err) => {
                        let cancelled = cancel_clone.load(Ordering::SeqCst);
                        if !cancelled && actual_backend != "cpu" {
                            if let Some(cpu_exe) = cpu_fallback_exe {
                                update_job_status(
                                    &status_arc,
                                    &app_clone,
                                    IntelligenceJobStatus {
                                        active: true,
                                        meeting_id: Some(mid_clone.clone()),
                                        report_id: Some(rid_clone.clone()),
                                        state: "loading_model".to_string(),
                                        progress_message: Some(format!(
                                            "{} backend failed ({}); falling back to CPU AVX2...",
                                            actual_backend, err
                                        )),
                                        version_no: Some(ver_no),
                                        error: None,
                                        execution_backend: Some("cpu".to_string()),
                                        active_vram_mb: crate::hardware::query_live_gpu_usage().map(|g| g.vram_used_mb),
                                        process_ram_mb: None,
                                    },
                                );
                                match LlamaSidecar::start(
                                    cpu_exe,
                                    model_path,
                                    ctx_size,
                                    threads,
                                    0,
                                    Some(&cancel_clone),
                                    Some(pid_clone.clone()),
                                ) {
                                    Ok(sc) => sc,
                                    Err(cpu_err) => {
                                        let msg = cpu_err.to_string();
                                        let term_state = if cancel_clone.load(Ordering::SeqCst) { "cancelled" } else { "failed" };
                                        let _ = db.fail_or_cancel_report(&rid_clone, term_state, Some(&msg));
                                        update_job_status(
                                            &status_arc,
                                            &app_clone,
                                            IntelligenceJobStatus {
                                                active: false,
                                                meeting_id: Some(mid_clone),
                                                report_id: Some(rid_clone),
                                                state: term_state.to_string(),
                                                progress_message: None,
                                                version_no: Some(ver_no),
                                                error: Some(msg),
                                                execution_backend: None,
                                                active_vram_mb: None,
                                                process_ram_mb: None,
                                            },
                                        );
                                        return;
                                    }
                                }
                            } else {
                                let msg = err.to_string();
                                let _ = db.fail_or_cancel_report(&rid_clone, "failed", Some(&msg));
                                update_job_status(
                                    &status_arc,
                                    &app_clone,
                                    IntelligenceJobStatus {
                                        active: false,
                                        meeting_id: Some(mid_clone),
                                        report_id: Some(rid_clone),
                                        state: "failed".to_string(),
                                        progress_message: None,
                                        version_no: Some(ver_no),
                                        error: Some(msg),
                                        execution_backend: None,
                                        active_vram_mb: None,
                                        process_ram_mb: None,
                                    },
                                );
                                return;
                            }
                        } else {
                            let term_state = if cancelled { "cancelled" } else { "failed" };
                            let msg = err.to_string();
                            let _ = db.fail_or_cancel_report(&rid_clone, term_state, Some(&msg));
                            update_job_status(
                                &status_arc,
                                &app_clone,
                                IntelligenceJobStatus {
                                    active: false,
                                    meeting_id: Some(mid_clone),
                                    report_id: Some(rid_clone),
                                    state: term_state.to_string(),
                                    progress_message: None,
                                    version_no: Some(ver_no),
                                    error: Some(msg),
                                    execution_backend: None,
                                    active_vram_mb: None,
                                    process_ram_mb: None,
                                },
                            );
                            return;
                        }
                    }
                };

                let _ = db.mark_report_processing(&rid_clone, 1);
                let live_vram = crate::hardware::query_live_gpu_usage().map(|g| g.vram_used_mb);
                let live_ram = crate::hardware::query_process_working_set_mb(pid_clone.load(Ordering::SeqCst));
                let eff_backend = if gpu_layers > 0 { actual_backend.clone() } else { "cpu".to_string() };
                update_job_status(
                    &status_arc,
                    &app_clone,
                    IntelligenceJobStatus {
                        active: true,
                        meeting_id: Some(mid_clone.clone()),
                        report_id: Some(rid_clone.clone()),
                        state: "analyzing".to_string(),
                        progress_message: Some(format!(
                            "Analyzing {} transcript segment(s) & grounding evidence (model loaded in {} ms)...",
                            segments.len(),
                            sidecar.load_ms()
                        )),
                        version_no: Some(ver_no),
                        error: None,
                        execution_backend: Some(eff_backend.clone()),
                        active_vram_mb: live_vram,
                        process_ram_mb: live_ram,
                    },
                );

                let analysis_res = analyze_transcript_with_sidecar(
                    &mut sidecar,
                    &meeting_title,
                    &segments,
                    &gaps,
                    &chosen_lang,
                    1200,
                    Some(&cancel_clone),
                );
                // Always unload sidecar immediately when inference ends!
                sidecar.stop();
                pid_clone.store(0, Ordering::SeqCst);

                match analysis_res {
                    Ok((validated, metrics)) => {
                        if cancel_clone.load(Ordering::SeqCst) {
                            let _ = db.fail_or_cancel_report(
                                &rid_clone,
                                "cancelled",
                                Some("Cancelled before report commit."),
                            );
                            update_job_status(
                                &status_arc,
                                &app_clone,
                                IntelligenceJobStatus {
                                    active: false,
                                    meeting_id: Some(mid_clone),
                                    report_id: Some(rid_clone),
                                    state: "cancelled".to_string(),
                                    progress_message: None,
                                    version_no: Some(ver_no),
                                    error: None,
                                    execution_backend: None,
                                    active_vram_mb: None,
                                    process_ram_mb: None,
                                },
                            );
                            return;
                        }

                        update_job_status(
                            &status_arc,
                            &app_clone,
                            IntelligenceJobStatus {
                                active: true,
                                meeting_id: Some(mid_clone.clone()),
                                report_id: Some(rid_clone.clone()),
                                state: "saving".to_string(),
                                progress_message: Some("Persisting validated report and evidence links...".to_string()),
                                version_no: Some(ver_no),
                                error: None,
                                execution_backend: Some(eff_backend),
                                active_vram_mb: live_vram,
                                process_ram_mb: live_ram,
                            },
                        );
                        let _ = db.mark_report_processing(&rid_clone, metrics.chunk_count as i64);

                        match db.commit_completed_report(
                            &rid_clone,
                            &mid_clone,
                            &validated,
                            metrics.total_inference_ms,
                            metrics.total_tokens_generated,
                        ) {
                            Ok(_) => {
                                update_job_status(
                                    &status_arc,
                                    &app_clone,
                                    IntelligenceJobStatus {
                                        active: false,
                                        meeting_id: Some(mid_clone),
                                        report_id: Some(rid_clone.clone()),
                                        state: "completed".to_string(),
                                        progress_message: Some(format!(
                                            "Report v{} completed ({} chunk(s), {} ms inference).",
                                            ver_no, metrics.chunk_count, metrics.total_inference_ms
                                        )),
                                        version_no: Some(ver_no),
                                        error: None,
                                        execution_backend: None,
                                        active_vram_mb: crate::hardware::query_live_gpu_usage().map(|g| g.vram_used_mb),
                                        process_ram_mb: None,
                                    },
                                );
                            }
                            Err(err) => {
                                let msg = err.to_string();
                                let _ = db.fail_or_cancel_report(&rid_clone, "failed", Some(&msg));
                                update_job_status(
                                    &status_arc,
                                    &app_clone,
                                    IntelligenceJobStatus {
                                        active: false,
                                        meeting_id: Some(mid_clone),
                                        report_id: Some(rid_clone.clone()),
                                        state: "failed".to_string(),
                                        progress_message: None,
                                        version_no: Some(ver_no),
                                        error: Some(msg),
                                        execution_backend: None,
                                        active_vram_mb: None,
                                        process_ram_mb: None,
                                    },
                                );
                            }
                        }
                    }
                    Err(err) => {
                        let cancelled = cancel_clone.load(Ordering::SeqCst);
                        let term_state = if cancelled { "cancelled" } else { "failed" };
                        let msg = err.to_string();
                        let _ = db.fail_or_cancel_report(&rid_clone, term_state, Some(&msg));
                        update_job_status(
                            &status_arc,
                            &app_clone,
                            IntelligenceJobStatus {
                                active: false,
                                meeting_id: Some(mid_clone),
                                report_id: Some(rid_clone.clone()),
                                state: term_state.to_string(),
                                progress_message: None,
                                version_no: Some(ver_no),
                                error: if cancelled { None } else { Some(msg) },
                                execution_backend: None,
                                active_vram_mb: None,
                                process_ram_mb: None,
                            },
                        );
                    }
                }

                if let Ok(mut g) = running_arc.lock() {
                    if g.as_ref().is_some_and(|r| r.report_id == rid_clone) {
                        *g = None;
                    }
                }
            })
            .map_err(|e| AppError::Platform(format!("Failed spawning intelligence thread: {}", e)))?;

        if let Ok(mut guard) = self.running.lock() {
            *guard = Some(RunningAnalysis {
                meeting_id,
                report_id,
                cancel_flag,
                active_pid,
                handle: Some(handle),
            });
        }

        Ok(pending_report)
    }

    pub fn shutdown(&self) {
        let taken = self.running.lock().ok().and_then(|mut g| g.take());
        if let Some(mut run) = taken {
            run.cancel_flag.store(true, Ordering::SeqCst);
            let pid = run.active_pid.swap(0, Ordering::SeqCst);
            force_kill_pid(pid);
            if let Some(h) = run.handle.take() {
                let _ = h.join();
            }
        }
    }

    pub fn get_bundle(
        &self,
        meeting_id: &str,
        preferred_report_id: Option<&str>,
    ) -> AppResult<MeetingIntelligenceBundle> {
        self.db.get_meeting_intelligence(meeting_id, preferred_report_id)
    }
}

impl Drop for IntelligenceManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn update_job_status(
    status_arc: &Arc<Mutex<IntelligenceJobStatus>>,
    app_handle: &Option<AppHandle>,
    next: IntelligenceJobStatus,
) {
    if let Ok(mut guard) = status_arc.lock() {
        *guard = next.clone();
    }
    if let Some(app) = app_handle {
        let _ = app.emit("intelligence://status", &next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::capture_repo::{
        FinalizeChunkRecord, NewAudioTrackRecord, NewMeetingRecord,
    };
    use crate::hardware::query_live_gpu_usage;

    #[test]
    #[ignore = "Full GTX 1650 sequential Whisper + ONNX CAM++ + Qwen2.5 CUDA end-to-end validation; run with --ignored"]
    fn end_to_end_sequential_whisper_and_qwen_cuda_pipeline() {
        let appdata = std::env::var("APPDATA").expect("APPDATA env");
        let rec_dir = std::path::PathBuf::from(&appdata)
            .join("com.meetmind.ai")
            .join("recordings")
            .join("0079b0ab-9088-479b-80ec-e3c68bbaaa60")
            .join("track_a");
        if !rec_dir.is_dir() {
            eprintln!("SKIP: real Meet dir not found at {:?}", rec_dir);
            return;
        }

        let tmp = std::env::temp_dir().join("meetmind_seq_cuda_e2e");
        let _ = std::fs::remove_dir_all(&tmp);
        let storage = StoragePaths::initialize(tmp.clone()).unwrap();
        let db = Arc::new(Database::open_at(&storage.db_path).unwrap());

        let mid = "m-seq-e2e";
        db.create_recording_meeting(&NewMeetingRecord {
            id: mid,
            title: "Real Meet Sequential CUDA Validation",
            platform_hint: Some("Google Meet"),
            started_at: "2026-12-02T12:00:00Z",
            qpc_origin: 0,
            qpc_frequency: 10_000_000,
            report_language: Some("en"),
            consent_acknowledged: true,
        })
        .unwrap();
        db.update_meeting_status(mid, "completed", Some("2026-12-02T12:02:00Z"), Some(50_000), None)
            .unwrap();
        db.insert_audio_track(&NewAudioTrackRecord {
            id: "t-seq-a",
            meeting_id: mid,
            track_role: "system_loopback",
            device_id: "spk",
            device_name: "Meet Tab Loopback",
            sample_rate: 48_000,
            channels: 2,
            sample_format: "f32le",
            file_path: "track_a",
            started_offset_ms: 0,
        })
        .unwrap();

        let seqs = [31i64, 32, 67, 68, 69];
        let mut offset_ms = 0i64;
        for (idx, seq) in seqs.iter().enumerate() {
            let wav = rec_dir.join(format!("chunk_{:06}.wav", seq));
            if !wav.is_file() {
                continue;
            }
            let meta = std::fs::metadata(&wav).unwrap();
            let mut hdr = [0u8; 44];
            {
                use std::io::Read;
                std::fs::File::open(&wav).unwrap().read_exact(&mut hdr).unwrap();
            }
            let channels = u16::from_le_bytes([hdr[22], hdr[23]]).max(1);
            let sample_rate = u32::from_le_bytes([hdr[24], hdr[25], hdr[26], hdr[27]]).max(1);
            let block_align = u16::from_le_bytes([hdr[32], hdr[33]]).max(2) as u64;
            let frames = meta.len().saturating_sub(44) / block_align;
            let dur_ms = ((frames * 1_000) / sample_rate as u64) as i64;
            let cid = format!("c-real-{}", seq);
            db.insert_audio_chunk_writing(
                &cid,
                mid,
                "t-seq-a",
                idx as i64,
                offset_ms,
                offset_ms * 10_000,
                Some(offset_ms as u64 * 48),
                sample_rate,
                channels,
                &wav.to_string_lossy(),
            )
            .unwrap();
            db.finalize_audio_chunk(&FinalizeChunkRecord {
                id: &cid,
                end_offset_ms: offset_ms + dur_ms,
                duration_ms: dur_ms,
                qpc_end_ticks: (offset_ms + dur_ms) * 10_000,
                device_pos_end_frames: Some((offset_ms + dur_ms) as u64 * 48),
                file_path: &wav.to_string_lossy(),
                byte_size: meta.len(),
                frame_count: frames,
                active_frames: frames,
                silent_frames: 0,
                dropped_frames: 0,
                drift_ppm: None,
                finalization_state: "finalized",
            })
            .unwrap();
            offset_ms += dur_ms;
        }

        let mut settings = db.get_settings().unwrap();
        settings.final_whisper_model = "ggml-large-v3-turbo-q5_0".to_string();
        settings.whisper_backend = "cuda".to_string();
        settings.speaker_diarization_enabled = true;
        settings.language_mode = "auto".to_string();
        settings.preferred_languages = vec!["en".into(), "bn".into(), "hi".into()];
        settings.llm_model = "qwen2.5-1.5b-instruct-q4_k_m".to_string();
        settings.llm_backend = "cuda".to_string();

        let vram_before_whisper = query_live_gpu_usage();
        let transcription = TranscriptionManager::new(db.clone(), storage.clone());
        let st_t0 = std::time::Instant::now();
        let st_snap = transcription
            .transcribe_recorded_meeting(mid, &settings, true, None)
            .expect("batch CUDA transcription");
        let st_elapsed_ms = st_t0.elapsed().as_millis();
        let vram_after_whisper_unload = query_live_gpu_usage();

        let spks = db.list_meeting_speakers(mid).unwrap();
        let segs = db.list_transcript_segments_for_meeting(mid).unwrap();
        eprintln!(
            "SEQ_E2E_STT elapsed_ms={} model={:?} backend={:?} diar_active={} spks={} segs={} stt_vram_mb={:?} vram_before={:?} vram_after_unload={:?}",
            st_elapsed_ms,
            st_snap.model_name,
            st_snap.execution_backend,
            st_snap.diarization_active,
            spks.len(),
            segs.len(),
            st_snap.active_vram_mb,
            vram_before_whisper.as_ref().map(|g| g.vram_used_mb),
            vram_after_whisper_unload.as_ref().map(|g| g.vram_used_mb),
        );
        for s in &segs {
            eprintln!(
                "  REAL_SEG [{}..{}] speaker={:?} conf={} lang={:?} | {}",
                s.start_offset_ms,
                s.end_offset_ms,
                s.speaker_name,
                s.speaker_confidence,
                s.detected_language,
                s.text
            );
        }
        assert_eq!(st_snap.execution_backend.as_deref(), Some("cuda"));
        assert!(!segs.is_empty());

        // Apply manual speaker correction before LLM intelligence extraction
        if let Some(target) = spks.iter().find(|s| s.cluster_label.as_deref() == Some("Speaker 2")) {
            let corr = db.assign_speaker_name(mid, &target.id, "Subhankar").unwrap();
            assert_eq!(corr.new_display_name, "Subhankar");
        }

        // Now run IntelligenceManager sequentially on CUDA and observe peak VRAM + clean report
        let intel_mgr = IntelligenceManager::new(db.clone(), storage.clone());
        let llm_t0 = std::time::Instant::now();
        let pending = intel_mgr
            .start_analysis(
                mid.to_string(),
                None,
                Some("en".to_string()),
                &settings,
                Some(&transcription),
                None,
            )
            .expect("start CUDA analysis");
        let mut peak_llm_vram_mb = 0u64;
        let mut peak_llm_ram_mb = 0u64;
        let mut final_backend = None;
        for _ in 0..240 {
            let j = intel_mgr.status();
            if let Some(v) = j.active_vram_mb {
                peak_llm_vram_mb = peak_llm_vram_mb.max(v);
            }
            if let Some(r) = j.process_ram_mb {
                peak_llm_ram_mb = peak_llm_ram_mb.max(r);
            }
            if j.execution_backend.is_some() {
                final_backend = j.execution_backend.clone();
            }
            if !j.active && matches!(j.state.as_str(), "completed" | "failed" | "cancelled") {
                assert_eq!(j.state, "completed", "LLM analysis failed: {:?}", j.error);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        let llm_elapsed_ms = llm_t0.elapsed().as_millis();
        let bundle = intel_mgr.get_bundle(mid, Some(&pending.id)).unwrap();
        let report = bundle.active_report.expect("active report");
        let vram_after_llm = query_live_gpu_usage();
        eprintln!(
            "SEQ_E2E_LLM elapsed_ms={} backend={:?} peak_vram_mb={} peak_ram_mb={} after_unload_vram={:?} summary_chars={}",
            llm_elapsed_ms,
            final_backend,
            peak_llm_vram_mb,
            peak_llm_ram_mb,
            vram_after_llm.as_ref().map(|g| g.vram_used_mb),
            report.executive_summary.as_deref().map(|s| s.len()).unwrap_or(0)
        );
        assert_eq!(final_backend.as_deref(), Some("cuda"));
        assert_eq!(report.status, "completed");
        assert!(peak_llm_vram_mb <= 3500, "Peak VRAM exceeded safe 4GB ceiling: {}", peak_llm_vram_mb);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

