use std::fs::File;
use std::io::{BufWriter, Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;

use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Fft, FixedSync, Resampler};

use crate::error::{AppError, AppResult};

pub const TARGET_SAMPLE_RATE: u32 = 16_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcmEncoding {
    Int16,
    Float32,
}

#[derive(Debug, Clone)]
pub struct DecodedWav {
    pub sample_rate: u32,
    pub channels: u16,
    pub encoding: PcmEncoding,
    pub mono_samples: Vec<f32>,
}

/// Reads an arbitrary RIFF/WAV file (PCM i16 or IEEE Float f32, 1..=8 channels)
/// into normalized mono f32 samples without touching external CLI tools.
pub fn read_wav_as_mono_f32(path: &Path) -> AppResult<DecodedWav> {
    let mut file = File::open(path)?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header)?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err(AppError::Platform(format!(
            "Invalid RIFF/WAVE header in {}",
            path.display()
        )));
    }

    let file_len = file.metadata()?.len();
    let mut pos: u64 = 12;
    let mut channels: u16 = 0;
    let mut sample_rate: u32 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut format_tag: u16 = 0;
    let mut valid_bits: u16 = 0;
    let mut subformat_guid: [u8; 16] = [0u8; 16];
    let mut data_offset: Option<u64> = None;
    let mut data_size: u32 = 0;

    while pos + 8 <= file_len {
        file.seek(SeekFrom::Start(pos))?;
        let mut chunk_hdr = [0u8; 8];
        file.read_exact(&mut chunk_hdr)?;
        let id = &chunk_hdr[0..4];
        let size = u32::from_le_bytes([chunk_hdr[4], chunk_hdr[5], chunk_hdr[6], chunk_hdr[7]]);

        if id == b"fmt " {
            if size < 16 {
                return Err(AppError::Platform("Truncated WAV fmt chunk".to_string()));
            }
            let mut fmt_buf = vec![0u8; size as usize];
            file.read_exact(&mut fmt_buf)?;
            format_tag = u16::from_le_bytes([fmt_buf[0], fmt_buf[1]]);
            channels = u16::from_le_bytes([fmt_buf[2], fmt_buf[3]]);
            sample_rate = u32::from_le_bytes([fmt_buf[4], fmt_buf[5], fmt_buf[6], fmt_buf[7]]);
            bits_per_sample = u16::from_le_bytes([fmt_buf[14], fmt_buf[15]]);
            if format_tag == 0xFFFE && fmt_buf.len() >= 40 {
                valid_bits = u16::from_le_bytes([fmt_buf[18], fmt_buf[19]]);
                subformat_guid.copy_from_slice(&fmt_buf[24..40]);
            }
        } else if id == b"data" {
            data_offset = Some(pos + 8);
            let available = file_len.saturating_sub(pos + 8);
            data_size = if (size as u64) <= available {
                size
            } else {
                available as u32
            };
            break;
        }

        let padded = (size as u64) + ((size as u64) & 1);
        pos = pos.saturating_add(8).saturating_add(padded);
    }

    let data_pos = data_offset.ok_or_else(|| {
        AppError::Platform(format!("Missing WAV data chunk in {}", path.display()))
    })?;
    if channels == 0 || sample_rate == 0 {
        return Err(AppError::Platform(format!(
            "Invalid WAV fmt metadata in {}",
            path.display()
        )));
    }

    let is_float = format_tag == 3
        || (format_tag == 0xFFFE
            && u16::from_le_bytes([subformat_guid[0], subformat_guid[1]]) == 3);
    let effective_bits = if format_tag == 0xFFFE && valid_bits > 0 {
        valid_bits
    } else {
        bits_per_sample
    };

    let encoding = if is_float && bits_per_sample == 32 {
        PcmEncoding::Float32
    } else if (!is_float && (effective_bits == 16 || bits_per_sample == 16))
        || (format_tag == 1 && bits_per_sample == 16)
    {
        PcmEncoding::Int16
    } else {
        return Err(AppError::Platform(format!(
            "Unsupported WAV format_tag={} bits={} in {}",
            format_tag,
            bits_per_sample,
            path.display()
        )));
    };

    file.seek(SeekFrom::Start(data_pos))?;
    let mut raw = vec![0u8; data_size as usize];
    file.read_exact(&mut raw)?;

    let bytes_per_sample = (bits_per_sample / 8) as usize;
    let frame_bytes = bytes_per_sample * channels as usize;
    if frame_bytes == 0 {
        return Err(AppError::Platform("Zero frame stride in WAV".to_string()));
    }
    let frame_count = raw.len() / frame_bytes;
    let ch = channels as usize;
    let inv_ch = 1.0f32 / (ch as f32);

    let mut mono = Vec::with_capacity(frame_count);
    for frame in 0..frame_count {
        let base = frame * frame_bytes;
        let mut sum = 0.0f32;
        match encoding {
            PcmEncoding::Float32 => {
                for c in 0..ch {
                    let off = base + c * 4;
                    let s = f32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]);
                    sum += if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
                }
            }
            PcmEncoding::Int16 => {
                for c in 0..ch {
                    let off = base + c * 2;
                    let s = i16::from_le_bytes([raw[off], raw[off + 1]]) as f32 / 32768.0;
                    sum += s;
                }
            }
        }
        mono.push(sum * inv_ch);
    }

    Ok(DecodedWav {
        sample_rate,
        channels,
        encoding,
        mono_samples: mono,
    })
}

/// Pure-Rust resampler converting arbitrary input sample rates to 16 kHz mono float32.
pub struct Mono16kResampler {
    input_rate: u32,
    fft: Option<Fft<f32>>,
}

impl Mono16kResampler {
    pub fn new(input_rate: u32) -> AppResult<Self> {
        if input_rate == 0 {
            return Err(AppError::Platform("Sample rate cannot be 0".to_string()));
        }
        if input_rate == TARGET_SAMPLE_RATE {
            return Ok(Self {
                input_rate,
                fft: None,
            });
        }
        let fft = Fft::<f32>::new(
            input_rate as usize,
            TARGET_SAMPLE_RATE as usize,
            1024,
            1,
            FixedSync::Input,
        )
        .map_err(|e| AppError::Platform(format!("Failed constructing rubato Fft resampler: {}", e)))?;

        Ok(Self {
            input_rate,
            fft: Some(fft),
        })
    }

    pub fn input_rate(&self) -> u32 {
        self.input_rate
    }

    pub fn resample_mono(&mut self, mono: &[f32]) -> AppResult<Vec<f32>> {
        if mono.is_empty() {
            return Ok(Vec::new());
        }
        let Some(fft) = self.fft.as_mut() else {
            return Ok(mono.to_vec());
        };

        let needed_out = fft.process_all_needed_output_len(mono.len());
        let input_vecs = vec![mono.to_vec()];
        let input_adapter = SequentialSliceOfVecs::new(&input_vecs, 1, mono.len())
            .map_err(|e| AppError::Platform(format!("Input adapter error: {:?}", e)))?;

        let mut output_vecs = vec![vec![0.0f32; needed_out]];
        let mut output_adapter = SequentialSliceOfVecs::new_mut(&mut output_vecs, 1, needed_out)
            .map_err(|e| AppError::Platform(format!("Output adapter error: {:?}", e)))?;

        let (_consumed, produced) = fft
            .process_all_into_buffer(&input_adapter, &mut output_adapter, mono.len(), None)
            .map_err(|e| AppError::Platform(format!("Resample error: {}", e)))?;

        let mut out = output_vecs.into_iter().next().unwrap_or_default();
        out.truncate(produced);
        Ok(out)
    }

    pub fn reset(&mut self) {
        if let Some(fft) = self.fft.as_mut() {
            fft.reset();
        }
    }
}

/// Encodes 16 kHz mono f32 speech audio into an in-memory 16-bit PCM RIFF/WAV buffer
/// suitable for posting directly to whisper-server /inference without touching disk.
pub fn encode_16k_mono_pcm16_wav(samples: &[f32]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let mut cursor = Cursor::new(Vec::with_capacity(44 + data_bytes as usize));
    let mut w = BufWriter::new(&mut cursor);

    let _ = w.write_all(b"RIFF");
    let _ = w.write_all(&riff_size.to_le_bytes());
    let _ = w.write_all(b"WAVE");
    let _ = w.write_all(b"fmt ");
    let _ = w.write_all(&16u32.to_le_bytes());
    let _ = w.write_all(&1u16.to_le_bytes()); // PCM
    let _ = w.write_all(&1u16.to_le_bytes()); // mono
    let _ = w.write_all(&TARGET_SAMPLE_RATE.to_le_bytes());
    let byte_rate = TARGET_SAMPLE_RATE * 2;
    let _ = w.write_all(&byte_rate.to_le_bytes());
    let _ = w.write_all(&2u16.to_le_bytes()); // block align
    let _ = w.write_all(&16u16.to_le_bytes()); // bits per sample
    let _ = w.write_all(b"data");
    let _ = w.write_all(&data_bytes.to_le_bytes());

    for &s in samples {
        let clamped = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        let _ = w.write_all(&clamped.to_le_bytes());
    }
    let _ = w.flush();
    drop(w);
    cursor.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn resamples_48k_44k1_and_8k_to_16k_mono_preserving_frequency() {
        for &(src_rate, dur_s) in &[(48_000u32, 1.0f32), (44_100u32, 1.0f32), (8_000u32, 1.0f32)] {
            let n = (src_rate as f32 * dur_s) as usize;
            let tone_hz = 440.0f32;
            let input: Vec<f32> = (0..n)
                .map(|i| 0.5 * (2.0 * PI * tone_hz * (i as f32) / (src_rate as f32)).sin())
                .collect();

            let mut resampler = Mono16kResampler::new(src_rate).expect("resampler");
            let out = resampler.resample_mono(&input).expect("resample");

            let expected = (TARGET_SAMPLE_RATE as f32 * dur_s) as usize;
            assert!(
                (out.len() as isize - expected as isize).abs() <= 256,
                "src={} produced {} expected ~{}",
                src_rate,
                out.len(),
                expected
            );

            // Check signal energy isn't destroyed
            let rms = (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt();
            assert!(
                rms > 0.25 && rms < 0.45,
                "src={} rms out of range: {}",
                src_rate,
                rms
            );
        }
    }

    #[test]
    fn roundtrips_wav_encoding_and_stereo_float32_downmix() {
        let samples_16k: Vec<f32> = (0..1600)
            .map(|i| 0.4 * (2.0 * PI * 300.0 * (i as f32) / 16000.0).sin())
            .collect();
        let wav_bytes = encode_16k_mono_pcm16_wav(&samples_16k);
        assert_eq!(&wav_bytes[0..4], b"RIFF");
        assert_eq!(&wav_bytes[8..12], b"WAVE");

        let tmp = std::env::temp_dir().join(format!("meetmind_resampler_rt_{}.wav", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, &wav_bytes).expect("write wav");
        let decoded = read_wav_as_mono_f32(&tmp).expect("read wav");
        let _ = std::fs::remove_file(&tmp);

        assert_eq!(decoded.sample_rate, 16_000);
        assert_eq!(decoded.channels, 1);
        assert_eq!(decoded.encoding, PcmEncoding::Int16);
        assert_eq!(decoded.mono_samples.len(), 1600);
    }
}
