use std::env;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::storage::StoragePaths;

pub const SILERO_VAD_FILENAME: &str = "silero_vad.onnx";
pub const SILERO_VAD_DOWNLOAD_URL: &str =
    "https://raw.githubusercontent.com/snakers4/silero-vad/master/src/silero_vad/data/silero_vad.onnx";
pub const SPEAKER_EMBEDDING_FILENAME: &str =
    "3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx";
pub const SPEAKER_EMBEDDING_DOWNLOAD_URL: &str =
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WhisperModelSpec {
    pub id: String,
    pub display_name: String,
    pub file_name: String,
    pub role: String,
    pub installed: bool,
    pub path: Option<String>,
    pub size_bytes: Option<u64>,
    pub download_url: String,
    pub license: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelReadinessReport {
    pub live_ready: bool,
    pub whisper_server_available: bool,
    pub whisper_server_path: Option<String>,
    pub whisper_cuda_available: bool,
    pub whisper_cpu_available: bool,
    pub active_whisper_backend: String,
    pub onnxruntime_available: bool,
    pub onnxruntime_path: Option<String>,
    pub silero_vad_available: bool,
    pub silero_vad_path: Option<String>,
    pub speaker_embedding_available: bool,
    pub speaker_embedding_path: Option<String>,
    pub models_dir: String,
    pub engines_dir: String,
    pub selected_live_model: String,
    pub selected_live_model_installed: bool,
    pub whisper_models: Vec<WhisperModelSpec>,
    pub guidance: Option<String>,
}

struct CatalogEntry {
    id: &'static str,
    display_name: &'static str,
    file_name: &'static str,
    role: &'static str,
    download_url: &'static str,
    license: &'static str,
    notes: &'static str,
}

const WHISPER_CATALOG: &[CatalogEntry] = &[
    CatalogEntry {
        id: "ggml-tiny-q5_1",
        display_name: "Whisper Tiny Multilingual Q5_1",
        file_name: "ggml-tiny-q5_1.bin",
        role: "live_fast",
        download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin",
        license: "MIT",
        notes: "~32 MB quantized multilingual model; lowest CPU load and latency on constrained laptops.",
    },
    CatalogEntry {
        id: "ggml-base-q5_1",
        display_name: "Whisper Base Multilingual Q5_1",
        file_name: "ggml-base-q5_1.bin",
        role: "live_balanced",
        download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base-q5_1.bin",
        license: "MIT",
        notes: "~57 MB quantized multilingual model; better English/Hindi/Bengali fidelity within live 8 GB RAM budget.",
    },
    CatalogEntry {
        id: "ggml-small-q5_1",
        display_name: "Whisper Small Multilingual Q5_1",
        file_name: "ggml-small-q5_1.bin",
        role: "live_accurate",
        download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
        license: "MIT",
        notes: "~190 MB quantized multilingual model; strong English/Hindi/Bengali fidelity (~2.0s/chunk on GTX 1650 CUDA).",
    },
    CatalogEntry {
        id: "ggml-large-v3-turbo-q5_0",
        display_name: "Whisper Large-v3-Turbo Q5_0",
        file_name: "ggml-large-v3-turbo-q5_0.bin",
        role: "post_meeting_candidate",
        download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
        license: "MIT",
        notes: "~547 MB distilled Large-v3 multilingual model; highest post-meeting accuracy on Bengali/Hindi/English.",
    },
];

pub fn candidate_model_dirs(storage: &StoragePaths) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(custom) = env::var("MEETMIND_MODELS_DIR") {
        if !custom.trim().is_empty() {
            dirs.push(PathBuf::from(custom));
        }
    }
    dirs.push(storage.models_dir.clone());
    if let Ok(exe) = env::current_exe() {
        for anc in exe.ancestors().skip(1).take(7) {
            let p1 = anc.join("models");
            if p1.is_dir() && !dirs.contains(&p1) {
                dirs.push(p1);
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        for anc in cwd.ancestors().take(5) {
            let candidate = anc.join("models");
            if candidate.is_dir() && !dirs.contains(&candidate) {
                dirs.push(candidate);
            }
        }
    }
    dirs
}

pub fn candidate_whisper_server_paths(storage: &StoragePaths) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(custom) = env::var("MEETMIND_WHISPER_DIR") {
        let p = PathBuf::from(custom);
        candidates.push(p.join("cuda").join("whisper-server.exe"));
        candidates.push(p.join("whisper-server.exe"));
        candidates.push(p.join("Release").join("whisper-server.exe"));
    }
    candidates.push(
        storage
            .data_root
            .join("engines")
            .join("whisper")
            .join("cuda")
            .join("whisper-server.exe"),
    );
    candidates.push(
        storage
            .data_root
            .join("engines")
            .join("whisper")
            .join("whisper-server.exe"),
    );
    candidates.push(
        storage
            .data_root
            .join("engines")
            .join("whisper")
            .join("Release")
            .join("whisper-server.exe"),
    );
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.join("whisper-server.exe"));
        }
        for anc in exe.ancestors().skip(1).take(7) {
            let cuda_bin = anc
                .join("engines")
                .join("whisper")
                .join("cuda")
                .join("whisper-server.exe");
            let release_bin = anc
                .join("engines")
                .join("whisper")
                .join("Release")
                .join("whisper-server.exe");
            let flat_bin = anc
                .join("engines")
                .join("whisper")
                .join("whisper-server.exe");
            for p in [cuda_bin, release_bin, flat_bin] {
                if !candidates.contains(&p) {
                    candidates.push(p);
                }
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        for anc in cwd.ancestors().take(5) {
            let cuda_bin = anc
                .join("engines")
                .join("whisper")
                .join("cuda")
                .join("whisper-server.exe");
            let release_bin = anc
                .join("engines")
                .join("whisper")
                .join("Release")
                .join("whisper-server.exe");
            let flat_bin = anc
                .join("engines")
                .join("whisper")
                .join("whisper-server.exe");
            for p in [cuda_bin, release_bin, flat_bin] {
                if !candidates.contains(&p) {
                    candidates.push(p);
                }
            }
        }
    }
    candidates
}

pub fn resolve_whisper_server_exe(storage: &StoragePaths) -> Option<PathBuf> {
    candidate_whisper_server_paths(storage)
        .into_iter()
        .find(|p| p.is_file())
}

pub fn resolve_whisper_cpu_fallback_exe(storage: &StoragePaths) -> Option<PathBuf> {
    candidate_whisper_server_paths(storage)
        .into_iter()
        .find(|p| p.is_file() && !p.to_string_lossy().to_lowercase().contains("cuda"))
}

pub fn resolve_whisper_cuda_exe(storage: &StoragePaths) -> Option<PathBuf> {
    candidate_whisper_server_paths(storage)
        .into_iter()
        .find(|p| p.is_file() && p.to_string_lossy().to_lowercase().contains("cuda"))
}

/// Resolves `(exe_path, actual_backend)` honoring `"auto" | "cuda" | "cpu"` with safe CPU fallback.
pub fn resolve_whisper_server_for_backend(
    storage: &StoragePaths,
    requested_backend: &str,
) -> Option<(PathBuf, String)> {
    match requested_backend.trim().to_lowercase().as_str() {
        "cpu" => resolve_whisper_cpu_fallback_exe(storage).map(|p| (p, "cpu".to_string())),
        "cuda" => resolve_whisper_cuda_exe(storage)
            .map(|p| (p, "cuda".to_string()))
            .or_else(|| resolve_whisper_cpu_fallback_exe(storage).map(|p| (p, "cpu".to_string()))),
        _ => resolve_whisper_cuda_exe(storage)
            .map(|p| (p, "cuda".to_string()))
            .or_else(|| resolve_whisper_cpu_fallback_exe(storage).map(|p| (p, "cpu".to_string()))),
    }
}

pub fn resolve_onnxruntime_dll(storage: Option<&StoragePaths>) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(custom) = env::var("ORT_DYLIB_PATH") {
        if !custom.trim().is_empty() {
            candidates.push(PathBuf::from(custom));
        }
    }
    if let Some(st) = storage {
        candidates.push(
            st.data_root
                .join("engines")
                .join("onnxruntime")
                .join("onnxruntime.dll"),
        );
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.join("onnxruntime.dll"));
        }
        for anc in exe.ancestors().skip(1).take(7) {
            let p = anc
                .join("engines")
                .join("onnxruntime")
                .join("onnxruntime.dll");
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        for anc in cwd.ancestors().take(6) {
            let p = anc
                .join("engines")
                .join("onnxruntime")
                .join("onnxruntime.dll");
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

pub fn resolve_silero_vad_path(storage: &StoragePaths) -> Option<PathBuf> {
    candidate_model_dirs(storage)
        .into_iter()
        .map(|d| d.join(SILERO_VAD_FILENAME))
        .find(|p| p.is_file())
}

pub fn resolve_speaker_embedding_path(storage: &StoragePaths) -> Option<PathBuf> {
    candidate_model_dirs(storage)
        .into_iter()
        .map(|d| d.join(SPEAKER_EMBEDDING_FILENAME))
        .find(|p| p.is_file())
}

pub fn model_file_name_for_id(model_id: &str) -> String {
    let clean = model_id.trim();
    if clean.ends_with(".bin") {
        clean.to_string()
    } else {
        format!("{}.bin", clean)
    }
}

pub fn resolve_whisper_model_path(storage: &StoragePaths, model_id: &str) -> Option<PathBuf> {
    let fname = model_file_name_for_id(model_id);
    candidate_model_dirs(storage)
        .into_iter()
        .map(|d| d.join(&fname))
        .find(|p| p.is_file())
}

pub fn inspect_model_readiness(
    storage: &StoragePaths,
    selected_live_model: &str,
) -> ModelReadinessReport {
    inspect_model_readiness_with_backend(storage, selected_live_model, "auto")
}

pub fn inspect_model_readiness_with_backend(
    storage: &StoragePaths,
    selected_live_model: &str,
    whisper_backend: &str,
) -> ModelReadinessReport {
    let resolved = resolve_whisper_server_for_backend(storage, whisper_backend);
    let server_path = resolved.as_ref().map(|(p, _)| p.clone());
    let active_whisper_backend = resolved
        .as_ref()
        .map(|(_, b)| b.clone())
        .unwrap_or_else(|| "cpu".to_string());
    let whisper_cuda_available = resolve_whisper_cuda_exe(storage).is_some();
    let whisper_cpu_available = resolve_whisper_cpu_fallback_exe(storage).is_some();
    let ort_path = resolve_onnxruntime_dll(Some(storage));
    let vad_path = resolve_silero_vad_path(storage);
    let speaker_emb_path = resolve_speaker_embedding_path(storage);
    let selected_path = resolve_whisper_model_path(storage, selected_live_model);

    let models_dir = candidate_model_dirs(storage)
        .into_iter()
        .find(|d| d.is_dir())
        .unwrap_or_else(|| storage.models_dir.clone());
    let engines_dir = server_path
        .as_ref()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| storage.data_root.join("engines").join("whisper"));

    let whisper_models: Vec<WhisperModelSpec> = WHISPER_CATALOG
        .iter()
        .map(|entry| {
            let found = resolve_whisper_model_path(storage, entry.id);
            let size_bytes = found
                .as_ref()
                .and_then(|p| fs::metadata(p).ok())
                .map(|m| m.len());
            WhisperModelSpec {
                id: entry.id.to_string(),
                display_name: entry.display_name.to_string(),
                file_name: entry.file_name.to_string(),
                role: entry.role.to_string(),
                installed: found.is_some(),
                path: found.map(|p| p.to_string_lossy().to_string()),
                size_bytes,
                download_url: entry.download_url.to_string(),
                license: entry.license.to_string(),
                notes: entry.notes.to_string(),
            }
        })
        .collect();

    let mut missing = Vec::new();
    if server_path.is_none() {
        missing.push(format!(
            "whisper-server.exe not found (checked {})",
            engines_dir.display()
        ));
    }
    if ort_path.is_none() {
        missing.push("onnxruntime.dll not found under engines/onnxruntime/".to_string());
    }
    if vad_path.is_none() {
        missing.push(format!(
            "{} not found in {}",
            SILERO_VAD_FILENAME,
            models_dir.display()
        ));
    }
    if selected_path.is_none() {
        missing.push(format!(
            "Whisper model {} not found in {}",
            model_file_name_for_id(selected_live_model),
            models_dir.display()
        ));
    }

    let guidance = if missing.is_empty() {
        None
    } else {
        Some(format!(
            "Audio recording still works independently, but live transcription requires missing local assets: {}. Open Settings -> AI Models or Readiness to download/verify local models.",
            missing.join("; ")
        ))
    };

    ModelReadinessReport {
        live_ready: server_path.is_some()
            && ort_path.is_some()
            && vad_path.is_some()
            && selected_path.is_some(),
        whisper_server_available: server_path.is_some(),
        whisper_server_path: server_path.map(|p| p.to_string_lossy().to_string()),
        whisper_cuda_available,
        whisper_cpu_available,
        active_whisper_backend,
        onnxruntime_available: ort_path.is_some(),
        onnxruntime_path: ort_path.map(|p| p.to_string_lossy().to_string()),
        silero_vad_available: vad_path.is_some(),
        silero_vad_path: vad_path.map(|p| p.to_string_lossy().to_string()),
        speaker_embedding_available: speaker_emb_path.is_some(),
        speaker_embedding_path: speaker_emb_path.map(|p| p.to_string_lossy().to_string()),
        models_dir: models_dir.to_string_lossy().to_string(),
        engines_dir: engines_dir.to_string_lossy().to_string(),
        selected_live_model: selected_live_model.to_string(),
        selected_live_model_installed: selected_path.is_some(),
        whisper_models,
        guidance,
    }
}

/// Explicit user-triggered download for Silero VAD or multilingual Whisper GGML models.
pub fn download_model_asset(storage: &StoragePaths, asset_id: &str) -> AppResult<PathBuf> {
    let (file_name, url) = if asset_id == "silero_vad" || asset_id == SILERO_VAD_FILENAME {
        (SILERO_VAD_FILENAME, SILERO_VAD_DOWNLOAD_URL)
    } else if asset_id == "speaker_embedding" || asset_id == SPEAKER_EMBEDDING_FILENAME {
        (SPEAKER_EMBEDDING_FILENAME, SPEAKER_EMBEDDING_DOWNLOAD_URL)
    } else if let Some(entry) = WHISPER_CATALOG.iter().find(|e| e.id == asset_id) {
        (entry.file_name, entry.download_url)
    } else {
        return Err(AppError::Validation(format!(
            "Unknown local model identifier: {}",
            asset_id
        )));
    };

    let target_dir = if storage.models_dir.exists() {
        storage.models_dir.clone()
    } else {
        fs::create_dir_all(&storage.models_dir)?;
        storage.models_dir.clone()
    };

    let final_path = target_dir.join(file_name);
    if final_path.is_file() {
        return Ok(final_path);
    }
    let part_path = target_dir.join(format!("{}.part", file_name));

    let resp = ureq::get(url)
        .call()
        .map_err(|e| AppError::Platform(format!("Failed downloading {}: {}", file_name, e)))?;

    let mut reader = resp.into_body().into_reader();
    let mut out = File::create(&part_path)?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut total_bytes: u64 = 0;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        total_bytes += n as u64;
    }
    out.flush()?;
    out.sync_all()?;
    drop(out);

    if total_bytes < 100_000 {
        let _ = fs::remove_file(&part_path);
        return Err(AppError::Platform(format!(
            "Downloaded {} was unexpectedly tiny ({} bytes); aborted.",
            file_name, total_bytes
        )));
    }

    fs::rename(&part_path, &final_path)?;
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_cuda_and_cpu_fallback_whisper_backends() {
        let tmp = std::env::temp_dir().join("meetmind_models_backend_test");
        let _ = fs::remove_dir_all(&tmp);
        let storage = StoragePaths::initialize(tmp.clone()).unwrap();

        let auto_res = resolve_whisper_server_for_backend(&storage, "auto");
        let cpu_res = resolve_whisper_server_for_backend(&storage, "cpu");

        assert!(cpu_res.is_some(), "CPU whisper-server.exe fallback must resolve");
        assert_eq!(cpu_res.as_ref().unwrap().1, "cpu");
        assert!(
            !cpu_res.as_ref().unwrap().0.to_string_lossy().to_lowercase().contains("cuda"),
            "CPU backend must not point to CUDA binary"
        );

        let report = inspect_model_readiness_with_backend(&storage, "ggml-tiny-q5_1", "auto");
        assert!(report.whisper_cpu_available);
        if report.whisper_cuda_available {
            assert_eq!(auto_res.as_ref().unwrap().1, "cuda");
            assert_eq!(report.active_whisper_backend, "cuda");
        } else {
            assert_eq!(auto_res.as_ref().unwrap().1, "cpu");
            assert_eq!(report.active_whisper_backend, "cpu");
        }
        assert!(report.speaker_embedding_available);
        assert!(report.silero_vad_available);

        let _ = fs::remove_dir_all(&tmp);
    }
}

