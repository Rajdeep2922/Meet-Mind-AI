use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;

use crate::error::{AppError, AppResult};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct LlamaCompletionResult {
    pub content: String,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub inference_ms: i64,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    #[serde(default)]
    pub choices: Vec<ChatChoice>,
    #[serde(default)]
    pub usage: Option<ChatUsage>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    pub message: ChatMessage,
}

#[derive(Debug, Deserialize)]
struct ChatMessage {
    #[serde(default)]
    pub content: String,
}

#[derive(Debug, Deserialize)]
struct ChatUsage {
    #[serde(default)]
    pub prompt_tokens: i64,
    #[serde(default)]
    pub completion_tokens: i64,
}

pub struct LlamaSidecar {
    server_exe: PathBuf,
    model_path: PathBuf,
    context_size: u32,
    threads: usize,
    gpu_layers: i32,
    port: u16,
    child: Option<Child>,
    active_pid: Option<Arc<AtomicU32>>,
    agent: ureq::Agent,
    load_ms: i64,
}

impl LlamaSidecar {
    pub fn start(
        server_exe: PathBuf,
        model_path: PathBuf,
        context_size: u32,
        threads: usize,
        gpu_layers: i32,
        cancel_flag: Option<&AtomicBool>,
        active_pid: Option<Arc<AtomicU32>>,
    ) -> AppResult<Self> {
        let port = pick_ephemeral_port()?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(180)))
            .build()
            .into();

        let mut sc = Self {
            server_exe,
            model_path,
            context_size: context_size.clamp(512, 8192),
            threads: threads.clamp(2, 8),
            gpu_layers,
            port,
            child: None,
            active_pid,
            agent,
            load_ms: 0,
        };
        sc.spawn_and_wait_ready(cancel_flag)?;
        Ok(sc)
    }

    pub fn load_ms(&self) -> i64 {
        self.load_ms
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    fn spawn_and_wait_ready(&mut self, cancel_flag: Option<&AtomicBool>) -> AppResult<()> {
        let started = Instant::now();
        let mut cmd = Command::new(&self.server_exe);
        if let Some(parent) = self.server_exe.parent() {
            cmd.current_dir(parent);
        }
        cmd.arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(self.port.to_string())
            .arg("-m")
            .arg(&self.model_path)
            .arg("-c")
            .arg(self.context_size.to_string())
            .arg("-t")
            .arg(self.threads.to_string())
            .arg("-ngl")
            .arg(self.gpu_layers.to_string())
            .arg("--parallel")
            .arg("1")
            .arg("--no-webui")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| {
            AppError::Platform(format!(
                "Failed starting llama-server ({}): {}",
                self.server_exe.display(),
                e
            ))
        })?;
        if let Some(ref pid_slot) = self.active_pid {
            pid_slot.store(child.id(), Ordering::SeqCst);
        }

        let health_url = format!("http://127.0.0.1:{}/health", self.port);
        let deadline = Instant::now() + Duration::from_secs(60);

        while Instant::now() < deadline {
            if cancel_flag.is_some_and(|c| c.load(Ordering::SeqCst)) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::Validation("Analysis cancelled during model load".to_string()));
            }
            if let Ok(Some(status)) = child.try_wait() {
                return Err(AppError::Platform(format!(
                    "llama-server exited early with status {}",
                    status
                )));
            }
            if let Ok(resp) = self.agent.get(&health_url).call() {
                if resp.status().as_u16() == 200 {
                    self.load_ms = started.elapsed().as_millis() as i64;
                    self.child = Some(child);
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(180));
        }

        let _ = child.kill();
        let _ = child.wait();
        Err(AppError::Platform(
            "Timed out waiting for llama-server readiness".to_string(),
        ))
    }

    pub fn ensure_alive(&mut self, cancel_flag: Option<&AtomicBool>) -> AppResult<()> {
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
        self.spawn_and_wait_ready(cancel_flag)
    }

    pub fn chat_json(
        &mut self,
        system_prompt: &str,
        user_prompt: &str,
        max_tokens: u32,
        cancel_flag: Option<&AtomicBool>,
    ) -> AppResult<LlamaCompletionResult> {
        let payload = json!({
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_prompt }
            ],
            "temperature": 0.1,
            "top_p": 0.9,
            "max_tokens": max_tokens,
            "response_format": { "type": "json_object" },
            "stream": false
        });
        self.send_chat_payload(payload, cancel_flag)
    }

    pub fn chat_plain(
        &mut self,
        system_prompt: &str,
        user_prompt: &str,
        max_tokens: u32,
        temperature: f32,
        cancel_flag: Option<&AtomicBool>,
    ) -> AppResult<LlamaCompletionResult> {
        let payload = json!({
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_prompt }
            ],
            "temperature": temperature,
            "top_p": 0.95,
            "max_tokens": max_tokens,
            "stream": false
        });
        self.send_chat_payload(payload, cancel_flag)
    }

    fn send_chat_payload(
        &mut self,
        payload: serde_json::Value,
        cancel_flag: Option<&AtomicBool>,
    ) -> AppResult<LlamaCompletionResult> {
        if cancel_flag.is_some_and(|c| c.load(Ordering::SeqCst)) {
            return Err(AppError::Validation("Analysis cancelled".to_string()));
        }
        self.ensure_alive(cancel_flag)?;

        let url = format!("http://127.0.0.1:{}/v1/chat/completions", self.port);
        let t0 = Instant::now();
        let resp_res = self.agent.post(&url).send_json(&payload);

        let mut resp = match resp_res {
            Ok(r) => r,
            Err(first_err) => {
                if cancel_flag.is_some_and(|c| c.load(Ordering::SeqCst)) {
                    return Err(AppError::Validation("Analysis cancelled".to_string()));
                }
                // One bounded crash recovery retry
                self.stop();
                self.port = pick_ephemeral_port()?;
                if self.spawn_and_wait_ready(cancel_flag).is_err() {
                    return Err(AppError::Platform(format!(
                        "llama-server request failed: {}",
                        first_err
                    )));
                }
                self.agent
                    .post(&format!("http://127.0.0.1:{}/v1/chat/completions", self.port))
                    .send_json(&payload)
                    .map_err(|e| AppError::Platform(format!("llama-server retry failed: {}", e)))?
            }
        };

        let elapsed = t0.elapsed().as_millis() as i64;
        let parsed: ChatCompletionResponse = resp
            .body_mut()
            .read_json()
            .map_err(|e| AppError::Platform(format!("Invalid llama-server response JSON: {}", e)))?;

        let content = parsed
            .choices
            .into_iter()
            .next()
            .map(|c| c.message.content)
            .unwrap_or_default();
        let usage = parsed.usage.unwrap_or(ChatUsage {
            prompt_tokens: 0,
            completion_tokens: 0,
        });

        Ok(LlamaCompletionResult {
            content,
            prompt_tokens: usage.prompt_tokens,
            completion_tokens: usage.completion_tokens,
            inference_ms: elapsed,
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

impl Drop for LlamaSidecar {
    fn drop(&mut self) {
        self.stop();
    }
}

fn pick_ephemeral_port() -> AppResult<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}
