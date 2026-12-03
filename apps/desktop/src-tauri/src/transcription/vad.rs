use std::path::Path;
use std::sync::OnceLock;

use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;

use crate::error::{AppError, AppResult};

pub const VAD_FRAME_SAMPLES: usize = 512; // 32 ms @ 16 kHz
pub const VAD_CONTEXT_SAMPLES: usize = 64;
pub const VAD_STATE_LEN: usize = 2 * 1 * 128; // [2, 1, 128]
pub const VAD_SAMPLE_RATE_HZ: i64 = 16_000;

static ORT_ENV: OnceLock<Result<Environment, String>> = OnceLock::new();

fn resolve_ort_dll_for_model(model_path: &Path) -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("ORT_DYLIB_PATH") {
        let pb = std::path::PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    for anc in model_path.ancestors().take(5) {
        let p = anc
            .join("engines")
            .join("onnxruntime")
            .join("onnxruntime.dll");
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let p1 = parent.join("onnxruntime.dll");
            if p1.is_file() {
                return Some(p1);
            }
        }
        for anc in exe.ancestors().skip(1).take(7) {
            let p2 = anc
                .join("engines")
                .join("onnxruntime")
                .join("onnxruntime.dll");
            if p2.is_file() {
                return Some(p2);
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors().take(6) {
            let p = anc
                .join("engines")
                .join("onnxruntime")
                .join("onnxruntime.dll");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

pub(crate) fn shared_ort_env(model_path: &Path) -> AppResult<&'static Environment> {
    let res = ORT_ENV.get_or_init(|| {
        let dll = resolve_ort_dll_for_model(model_path).ok_or_else(|| {
            "onnxruntime.dll not found under engines/onnxruntime/".to_string()
        })?;
        ort::init_from(&dll)
            .map_err(|e| format!("Failed loading {}: {:?}", dll.display(), e))?
            .with_name("meetmind-silero-vad")
            .build()
            .map_err(|e| format!("Failed initializing ONNX Runtime environment: {}", e))
    });
    res.as_ref().map_err(|msg| AppError::Platform(msg.clone()))
}

#[derive(Debug, Clone)]
pub struct VadConfig {
    pub speech_threshold: f32,
    pub release_threshold: f32,
    pub min_speech_ms: u32,
    pub min_silence_ms: u32,
    pub speech_pad_ms: u32,
    pub max_speech_window_ms: u32,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            speech_threshold: 0.50,
            release_threshold: 0.35,
            min_speech_ms: 250,
            min_silence_ms: 750,
            speech_pad_ms: 140,
            max_speech_window_ms: 12_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VoicedSpan {
    pub start_sample: usize,
    pub end_sample: usize,
    pub mean_prob: f32,
    pub max_prob: f32,
    /// True if speech stayed active at the end of the provided buffer without closing silence.
    pub open_at_end: bool,
}

/// Pure hysteresis speech segmenter over per-frame (512-sample = 32ms) probabilities.
pub fn segment_vad_probabilities(
    probs: &[f32],
    total_samples: usize,
    frame_samples: usize,
    sample_rate: u32,
    cfg: &VadConfig,
) -> Vec<VoicedSpan> {
    if probs.is_empty() || total_samples == 0 || frame_samples == 0 || sample_rate == 0 {
        return Vec::new();
    }

    let ms_per_frame = (frame_samples as f32 * 1000.0) / sample_rate as f32;
    let min_speech_frames = ((cfg.min_speech_ms as f32) / ms_per_frame).ceil().max(1.0) as usize;
    let min_silence_frames = ((cfg.min_silence_ms as f32) / ms_per_frame).ceil().max(1.0) as usize;
    let pad_samples = ((cfg.speech_pad_ms as usize) * sample_rate as usize) / 1000;
    let max_speech_frames = ((cfg.max_speech_window_ms as f32) / ms_per_frame)
        .floor()
        .max(min_speech_frames as f32) as usize;
    let overlap_frames = ((500.0f32) / ms_per_frame).round().max(1.0) as usize;

    let mut spans: Vec<VoicedSpan> = Vec::new();
    let mut in_speech = false;
    let mut speech_start_frame = 0usize;
    let mut silence_run = 0usize;

    let mut i = 0usize;
    while i < probs.len() {
        let p = probs[i];
        if !in_speech {
            if p >= cfg.speech_threshold {
                in_speech = true;
                speech_start_frame = i;
                silence_run = 0;
            }
            i += 1;
        } else {
            let active_frames = i.saturating_sub(speech_start_frame) + 1;
            if active_frames >= max_speech_frames {
                let end_frame = i + 1;
                if let Some(span) = build_span(
                    probs,
                    speech_start_frame,
                    end_frame,
                    total_samples,
                    frame_samples,
                    pad_samples,
                    false,
                ) {
                    spans.push(span);
                }
                let next_start = end_frame.saturating_sub(overlap_frames);
                speech_start_frame = next_start;
                silence_run = 0;
                i += 1;
                continue;
            }

            if p < cfg.release_threshold {
                silence_run += 1;
                if silence_run >= min_silence_frames {
                    let speech_end_frame = (i + 1).saturating_sub(silence_run);
                    if speech_end_frame.saturating_sub(speech_start_frame) >= min_speech_frames {
                        if let Some(span) = build_span(
                            probs,
                            speech_start_frame,
                            speech_end_frame,
                            total_samples,
                            frame_samples,
                            pad_samples,
                            false,
                        ) {
                            spans.push(span);
                        }
                    }
                    in_speech = false;
                    silence_run = 0;
                }
            } else {
                silence_run = 0;
            }
            i += 1;
        }
    }

    if in_speech {
        let trailing_speech_end = probs.len().saturating_sub(silence_run);
        let speech_frames = trailing_speech_end.saturating_sub(speech_start_frame);
        let still_talking = silence_run == 0;
        if speech_frames >= min_speech_frames || still_talking {
            if let Some(span) = build_span(
                probs,
                speech_start_frame,
                trailing_speech_end.max(speech_start_frame + 1),
                total_samples,
                frame_samples,
                pad_samples,
                still_talking,
            ) {
                spans.push(span);
            }
        }
    }

    // Coalesce short isolated speech bursts (<1.8s, e.g. "I agree." / greetings) with an adjacent span
    // separated by <= 1.2s pause if combined duration stays within max_speech_window_ms.
    let max_samples = ((cfg.max_speech_window_ms as usize) * sample_rate as usize) / 1000;
    let short_burst_samples = (1_800 * sample_rate as usize) / 1000;
    let max_bridge_gap_samples = (1_200 * sample_rate as usize) / 1000;
    let mut merged: Vec<VoicedSpan> = Vec::with_capacity(spans.len());
    for span in spans {
        if let Some(prev) = merged.last_mut() {
            let prev_len = prev.end_sample.saturating_sub(prev.start_sample);
            let curr_len = span.end_sample.saturating_sub(span.start_sample);
            let gap = span.start_sample.saturating_sub(prev.end_sample);
            let combined_len = span.end_sample.saturating_sub(prev.start_sample);
            if !prev.open_at_end
                && gap <= max_bridge_gap_samples
                && combined_len <= max_samples
                && (prev_len < short_burst_samples || curr_len < short_burst_samples)
            {
                prev.end_sample = span.end_sample;
                prev.mean_prob = ((prev.mean_prob + span.mean_prob) * 0.5).clamp(0.0, 1.0);
                prev.max_prob = prev.max_prob.max(span.max_prob);
                prev.open_at_end = span.open_at_end;
                continue;
            }
        }
        merged.push(span);
    }

    merged
}

fn build_span(
    probs: &[f32],
    start_frame: usize,
    end_frame: usize,
    total_samples: usize,
    frame_samples: usize,
    pad_samples: usize,
    open_at_end: bool,
) -> Option<VoicedSpan> {
    if end_frame <= start_frame || end_frame > probs.len() {
        return None;
    }
    let slice = &probs[start_frame..end_frame];
    let mean_prob = slice.iter().sum::<f32>() / slice.len() as f32;
    let max_prob = slice.iter().copied().fold(0.0f32, f32::max);

    let raw_start = start_frame * frame_samples;
    let raw_end = (end_frame * frame_samples).min(total_samples);
    let start_sample = raw_start.saturating_sub(pad_samples);
    let end_sample = (raw_end + pad_samples).min(total_samples);

    if end_sample <= start_sample {
        return None;
    }

    Some(VoicedSpan {
        start_sample,
        end_sample,
        mean_prob,
        max_prob,
        open_at_end,
    })
}

/// Stateful per-track Silero VAD ONNX session (16 kHz, 512-sample windows).
pub struct SileroVad {
    session: Session,
    state: Vec<f32>,
    context: [f32; VAD_CONTEXT_SAMPLES],
    uses_combined_state: bool,
    h_state: Vec<f32>,
    c_state: Vec<f32>,
}

impl SileroVad {
    pub fn from_file(model_path: &Path) -> AppResult<Self> {
        let env = shared_ort_env(model_path)?;
        let session = Session::builder(env)
            .map_err(|e| AppError::Platform(format!("ORT session builder error: {}", e)))?
            .with_intra_threads(1)
            .map_err(|e| AppError::Platform(format!("ORT intra threads error: {}", e)))?
            .commit_from_file(model_path)
            .map_err(|e| {
                AppError::Platform(format!(
                    "Failed loading Silero VAD model {}: {}",
                    model_path.display(),
                    e
                ))
            })?;

        let uses_combined_state = session.inputs().iter().any(|i| i.name() == "state");

        Ok(Self {
            session,
            state: vec![0.0f32; VAD_STATE_LEN],
            context: [0.0f32; VAD_CONTEXT_SAMPLES],
            uses_combined_state,
            h_state: vec![0.0f32; VAD_STATE_LEN],
            c_state: vec![0.0f32; VAD_STATE_LEN],
        })
    }

    pub fn reset(&mut self) {
        self.state.fill(0.0);
        self.h_state.fill(0.0);
        self.c_state.fill(0.0);
        self.context.fill(0.0);
    }

    /// Evaluates one 512-sample frame (pads with 0.0 if caller passes tail shorter than 512).
    pub fn process_frame(&mut self, frame: &[f32]) -> AppResult<f32> {
        let mut padded_512 = [0.0f32; VAD_FRAME_SAMPLES];
        let copy_len = frame.len().min(VAD_FRAME_SAMPLES);
        padded_512[..copy_len].copy_from_slice(&frame[..copy_len]);

        if self.uses_combined_state {
            // Silero VAD v5/v6 prepends 64-sample context: [1, 576]
            let mut input_with_ctx = Vec::with_capacity(VAD_CONTEXT_SAMPLES + VAD_FRAME_SAMPLES);
            input_with_ctx.extend_from_slice(&self.context);
            input_with_ctx.extend_from_slice(&padded_512);
            self.context
                .copy_from_slice(&padded_512[VAD_FRAME_SAMPLES - VAD_CONTEXT_SAMPLES..]);

            let input_tensor =
                Tensor::from_array(([1usize, input_with_ctx.len()], input_with_ctx))
                    .map_err(|e| AppError::Platform(format!("VAD input tensor: {}", e)))?;
            let state_tensor = Tensor::from_array(([2usize, 1, 128], self.state.clone()))
                .map_err(|e| AppError::Platform(format!("VAD state tensor: {}", e)))?;
            let sr_tensor = Tensor::from_array(([1usize], vec![VAD_SAMPLE_RATE_HZ]))
                .map_err(|e| AppError::Platform(format!("VAD sr tensor: {}", e)))?;

            let outputs = self
                .session
                .run(ort::inputs![
                    "input" => input_tensor,
                    "state" => state_tensor,
                    "sr" => sr_tensor,
                ])
                .map_err(|e| AppError::Platform(format!("Silero VAD inference error: {}", e)))?;

            let (_, out_prob) = outputs["output"]
                .try_extract_tensor::<f32>()
                .map_err(|e| AppError::Platform(format!("VAD extract output error: {}", e)))?;
            let prob = out_prob.first().copied().unwrap_or(0.0);

            if let Some(next_state) = outputs.get("stateN") {
                let (_, state_slice) = next_state
                    .try_extract_tensor::<f32>()
                    .map_err(|e| AppError::Platform(format!("VAD extract stateN error: {}", e)))?;
                if state_slice.len() == VAD_STATE_LEN {
                    self.state.copy_from_slice(state_slice);
                }
            }
            Ok(prob)
        } else {
            // Fallback for older v4 models (input, h, c, sr)
            let input_tensor = Tensor::from_array(([1usize, VAD_FRAME_SAMPLES], padded_512.to_vec()))
                .map_err(|e| AppError::Platform(format!("VAD v4 input tensor: {}", e)))?;
            let sr_tensor = Tensor::from_array(([1usize], vec![VAD_SAMPLE_RATE_HZ]))
                .map_err(|e| AppError::Platform(format!("VAD v4 sr tensor: {}", e)))?;
            let h_tensor = Tensor::from_array(([2usize, 1, 64], self.h_state[..128].to_vec()))
                .map_err(|e| AppError::Platform(format!("VAD v4 h tensor: {}", e)))?;
            let c_tensor = Tensor::from_array(([2usize, 1, 64], self.c_state[..128].to_vec()))
                .map_err(|e| AppError::Platform(format!("VAD v4 c tensor: {}", e)))?;

            let outputs = self
                .session
                .run(ort::inputs![
                    "input" => input_tensor,
                    "sr" => sr_tensor,
                    "h" => h_tensor,
                    "c" => c_tensor,
                ])
                .map_err(|e| AppError::Platform(format!("Silero VAD v4 inference error: {}", e)))?;

            let (_, out_prob) = outputs["output"]
                .try_extract_tensor::<f32>()
                .map_err(|e| AppError::Platform(format!("VAD v4 output error: {}", e)))?;
            let prob = out_prob.first().copied().unwrap_or(0.0);
            if let (Some(hn), Some(cn)) = (outputs.get("hn"), outputs.get("cn")) {
                if let (Ok((_, hs)), Ok((_, cs))) =
                    (hn.try_extract_tensor::<f32>(), cn.try_extract_tensor::<f32>())
                {
                    let len = hs.len().min(self.h_state.len());
                    self.h_state[..len].copy_from_slice(&hs[..len]);
                    let len_c = cs.len().min(self.c_state.len());
                    self.c_state[..len_c].copy_from_slice(&cs[..len_c]);
                }
            }
            Ok(prob)
        }
    }

    pub fn score_samples_16k(&mut self, samples: &[f32]) -> AppResult<Vec<f32>> {
        if samples.is_empty() {
            return Ok(Vec::new());
        }
        let mut probs = Vec::with_capacity(samples.len().div_ceil(VAD_FRAME_SAMPLES));
        for chunk in samples.chunks(VAD_FRAME_SAMPLES) {
            probs.push(self.process_frame(chunk)?);
        }
        Ok(probs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_speech_with_hangover_noise_rejection_and_max_window() {
        let cfg = VadConfig {
            speech_threshold: 0.50,
            release_threshold: 0.35,
            min_speech_ms: 250,
            min_silence_ms: 320,
            speech_pad_ms: 64,
            max_speech_window_ms: 2_000,
        };

        // 100 frames (~3.2s at 32ms/frame)
        let mut probs = vec![0.05f32; 100];
        // Transient click (3 frames = 96ms < 250ms) -> rejected
        probs[5] = 0.85;
        probs[6] = 0.82;
        probs[7] = 0.78;
        // Real speech burst (frames 20..36 = 16 frames = 512ms)
        for p in &mut probs[20..36] {
            *p = 0.90;
        }
        // Brief dip below release (4 frames = 128ms < 320ms) shouldn't split!
        for p in &mut probs[36..40] {
            *p = 0.25;
        }
        for p in &mut probs[40..55] {
            *p = 0.88;
        }
        // Trailing active speech at frames 85..100 -> open_at_end = true
        for p in &mut probs[85..100] {
            *p = 0.92;
        }

        let spans = segment_vad_probabilities(&probs, 100 * 512, 512, 16_000, &cfg);
        assert_eq!(spans.len(), 2);
        assert!(!spans[0].open_at_end);
        assert!(spans[0].start_sample <= 20 * 512);
        assert!(spans[0].end_sample >= 55 * 512);
        assert!(spans[1].open_at_end);
        assert!(spans[1].start_sample <= 85 * 512);
    }

    #[test]
    fn loads_silero_vad_onnx_and_scores_silence_low() {
        let candidate = std::env::current_dir()
            .ok()
            .and_then(|d| {
                d.ancestors()
                    .take(5)
                    .map(|a| a.join("models").join("silero_vad.onnx"))
                    .find(|p| p.is_file())
            });
        let Some(vad_path) = candidate else {
            return; // Model absent in isolated CI; covered by integration gate
        };

        let mut vad = SileroVad::from_file(&vad_path).expect("load silero_vad.onnx");
        let silence = vec![0.0f32; 16_000];
        let probs = vad.score_samples_16k(&silence).expect("run silero vad");
        assert!(!probs.is_empty());
        let max_p = probs.iter().copied().fold(0.0f32, f32::max);
        assert!(max_p < 0.25, "Silence produced unexpected high VAD prob {}", max_p);
    }
}
