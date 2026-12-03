use std::collections::HashMap;
use std::env;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::error::{AppError, AppResult};
use crate::storage::StoragePaths;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelSpec {
    pub id: String,
    pub display_name: String,
    pub file_name: String,
    pub role: String,
    pub installed: bool,
    pub path: Option<String>,
    pub size_bytes: Option<u64>,
    pub estimated_ram_mb: u64,
    pub download_url: String,
    pub license: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelligenceReadinessReport {
    pub ready: bool,
    pub cpu_server_available: bool,
    pub cpu_server_path: Option<String>,
    pub cuda_server_available: bool,
    pub cuda_server_path: Option<String>,
    pub vulkan_server_available: bool,
    pub vulkan_server_path: Option<String>,
    pub models_dir: String,
    pub engines_dir: String,
    pub selected_model: String,
    pub selected_backend: String,
    pub selected_model_installed: bool,
    pub llm_models: Vec<LlmModelSpec>,
    pub guidance: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDownloadProgress {
    pub asset_id: String,
    pub status: String, // "downloading" | "verifying" | "completed" | "cancelled" | "failed"
    pub bytes_downloaded: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<f32>,
    pub message: Option<String>,
}

struct LlmCatalogEntry {
    id: &'static str,
    display_name: &'static str,
    file_name: &'static str,
    role: &'static str,
    estimated_ram_mb: u64,
    download_url: &'static str,
    license: &'static str,
    notes: &'static str,
}

const LLM_CATALOG: &[LlmCatalogEntry] = &[
    LlmCatalogEntry {
        id: "qwen2.5-1.5b-instruct-q4_k_m",
        display_name: "Qwen2.5-1.5B-Instruct Q4_K_M",
        file_name: "qwen2.5-1.5b-instruct-q4_k_m.gguf",
        role: "default",
        estimated_ram_mb: 1450,
        download_url: "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/main/qwen2.5-1.5b-instruct-q4_k_m.gguf",
        license: "Apache-2.0",
        notes: "~1.04 GiB GGUF; default model for 8 GB RAM laptops (CPU AVX2, fast ~2.9s load; see limitations on pure Bengali).",
    },
    LlmCatalogEntry {
        id: "qwen2.5-3b-instruct-q4_k_m",
        display_name: "Qwen2.5-3B-Instruct Q4_K_M",
        file_name: "qwen2.5-3b-instruct-q4_k_m.gguf",
        role: "optional_high_ram",
        estimated_ram_mb: 2450,
        download_url: "https://huggingface.co/Qwen/Qwen2.5-3B-Instruct-GGUF/resolve/main/qwen2.5-3b-instruct-q4_k_m.gguf",
        license: "Apache-2.0",
        notes: "~1.96 GiB GGUF; optional higher-capacity model (~3.0 GB RSS, ~46s cold load on CPU; stronger code-switched EN-HI).",
    },
];

pub fn candidate_llama_server_paths(storage: &StoragePaths, variant: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(custom) = env::var("MEETMIND_LLAMA_DIR") {
        let base = PathBuf::from(custom);
        out.push(base.join(variant).join("llama-server.exe"));
        out.push(base.join("llama-server.exe"));
    }
    out.push(
        storage
            .data_root
            .join("engines")
            .join("llama")
            .join(variant)
            .join("llama-server.exe"),
    );
    out.push(
        storage
            .data_root
            .join("engines")
            .join("llama")
            .join("llama-server.exe"),
    );
    if let Ok(exe) = env::current_exe() {
        for anc in exe.ancestors().skip(1).take(7) {
            let p1 = anc
                .join("engines")
                .join("llama")
                .join(variant)
                .join("llama-server.exe");
            let p2 = anc
                .join("engines")
                .join("llama")
                .join("llama-server.exe");
            if !out.contains(&p1) {
                out.push(p1);
            }
            if !out.contains(&p2) {
                out.push(p2);
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        for anc in cwd.ancestors().take(6) {
            let p1 = anc
                .join("engines")
                .join("llama")
                .join(variant)
                .join("llama-server.exe");
            if !out.contains(&p1) {
                out.push(p1);
            }
        }
    }
    out
}

pub fn resolve_llama_server_exe(storage: &StoragePaths, requested_backend: &str) -> Option<(PathBuf, String)> {
    let cpu = candidate_llama_server_paths(storage, "cpu")
        .into_iter()
        .find(|p| p.is_file());
    let cuda = candidate_llama_server_paths(storage, "cuda")
        .into_iter()
        .find(|p| p.is_file());
    let vulkan = candidate_llama_server_paths(storage, "vulkan")
        .into_iter()
        .find(|p| p.is_file());

    resolve_llama_server_from_candidates(cpu, cuda, vulkan, requested_backend)
}

fn resolve_llama_server_from_candidates(
    cpu: Option<PathBuf>,
    cuda: Option<PathBuf>,
    vulkan: Option<PathBuf>,
    requested_backend: &str,
) -> Option<(PathBuf, String)> {
    match requested_backend {
        "cuda" => {
            if let Some(cu) = cuda {
                return Some((cu, "cuda".to_string()));
            }
            cpu.map(|c| (c, "cpu".to_string()))
        }
        "vulkan" => {
            if let Some(v) = vulkan {
                return Some((v, "vulkan".to_string()));
            }
            cpu.map(|c| (c, "cpu".to_string()))
        }
        // Default / CPU / auto: always use CPU AVX2 (Vulkan deadlocked on dual-GPU AMD+NVIDIA)
        _ => cpu.map(|c| (c, "cpu".to_string())),
    }
}

pub fn llm_file_name_for_id(model_id: &str) -> String {
    let clean = model_id.trim();
    if clean.ends_with(".gguf") {
        clean.to_string()
    } else {
        format!("{}.gguf", clean)
    }
}

pub fn resolve_llm_model_path(storage: &StoragePaths, model_id: &str) -> Option<PathBuf> {
    let fname = llm_file_name_for_id(model_id);
    crate::transcription::models::candidate_model_dirs(storage)
        .into_iter()
        .map(|d| d.join(&fname))
        .find(|p| p.is_file())
}

/// Validates GGUF header magic bytes (`GGUF`) and non-trivial file size.
pub fn verify_gguf_integrity(path: &Path) -> AppResult<u64> {
    let meta = fs::metadata(path)?;
    if meta.len() < 1_048_576 {
        return Err(AppError::Validation(format!(
            "GGUF model {} is too small ({} bytes) to be valid.",
            path.display(),
            meta.len()
        )));
    }
    let mut f = File::open(path)?;
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic)?;
    if &magic != b"GGUF" {
        return Err(AppError::Validation(format!(
            "Invalid GGUF magic bytes in {} (expected GGUF).",
            path.display()
        )));
    }
    Ok(meta.len())
}

pub fn inspect_intelligence_readiness(
    storage: &StoragePaths,
    selected_model: &str,
    selected_backend: &str,
) -> IntelligenceReadinessReport {
    let cpu_path = candidate_llama_server_paths(storage, "cpu")
        .into_iter()
        .find(|p| p.is_file());
    let cuda_path = candidate_llama_server_paths(storage, "cuda")
        .into_iter()
        .find(|p| p.is_file());
    let vulkan_path = candidate_llama_server_paths(storage, "vulkan")
        .into_iter()
        .find(|p| p.is_file());
    let resolved_server = resolve_llama_server_exe(storage, selected_backend);
    let selected_path = resolve_llm_model_path(storage, selected_model);

    let models_dir = crate::transcription::models::candidate_model_dirs(storage)
        .into_iter()
        .find(|d| d.is_dir())
        .unwrap_or_else(|| storage.models_dir.clone());
    let engines_dir = resolved_server
        .as_ref()
        .and_then(|(p, _)| p.parent())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| storage.data_root.join("engines").join("llama"));

    let llm_models: Vec<LlmModelSpec> = LLM_CATALOG
        .iter()
        .map(|entry| {
            let found = resolve_llm_model_path(storage, entry.id);
            let size_bytes = found
                .as_ref()
                .and_then(|p| fs::metadata(p).ok())
                .map(|m| m.len());
            LlmModelSpec {
                id: entry.id.to_string(),
                display_name: entry.display_name.to_string(),
                file_name: entry.file_name.to_string(),
                role: entry.role.to_string(),
                installed: found.is_some(),
                path: found.map(|p| p.to_string_lossy().to_string()),
                size_bytes,
                estimated_ram_mb: entry.estimated_ram_mb,
                download_url: entry.download_url.to_string(),
                license: entry.license.to_string(),
                notes: entry.notes.to_string(),
            }
        })
        .collect();

    let mut missing = Vec::new();
    if resolved_server.is_none() {
        missing.push(format!("llama-server.exe not found under {}", engines_dir.display()));
    }
    if selected_path.is_none() {
        missing.push(format!(
            "LLM weights {} not found in {}",
            llm_file_name_for_id(selected_model),
            models_dir.display()
        ));
    }

    let guidance = if missing.is_empty() {
        None
    } else {
        Some(format!(
            "Post-meeting AI analysis requires missing local assets: {}. Audio recording & transcription remain unaffected.",
            missing.join("; ")
        ))
    };

    IntelligenceReadinessReport {
        ready: resolved_server.is_some() && selected_path.is_some(),
        cpu_server_available: cpu_path.is_some(),
        cpu_server_path: cpu_path.map(|p| p.to_string_lossy().to_string()),
        cuda_server_available: cuda_path.is_some(),
        cuda_server_path: cuda_path.map(|p| p.to_string_lossy().to_string()),
        vulkan_server_available: vulkan_path.is_some(),
        vulkan_server_path: vulkan_path.map(|p| p.to_string_lossy().to_string()),
        models_dir: models_dir.to_string_lossy().to_string(),
        engines_dir: engines_dir.to_string_lossy().to_string(),
        selected_model: selected_model.to_string(),
        selected_backend: selected_backend.to_string(),
        selected_model_installed: selected_path.is_some(),
        llm_models,
        guidance,
    }
}

/// Coordinates cancellable, progress-reporting local GGUF downloads.
pub struct LlmDownloadCoordinator {
    active: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl Default for LlmDownloadCoordinator {
    fn default() -> Self {
        Self {
            active: Mutex::new(HashMap::new()),
        }
    }
}

impl LlmDownloadCoordinator {
    pub fn cancel(&self, asset_id: &str) -> bool {
        if let Ok(guard) = self.active.lock() {
            if let Some(flag) = guard.get(asset_id) {
                flag.store(true, Ordering::SeqCst);
                return true;
            }
        }
        false
    }

    pub fn download_gguf_with_progress(
        &self,
        storage: &StoragePaths,
        asset_id: &str,
        app_handle: Option<&AppHandle>,
    ) -> AppResult<PathBuf> {
        let entry = LLM_CATALOG
            .iter()
            .find(|e| e.id == asset_id)
            .ok_or_else(|| AppError::Validation(format!("Unknown LLM model id: {}", asset_id)))?;

        if !storage.models_dir.exists() {
            fs::create_dir_all(&storage.models_dir)?;
        }

        let final_path = storage.models_dir.join(entry.file_name);
        if final_path.is_file() {
            verify_gguf_integrity(&final_path)?;
            return Ok(final_path);
        }

        let cancel_flag = Arc::new(AtomicBool::new(false));
        {
            let mut guard = self
                .active
                .lock()
                .map_err(|_| AppError::Platform("Download coordinator poisoned".to_string()))?;
            if guard.contains_key(asset_id) {
                return Err(AppError::Validation(format!(
                    "Download already active for {}",
                    asset_id
                )));
            }
            guard.insert(asset_id.to_string(), cancel_flag.clone());
        }

        let part_path = storage.models_dir.join(format!("{}.part", entry.file_name));
        let res = run_cancellable_download(
            entry.id,
            entry.download_url,
            &part_path,
            &final_path,
            &cancel_flag,
            app_handle,
        );

        if let Ok(mut guard) = self.active.lock() {
            guard.remove(asset_id);
        }
        res
    }
}

fn run_cancellable_download(
    asset_id: &str,
    url: &str,
    part_path: &Path,
    final_path: &Path,
    cancel_flag: &AtomicBool,
    app_handle: Option<&AppHandle>,
) -> AppResult<PathBuf> {
    let resp = ureq::get(url)
        .call()
        .map_err(|e| AppError::Platform(format!("Download request failed for {}: {}", asset_id, e)))?;

    let total_bytes = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());

    let mut reader = resp.into_body().into_reader();
    let mut out = File::create(part_path)?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let mut last_emit_mb: u64 = 0;

    loop {
        if cancel_flag.load(Ordering::SeqCst) {
            drop(out);
            let _ = fs::remove_file(part_path);
            emit_dl_progress(
                app_handle,
                ModelDownloadProgress {
                    asset_id: asset_id.to_string(),
                    status: "cancelled".to_string(),
                    bytes_downloaded: downloaded,
                    total_bytes,
                    percent: total_bytes.map(|t| (downloaded as f32 * 100.0) / t.max(1) as f32),
                    message: Some("Download cancelled by user.".to_string()),
                },
            );
            return Err(AppError::Validation("Model download cancelled by user".to_string()));
        }

        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        downloaded += n as u64;

        let cur_mb = downloaded / (4 * 1024 * 1024);
        if cur_mb > last_emit_mb {
            last_emit_mb = cur_mb;
            emit_dl_progress(
                app_handle,
                ModelDownloadProgress {
                    asset_id: asset_id.to_string(),
                    status: "downloading".to_string(),
                    bytes_downloaded: downloaded,
                    total_bytes,
                    percent: total_bytes.map(|t| (downloaded as f32 * 100.0) / t.max(1) as f32),
                    message: None,
                },
            );
        }
    }

    out.flush()?;
    out.sync_all()?;
    drop(out);

    if let Some(expected) = total_bytes {
        if downloaded != expected {
            let _ = fs::remove_file(part_path);
            return Err(AppError::Platform(format!(
                "Incomplete download for {} ({} of {} bytes).",
                asset_id, downloaded, expected
            )));
        }
    }

    emit_dl_progress(
        app_handle,
        ModelDownloadProgress {
            asset_id: asset_id.to_string(),
            status: "verifying".to_string(),
            bytes_downloaded: downloaded,
            total_bytes,
            percent: Some(100.0),
            message: Some("Verifying GGUF header...".to_string()),
        },
    );

    if let Err(err) = verify_gguf_integrity(part_path) {
        let _ = fs::remove_file(part_path);
        return Err(err);
    }

    fs::rename(part_path, final_path)?;
    emit_dl_progress(
        app_handle,
        ModelDownloadProgress {
            asset_id: asset_id.to_string(),
            status: "completed".to_string(),
            bytes_downloaded: downloaded,
            total_bytes,
            percent: Some(100.0),
            message: None,
        },
    );
    Ok(final_path.to_path_buf())
}

fn emit_dl_progress(app_handle: Option<&AppHandle>, progress: ModelDownloadProgress) {
    if let Some(app) = app_handle {
        let _ = app.emit("intelligence://download-progress", &progress);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_cpu_by_default_and_cuda_when_requested_with_cpu_fallback() {
        let cpu_exe = PathBuf::from("cpu/llama-server.exe");
        let cuda_exe = PathBuf::from("cuda/llama-server.exe");
        let vulkan_exe = PathBuf::from("vulkan/llama-server.exe");

        // When cuda is absent, requesting "cuda" falls back cleanly to "cpu"
        let (p_fb, b_fb) = resolve_llama_server_from_candidates(
            Some(cpu_exe.clone()),
            None,
            Some(vulkan_exe.clone()),
            "cuda",
        )
        .expect("fallback cpu");
        assert_eq!(b_fb, "cpu");
        assert_eq!(p_fb, cpu_exe);

        // Even with cuda and vulkan present, "cpu" and "auto" MUST resolve "cpu"
        let (p_def, b_def) = resolve_llama_server_from_candidates(
            Some(cpu_exe.clone()),
            Some(cuda_exe.clone()),
            Some(vulkan_exe.clone()),
            "cpu",
        )
        .expect("default cpu");
        assert_eq!(b_def, "cpu");
        assert_eq!(p_def, cpu_exe);

        let (_, b_auto) = resolve_llama_server_from_candidates(
            Some(cpu_exe.clone()),
            Some(cuda_exe.clone()),
            Some(vulkan_exe.clone()),
            "auto",
        )
        .expect("auto cpu");
        assert_eq!(b_auto, "cpu");

        // Explicit "cuda" resolves "cuda"
        let (p_cu, b_cu) = resolve_llama_server_from_candidates(
            Some(cpu_exe),
            Some(cuda_exe.clone()),
            Some(vulkan_exe),
            "cuda",
        )
        .expect("explicit cuda");
        assert_eq!(b_cu, "cuda");
        assert_eq!(p_cu, cuda_exe);
    }
}
