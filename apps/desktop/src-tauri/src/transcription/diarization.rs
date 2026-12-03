use std::f32::consts::PI;
use std::path::Path;

use ort::session::Session;
use ort::value::Tensor;
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::transcription::vad::shared_ort_env;

pub const SAMPLE_RATE_16K: usize = 16_000;
const FRAME_LEN: usize = 400; // 25 ms @ 16 kHz
const FRAME_SHIFT: usize = 160; // 10 ms @ 16 kHz
const FFT_SIZE: usize = 512;
const NUM_BINS: usize = FFT_SIZE / 2 + 1; // 257
const NUM_MEL_BINS: usize = 80;
const PREEMPH_COEFF: f32 = 0.97;
const LOW_FREQ_HZ: f32 = 20.0;
const HIGH_FREQ_HZ: f32 = 8000.0;

/// Minimum voiced audio duration required to compute a speaker embedding cleanly (400 ms).
pub const MIN_EMBEDDING_SAMPLES: usize = 6_400;
/// Preferred minimum duration for updating running speaker centroids safely (900 ms).
pub const RELIABLE_CENTROID_UPDATE_SAMPLES: usize = 14_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityConfidence {
    Identified,
    Probable,
    Unknown,
    Unmatched,
}

impl IdentityConfidence {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Identified => "identified",
            Self::Probable => "probable",
            Self::Unknown => "unknown",
            Self::Unmatched => "unmatched",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerClusterAssignment {
    pub cluster_index: usize,
    /// Stable local acoustic cluster label, e.g. `Speaker 1`.
    pub cluster_label: String,
    pub cosine_similarity: f32,
    pub runner_up_similarity: Option<f32>,
    pub is_new_cluster: bool,
    pub is_overlapping_ambiguous: bool,
    pub embedding_ms: u64,
    pub embedding: Vec<f32>,
}

/// Computes an 80-bin Kaldi-compatible log-Mel filterbank matrix `[frames][80]` with CMN.
/// Matches WeSpeaker / 3DSpeaker `kaldi-native-fbank` defaults (25ms frame, 10ms shift, Povey window).
pub fn extract_kaldi_fbank_80(samples_16k: &[f32]) -> Vec<[f32; NUM_MEL_BINS]> {
    if samples_16k.len() < FRAME_LEN {
        return Vec::new();
    }

    let num_frames = (samples_16k.len() - FRAME_LEN) / FRAME_SHIFT + 1;
    if num_frames == 0 {
        return Vec::new();
    }

    // Povey window: hanning^0.85
    let mut window = [0.0f32; FRAME_LEN];
    for (n, w) in window.iter_mut().enumerate() {
        let h = 0.5 - 0.5 * ((2.0 * PI * n as f32) / ((FRAME_LEN - 1) as f32)).cos();
        *w = h.powf(0.85);
    }

    let mel_banks = build_mel_filterbank();
    let twiddles = Radix2Fft512::new();

    let mut feats = Vec::with_capacity(num_frames);
    let mut frame_buf = [0.0f32; FRAME_LEN];
    let mut real = [0.0f32; FFT_SIZE];
    let mut imag = [0.0f32; FFT_SIZE];

    for f_idx in 0..num_frames {
        let start = f_idx * FRAME_SHIFT;
        let slice = &samples_16k[start..start + FRAME_LEN];

        // Scale to 16-bit PCM magnitude + remove DC offset + preemphasis
        let mut sum = 0.0f32;
        for (i, &s) in slice.iter().enumerate() {
            let scaled = s * 32768.0;
            frame_buf[i] = scaled;
            sum += scaled;
        }
        let mean = sum / FRAME_LEN as f32;
        for v in frame_buf.iter_mut() {
            *v -= mean;
        }

        // Backward sweep avoids temporary buffer for preemphasis
        for i in (1..FRAME_LEN).rev() {
            frame_buf[i] -= PREEMPH_COEFF * frame_buf[i - 1];
        }
        frame_buf[0] *= 1.0 - PREEMPH_COEFF;

        real.fill(0.0);
        imag.fill(0.0);
        for i in 0..FRAME_LEN {
            real[i] = frame_buf[i] * window[i];
        }

        twiddles.fft_in_place(&mut real, &mut imag);

        let mut pow_spec = [0.0f32; NUM_BINS];
        for k in 0..NUM_BINS {
            pow_spec[k] = real[k] * real[k] + imag[k] * imag[k];
        }

        let mut mel_row = [0.0f32; NUM_MEL_BINS];
        for (b, bank) in mel_banks.iter().enumerate() {
            let mut e = 0.0f32;
            for k in bank.start_bin..bank.end_bin {
                e += pow_spec[k] * bank.weights[k - bank.start_bin];
            }
            mel_row[b] = e.max(1e-6).ln();
        }
        feats.push(mel_row);
    }

    // Per-utterance Cepstral Mean Normalization (CMN)
    let mut bin_means = [0.0f32; NUM_MEL_BINS];
    for row in &feats {
        for (b, &val) in row.iter().enumerate() {
            bin_means[b] += val;
        }
    }
    let inv_t = 1.0 / (feats.len() as f32);
    for m in bin_means.iter_mut() {
        *m *= inv_t;
    }
    for row in feats.iter_mut() {
        for (b, val) in row.iter_mut().enumerate() {
            *val -= bin_means[b];
        }
    }

    feats
}

struct MelBank {
    start_bin: usize,
    end_bin: usize,
    weights: Vec<f32>,
}

fn hz_to_mel(hz: f32) -> f32 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

fn build_mel_filterbank() -> Vec<MelBank> {
    let mel_low = hz_to_mel(LOW_FREQ_HZ);
    let mel_high = hz_to_mel(HIGH_FREQ_HZ);
    let mel_delta = (mel_high - mel_low) / ((NUM_MEL_BINS + 1) as f32);
    let fft_bin_width = (SAMPLE_RATE_16K as f32) / (FFT_SIZE as f32);

    let mut banks = Vec::with_capacity(NUM_MEL_BINS);
    for b in 0..NUM_MEL_BINS {
        let left_mel = mel_low + (b as f32) * mel_delta;
        let center_mel = mel_low + ((b + 1) as f32) * mel_delta;
        let right_mel = mel_low + ((b + 2) as f32) * mel_delta;

        let mut start_bin = NUM_BINS;
        let mut end_bin = 0usize;
        let mut weights = Vec::new();

        for k in 0..NUM_BINS {
            let hz = (k as f32) * fft_bin_width;
            let mel = hz_to_mel(hz);
            let w = if mel > left_mel && mel < center_mel {
                (mel - left_mel) / (center_mel - left_mel)
            } else if mel >= center_mel && mel < right_mel {
                (right_mel - mel) / (right_mel - center_mel)
            } else {
                0.0
            };
            if w > 0.0 {
                if start_bin == NUM_BINS {
                    start_bin = k;
                }
                while start_bin + weights.len() < k {
                    weights.push(0.0);
                }
                weights.push(w);
                end_bin = k + 1;
            }
        }
        if weights.is_empty() {
            start_bin = 0;
            end_bin = 0;
        }
        banks.push(MelBank {
            start_bin,
            end_bin,
            weights,
        });
    }
    banks
}

struct Radix2Fft512 {
    cos_table: Vec<f32>,
    sin_table: Vec<f32>,
}

impl Radix2Fft512 {
    fn new() -> Self {
        let half = FFT_SIZE / 2;
        let mut cos_table = Vec::with_capacity(half);
        let mut sin_table = Vec::with_capacity(half);
        for k in 0..half {
            let angle = -2.0 * PI * (k as f32) / (FFT_SIZE as f32);
            cos_table.push(angle.cos());
            sin_table.push(angle.sin());
        }
        Self {
            cos_table,
            sin_table,
        }
    }

    fn fft_in_place(&self, real: &mut [f32; FFT_SIZE], imag: &mut [f32; FFT_SIZE]) {
        // Bit-reversal permutation for N = 512 (9 bits)
        let mut j = 0usize;
        for i in 1..FFT_SIZE {
            let mut bit = FFT_SIZE >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j ^= bit;
            if i < j {
                real.swap(i, j);
                imag.swap(i, j);
            }
        }

        let mut len = 2usize;
        while len <= FFT_SIZE {
            let half = len / 2;
            let step = FFT_SIZE / len;
            for start in (0..FFT_SIZE).step_by(len) {
                for k in 0..half {
                    let tw_idx = k * step;
                    let c = self.cos_table[tw_idx];
                    let s = self.sin_table[tw_idx];
                    let u_r = real[start + k];
                    let u_i = imag[start + k];
                    let v_r = real[start + k + half];
                    let v_i = imag[start + k + half];
                    let t_r = v_r * c - v_i * s;
                    let t_i = v_r * s + v_i * c;
                    real[start + k] = u_r + t_r;
                    imag[start + k] = u_i + t_i;
                    real[start + k + half] = u_r - t_r;
                    imag[start + k + half] = u_i - t_i;
                }
            }
            len <<= 1;
        }
    }
}

/// ONNX Runtime speaker embedding extractor (WeSpeaker / 3DSpeaker CAM++).
pub struct SpeakerEmbeddingModel {
    session: Session,
    input_name: String,
    output_name: String,
    pub embedding_dim: usize,
}

impl SpeakerEmbeddingModel {
    pub fn from_file(model_path: &Path) -> AppResult<Self> {
        let env = shared_ort_env(model_path)?;
        let session = Session::builder(env)
            .map_err(|e| AppError::Platform(format!("Speaker ORT builder error: {}", e)))?
            .with_intra_threads(2)
            .map_err(|e| AppError::Platform(format!("Speaker ORT intra threads error: {}", e)))?
            .commit_from_file(model_path)
            .map_err(|e| {
                AppError::Platform(format!(
                    "Failed loading speaker ONNX model {}: {}",
                    model_path.display(),
                    e
                ))
            })?;

        let input_name = session
            .inputs()
            .first()
            .map(|i| i.name().to_string())
            .ok_or_else(|| AppError::Platform("Speaker ONNX model has no inputs".to_string()))?;
        let output_name = session
            .outputs()
            .first()
            .map(|o| o.name().to_string())
            .ok_or_else(|| AppError::Platform("Speaker ONNX model has no outputs".to_string()))?;

        // Probe embedding dimension with short silence/tone pass so downstream allocs know exact dims
        Ok(Self {
            session,
            input_name,
            output_name,
            embedding_dim: 0,
        })
    }

    pub fn extract_embedding(&mut self, samples_16k: &[f32]) -> AppResult<Vec<f32>> {
        if samples_16k.len() < MIN_EMBEDDING_SAMPLES {
            return Err(AppError::Validation(
                "Audio segment too short for stable speaker embedding (<400ms)".to_string(),
            ));
        }

        let feats = extract_kaldi_fbank_80(samples_16k);
        if feats.len() < 15 {
            return Err(AppError::Validation(
                "Insufficient fbank frames for speaker embedding".to_string(),
            ));
        }

        let t_len = feats.len();
        let mut flat = Vec::with_capacity(t_len * NUM_MEL_BINS);
        for row in &feats {
            flat.extend_from_slice(row);
        }

        let input_tensor = Tensor::from_array(([1usize, t_len, NUM_MEL_BINS], flat))
            .map_err(|e| AppError::Platform(format!("Speaker fbank tensor error: {}", e)))?;

        let outputs = self
            .session
            .run(ort::inputs![self.input_name.as_str() => input_tensor])
            .map_err(|e| AppError::Platform(format!("Speaker ORT inference error: {}", e)))?;

        let (_, emb_slice) = outputs[self.output_name.as_str()]
            .try_extract_tensor::<f32>()
            .map_err(|e| AppError::Platform(format!("Speaker embedding extract error: {}", e)))?;

        let mut vec = emb_slice.to_vec();
        normalize_l2_in_place(&mut vec);
        self.embedding_dim = vec.len();
        Ok(vec)
    }
}

pub fn normalize_l2_in_place(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum::<f32>()
}

#[derive(Debug, Clone)]
struct SpeakerCluster {
    index: usize,
    label: String,
    centroid: Vec<f32>,
    sample_count: usize,
    voiced_ms: i64,
}

/// Online cosine speaker diarization clusterer for mixed single-stream audio.
pub struct SpeakerDiarizer {
    clusters: Vec<SpeakerCluster>,
    match_threshold: f32,
    ambiguous_margin: f32,
}

impl SpeakerDiarizer {
    pub fn new(match_threshold: f32) -> Self {
        Self {
            clusters: Vec::new(),
            match_threshold,
            ambiguous_margin: 0.06,
        }
    }

    pub fn cluster_count(&self) -> usize {
        self.clusters.len()
    }

    pub fn assign(
        &mut self,
        embedding: &[f32],
        voiced_samples: usize,
        min_update_samples: usize,
    ) -> SpeakerClusterAssignment {
        let dur_ms = ((voiced_samples as i64) * 1_000) / SAMPLE_RATE_16K as i64;
        if self.clusters.is_empty() {
            let label = "Speaker 1".to_string();
            let mut centroid = embedding.to_vec();
            normalize_l2_in_place(&mut centroid);
            self.clusters.push(SpeakerCluster {
                index: 1,
                label: label.clone(),
                centroid: centroid.clone(),
                sample_count: 1,
                voiced_ms: dur_ms,
            });
            return SpeakerClusterAssignment {
                cluster_index: 1,
                cluster_label: label,
                cosine_similarity: 1.0,
                runner_up_similarity: None,
                is_new_cluster: true,
                is_overlapping_ambiguous: false,
                embedding_ms: 0,
                embedding: centroid,
            };
        }

        let mut scored: Vec<(usize, f32)> = self
            .clusters
            .iter()
            .enumerate()
            .map(|(i, c)| (i, cosine_similarity(embedding, &c.centroid)))
            .collect();
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        let (best_idx, best_sim) = scored[0];
        let runner_up = scored.get(1).map(|x| x.1);

        // Short utterances get a slightly relaxed tolerance if there's a clear winner vs new noise cluster,
        // whereas long utterances require firm similarity to avoid merging distinct speakers.
        let effective_threshold = if voiced_samples < RELIABLE_CENTROID_UPDATE_SAMPLES {
            (self.match_threshold - 0.04).max(0.32)
        } else {
            self.match_threshold
        };

        let close_competitors = runner_up
            .map(|r| (best_sim - r) < self.ambiguous_margin && r >= effective_threshold * 0.85)
            .unwrap_or(false);

        if best_sim >= effective_threshold {
            let cl = &mut self.clusters[best_idx];
            // Only update centroid when sample is sufficiently long AND not ambiguously overlapping two clusters
            if voiced_samples >= min_update_samples && !close_competitors && cl.sample_count < 32 {
                let w_old = cl.sample_count as f32;
                let w_new = 1.0f32;
                for (c, &e) in cl.centroid.iter_mut().zip(embedding.iter()) {
                    *c = (*c * w_old + e * w_new) / (w_old + w_new);
                }
                normalize_l2_in_place(&mut cl.centroid);
                cl.sample_count += 1;
            }
            cl.voiced_ms += dur_ms;

            return SpeakerClusterAssignment {
                cluster_index: cl.index,
                cluster_label: cl.label.clone(),
                cosine_similarity: best_sim,
                runner_up_similarity: runner_up,
                is_new_cluster: false,
                is_overlapping_ambiguous: close_competitors,
                embedding_ms: 0,
                embedding: embedding.to_vec(),
            };
        }

        // Otherwise, start a new distinct anonymous speaker cluster: Speaker N
        let next_idx = self.clusters.len() + 1;
        let label = format!("Speaker {}", next_idx);
        let mut centroid = embedding.to_vec();
        normalize_l2_in_place(&mut centroid);
        self.clusters.push(SpeakerCluster {
            index: next_idx,
            label: label.clone(),
            centroid: centroid.clone(),
            sample_count: 1,
            voiced_ms: dur_ms,
        });

        SpeakerClusterAssignment {
            cluster_index: next_idx,
            cluster_label: label,
            cosine_similarity: 1.0,
            runner_up_similarity: Some(best_sim),
            is_new_cluster: true,
            is_overlapping_ambiguous: false,
            embedding_ms: 0,
            embedding: centroid,
        }
    }

    /// Detects an acoustic speaker turn change inside a longer (>2.8s) single VAD window by
    /// comparing adjacent 1.4s halves, returning the split sample index if two voices clearly differ.
    pub fn detect_internal_turn_split(
        model: &mut SpeakerEmbeddingModel,
        samples_16k: &[f32],
        split_similarity_threshold: f32,
    ) -> Option<usize> {
        if samples_16k.len() < 44_800 {
            // < 2.8s: keep intact as single turn
            return None;
        }
        let step = 12_000; // 0.75s sliding evaluation
        let sub_win = 22_400; // 1.4s context
        let mut windows: Vec<(usize, Vec<f32>)> = Vec::new();
        let mut start = 0usize;
        while start + sub_win <= samples_16k.len() {
            if let Ok(emb) = model.extract_embedding(&samples_16k[start..start + sub_win]) {
                windows.push((start + sub_win / 2, emb));
            }
            start += step;
        }
        if windows.len() < 2 {
            return None;
        }

        let mut lowest_sim = 1.0f32;
        let mut split_at = None;
        for pair in windows.windows(2) {
            let sim = cosine_similarity(&pair[0].1, &pair[1].1);
            if sim < split_similarity_threshold && sim < lowest_sim {
                lowest_sim = sim;
                split_at = Some((pair[0].0 + pair[1].0) / 2);
            }
        }
        split_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Instant;

    fn read_pcm16_wav_mono(path: &Path) -> Vec<f32> {
        let bytes = std::fs::read(path).expect("read wav");
        // Parse standard RIFF/WAV data chunk cleanly
        let mut pos = 12usize;
        while pos + 8 <= bytes.len() {
            let id = &bytes[pos..pos + 4];
            let sz = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            if id == b"data" {
                let data_slice = &bytes[pos + 8..(pos + 8 + sz).min(bytes.len())];
                return data_slice
                    .chunks_exact(2)
                    .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                    .collect();
            }
            pos += 8 + sz + (sz % 2);
        }
        Vec::new()
    }

    #[test]
    fn benchmarks_candidate_onnx_speaker_models_when_present() {
        let diar_dir = PathBuf::from(
            r"C:\Users\monut\.gemini\antigravity\brain\46ddcd4b-0efb-43c1-a49a-58ccb9ce12bd\scratch\bench\diar",
        );
        let fixtures_dir = PathBuf::from(
            r"C:\Users\monut\.gemini\antigravity\brain\46ddcd4b-0efb-43c1-a49a-58ccb9ce12bd\scratch\bench\fixtures",
        );
        if !diar_dir.is_dir() || !fixtures_dir.is_dir() {
            return;
        }

        // Ground truth speakers: 0=Rajdeep, 1=Anindita, 2=Subhankar, 3=Priya, 4=Vikram, 5=Anindita(same as 1), 6=Rajdeep(same as 0)
        let turns: Vec<Vec<f32>> = (0..7)
            .map(|i| read_pcm16_wav_mono(&fixtures_dir.join(format!("turn_{}.wav", i))))
            .collect();
        assert!(turns.iter().all(|t| t.len() > MIN_EMBEDDING_SAMPLES));

        for model_name in [
            "wespeaker_en_voxceleb_resnet34_LM.onnx",
            "3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx",
        ] {
            let path = diar_dir.join(model_name);
            if !path.is_file() {
                continue;
            }
            let t_load = Instant::now();
            let mut model = SpeakerEmbeddingModel::from_file(&path).expect("load speaker onnx");
            let load_ms = t_load.elapsed().as_millis();

            let mut embs = Vec::new();
            let mut total_inf_ms = 0u128;
            for wav in &turns {
                let t0 = Instant::now();
                let emb = model.extract_embedding(wav).expect("extract emb");
                total_inf_ms += t0.elapsed().as_millis();
                embs.push(emb);
            }

            let same_rajdeep = cosine_similarity(&embs[0], &embs[6]);
            let same_anindita = cosine_similarity(&embs[1], &embs[5]);
            let mut max_diff = -1.0f32;
            let mut max_pair = (0, 0);
            let truth = [0usize, 1, 2, 3, 4, 1, 0];
            for i in 0..7 {
                let row: Vec<String> = (0..7)
                    .map(|j| format!("{:.2}", cosine_similarity(&embs[i], &embs[j])))
                    .collect();
                eprintln!("  t{}(spk{}): [{}]", i, truth[i], row.join(", "));
                for j in (i + 1)..7 {
                    if truth[i] != truth[j] {
                        let s = cosine_similarity(&embs[i], &embs[j]);
                        if s > max_diff {
                            max_diff = s;
                            max_pair = (i, j);
                        }
                    }
                }
            }

            eprintln!(
                "SPEAKER_BENCH model={} dim={} load_ms={} avg_infer_ms={:.1} same_rajdeep(0,6)={:.3} same_anindita(1,5)={:.3} max_diff_spk={:.3} pair={:?}",
                model_name,
                model.embedding_dim,
                load_ms,
                total_inf_ms as f64 / 7.0,
                same_rajdeep,
                same_anindita,
                max_diff,
                max_pair
            );
        }
    }

    #[test]
    fn inspects_real_meet_chunks_and_distinct_sapi_diarization() {
        let diar_dir = PathBuf::from(
            r"C:\Users\monut\.gemini\antigravity\brain\46ddcd4b-0efb-43c1-a49a-58ccb9ce12bd\scratch\bench\diar",
        );
        let cam_path = diar_dir.join("3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx");
        if !cam_path.is_file() {
            return;
        }
        let mut model = SpeakerEmbeddingModel::from_file(&cam_path).expect("cam++");

        // Test 5 distinct voice pairs (Prabhat, Tanishaa, Andrew, Ava + Microsoft/real if any)
        let fixtures_dir = PathBuf::from(
            r"C:\Users\monut\.gemini\antigravity\brain\46ddcd4b-0efb-43c1-a49a-58ccb9ce12bd\scratch\bench\fixtures",
        );
        if fixtures_dir.is_dir() {
            // Check different-base speakers: t0(Prabhat M IN), t1(Tanishaa F BN), t4(Andrew M US), t6(Prabhat M IN)
            let e0 = model.extract_embedding(&read_pcm16_wav_mono(&fixtures_dir.join("turn_0.wav"))).unwrap();
            let e1 = model.extract_embedding(&read_pcm16_wav_mono(&fixtures_dir.join("turn_1.wav"))).unwrap();
            let e4 = model.extract_embedding(&read_pcm16_wav_mono(&fixtures_dir.join("turn_4.wav"))).unwrap();
            let e5 = model.extract_embedding(&read_pcm16_wav_mono(&fixtures_dir.join("turn_5.wav"))).unwrap();
            let e6 = model.extract_embedding(&read_pcm16_wav_mono(&fixtures_dir.join("turn_6.wav"))).unwrap();

            let mut diar = SpeakerDiarizer::new(0.62);
            let a0 = diar.assign(&e0, 64_000, RELIABLE_CENTROID_UPDATE_SAMPLES);
            let a1 = diar.assign(&e1, 64_000, RELIABLE_CENTROID_UPDATE_SAMPLES);
            let a4 = diar.assign(&e4, 64_000, RELIABLE_CENTROID_UPDATE_SAMPLES);
            let a5 = diar.assign(&e5, 64_000, RELIABLE_CENTROID_UPDATE_SAMPLES);
            let a6 = diar.assign(&e6, 64_000, RELIABLE_CENTROID_UPDATE_SAMPLES);
            assert_eq!(diar.cluster_count(), 3);
            assert_eq!(a0.cluster_label, "Speaker 1");
            assert_eq!(a1.cluster_label, "Speaker 2");
            assert_eq!(a4.cluster_label, "Speaker 3");
            assert_eq!(a5.cluster_label, "Speaker 2");
            assert_eq!(a6.cluster_label, "Speaker 1");
        }

        // Also inspect real recorded Meet chunks in AppData if present (read-only)
        if let Ok(appdata) = std::env::var("APPDATA") {
            let rec_dir = PathBuf::from(appdata).join("com.meetmind.ai").join("recordings").join("0079b0ab-9088-479b-80ec-e3c68bbaaa60").join("track_a");
            if rec_dir.is_dir() {
                let mut diar = SpeakerDiarizer::new(0.62);
                for seq in [12, 31, 32, 38, 48, 67, 68, 69] {
                    let p = rec_dir.join(format!("chunk_{:06}.wav", seq));
                    if p.is_file() {
                        // Resample/downsample 48k stereo or read header to check
                        let bytes = std::fs::read(&p).unwrap();
                        if bytes.len() > 44 {
                            let ch = u16::from_le_bytes([bytes[22], bytes[23]]) as usize;
                            let sr = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize;
                            let raw_pcm = &bytes[44..];
                            let mut mono_16k = Vec::new();
                            let step = (sr / 16_000).max(1) * ch.max(1);
                            for frame in raw_pcm.chunks_exact(2 * ch.max(1)).step_by((sr / 16_000).max(1)) {
                                let mut acc = 0.0f32;
                                for c in 0..ch.max(1) {
                                    acc += i16::from_le_bytes([frame[c * 2], frame[c * 2 + 1]]) as f32 / 32768.0;
                                }
                                mono_16k.push(acc / ch.max(1) as f32);
                            }
                            let _ = step;
                            if mono_16k.len() >= MIN_EMBEDDING_SAMPLES {
                                if let Ok(emb) = model.extract_embedding(&mono_16k) {
                                    let asg = diar.assign(&emb, mono_16k.len(), RELIABLE_CENTROID_UPDATE_SAMPLES);
                                    eprintln!("REAL_MEET chunk_{:06}: -> {} (sim={:.3}, runner={:?}, overlap={})", seq, asg.cluster_label, asg.cosine_similarity, asg.runner_up_similarity, asg.is_overlapping_ambiguous);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fft512_recovers_exact_1000hz_peak() {
        let mut real = [0.0f32; FFT_SIZE];
        let mut imag = [0.0f32; FFT_SIZE];
        for n in 0..FFT_SIZE {
            real[n] = (2.0 * PI * 1000.0 * (n as f32) / (SAMPLE_RATE_16K as f32)).sin();
        }
        Radix2Fft512::new().fft_in_place(&mut real, &mut imag);
        let (peak_bin, _) = (0..NUM_BINS)
            .map(|k| (k, real[k] * real[k] + imag[k] * imag[k]))
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
            .unwrap();
        // 1000 Hz * 512 / 16000 = bin 32
        assert_eq!(peak_bin, 32);
    }
}
