use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crossbeam_channel::{bounded, Sender};
use uuid::Uuid;

use crate::database::capture_repo::NewAudioGapRecord;
use crate::database::Database;
use crate::error::{AppError, AppResult};

pub const EVENT_QUEUE_CAPACITY: usize = 2048;

pub enum TelemetryPersistMsg {
    TimelineEvent {
        meeting_id: String,
        track_id: Option<String>,
        track_role: &'static str,
        event_type: &'static str,
        start_offset_ms: i64,
        end_offset_ms: Option<i64>,
        qpc_ticks: i64,
        device_id: Option<String>,
        details_json: Option<String>,
    },
    AudioGap {
        meeting_id: String,
        track_id: String,
        track_role: &'static str,
        gap_category: &'static str,
        reason: String,
        qpc_ticks: i64,
        start_offset_ms: i64,
        end_offset_ms: i64,
        starting_frame_pos: u64,
        missing_frames: u64,
        missing_duration_ms: i64,
        sample_rate: u32,
    },
    Stop,
}

/// Dedicated persistence worker for critical timeline events and gap records.
/// Completely independent of audio frame queues so audio queue saturation never drops events.
#[derive(Clone)]
pub struct TimelineEventHandle {
    tx: Sender<TelemetryPersistMsg>,
}

impl TimelineEventHandle {
    pub fn record_event(
        &self,
        meeting_id: &str,
        track_id: Option<&str>,
        track_role: &'static str,
        event_type: &'static str,
        start_offset_ms: i64,
        end_offset_ms: Option<i64>,
        qpc_ticks: i64,
        device_id: Option<&str>,
        details_json: Option<&str>,
    ) {
        let _ = self.tx.try_send(TelemetryPersistMsg::TimelineEvent {
            meeting_id: meeting_id.to_string(),
            track_id: track_id.map(str::to_string),
            track_role,
            event_type,
            start_offset_ms,
            end_offset_ms,
            qpc_ticks,
            device_id: device_id.map(str::to_string),
            details_json: details_json.map(str::to_string),
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_gap(
        &self,
        meeting_id: &str,
        track_id: &str,
        track_role: &'static str,
        gap_category: &'static str,
        reason: &str,
        qpc_ticks: i64,
        start_offset_ms: i64,
        end_offset_ms: i64,
        starting_frame_pos: u64,
        missing_frames: u64,
        missing_duration_ms: i64,
        sample_rate: u32,
    ) {
        let _ = self.tx.try_send(TelemetryPersistMsg::AudioGap {
            meeting_id: meeting_id.to_string(),
            track_id: track_id.to_string(),
            track_role,
            gap_category,
            reason: reason.to_string(),
            qpc_ticks,
            start_offset_ms,
            end_offset_ms,
            starting_frame_pos,
            missing_frames,
            missing_duration_ms,
            sample_rate,
        });
    }
}

pub struct TimelineEventWorker {
    tx: Sender<TelemetryPersistMsg>,
    handle: Option<JoinHandle<()>>,
}

impl TimelineEventWorker {
    pub fn spawn(db: Arc<Database>) -> AppResult<Self> {
        let (tx, rx) = bounded::<TelemetryPersistMsg>(EVENT_QUEUE_CAPACITY);
        let handle = thread::Builder::new()
            .name("meetmind-timeline-events".to_string())
            .spawn(move || {
                while let Ok(msg) = rx.recv() {
                    match msg {
                        TelemetryPersistMsg::TimelineEvent {
                            meeting_id,
                            track_id,
                            track_role,
                            event_type,
                            start_offset_ms,
                            end_offset_ms,
                            qpc_ticks,
                            device_id,
                            details_json,
                        } => {
                            let _ = db.insert_timeline_event(
                                &Uuid::new_v4().to_string(),
                                &meeting_id,
                                track_id.as_deref(),
                                track_role,
                                event_type,
                                start_offset_ms,
                                end_offset_ms,
                                qpc_ticks,
                                device_id.as_deref(),
                                details_json.as_deref(),
                            );
                        }
                        TelemetryPersistMsg::AudioGap {
                            meeting_id,
                            track_id,
                            track_role,
                            gap_category,
                            reason,
                            qpc_ticks,
                            start_offset_ms,
                            end_offset_ms,
                            starting_frame_pos,
                            missing_frames,
                            missing_duration_ms,
                            sample_rate,
                        } => {
                            let _ = db.insert_audio_gap(&NewAudioGapRecord {
                                id: &Uuid::new_v4().to_string(),
                                meeting_id: &meeting_id,
                                track_id: &track_id,
                                track_role,
                                gap_category,
                                reason: &reason,
                                qpc_ticks,
                                start_offset_ms,
                                end_offset_ms,
                                starting_frame_pos,
                                missing_frames,
                                missing_duration_ms,
                                sample_rate,
                            });
                        }
                        TelemetryPersistMsg::Stop => break,
                    }
                }
            })
            .map_err(|e| AppError::Platform(format!("Failed to spawn timeline event worker: {}", e)))?;

        Ok(Self {
            tx,
            handle: Some(handle),
        })
    }

    pub fn handle(&self) -> TimelineEventHandle {
        TimelineEventHandle {
            tx: self.tx.clone(),
        }
    }

    pub fn stop_and_join(mut self) {
        let _ = self.tx.send(TelemetryPersistMsg::Stop);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::capture_repo::{NewAudioTrackRecord, NewMeetingRecord};

    #[test]
    fn persists_gaps_and_events_on_independent_channel() {
        let db = Arc::new(Database::open_in_memory().expect("open db"));
        db.create_recording_meeting(&NewMeetingRecord {
            id: "m-ev",
            title: "Gap Test",
            platform_hint: None,
            started_at: "2026-11-30T00:00:00Z",
            qpc_origin: 1000,
            qpc_frequency: 10_000_000,
            report_language: None,
            consent_acknowledged: true,
        })
        .expect("meeting");
        db.insert_audio_track(&NewAudioTrackRecord {
            id: "t-ev",
            meeting_id: "m-ev",
            track_role: "microphone",
            device_id: "mic1",
            device_name: "Mic",
            sample_rate: 48_000,
            channels: 2,
            sample_format: "f32le",
            file_path: "track_b",
            started_offset_ms: 0,
        })
        .expect("track");

        let worker = TimelineEventWorker::spawn(db.clone()).expect("spawn");
        let h = worker.handle();
        h.record_event(
            "m-ev",
            Some("t-ev"),
            "microphone",
            "buffer_overrun",
            5000,
            Some(5120),
            50000,
            Some("mic1"),
            Some("{\"missingFrames\":5760}"),
        );
        h.record_gap(
            "m-ev",
            "t-ev",
            "microphone",
            "missing_audio",
            "bounded_queue_full",
            50000,
            5000,
            5120,
            240_000,
            5_760,
            120,
            48_000,
        );
        worker.stop_and_join();

        let detail = db.get_meeting_detail("m-ev").expect("detail");
        assert_eq!(detail.timeline_events.len(), 1);
        assert_eq!(detail.audio_gaps.len(), 1);
        assert_eq!(detail.audio_gaps[0].missing_frames, 5_760);
        assert_eq!(detail.audio_gaps[0].gap_category, "missing_audio");
    }
}
