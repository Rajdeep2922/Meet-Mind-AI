use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::error::{AppError, AppResult};

pub const WAV_HEADER_BYTES: u64 = 44;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WavSampleFormat {
    Pcm16,
    Float32,
}

impl WavSampleFormat {
    pub fn format_tag(self) -> u16 {
        match self {
            WavSampleFormat::Pcm16 => 1,   // WAVE_FORMAT_PCM
            WavSampleFormat::Float32 => 3, // WAVE_FORMAT_IEEE_FLOAT
        }
    }

    pub fn bits_per_sample(self) -> u16 {
        match self {
            WavSampleFormat::Pcm16 => 16,
            WavSampleFormat::Float32 => 32,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            WavSampleFormat::Pcm16 => "i16le",
            WavSampleFormat::Float32 => "f32le",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WavFormatSpec {
    pub sample_format: WavSampleFormat,
    pub sample_rate: u32,
    pub channels: u16,
}

impl WavFormatSpec {
    pub fn block_align(self) -> u16 {
        self.channels * (self.sample_format.bits_per_sample() / 8)
    }

    pub fn byte_rate(self) -> u32 {
        self.sample_rate * (self.block_align() as u32)
    }

    pub fn duration_ms_for_frames(self, frames: u64) -> i64 {
        if self.sample_rate == 0 {
            return 0;
        }
        ((frames as u128 * 1_000) / (self.sample_rate as u128)) as i64
    }
}

pub fn build_wav_header(spec: WavFormatSpec, data_bytes: u32) -> [u8; 44] {
    let mut header = [0u8; 44];
    let riff_size = 36u32.saturating_add(data_bytes);

    header[0..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&riff_size.to_le_bytes());
    header[8..12].copy_from_slice(b"WAVE");
    header[12..16].copy_from_slice(b"fmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes()); // PCM/Float fmt chunk size
    header[20..22].copy_from_slice(&spec.sample_format.format_tag().to_le_bytes());
    header[22..24].copy_from_slice(&spec.channels.to_le_bytes());
    header[24..28].copy_from_slice(&spec.sample_rate.to_le_bytes());
    header[28..32].copy_from_slice(&spec.byte_rate().to_le_bytes());
    header[32..34].copy_from_slice(&spec.block_align().to_le_bytes());
    header[34..36].copy_from_slice(&spec.sample_format.bits_per_sample().to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    header
}

/// Crash-safe incremental WAV chunk writer.
/// Writes to `<name>.wav.part`, flushes header sizes periodically for crash durability,
/// and atomically renames to `<name>.wav` on finalization.
pub struct AtomicChunkWriter {
    part_path: PathBuf,
    final_path: PathBuf,
    spec: WavFormatSpec,
    writer: BufWriter<File>,
    data_bytes: u64,
    frame_count: u64,
    last_flush: Instant,
    last_header_sync: Instant,
}

impl AtomicChunkWriter {
    pub fn create(part_path: PathBuf, final_path: PathBuf, spec: WavFormatSpec) -> AppResult<Self> {
        if let Some(parent) = part_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .read(true)
            .truncate(true)
            .open(&part_path)?;
        let mut writer = BufWriter::with_capacity(64 * 1024, file);
        let initial_header = build_wav_header(spec, 0);
        writer.write_all(&initial_header)?;
        writer.flush()?;

        Ok(Self {
            part_path,
            final_path,
            spec,
            writer,
            data_bytes: 0,
            frame_count: 0,
            last_flush: Instant::now(),
            last_header_sync: Instant::now(),
        })
    }

    pub fn write_frames(&mut self, bytes: &[u8], frames: u64) -> AppResult<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.writer.write_all(bytes)?;
        self.data_bytes += bytes.len() as u64;
        self.frame_count += frames;

        // Flush OS file buffer to page cache every ~100ms for <100ms forced-kill audio loss,
        // and patch WAV header sizes in OS page cache every ~1s without calling sync_data()
        // (FlushFileBuffers) mid-chunk, avoiding multi-second NTFS disk stalls during capture.
        // sync_all() runs once per chunk on atomic finalization.
        if self.last_header_sync.elapsed() >= Duration::from_secs(1) {
            self.patch_header_buffered()?;
            self.last_header_sync = Instant::now();
            self.last_flush = Instant::now();
        } else if self.last_flush.elapsed() >= Duration::from_millis(100) {
            self.writer.flush()?;
            self.last_flush = Instant::now();
        }
        Ok(())
    }

    pub fn patch_header_buffered(&mut self) -> AppResult<()> {
        self.writer.flush()?;
        let data_u32 = u32::try_from(self.data_bytes).unwrap_or(u32::MAX);
        let header = build_wav_header(self.spec, data_u32);
        let file = self.writer.get_mut();
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&header)?;
        file.seek(SeekFrom::End(0))?;
        Ok(())
    }

    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }

    pub fn byte_size(&self) -> u64 {
        WAV_HEADER_BYTES + self.data_bytes
    }

    pub fn duration_ms(&self) -> i64 {
        self.spec.duration_ms_for_frames(self.frame_count)
    }

    /// Flush buffers, write exact RIFF/data sizes, sync to disk, and atomically rename `.part` -> `.wav`.
    pub fn finalize(mut self) -> AppResult<(PathBuf, u64, u64, i64)> {
        self.writer.flush()?;
        let data_u32 = u32::try_from(self.data_bytes).unwrap_or(u32::MAX);
        let header = build_wav_header(self.spec, data_u32);
        let file = self.writer.get_mut();
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&header)?;
        file.sync_all()?;
        drop(self.writer);

        if self.final_path.exists() {
            fs::remove_file(&self.final_path)?;
        }
        fs::rename(&self.part_path, &self.final_path)?;

        let total_bytes = WAV_HEADER_BYTES + self.data_bytes;
        let duration_ms = self.spec.duration_ms_for_frames(self.frame_count);
        Ok((self.final_path, total_bytes, self.frame_count, duration_ms))
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WavValidationReport {
    pub valid: bool,
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub format_tag: u16,
    pub data_bytes: u64,
    pub frame_count: u64,
    pub duration_ms: i64,
    pub error: Option<String>,
}

pub fn validate_wav_file(path: &Path) -> WavValidationReport {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            return WavValidationReport {
                valid: false,
                sample_rate: 0,
                channels: 0,
                bits_per_sample: 0,
                format_tag: 0,
                data_bytes: 0,
                frame_count: 0,
                duration_ms: 0,
                error: Some(format!("Open failed: {}", e)),
            }
        }
    };

    let actual_len = match file.metadata() {
        Ok(m) => m.len(),
        Err(e) => {
            return WavValidationReport {
                valid: false,
                sample_rate: 0,
                channels: 0,
                bits_per_sample: 0,
                format_tag: 0,
                data_bytes: 0,
                frame_count: 0,
                duration_ms: 0,
                error: Some(format!("Metadata failed: {}", e)),
            }
        }
    };

    if actual_len < WAV_HEADER_BYTES {
        return WavValidationReport {
            valid: false,
            sample_rate: 0,
            channels: 0,
            bits_per_sample: 0,
            format_tag: 0,
            data_bytes: 0,
            frame_count: 0,
            duration_ms: 0,
            error: Some("File shorter than 44-byte WAV header".to_string()),
        };
    }

    let mut hdr = [0u8; 44];
    if let Err(e) = file.read_exact(&mut hdr) {
        return WavValidationReport {
            valid: false,
            sample_rate: 0,
            channels: 0,
            bits_per_sample: 0,
            format_tag: 0,
            data_bytes: 0,
            frame_count: 0,
            duration_ms: 0,
            error: Some(format!("Header read failed: {}", e)),
        };
    }

    if &hdr[0..4] != b"RIFF" || &hdr[8..12] != b"WAVE" || &hdr[12..16] != b"fmt " || &hdr[36..40] != b"data" {
        return WavValidationReport {
            valid: false,
            sample_rate: 0,
            channels: 0,
            bits_per_sample: 0,
            format_tag: 0,
            data_bytes: 0,
            frame_count: 0,
            duration_ms: 0,
            error: Some("Invalid RIFF/WAVE/fmt/data signature".to_string()),
        };
    }

    let format_tag = u16::from_le_bytes([hdr[20], hdr[21]]);
    let channels = u16::from_le_bytes([hdr[22], hdr[23]]);
    let sample_rate = u32::from_le_bytes([hdr[24], hdr[25], hdr[26], hdr[27]]);
    let block_align = u16::from_le_bytes([hdr[32], hdr[33]]);
    let bits_per_sample = u16::from_le_bytes([hdr[34], hdr[35]]);
    let declared_data_bytes = u32::from_le_bytes([hdr[40], hdr[41], hdr[42], hdr[43]]) as u64;
    let payload_on_disk = actual_len - WAV_HEADER_BYTES;

    let valid = (format_tag == 1 || format_tag == 3)
        && channels > 0
        && sample_rate > 0
        && block_align > 0
        && declared_data_bytes <= payload_on_disk
        && declared_data_bytes > 0;

    let frame_count = if block_align > 0 {
        declared_data_bytes / (block_align as u64)
    } else {
        0
    };
    let duration_ms = if sample_rate > 0 {
        ((frame_count as u128 * 1_000) / (sample_rate as u128)) as i64
    } else {
        0
    };

    WavValidationReport {
        valid,
        sample_rate,
        channels,
        bits_per_sample,
        format_tag,
        data_bytes: declared_data_bytes,
        frame_count,
        duration_ms,
        error: if valid {
            None
        } else {
            Some(format!(
                "Header/payload mismatch (declared={}, disk={})",
                declared_data_bytes, payload_on_disk
            ))
        },
    }
}

#[derive(Debug, Clone)]
pub struct RecoveredWavResult {
    pub final_path: PathBuf,
    pub total_bytes: u64,
    pub frame_count: u64,
    pub duration_ms: i64,
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: &'static str,
}

/// Repairs an interrupted `.wav.part` file by reading its existing 44-byte fmt header,
/// trimming any partial trailing frame, patching RIFF/data sizes, and renaming to `.wav`.
pub fn recover_wav_part(part_path: &Path, final_path: &Path) -> AppResult<RecoveredWavResult> {
    let mut file = OpenOptions::new().read(true).write(true).open(part_path)?;
    let len = file.metadata()?.len();
    if len <= WAV_HEADER_BYTES {
        return Err(AppError::Validation(
            "Incomplete chunk has zero audio payload bytes".to_string(),
        ));
    }

    let mut hdr = [0u8; 44];
    file.read_exact(&mut hdr)?;
    if &hdr[0..4] != b"RIFF" || &hdr[8..12] != b"WAVE" || &hdr[12..16] != b"fmt " {
        return Err(AppError::Validation(
            "Corrupted WAV header in .part file".to_string(),
        ));
    }

    let format_tag = u16::from_le_bytes([hdr[20], hdr[21]]);
    let channels = u16::from_le_bytes([hdr[22], hdr[23]]);
    let sample_rate = u32::from_le_bytes([hdr[24], hdr[25], hdr[26], hdr[27]]);
    let block_align = u16::from_le_bytes([hdr[32], hdr[33]]);
    let bits_per_sample = u16::from_le_bytes([hdr[34], hdr[35]]);

    let sample_format = match (format_tag, bits_per_sample) {
        (1, 16) => WavSampleFormat::Pcm16,
        (3, 32) => WavSampleFormat::Float32,
        _ => {
            return Err(AppError::Validation(format!(
                "Unsupported WAV fmt in recovery: tag={} bps={}",
                format_tag, bits_per_sample
            )));
        }
    };

    if block_align == 0 || sample_rate == 0 || channels == 0 {
        return Err(AppError::Validation(
            "Invalid WAV geometry in .part file".to_string(),
        ));
    }

    let raw_payload = len - WAV_HEADER_BYTES;
    let aligned_payload = raw_payload - (raw_payload % (block_align as u64));
    if aligned_payload == 0 {
        return Err(AppError::Validation(
            "No complete audio frames in .part file".to_string(),
        ));
    }

    if aligned_payload != raw_payload {
        file.set_len(WAV_HEADER_BYTES + aligned_payload)?;
    }

    let spec = WavFormatSpec {
        sample_format,
        sample_rate,
        channels,
    };
    let data_u32 = u32::try_from(aligned_payload).unwrap_or(u32::MAX);
    let patched = build_wav_header(spec, data_u32);
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&patched)?;
    file.sync_all()?;
    drop(file);

    if final_path.exists() {
        fs::remove_file(final_path)?;
    }
    fs::rename(part_path, final_path)?;

    let frame_count = aligned_payload / (block_align as u64);
    let duration_ms = spec.duration_ms_for_frames(frame_count);

    Ok(RecoveredWavResult {
        final_path: final_path.to_path_buf(),
        total_bytes: WAV_HEADER_BYTES + aligned_payload,
        frame_count,
        duration_ms,
        sample_rate,
        channels,
        sample_format: sample_format.as_str(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!("meetmind_wav_test_{}_{}", label, nanos))
    }

    #[test]
    fn atomic_write_and_crash_part_recovery_produce_valid_wav() {
        let dir = test_dir("recovery");
        fs::create_dir_all(&dir).expect("mkdir");
        let spec = WavFormatSpec {
            sample_format: WavSampleFormat::Float32,
            sample_rate: 48_000,
            channels: 2,
        };

        // 1. Test clean atomic finalize
        let part1 = dir.join("chunk_000001.wav.part");
        let final1 = dir.join("chunk_000001.wav");
        let mut w1 = AtomicChunkWriter::create(part1.clone(), final1.clone(), spec).expect("create");
        let frames = 4800u64; // 100 ms
        let payload = vec![0u8; (frames as usize) * (spec.block_align() as usize)];
        w1.write_frames(&payload, frames).expect("write");
        let (out, bytes, cnt, dur) = w1.finalize().expect("finalize");
        assert_eq!(out, final1);
        assert!(!part1.exists());
        assert_eq!(cnt, frames);
        assert_eq!(dur, 100);
        assert_eq!(bytes, 44 + payload.len() as u64);
        let report = validate_wav_file(&final1);
        assert!(report.valid, "validation failed: {:?}", report.error);

        // 2. Simulate abrupt process kill mid-write with trailing partial bytes
        let part2 = dir.join("chunk_000002.wav.part");
        let final2 = dir.join("chunk_000002.wav");
        {
            let mut f = File::create(&part2).expect("create part2");
            // Simulate stale 0-byte data size in header while payload was appended!
            f.write_all(&build_wav_header(spec, 0)).expect("hdr");
            f.write_all(&payload).expect("frames");
            f.write_all(&[1, 2, 3]).expect("partial broken frame");
            f.sync_all().expect("sync");
        }

        let recovered = recover_wav_part(&part2, &final2).expect("recover part2");
        assert!(!part2.exists());
        assert!(final2.exists());
        assert_eq!(recovered.frame_count, frames);
        assert_eq!(recovered.duration_ms, 100);
        let rep2 = validate_wav_file(&final2);
        assert!(rep2.valid, "recovered wav invalid: {:?}", rep2.error);

        let _ = fs::remove_dir_all(&dir);
    }
}
