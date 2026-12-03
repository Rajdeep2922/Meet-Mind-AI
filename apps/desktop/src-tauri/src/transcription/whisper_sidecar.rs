use std::collections::HashMap;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::transcription::resampler::encode_16k_mono_pcm16_wav;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Deserialize)]
pub struct WhisperServerSegment {
    pub start: f64,
    pub end: f64,
    pub text: String,
    #[serde(default)]
    pub avg_logprob: Option<f64>,
    #[serde(default)]
    pub no_speech_prob: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
struct WhisperServerResponse {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub detected_language: Option<String>,
    #[serde(default)]
    pub detected_language_probability: Option<f32>,
    #[serde(default)]
    pub language_probabilities: HashMap<String, f32>,
    #[serde(default)]
    pub segments: Vec<WhisperServerSegment>,
}

#[derive(Debug, Clone)]
pub struct WhisperInferenceOutput {
    pub full_text: String,
    pub detected_language: Option<String>,
    pub detected_language_probability: Option<f32>,
    pub language_probabilities: HashMap<String, f32>,
    pub segments: Vec<WhisperServerSegment>,
    pub inference_ms: i64,
}

pub struct WhisperSidecar {
    server_exe: PathBuf,
    model_path: PathBuf,
    threads: usize,
    port: u16,
    child: Option<Child>,
    active_pid: Option<Arc<AtomicU32>>,
    agent: ureq::Agent,
    is_cuda: bool,
}

impl WhisperSidecar {
    pub fn start(server_exe: PathBuf, model_path: PathBuf, threads: usize) -> AppResult<Self> {
        Self::start_tracked(server_exe, model_path, threads, None)
    }

    pub fn start_tracked(
        server_exe: PathBuf,
        model_path: PathBuf,
        threads: usize,
        active_pid: Option<Arc<AtomicU32>>,
    ) -> AppResult<Self> {
        let port = pick_ephemeral_port()?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(90)))
            .build()
            .into();
        let is_cuda = server_exe
            .to_string_lossy()
            .to_lowercase()
            .contains("cuda");

        let mut sidecar = Self {
            server_exe,
            model_path,
            threads: threads.clamp(2, 8),
            port,
            child: None,
            active_pid,
            agent,
            is_cuda,
        };
        sidecar.spawn_and_wait_ready()?;
        Ok(sidecar)
    }

    pub fn active_backend(&self) -> &'static str {
        if self.is_cuda {
            "cuda"
        } else {
            "cpu"
        }
    }

    pub fn child_pid(&self) -> Option<u32> {
        self.child.as_ref().map(|c| c.id())
    }

    pub fn model_path(&self) -> &Path {
        &self.model_path
    }

    fn spawn_and_wait_ready(&mut self) -> AppResult<()> {
        let mut cmd = Command::new(&self.server_exe);
        if let Some(parent) = self.server_exe.parent() {
            cmd.current_dir(parent);
        }
        let is_cuda_build = self.is_cuda;
        let model_name_lower = self
            .model_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();
        cmd.arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(self.port.to_string())
            .arg("-m")
            .arg(&self.model_path)
            .arg("-t")
            .arg(self.threads.to_string())
            .arg("-l")
            .arg("auto")
            .arg("--no-fallback")
            .arg("--suppress-nst");
        // Cap audio context to 704 frames (~14.08s, exceeding VAD 12.24s window cap) for large/medium models
        // to cut GTX 1650 encoder inference by ~2.5x without truncating voiced windows.
        if model_name_lower.contains("large") || model_name_lower.contains("medium") {
            cmd.arg("-ac").arg("704");
        }
        if is_cuda_build {
            // Avoid slow non-tensor-core flash-attn fallback on Turing GTX 1650 (~2s vs 62s).
            cmd.arg("-nfa");
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| {
            AppError::Platform(format!(
                "Failed spawning whisper-server ({}): {}",
                self.server_exe.display(),
                e
            ))
        })?;
        if let Some(ref pid_slot) = self.active_pid {
            pid_slot.store(child.id(), Ordering::SeqCst);
        }

        let health_url = format!("http://127.0.0.1:{}/", self.port);
        // Allow up to 60s for cold CUDA driver/model initialization (~26s measured on GTX 1650).
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(AppError::Platform(format!(
                    "whisper-server exited early with status {}",
                    status
                )));
            }
            if let Ok(resp) = self.agent.get(&health_url).call() {
                if resp.status().as_u16() < 500 {
                    self.child = Some(child);
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(120));
        }

        let _ = child.kill();
        let _ = child.wait();
        Err(AppError::Platform(
            "Timed out waiting for whisper-server HTTP endpoint readiness".to_string(),
        ))
    }

    pub fn ensure_alive(&mut self) -> AppResult<()> {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => return Ok(()),
                Ok(Some(_)) | Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    self.child = None;
                }
            }
        }
        self.port = pick_ephemeral_port()?;
        self.spawn_and_wait_ready()
    }

    pub fn infer_samples_16k(
        &mut self,
        samples_16k: &[f32],
        language_hint: &str,
    ) -> AppResult<WhisperInferenceOutput> {
        self.infer_samples_16k_with_prompt(samples_16k, language_hint, None)
    }

    pub fn infer_samples_16k_with_prompt(
        &mut self,
        samples_16k: &[f32],
        language_hint: &str,
        prompt: Option<&str>,
    ) -> AppResult<WhisperInferenceOutput> {
        self.ensure_alive()?;
        let wav_bytes = encode_16k_mono_pcm16_wav(samples_16k);
        let started = Instant::now();

        match self.post_inference(&wav_bytes, language_hint, prompt) {
            Ok(mut out) => {
                out.inference_ms = started.elapsed().as_millis() as i64;
                Ok(out)
            }
            Err(first_err) => {
                // Retry once after recycling sidecar if transport/crash happened
                self.stop();
                self.port = pick_ephemeral_port()?;
                if self.spawn_and_wait_ready().is_err() {
                    return Err(first_err);
                }
                let retry_start = Instant::now();
                let mut out = self.post_inference(&wav_bytes, language_hint, prompt)?;
                out.inference_ms = retry_start.elapsed().as_millis() as i64;
                Ok(out)
            }
        }
    }

    fn post_inference(
        &self,
        wav_bytes: &[u8],
        language_hint: &str,
        prompt: Option<&str>,
    ) -> AppResult<WhisperInferenceOutput> {
        let boundary = format!("----MeetMindBoundary{}", uuid::Uuid::new_v4().simple());
        let mut body: Vec<u8> = Vec::with_capacity(wav_bytes.len() + 1024);

        let write_field = |buf: &mut Vec<u8>, name: &str, val: &str| {
            let _ = write!(
                buf,
                "--{}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{}\r\n",
                boundary, name, val
            );
        };

        write_field(&mut body, "response_format", "verbose_json");
        write_field(&mut body, "temperature", "0.0");
        write_field(&mut body, "translate", "false");
        write_field(&mut body, "suppress_nst", "true");
        write_field(&mut body, "language", language_hint);
        if let Some(p) = prompt.map(str::trim).filter(|s| !s.is_empty()) {
            write_field(&mut body, "prompt", p);
        }

        let _ = write!(
            body,
            "--{}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"window.wav\"\r\nContent-Type: audio/wav\r\n\r\n",
            boundary
        );
        body.extend_from_slice(wav_bytes);
        let _ = write!(body, "\r\n--{}--\r\n", boundary);

        let url = format!("http://127.0.0.1:{}/inference", self.port);
        let content_type = format!("multipart/form-data; boundary={}", boundary);

        let mut resp = self
            .agent
            .post(&url)
            .header("Content-Type", &content_type)
            .send(&body[..])
            .map_err(|e| AppError::Platform(format!("whisper-server POST failed: {}", e)))?;

        let parsed: WhisperServerResponse = resp
            .body_mut()
            .read_json()
            .map_err(|e| AppError::Platform(format!("Invalid whisper-server JSON: {}", e)))?;

        Ok(WhisperInferenceOutput {
            full_text: parsed.text,
            detected_language: parsed.detected_language.or(parsed.language),
            detected_language_probability: parsed.detected_language_probability,
            language_probabilities: parsed.language_probabilities,
            segments: parsed.segments,
            inference_ms: 0,
        })
    }

    pub fn stop(&mut self) {
        if let Some(ref pid_slot) = self.active_pid {
            pid_slot.store(0, Ordering::SeqCst);
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for WhisperSidecar {
    fn drop(&mut self) {
        self.stop();
    }
}

fn pick_ephemeral_port() -> AppResult<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}
