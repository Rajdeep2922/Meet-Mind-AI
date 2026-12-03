use std::path::{Path, PathBuf};

use serde::Serialize;
use uuid::Uuid;

use crate::audio::clock::SessionClock;
use crate::audio::wav::{recover_wav_part, validate_wav_file, WavValidationReport};
use crate::database::capture_repo::FinalizeChunkRecord;
use crate::database::Database;
use crate::error::AppResult;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryReport {
    pub interrupted_meetings: usize,
    pub recovered_chunks: usize,
    pub adopted_orphan_chunks: usize,
    pub corrupted_chunks: usize,
    pub missing_chunk_files: usize,
    pub details: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingAudioInspection {
    pub meeting_id: String,
    pub total_chunks: usize,
    pub playable_chunks: usize,
    pub invalid_chunks: usize,
    pub total_duration_ms: i64,
    pub chunk_reports: Vec<ChunkInspectionItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkInspectionItem {
    pub chunk_id: String,
    pub track_id: String,
    pub sequence_no: i64,
    pub finalization_state: String,
    pub validation: WavValidationReport,
}

/// Scans SQLite and the recordings directory on startup to recover interrupted
/// recordings, repair `.wav.part` files, detect orphaned WAV files, and flag missing files.
pub fn recover_unfinished_recordings(
    db: &Database,
    recordings_root: &Path,
) -> AppResult<RecoveryReport> {
    let mut report = RecoveryReport {
        interrupted_meetings: 0,
        recovered_chunks: 0,
        adopted_orphan_chunks: 0,
        corrupted_chunks: 0,
        missing_chunk_files: 0,
        details: Vec::new(),
    };

    let unfinished_ids = db.find_unfinished_meetings()?;
    for meeting_id in &unfinished_ids {
        report.interrupted_meetings += 1;
        db.update_meeting_status(
            meeting_id,
            "interrupted_recoverable",
            None,
            None,
            Some("Application terminated unexpectedly during recording; recovery scan applied."),
        )?;
        let _ = db.insert_timeline_event(
            &Uuid::new_v4().to_string(),
            meeting_id,
            None,
            "session",
            "crash_recovered",
            0,
            None,
            SessionClock::now_qpc_ticks(),
            None,
            Some("{\"source\":\"startup_recovery\"}"),
        );
        report
            .details
            .push(format!("Marked unfinished meeting {} as recoverable.", meeting_id));
    }

    let all_meeting_ids = db.list_all_meeting_ids()?;
    for meeting_id in all_meeting_ids {
        let tracks = db.list_tracks_for_meeting(&meeting_id)?;
        let meeting_dir = recordings_root.join(&meeting_id);

        // 1. Recover any DB-registered 'writing' chunks whose .part files remain on disk
        let writing_chunks = db.list_writing_chunks_for_meeting(&meeting_id)?;
        for (chunk_id, file_path, start_offset_ms) in writing_chunks {
            let part_path = PathBuf::from(&file_path);
            if part_path.exists() {
                let final_path = strip_part_suffix(&part_path);
                match recover_wav_part(&part_path, &final_path) {
                    Ok(rec) => {
                        let final_str = rec.final_path.to_string_lossy().to_string();
                        let _ = db.finalize_audio_chunk(&FinalizeChunkRecord {
                            id: &chunk_id,
                            end_offset_ms: start_offset_ms + rec.duration_ms,
                            duration_ms: rec.duration_ms,
                            qpc_end_ticks: SessionClock::now_qpc_ticks(),
                            device_pos_end_frames: None,
                            file_path: &final_str,
                            byte_size: rec.total_bytes,
                            frame_count: rec.frame_count,
                            active_frames: rec.frame_count,
                            silent_frames: 0,
                            dropped_frames: 0,
                            drift_ppm: None,
                            finalization_state: "recovered",
                        });
                        report.recovered_chunks += 1;
                    }
                    Err(e) => {
                        let _ = db.mark_chunk_state(&chunk_id, "corrupted");
                        report.corrupted_chunks += 1;
                        report.details.push(format!(
                            "Could not recover incomplete chunk for meeting {}: {}",
                            meeting_id, e
                        ));
                    }
                }
            } else {
                let _ = db.mark_chunk_state(&chunk_id, "corrupted");
                report.missing_chunk_files += 1;
            }
        }

        // 2. Verify finalized/recovered chunks still exist on disk
        let chunks = db.list_all_chunks_for_meeting(&meeting_id)?;
        for chunk in chunks {
            if chunk.finalization_state == "finalized" || chunk.finalization_state == "recovered" {
                let p = PathBuf::from(&chunk.file_path);
                if !p.exists() {
                    let _ = db.mark_chunk_state(&chunk.id, "corrupted");
                    report.missing_chunk_files += 1;
                    report.details.push(format!(
                        "Missing audio chunk file detected for meeting {} (seq {})",
                        meeting_id, chunk.sequence_no
                    ));
                }
            }
        }

        // 3. Detect orphaned .wav or .wav.part files inside track folders not indexed in SQLite
        for (subdir, track_role) in [("track_a", "system_loopback"), ("track_b", "microphone")] {
            let track_dir = meeting_dir.join(subdir);
            if !track_dir.exists() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&track_dir) else {
                continue;
            };
            let matching_track = tracks.iter().find(|t| t.track_role == track_role);

            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name.ends_with(".wav.part") {
                    let path_str = path.to_string_lossy().to_string();
                    if db.find_chunk_by_path(&path_str)?.is_none() {
                        let final_path = strip_part_suffix(&path);
                        if let Ok(rec) = recover_wav_part(&path, &final_path) {
                            if let Some(track) = matching_track {
                                let seq = db.next_chunk_sequence(&track.id)?;
                                let cid = Uuid::new_v4().to_string();
                                let final_str = rec.final_path.to_string_lossy().to_string();
                                db.insert_audio_chunk_writing(
                                    &cid,
                                    &meeting_id,
                                    &track.id,
                                    seq,
                                    0,
                                    0,
                                    None,
                                    rec.sample_rate,
                                    rec.channels,
                                    &final_str,
                                )?;
                                db.finalize_audio_chunk(&FinalizeChunkRecord {
                                    id: &cid,
                                    end_offset_ms: rec.duration_ms,
                                    duration_ms: rec.duration_ms,
                                    qpc_end_ticks: 0,
                                    device_pos_end_frames: None,
                                    file_path: &final_str,
                                    byte_size: rec.total_bytes,
                                    frame_count: rec.frame_count,
                                    active_frames: rec.frame_count,
                                    silent_frames: 0,
                                    dropped_frames: 0,
                                    drift_ppm: None,
                                    finalization_state: "recovered",
                                })?;
                                report.adopted_orphan_chunks += 1;
                            }
                        } else {
                            report.corrupted_chunks += 1;
                        }
                    }
                } else if name.ends_with(".wav") {
                    let path_str = path.to_string_lossy().to_string();
                    if db.find_chunk_by_path(&path_str)?.is_none() {
                        let validation = validate_wav_file(&path);
                        if validation.valid {
                            if let Some(track) = matching_track {
                                let seq = db.next_chunk_sequence(&track.id)?;
                                let cid = Uuid::new_v4().to_string();
                                db.insert_audio_chunk_writing(
                                    &cid,
                                    &meeting_id,
                                    &track.id,
                                    seq,
                                    0,
                                    0,
                                    None,
                                    validation.sample_rate,
                                    validation.channels,
                                    &path_str,
                                )?;
                                db.finalize_audio_chunk(&FinalizeChunkRecord {
                                    id: &cid,
                                    end_offset_ms: validation.duration_ms,
                                    duration_ms: validation.duration_ms,
                                    qpc_end_ticks: 0,
                                    device_pos_end_frames: None,
                                    file_path: &path_str,
                                    byte_size: 44 + validation.data_bytes,
                                    frame_count: validation.frame_count,
                                    active_frames: validation.frame_count,
                                    silent_frames: 0,
                                    dropped_frames: 0,
                                    drift_ppm: None,
                                    finalization_state: "recovered",
                                })?;
                                report.adopted_orphan_chunks += 1;
                            }
                        } else {
                            report.corrupted_chunks += 1;
                        }
                    }
                }
            }
        }

        // 4. Mark any tracks left 'active' or 'paused' as 'finalized' with recomputed chunk totals
        let refreshed_chunks = db.list_all_chunks_for_meeting(&meeting_id)?;
        for track in tracks {
            if track.status == "active" || track.status == "paused" {
                let track_chunks: Vec<_> = refreshed_chunks
                    .iter()
                    .filter(|c| c.track_id == track.id && c.finalization_state != "corrupted")
                    .collect();
                let frames_sum: u64 = track_chunks.iter().map(|c| c.frame_count.max(0) as u64).sum();
                let dur_sum: i64 = track_chunks.iter().map(|c| c.duration_ms).sum();
                let silent_sum: u64 = track_chunks.iter().map(|c| c.silent_frames.max(0) as u64).sum();
                let max_end: Option<i64> = track_chunks.iter().map(|c| c.end_offset_ms).max();

                let _ = db.update_audio_track_stats(
                    &track.id,
                    "finalized",
                    max_end.or(track.ended_offset_ms),
                    frames_sum.max(track.total_frames.max(0) as u64),
                    dur_sum.max(track.duration_ms),
                    track.dropped_packets as u64,
                    track.buffer_overruns as u64,
                    silent_sum.max(track.silent_frames.max(0) as u64),
                    track.estimated_drift_ppm,
                );
            }
        }

        if unfinished_ids.contains(&meeting_id) {
            let _ = db.recompute_meeting_duration(&meeting_id);
        }
    }

    if let Ok(requeued) = db.requeue_interrupted_transcription_work() {
        if requeued > 0 {
            report.details.push(format!(
                "Re-queued {} finalized chunks for transcription recovery.",
                requeued
            ));
        }
    }

    if let Ok(intel_recovered) = db.recover_interrupted_intelligence_jobs() {
        if intel_recovered > 0 {
            report.details.push(format!(
                "Marked {} interrupted post-meeting analysis report(s) as failed (safe to retry).",
                intel_recovered
            ));
        }
    }

    Ok(report)
}

pub fn inspect_meeting_audio(db: &Database, meeting_id: &str) -> AppResult<MeetingAudioInspection> {
    let detail = db.get_meeting_detail(meeting_id)?;
    let mut playable_chunks = 0usize;
    let mut invalid_chunks = 0usize;
    let mut total_duration_ms = 0i64;
    let mut chunk_reports = Vec::with_capacity(detail.chunks.len());

    for chunk in &detail.chunks {
        let validation = validate_wav_file(Path::new(&chunk.file_path));
        if validation.valid {
            playable_chunks += 1;
            total_duration_ms += validation.duration_ms;
        } else {
            invalid_chunks += 1;
        }
        chunk_reports.push(ChunkInspectionItem {
            chunk_id: chunk.id.clone(),
            track_id: chunk.track_id.clone(),
            sequence_no: chunk.sequence_no,
            finalization_state: chunk.finalization_state.clone(),
            validation,
        });
    }

    Ok(MeetingAudioInspection {
        meeting_id: meeting_id.to_string(),
        total_chunks: detail.chunks.len(),
        playable_chunks,
        invalid_chunks,
        total_duration_ms,
        chunk_reports,
    })
}

fn strip_part_suffix(part_path: &Path) -> PathBuf {
    let raw = part_path.to_string_lossy();
    if let Some(stripped) = raw.strip_suffix(".part") {
        PathBuf::from(stripped)
    } else {
        part_path.with_extension("wav")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::wav::{build_wav_header, WavFormatSpec, WavSampleFormat};
    use crate::database::capture_repo::{NewAudioTrackRecord, NewMeetingRecord};
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn recovers_interrupted_meeting_incomplete_parts_orphans_and_missing_files() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("meetmind_recov_test_{}", nanos));
        let rec_root = root.join("recordings");
        let db_path = root.join("test.db");
        std::fs::create_dir_all(&rec_root).expect("mkdir");

        let db = Database::open_at(&db_path).expect("open db");
        let meeting_id = "m-crash-1";
        let track_b_id = "tb-1";
        let track_b_dir = rec_root.join(meeting_id).join("track_b");
        std::fs::create_dir_all(&track_b_dir).expect("mkdir track");

        db.create_recording_meeting(&NewMeetingRecord {
            id: meeting_id,
            title: "Interrupted Meeting",
            platform_hint: Some("Zoom"),
            started_at: "2026-11-30T00:00:00Z",
            qpc_origin: 1000,
            qpc_frequency: 10_000_000,
            report_language: Some("en"),
            consent_acknowledged: true,
        })
        .expect("insert meeting");

        db.insert_audio_track(&NewAudioTrackRecord {
            id: track_b_id,
            meeting_id,
            track_role: "microphone",
            device_id: "dev-mic",
            device_name: "Test Mic",
            sample_rate: 48_000,
            channels: 1,
            sample_format: "f32le",
            file_path: &track_b_dir.to_string_lossy(),
            started_offset_ms: 0,
        })
        .expect("insert track");

        let spec = WavFormatSpec {
            sample_format: WavSampleFormat::Float32,
            sample_rate: 48_000,
            channels: 1,
        };
        let payload = vec![0u8; 4800 * (spec.block_align() as usize)]; // 100ms

        // 1. Registered 'writing' .part file on disk
        let part_file = track_b_dir.join("chunk_000001.wav.part");
        {
            let mut f = std::fs::File::create(&part_file).expect("create part");
            f.write_all(&build_wav_header(spec, 0)).expect("hdr");
            f.write_all(&payload).expect("payload");
        }
        db.insert_audio_chunk_writing(
            "ch-writing",
            meeting_id,
            track_b_id,
            1,
            0,
            1000,
            Some(0),
            48_000,
            1,
            &part_file.to_string_lossy(),
        )
        .expect("insert writing chunk");

        // 2. Orphaned .wav file on disk not in SQLite
        let orphan_file = track_b_dir.join("chunk_000002.wav");
        {
            let mut f = std::fs::File::create(&orphan_file).expect("create orphan");
            f.write_all(&build_wav_header(spec, payload.len() as u32))
                .expect("hdr");
            f.write_all(&payload).expect("payload");
        }

        // 3. Finalized DB row whose file is missing from disk
        let missing_path = track_b_dir.join("chunk_000003.wav");
        db.insert_audio_chunk_writing(
            "ch-missing",
            meeting_id,
            track_b_id,
            3,
            200,
            2000,
            Some(9600),
            48_000,
            1,
            &missing_path.to_string_lossy(),
        )
        .expect("insert missing");
        db.mark_chunk_state("ch-missing", "finalized")
            .expect("mark finalized");

        let report = recover_unfinished_recordings(&db, &rec_root).expect("recover");
        assert_eq!(report.interrupted_meetings, 1);
        assert_eq!(report.recovered_chunks, 1);
        assert_eq!(report.adopted_orphan_chunks, 1);
        assert_eq!(report.missing_chunk_files, 1);

        let detail = db.get_meeting_detail(meeting_id).expect("detail");
        assert_eq!(detail.meeting.status, "interrupted_recoverable");
        assert_eq!(detail.chunks.len(), 3);
        assert!(detail.chunks.iter().any(|c| c.finalization_state == "recovered"));
        assert!(detail.chunks.iter().any(|c| c.finalization_state == "corrupted"));

        let _ = std::fs::remove_dir_all(&root);
    }
}
