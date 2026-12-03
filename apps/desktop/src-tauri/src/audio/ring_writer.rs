use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crossbeam_channel::{bounded, Receiver, Sender, TrySendError};
use uuid::Uuid;

use crate::audio::wav::{AtomicChunkWriter, WavFormatSpec};
use crate::database::capture_repo::FinalizeChunkRecord;
use crate::database::Database;
use crate::error::{AppError, AppResult};
use crate::transcription::ChunkReadySignal;

pub const CHUNK_MAX_DURATION_MS: i64 = 3_500;

/// 1024 audio packets per track (~10.24 seconds at 10ms WASAPI packet cadence;
/// ~4.0 MB max buffered PCM per track at 48 kHz stereo f32le, ~8.0 MB total dual-track).
pub const BOUNDED_QUEUE_CAPACITY: usize = 1024;

pub enum DiskWriterMsg {
    Frames {
        bytes: Vec<u8>,
        frames: u64,
        start_offset_ms: i64,
        end_offset_ms: i64,
        qpc_start_ticks: i64,
        qpc_end_ticks: i64,
        device_pos_start: u64,
        device_pos_end: u64,
        is_silent_flag: bool,
        dropped_frames: u64,
        drift_ppm: Option<f64>,
        gap_before_ms: i64,
        gap_reason: Option<String>,
    },
    RollChunk,
    Stop,
}

pub struct BoundedDiskWriter {
    tx: Sender<DiskWriterMsg>,
    recycle_rx: Receiver<Vec<u8>>,
    handle: Option<JoinHandle<()>>,
}

struct OpenChunkState {
    chunk_id: String,
    track_id: String,
    sequence_no: i64,
    part_path: PathBuf,
    writer: AtomicChunkWriter,
    start_offset_ms: i64,
    last_offset_ms: i64,
    last_qpc_ticks: i64,
    last_device_pos: Option<u64>,
    active_frames: u64,
    silent_frames: u64,
    dropped_frames: u64,
    last_drift_ppm: Option<f64>,
}

impl BoundedDiskWriter {
    pub fn spawn(
        db: Arc<Database>,
        meeting_id: String,
        track_id: String,
        chunk_dir: PathBuf,
        spec: WavFormatSpec,
        initial_sequence: i64,
    ) -> AppResult<Self> {
        Self::spawn_with_notifier(
            db,
            meeting_id,
            track_id,
            chunk_dir,
            spec,
            initial_sequence,
            None,
        )
    }

    pub fn spawn_with_notifier(
        db: Arc<Database>,
        meeting_id: String,
        track_id: String,
        chunk_dir: PathBuf,
        spec: WavFormatSpec,
        initial_sequence: i64,
        chunk_notify_tx: Option<Sender<ChunkReadySignal>>,
    ) -> AppResult<Self> {
        std::fs::create_dir_all(&chunk_dir)?;
        let (tx, rx) = bounded::<DiskWriterMsg>(BOUNDED_QUEUE_CAPACITY);
        let (recycle_tx, recycle_rx) = bounded::<Vec<u8>>(BOUNDED_QUEUE_CAPACITY);

        let handle = thread::Builder::new()
            .name(format!("meetmind-writer-{}", &track_id[..8.min(track_id.len())]))
            .spawn(move || {
                run_writer_loop(
                    rx,
                    recycle_tx,
                    db,
                    meeting_id,
                    track_id,
                    chunk_dir,
                    spec,
                    initial_sequence,
                    chunk_notify_tx,
                );
            })
            .map_err(|e| AppError::Platform(format!("Failed to spawn disk writer: {}", e)))?;

        Ok(Self {
            tx,
            recycle_rx,
            handle: Some(handle),
        })
    }

    /// Reuses a recycled audio buffer when available to eliminate steady-state
    /// heap allocations on the real-time WASAPI capture thread.
    pub fn acquire_buffer(&self, byte_len: usize) -> Vec<u8> {
        match self.recycle_rx.try_recv() {
            Ok(mut buf) => {
                buf.clear();
                if buf.capacity() < byte_len {
                    buf.reserve(byte_len - buf.capacity());
                }
                buf
            }
            Err(_) => Vec::with_capacity(byte_len),
        }
    }

    /// Non-blocking enqueue for real-time audio capture threads.
    /// Returns `Err(())` if bounded queue is full (caller records `buffer_overrun`).
    pub fn try_push(&self, msg: DiskWriterMsg) -> Result<(), ()> {
        match self.tx.try_send(msg) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => Err(()),
        }
    }

    /// Non-blocking chunk roll signal (used on discontinuities, idle gaps, and post-overrun recovery).
    pub fn try_roll_chunk(&self) {
        let _ = self.tx.try_send(DiskWriterMsg::RollChunk);
    }

    pub fn roll_chunk(&self) {
        let _ = self.tx.send(DiskWriterMsg::RollChunk);
    }

    pub fn stop_and_join(mut self) {
        let _ = self.tx.send(DiskWriterMsg::Stop);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_writer_loop(
    rx: Receiver<DiskWriterMsg>,
    recycle_tx: Sender<Vec<u8>>,
    db: Arc<Database>,
    meeting_id: String,
    track_id: String,
    chunk_dir: PathBuf,
    spec: WavFormatSpec,
    mut sequence_no: i64,
    chunk_notify_tx: Option<Sender<ChunkReadySignal>>,
) {
    let mut current: Option<OpenChunkState> = None;

    while let Ok(msg) = rx.recv() {
        match msg {
            DiskWriterMsg::Frames {
                mut bytes,
                frames,
                start_offset_ms,
                end_offset_ms,
                qpc_start_ticks,
                qpc_end_ticks,
                device_pos_start,
                device_pos_end,
                is_silent_flag,
                dropped_frames,
                drift_ppm,
                gap_before_ms,
                gap_reason,
            } => {
                if current.is_none() {
                    let seq = sequence_no;
                    sequence_no += 1;
                    let chunk_id = Uuid::new_v4().to_string();
                    let base = format!("chunk_{:06}", seq);
                    let part_path = chunk_dir.join(format!("{}.wav.part", base));
                    let final_path = chunk_dir.join(format!("{}.wav", base));

                    match AtomicChunkWriter::create(part_path.clone(), final_path, spec) {
                        Ok(writer) => {
                            let part_str = part_path.to_string_lossy().to_string();
                            let _ = db.insert_audio_chunk_writing_with_gap(
                                &chunk_id,
                                &meeting_id,
                                &track_id,
                                seq,
                                start_offset_ms,
                                qpc_start_ticks,
                                Some(device_pos_start),
                                spec.sample_rate,
                                spec.channels,
                                &part_str,
                                gap_before_ms,
                                gap_reason.as_deref(),
                            );
                            current = Some(OpenChunkState {
                                chunk_id,
                                track_id: track_id.clone(),
                                sequence_no: seq,
                                part_path,
                                writer,
                                start_offset_ms,
                                last_offset_ms: end_offset_ms,
                                last_qpc_ticks: qpc_end_ticks,
                                last_device_pos: Some(device_pos_end),
                                active_frames: 0,
                                silent_frames: 0,
                                dropped_frames: 0,
                                last_drift_ppm: drift_ppm,
                            });
                        }
                        Err(_) => {
                            bytes.clear();
                            let _ = recycle_tx.try_send(bytes);
                            continue;
                        }
                    }
                }

                if let Some(state) = current.as_mut() {
                    let write_res = state.writer.write_frames(&bytes, frames);
                    bytes.clear();
                    let _ = recycle_tx.try_send(bytes);

                    if write_res.is_ok() {
                        state.last_offset_ms = end_offset_ms;
                        state.last_qpc_ticks = qpc_end_ticks;
                        state.last_device_pos = Some(device_pos_end);
                        if is_silent_flag {
                            state.silent_frames += frames;
                        } else {
                            state.active_frames += frames;
                        }
                        state.dropped_frames += dropped_frames;
                        if drift_ppm.is_some() {
                            state.last_drift_ppm = drift_ppm;
                        }

                        if state.writer.duration_ms() >= CHUNK_MAX_DURATION_MS {
                            if let Some(done) = current.take() {
                                finalize_state(&db, done, chunk_notify_tx.as_ref());
                            }
                        }
                    } else if let Some(broken) = current.take() {
                        let _ = db.mark_chunk_state(&broken.chunk_id, "corrupted");
                    }
                } else {
                    bytes.clear();
                    let _ = recycle_tx.try_send(bytes);
                }
            }
            DiskWriterMsg::RollChunk => {
                if let Some(done) = current.take() {
                    finalize_state(&db, done, chunk_notify_tx.as_ref());
                }
            }
            DiskWriterMsg::Stop => {
                if let Some(done) = current.take() {
                    finalize_state(&db, done, chunk_notify_tx.as_ref());
                }
                break;
            }
        }
    }
}

fn finalize_state(
    db: &Database,
    state: OpenChunkState,
    chunk_notify_tx: Option<&Sender<ChunkReadySignal>>,
) {
    if state.writer.frame_count() == 0 {
        drop(state.writer);
        let _ = std::fs::remove_file(&state.part_path);
        let _ = db.mark_chunk_state(&state.chunk_id, "corrupted");
        return;
    }

    match state.writer.finalize() {
        Ok((final_path, byte_size, frame_count, duration_ms)) => {
            let final_str = final_path.to_string_lossy().to_string();
            let end_offset_ms = state.last_offset_ms.max(state.start_offset_ms + duration_ms);
            let _ = db.finalize_audio_chunk(&FinalizeChunkRecord {
                id: &state.chunk_id,
                end_offset_ms,
                duration_ms,
                qpc_end_ticks: state.last_qpc_ticks,
                device_pos_end_frames: state.last_device_pos,
                file_path: &final_str,
                byte_size,
                frame_count,
                active_frames: state.active_frames,
                silent_frames: state.silent_frames,
                dropped_frames: state.dropped_frames,
                drift_ppm: state.last_drift_ppm,
                finalization_state: "finalized",
            });
            if let Some(tx) = chunk_notify_tx {
                let _ = tx.try_send(ChunkReadySignal {
                    chunk_id: state.chunk_id,
                    track_id: state.track_id,
                    sequence_no: state.sequence_no,
                });
            }
        }
        Err(_) => {
            let _ = db.mark_chunk_state(&state.chunk_id, "corrupted");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn bounded_writer_reports_overrun_without_blocking_when_full() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("meetmind_overrun_{}", nanos));
        std::fs::create_dir_all(&dir).expect("mkdir");

        let (tx, _rx) = bounded::<DiskWriterMsg>(BOUNDED_QUEUE_CAPACITY);
        for _ in 0..BOUNDED_QUEUE_CAPACITY {
            assert!(tx.try_send(DiskWriterMsg::RollChunk).is_ok());
        }
        assert!(tx.try_send(DiskWriterMsg::RollChunk).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writer_persists_gap_metadata_and_recycles_buffers() {
        use crate::audio::wav::WavSampleFormat;
        use crate::database::capture_repo::{NewAudioTrackRecord, NewMeetingRecord};
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("meetmind_gap_meta_{}", nanos));
        std::fs::create_dir_all(&root).expect("mkdir");

        let db = Arc::new(Database::open_at(&root.join("t.db")).expect("db"));
        db.create_recording_meeting(&NewMeetingRecord {
            id: "m-gap",
            title: "Gap Meta",
            platform_hint: None,
            started_at: "2026-11-30T00:00:00Z",
            qpc_origin: 0,
            qpc_frequency: 10_000_000,
            report_language: None,
            consent_acknowledged: true,
        })
        .expect("meeting");
        db.insert_audio_track(&NewAudioTrackRecord {
            id: "t-gap",
            meeting_id: "m-gap",
            track_role: "microphone",
            device_id: "mic",
            device_name: "Mic",
            sample_rate: 48_000,
            channels: 2,
            sample_format: "f32le",
            file_path: "track_b",
            started_offset_ms: 0,
        })
        .expect("track");

        let spec = WavFormatSpec {
            sample_format: WavSampleFormat::Float32,
            sample_rate: 48_000,
            channels: 2,
        };
        let writer = BoundedDiskWriter::spawn(
            db.clone(),
            "m-gap".to_string(),
            "t-gap".to_string(),
            root.join("track_b"),
            spec,
            1,
        )
        .expect("spawn");

        let mut buf1 = writer.acquire_buffer(3840);
        buf1.resize(3840, 0u8);
        writer
            .try_push(DiskWriterMsg::Frames {
                bytes: buf1,
                frames: 480,
                start_offset_ms: 0,
                end_offset_ms: 10,
                qpc_start_ticks: 0,
                qpc_end_ticks: 100_000,
                device_pos_start: 0,
                device_pos_end: 480,
                is_silent_flag: false,
                dropped_frames: 0,
                drift_ppm: None,
                gap_before_ms: 0,
                gap_reason: None,
            })
            .expect("push 1");
        writer.roll_chunk();

        let mut buf2 = writer.acquire_buffer(3840);
        buf2.resize(3840, 0u8);
        writer
            .try_push(DiskWriterMsg::Frames {
                bytes: buf2,
                frames: 480,
                start_offset_ms: 130,
                end_offset_ms: 140,
                qpc_start_ticks: 1_300_000,
                qpc_end_ticks: 1_400_000,
                device_pos_start: 6240,
                device_pos_end: 6720,
                is_silent_flag: false,
                dropped_frames: 0,
                drift_ppm: None,
                gap_before_ms: 120,
                gap_reason: Some("buffer_overrun".to_string()),
            })
            .expect("push 2");
        writer.stop_and_join();

        let detail = db.get_meeting_detail("m-gap").expect("detail");
        assert_eq!(detail.chunks.len(), 2);
        assert!(detail.chunks[1].is_continuous);
        assert_eq!(detail.chunks[1].gap_before_ms, 120);
        assert_eq!(detail.chunks[1].gap_reason.as_deref(), Some("buffer_overrun"));

        let _ = std::fs::remove_dir_all(&root);
    }
}
