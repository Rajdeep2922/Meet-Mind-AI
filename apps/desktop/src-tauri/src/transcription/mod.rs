pub mod diarization;
pub mod language;
pub mod models;
pub mod resampler;
pub mod translator;
pub mod vad;
pub mod whisper_sidecar;
pub mod worker;

use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crossbeam_channel::{bounded, Sender};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::database::AppSettings;
use crate::database::Database;
use crate::error::{AppError, AppResult};
use crate::storage::StoragePaths;
use crate::transcription::models::{
    inspect_model_readiness_with_backend, resolve_onnxruntime_dll, resolve_silero_vad_path,
    resolve_speaker_embedding_path, resolve_whisper_model_path,
    resolve_whisper_server_for_backend, ModelReadinessReport,
};
use crate::transcription::worker::{
    spawn_transcription_pipeline, ActiveTranscriptionRun, CHUNK_SIGNAL_QUEUE_CAPACITY,
};

#[derive(Debug, Clone)]
pub struct ChunkReadySignal {
    pub chunk_id: String,
    pub track_id: String,
    pub sequence_no: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveTranscriptionSnapshot {
    pub enabled: bool,
    pub state: String, // "idle" | "starting" | "active" | "delayed" | "degraded" | "models_missing" | "disabled"
    pub meeting_id: Option<String>,
    pub transcript_id: Option<String>,
    pub model_name: Option<String>,
    pub execution_backend: Option<String>,
    pub diarization_active: bool,
    pub detected_speaker_count: usize,
    pub active_vram_mb: Option<u64>,
    pub process_ram_mb: Option<u64>,
    pub language_mode: String,
    pub preferred_languages: Vec<String>,
    pub queued_windows: usize,
    pub processed_chunks: usize,
    pub emitted_segments: usize,
    pub deferred_chunks: usize,
    pub dropped_live_windows: usize,
    pub last_inference_ms: Option<i64>,
    pub avg_rtf: Option<f64>,
    pub processing_delay_ms: i64,
    pub warning: Option<String>,
    pub last_error: Option<String>,
}

impl Default for LiveTranscriptionSnapshot {
    fn default() -> Self {
        Self {
            enabled: false,
            state: "idle".to_string(),
            meeting_id: None,
            transcript_id: None,
            model_name: None,
            execution_backend: None,
            diarization_active: false,
            detected_speaker_count: 0,
            active_vram_mb: None,
            process_ram_mb: None,
            language_mode: "auto".to_string(),
            preferred_languages: vec!["en".into(), "hi".into(), "bn".into()],
            queued_windows: 0,
            processed_chunks: 0,
            emitted_segments: 0,
            deferred_chunks: 0,
            dropped_live_windows: 0,
            last_inference_ms: None,
            avg_rtf: None,
            processing_delay_ms: 0,
            warning: None,
            last_error: None,
        }
    }
}

pub struct TranscriptionManager {
    db: Arc<Database>,
    storage: StoragePaths,
    active: Mutex<Option<ActiveTranscriptionRun>>,
    draining: Mutex<Option<JoinHandle<()>>>,
    last_snapshot: Arc<Mutex<LiveTranscriptionSnapshot>>,
}

impl TranscriptionManager {
    pub fn new(db: Arc<Database>, storage: StoragePaths) -> Self {
        Self {
            db,
            storage,
            active: Mutex::new(None),
            draining: Mutex::new(None),
            last_snapshot: Arc::new(Mutex::new(LiveTranscriptionSnapshot::default())),
        }
    }

    pub fn readiness(&self, settings: &AppSettings) -> ModelReadinessReport {
        inspect_model_readiness_with_backend(
            &self.storage,
            &settings.live_whisper_model,
            &settings.whisper_backend,
        )
    }

    /// Starts live transcription for an active recording if enabled & assets are present.
    /// Returns an optional non-blocking chunk signal Sender for BoundedDiskWriter.
    /// Never prevents audio recording from starting when models are missing.
    pub fn start_for_meeting(
        &self,
        meeting_id: &str,
        settings: &AppSettings,
        app_handle: Option<AppHandle>,
    ) -> Option<Sender<ChunkReadySignal>> {
        self.stop_and_drain();

        if !settings.live_transcription_enabled {
            let snap = LiveTranscriptionSnapshot {
                enabled: false,
                state: "disabled".to_string(),
                meeting_id: Some(meeting_id.to_string()),
                language_mode: settings.language_mode.clone(),
                preferred_languages: settings.preferred_languages.clone(),
                warning: Some("Live transcription is disabled in Settings; audio recording continues.".to_string()),
                ..Default::default()
            };
            self.set_idle_snapshot(snap, &app_handle);
            return None;
        }

        let server_resolved =
            resolve_whisper_server_for_backend(&self.storage, &settings.whisper_backend);
        let ort_dll = resolve_onnxruntime_dll(Some(&self.storage));
        let vad_path = resolve_silero_vad_path(&self.storage);
        let model_path = resolve_whisper_model_path(&self.storage, &settings.live_whisper_model)
            .or_else(|| resolve_whisper_model_path(&self.storage, &settings.final_whisper_model));
        let speaker_emb_path = if settings.speaker_diarization_enabled {
            resolve_speaker_embedding_path(&self.storage)
        } else {
            None
        };

        let (Some((server_exe, _backend)), Some(_ort_dll), Some(vad_path), Some(model_path)) =
            (server_resolved, ort_dll, vad_path, model_path)
        else {
            let report = inspect_model_readiness_with_backend(
                &self.storage,
                &settings.live_whisper_model,
                &settings.whisper_backend,
            );
            let snap = LiveTranscriptionSnapshot {
                enabled: true,
                state: "models_missing".to_string(),
                meeting_id: Some(meeting_id.to_string()),
                model_name: Some(settings.live_whisper_model.clone()),
                language_mode: settings.language_mode.clone(),
                preferred_languages: settings.preferred_languages.clone(),
                warning: report.guidance,
                ..Default::default()
            };
            self.set_idle_snapshot(snap, &app_handle);
            return None;
        };

        let (sig_tx, sig_rx) = bounded::<ChunkReadySignal>(CHUNK_SIGNAL_QUEUE_CAPACITY);
        match spawn_transcription_pipeline(
            self.db.clone(),
            self.storage.clone(),
            meeting_id.to_string(),
            settings.clone(),
            server_exe,
            model_path,
            vad_path,
            speaker_emb_path,
            sig_rx,
            app_handle.clone(),
        ) {
            Ok(run) => {
                if let Ok(mut guard) = self.active.lock() {
                    *guard = Some(run);
                }
                Some(sig_tx)
            }
            Err(err) => {
                let snap = LiveTranscriptionSnapshot {
                    enabled: true,
                    state: "degraded".to_string(),
                    meeting_id: Some(meeting_id.to_string()),
                    model_name: Some(settings.live_whisper_model.clone()),
                    language_mode: settings.language_mode.clone(),
                    preferred_languages: settings.preferred_languages.clone(),
                    last_error: Some(err.to_string()),
                    warning: Some(format!(
                        "Live transcription could not initialize ({}); audio recording remains unaffected.",
                        err
                    )),
                    ..Default::default()
                };
                self.set_idle_snapshot(snap, &app_handle);
                None
            }
        }
    }

    pub fn stop_and_drain(&self) -> LiveTranscriptionSnapshot {
        self.join_draining();
        let taken = self.active.lock().ok().and_then(|mut g| g.take());
        if let Some(run) = taken {
            let final_snap = run.stop_and_drain(true);
            if let Ok(mut last) = self.last_snapshot.lock() {
                *last = final_snap.clone();
            }
            final_snap
        } else {
            self.snapshot()
        }
    }

    /// Signals active transcription to drain finalized tail chunks asynchronously so UI Stop stays responsive.
    pub fn begin_stop_drain(&self, app_handle: Option<AppHandle>) {
        self.join_draining();
        let taken = self.active.lock().ok().and_then(|mut g| g.take());
        let Some(run) = taken else {
            return;
        };

        let draining_snap = {
            let mut s = run.snapshot();
            s.state = "draining".to_string();
            s
        };
        self.set_idle_snapshot(draining_snap, &app_handle);

        let last_snap = self.last_snapshot.clone();
        let handle = std::thread::Builder::new()
            .name("mm-transcribe-drain".to_string())
            .spawn(move || {
                let final_snap = run.stop_and_drain(true);
                if let Ok(mut guard) = last_snap.lock() {
                    *guard = final_snap.clone();
                }
                if let Some(app) = app_handle {
                    let _ = app.emit("transcription://status", &final_snap);
                }
            })
            .ok();

        if let Ok(mut d) = self.draining.lock() {
            *d = handle;
        }
    }

    fn join_draining(&self) {
        let taken = self.draining.lock().ok().and_then(|mut g| g.take());
        if let Some(h) = taken {
            let _ = h.join();
        }
    }

    /// Re-runs or catches up transcription on an already recorded / crash-recovered meeting.
    pub fn transcribe_recorded_meeting(
        &self,
        meeting_id: &str,
        settings: &AppSettings,
        reprocess_from_scratch: bool,
        app_handle: Option<AppHandle>,
    ) -> AppResult<LiveTranscriptionSnapshot> {
        if self.active.lock().map(|g| g.is_some()).unwrap_or(false) {
            return Err(AppError::Validation(
                "Stop active live transcription before running manual batch catch-up.".to_string(),
            ));
        }

        let chosen_model_id = if reprocess_from_scratch
            && resolve_whisper_model_path(&self.storage, &settings.final_whisper_model).is_some()
        {
            settings.final_whisper_model.clone()
        } else {
            settings.live_whisper_model.clone()
        };

        let report = inspect_model_readiness_with_backend(
            &self.storage,
            &chosen_model_id,
            &settings.whisper_backend,
        );
        if !report.live_ready {
            return Err(AppError::Validation(report.guidance.unwrap_or_else(|| {
                "Whisper server, Silero VAD, or Whisper model missing.".to_string()
            })));
        }

        if reprocess_from_scratch {
            self.db.requeue_meeting_chunks_for_transcription(meeting_id)?;
        }

        let (server_exe, _) =
            resolve_whisper_server_for_backend(&self.storage, &settings.whisper_backend)
                .ok_or_else(|| AppError::NotFound("whisper-server.exe not found".to_string()))?;
        let vad_path = resolve_silero_vad_path(&self.storage)
            .ok_or_else(|| AppError::NotFound("silero_vad.onnx not found".to_string()))?;
        let model_path = resolve_whisper_model_path(&self.storage, &chosen_model_id)
            .ok_or_else(|| AppError::NotFound("Whisper model not found".to_string()))?;
        let speaker_emb_path = if settings.speaker_diarization_enabled {
            resolve_speaker_embedding_path(&self.storage)
        } else {
            None
        };

        let mut eff_settings = settings.clone();
        eff_settings.live_whisper_model = chosen_model_id;

        let (sig_tx, sig_rx) = bounded::<ChunkReadySignal>(CHUNK_SIGNAL_QUEUE_CAPACITY);
        let run = spawn_transcription_pipeline(
            self.db.clone(),
            self.storage.clone(),
            meeting_id.to_string(),
            eff_settings,
            server_exe,
            model_path,
            vad_path,
            speaker_emb_path,
            sig_rx,
            app_handle,
        )?;
        drop(sig_tx);
        let snap = run.stop_and_drain(true);
        if let Ok(mut last) = self.last_snapshot.lock() {
            *last = snap.clone();
        }
        Ok(snap)
    }

    pub fn snapshot(&self) -> LiveTranscriptionSnapshot {
        if let Ok(guard) = self.active.lock() {
            if let Some(run) = guard.as_ref() {
                return run.snapshot();
            }
        }
        self.last_snapshot
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    fn set_idle_snapshot(&self, snap: LiveTranscriptionSnapshot, app_handle: &Option<AppHandle>) {
        if let Some(app) = app_handle {
            let _ = app.emit("transcription://status", &snap);
        }
        if let Ok(mut last) = self.last_snapshot.lock() {
            *last = snap;
        }
    }
}
