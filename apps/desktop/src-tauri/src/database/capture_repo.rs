use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use crate::database::transcription_repo::TranscriptSegmentDto;
use crate::database::{Database, MeetingSummaryRow};
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrackRow {
    pub id: String,
    pub meeting_id: String,
    pub track_role: String,
    pub device_id: String,
    pub device_name: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: String,
    pub started_offset_ms: i64,
    pub ended_offset_ms: Option<i64>,
    pub total_frames: i64,
    pub duration_ms: i64,
    pub dropped_packets: i64,
    pub buffer_overruns: i64,
    pub silent_frames: i64,
    pub estimated_drift_ppm: Option<f64>,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioChunkRow {
    pub id: String,
    pub meeting_id: String,
    pub track_id: String,
    pub sequence_no: i64,
    pub start_offset_ms: i64,
    pub end_offset_ms: i64,
    pub duration_ms: i64,
    pub sample_rate: u32,
    pub channels: u16,
    #[serde(skip_serializing)]
    pub file_path: String,
    pub file_name: String,
    pub byte_size: i64,
    pub frame_count: i64,
    pub active_frames: i64,
    pub silent_frames: i64,
    pub dropped_frames: i64,
    pub drift_ppm: Option<f64>,
    pub is_continuous: bool,
    pub gap_before_ms: i64,
    pub gap_reason: Option<String>,
    pub finalization_state: String,
    pub processing_status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioGapRow {
    pub id: String,
    pub meeting_id: String,
    pub track_id: String,
    pub track_role: String,
    pub gap_category: String,
    pub reason: String,
    pub qpc_ticks: i64,
    pub start_offset_ms: i64,
    pub end_offset_ms: i64,
    pub starting_frame_pos: i64,
    pub missing_frames: i64,
    pub missing_duration_ms: i64,
    pub sample_rate: u32,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineEventRow {
    pub id: String,
    pub meeting_id: String,
    pub track_id: Option<String>,
    pub track_role: String,
    pub event_type: String,
    pub start_offset_ms: i64,
    pub end_offset_ms: Option<i64>,
    pub qpc_ticks: i64,
    pub device_id: Option<String>,
    pub details_json: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingDetail {
    pub meeting: MeetingSummaryRow,
    pub tracks: Vec<AudioTrackRow>,
    pub chunks: Vec<AudioChunkRow>,
    pub timeline_events: Vec<TimelineEventRow>,
    pub audio_gaps: Vec<AudioGapRow>,
    pub segments: Vec<TranscriptSegmentDto>,
}

pub struct NewAudioGapRecord<'a> {
    pub id: &'a str,
    pub meeting_id: &'a str,
    pub track_id: &'a str,
    pub track_role: &'a str,
    pub gap_category: &'a str,
    pub reason: &'a str,
    pub qpc_ticks: i64,
    pub start_offset_ms: i64,
    pub end_offset_ms: i64,
    pub starting_frame_pos: u64,
    pub missing_frames: u64,
    pub missing_duration_ms: i64,
    pub sample_rate: u32,
}

pub struct NewMeetingRecord<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub platform_hint: Option<&'a str>,
    pub started_at: &'a str,
    pub qpc_origin: i64,
    pub qpc_frequency: i64,
    pub report_language: Option<&'a str>,
    pub consent_acknowledged: bool,
}

pub struct NewAudioTrackRecord<'a> {
    pub id: &'a str,
    pub meeting_id: &'a str,
    pub track_role: &'a str,
    pub device_id: &'a str,
    pub device_name: &'a str,
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: &'a str,
    pub file_path: &'a str,
    pub started_offset_ms: i64,
}

pub struct FinalizeChunkRecord<'a> {
    pub id: &'a str,
    pub end_offset_ms: i64,
    pub duration_ms: i64,
    pub qpc_end_ticks: i64,
    pub device_pos_end_frames: Option<u64>,
    pub file_path: &'a str,
    pub byte_size: u64,
    pub frame_count: u64,
    pub active_frames: u64,
    pub silent_frames: u64,
    pub dropped_frames: u64,
    pub drift_ppm: Option<f64>,
    pub finalization_state: &'a str,
}

impl Database {
    pub fn create_recording_meeting(&self, rec: &NewMeetingRecord<'_>) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO meetings (
                id, title, platform_hint, status, started_at, duration_ms,
                qpc_origin, qpc_frequency, report_language, consent_acknowledged,
                created_at, updated_at
             ) VALUES (?1, ?2, ?3, 'recording', ?4, 0, ?5, ?6, ?7, ?8, ?4, ?4)",
            params![
                rec.id,
                rec.title,
                rec.platform_hint,
                rec.started_at,
                rec.qpc_origin,
                rec.qpc_frequency,
                rec.report_language,
                if rec.consent_acknowledged { 1 } else { 0 },
            ],
        )?;
        Ok(())
    }

    pub fn update_meeting_status(
        &self,
        meeting_id: &str,
        status: &str,
        ended_at: Option<&str>,
        duration_ms: Option<i64>,
        error_message: Option<&str>,
    ) -> AppResult<()> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE meetings
             SET status = ?2,
                 ended_at = COALESCE(?3, ended_at),
                 duration_ms = COALESCE(?4, duration_ms),
                 error_message = COALESCE(?5, error_message),
                 updated_at = ?6
             WHERE id = ?1",
            params![meeting_id, status, ended_at, duration_ms, error_message, now],
        )?;
        Ok(())
    }

    pub fn insert_audio_track(&self, rec: &NewAudioTrackRecord<'_>) -> AppResult<()> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO audio_tracks (
                id, meeting_id, track_role, device_id, device_name,
                sample_rate, channels, sample_format, file_path,
                started_offset_ms, total_frames, duration_ms, status, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, 0, 'active', ?11)",
            params![
                rec.id,
                rec.meeting_id,
                rec.track_role,
                rec.device_id,
                rec.device_name,
                rec.sample_rate as i64,
                rec.channels as i64,
                rec.sample_format,
                rec.file_path,
                rec.started_offset_ms,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn update_audio_track_stats(
        &self,
        track_id: &str,
        status: &str,
        ended_offset_ms: Option<i64>,
        total_frames: u64,
        duration_ms: i64,
        dropped_packets: u64,
        buffer_overruns: u64,
        silent_frames: u64,
        estimated_drift_ppm: Option<f64>,
    ) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE audio_tracks
             SET status = ?2,
                 ended_offset_ms = COALESCE(?3, ended_offset_ms),
                 total_frames = ?4,
                 duration_ms = ?5,
                 dropped_packets = ?6,
                 buffer_overruns = ?7,
                 silent_frames = ?8,
                 estimated_drift_ppm = COALESCE(?9, estimated_drift_ppm)
             WHERE id = ?1",
            params![
                track_id,
                status,
                ended_offset_ms,
                total_frames as i64,
                duration_ms,
                dropped_packets as i64,
                buffer_overruns as i64,
                silent_frames as i64,
                estimated_drift_ppm,
            ],
        )?;
        Ok(())
    }

    pub fn insert_audio_chunk_writing(
        &self,
        id: &str,
        meeting_id: &str,
        track_id: &str,
        sequence_no: i64,
        start_offset_ms: i64,
        qpc_start_ticks: i64,
        device_pos_start_frames: Option<u64>,
        sample_rate: u32,
        channels: u16,
        file_path: &str,
    ) -> AppResult<()> {
        self.insert_audio_chunk_writing_with_gap(
            id,
            meeting_id,
            track_id,
            sequence_no,
            start_offset_ms,
            qpc_start_ticks,
            device_pos_start_frames,
            sample_rate,
            channels,
            file_path,
            0,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_audio_chunk_writing_with_gap(
        &self,
        id: &str,
        meeting_id: &str,
        track_id: &str,
        sequence_no: i64,
        start_offset_ms: i64,
        qpc_start_ticks: i64,
        device_pos_start_frames: Option<u64>,
        sample_rate: u32,
        channels: u16,
        file_path: &str,
        gap_before_ms: i64,
        gap_reason: Option<&str>,
    ) -> AppResult<()> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO audio_chunks (
                id, meeting_id, track_id, sequence_no,
                start_offset_ms, end_offset_ms, duration_ms,
                qpc_start_ticks, qpc_end_ticks, device_pos_start_frames,
                sample_rate, channels, file_path, byte_size,
                is_continuous, gap_before_ms, gap_reason,
                processing_status, finalization_state, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?5, 0, ?6, ?6, ?7, ?8, ?9, ?10, 44, 1, ?11, ?12, 'recorded', 'writing', ?13)",
            params![
                id,
                meeting_id,
                track_id,
                sequence_no,
                start_offset_ms,
                qpc_start_ticks,
                device_pos_start_frames.map(|v| v as i64),
                sample_rate as i64,
                channels as i64,
                file_path,
                gap_before_ms,
                gap_reason,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn finalize_audio_chunk(&self, rec: &FinalizeChunkRecord<'_>) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE audio_chunks
             SET end_offset_ms = ?2,
                 duration_ms = ?3,
                 qpc_end_ticks = ?4,
                 device_pos_end_frames = ?5,
                 file_path = ?6,
                 byte_size = ?7,
                 frame_count = ?8,
                 active_frames = ?9,
                 silent_frames = ?10,
                 dropped_frames = ?11,
                 drift_ppm = ?12,
                 finalization_state = ?13
             WHERE id = ?1",
            params![
                rec.id,
                rec.end_offset_ms,
                rec.duration_ms,
                rec.qpc_end_ticks,
                rec.device_pos_end_frames.map(|v| v as i64),
                rec.file_path,
                rec.byte_size as i64,
                rec.frame_count as i64,
                rec.active_frames as i64,
                rec.silent_frames as i64,
                rec.dropped_frames as i64,
                rec.drift_ppm,
                rec.finalization_state,
            ],
        )?;
        Ok(())
    }

    pub fn insert_audio_gap(&self, rec: &NewAudioGapRecord<'_>) -> AppResult<()> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO audio_gaps (
                id, meeting_id, track_id, track_role, gap_category, reason,
                qpc_ticks, start_offset_ms, end_offset_ms, starting_frame_pos,
                missing_frames, missing_duration_ms, sample_rate, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                rec.id,
                rec.meeting_id,
                rec.track_id,
                rec.track_role,
                rec.gap_category,
                rec.reason,
                rec.qpc_ticks,
                rec.start_offset_ms,
                rec.end_offset_ms,
                rec.starting_frame_pos as i64,
                rec.missing_frames as i64,
                rec.missing_duration_ms,
                rec.sample_rate as i64,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn insert_timeline_event(
        &self,
        id: &str,
        meeting_id: &str,
        track_id: Option<&str>,
        track_role: &str,
        event_type: &str,
        start_offset_ms: i64,
        end_offset_ms: Option<i64>,
        qpc_ticks: i64,
        device_id: Option<&str>,
        details_json: Option<&str>,
    ) -> AppResult<()> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO track_timeline_events (
                id, meeting_id, track_id, track_role, event_type,
                start_offset_ms, end_offset_ms, qpc_ticks, device_id, details_json, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                id,
                meeting_id,
                track_id,
                track_role,
                event_type,
                start_offset_ms,
                end_offset_ms,
                qpc_ticks,
                device_id,
                details_json,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn get_meeting_detail(&self, meeting_id: &str) -> AppResult<MeetingDetail> {
        let (meeting, tracks, chunks, timeline_events, audio_gaps) = {
            let conn = self.lock()?;
            let meeting = conn
                .query_row(
                    "SELECT id, title, platform_hint, status, started_at, ended_at, duration_ms, report_language, created_at
                     FROM meetings WHERE id = ?1",
                    params![meeting_id],
                    super::map_meeting_row,
                )
                .optional()?
                .ok_or_else(|| AppError::NotFound(format!("Meeting {} not found", meeting_id)))?;

            let mut track_stmt = conn.prepare(
            "SELECT id, meeting_id, track_role, device_id, device_name, sample_rate, channels,
                    sample_format, started_offset_ms, ended_offset_ms, total_frames, duration_ms,
                    dropped_packets, buffer_overruns, silent_frames, estimated_drift_ppm, status, created_at
             FROM audio_tracks WHERE meeting_id = ?1 ORDER BY started_offset_ms ASC, created_at ASC",
        )?;
        let tracks = track_stmt
            .query_map(params![meeting_id], |row| {
                Ok(AudioTrackRow {
                    id: row.get(0)?,
                    meeting_id: row.get(1)?,
                    track_role: row.get(2)?,
                    device_id: row.get(3)?,
                    device_name: row.get(4)?,
                    sample_rate: row.get::<_, i64>(5)? as u32,
                    channels: row.get::<_, i64>(6)? as u16,
                    sample_format: row.get(7)?,
                    started_offset_ms: row.get(8)?,
                    ended_offset_ms: row.get(9)?,
                    total_frames: row.get(10)?,
                    duration_ms: row.get(11)?,
                    dropped_packets: row.get(12)?,
                    buffer_overruns: row.get(13)?,
                    silent_frames: row.get(14)?,
                    estimated_drift_ppm: row.get(15)?,
                    status: row.get(16)?,
                    created_at: row.get(17)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut chunk_stmt = conn.prepare(
            "SELECT id, meeting_id, track_id, sequence_no, start_offset_ms, end_offset_ms, duration_ms,
                    sample_rate, channels, file_path, byte_size, frame_count, active_frames,
                    silent_frames, dropped_frames, drift_ppm, is_continuous, gap_before_ms, gap_reason,
                    finalization_state, processing_status, created_at
             FROM audio_chunks WHERE meeting_id = ?1 ORDER BY start_offset_ms ASC, sequence_no ASC",
        )?;
        let chunks = chunk_stmt
            .query_map(params![meeting_id], |row| {
                Ok(AudioChunkRow {
                    id: row.get(0)?,
                    meeting_id: row.get(1)?,
                    track_id: row.get(2)?,
                    sequence_no: row.get(3)?,
                    start_offset_ms: row.get(4)?,
                    end_offset_ms: row.get(5)?,
                    duration_ms: row.get(6)?,
                    sample_rate: row.get::<_, i64>(7)? as u32,
                    channels: row.get::<_, i64>(8)? as u16,
                    file_name: {
                        let p: String = row.get(9)?;
                        std::path::Path::new(&p)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("chunk.wav")
                            .to_string()
                    },
                    file_path: row.get(9)?,
                    byte_size: row.get(10)?,
                    frame_count: row.get(11)?,
                    active_frames: row.get(12)?,
                    silent_frames: row.get(13)?,
                    dropped_frames: row.get(14)?,
                    drift_ppm: row.get(15)?,
                    is_continuous: row.get::<_, i64>(16)? == 1,
                    gap_before_ms: row.get(17)?,
                    gap_reason: row.get(18)?,
                    finalization_state: row.get(19)?,
                    processing_status: row.get(20)?,
                    created_at: row.get(21)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut evt_stmt = conn.prepare(
            "SELECT id, meeting_id, track_id, track_role, event_type, start_offset_ms,
                    end_offset_ms, qpc_ticks, device_id, details_json, created_at
             FROM track_timeline_events WHERE meeting_id = ?1 ORDER BY start_offset_ms ASC, created_at ASC",
        )?;
        let timeline_events = evt_stmt
            .query_map(params![meeting_id], |row| {
                Ok(TimelineEventRow {
                    id: row.get(0)?,
                    meeting_id: row.get(1)?,
                    track_id: row.get(2)?,
                    track_role: row.get(3)?,
                    event_type: row.get(4)?,
                    start_offset_ms: row.get(5)?,
                    end_offset_ms: row.get(6)?,
                    qpc_ticks: row.get(7)?,
                    device_id: row.get(8)?,
                    details_json: row.get(9)?,
                    created_at: row.get(10)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut gap_stmt = conn.prepare(
            "SELECT id, meeting_id, track_id, track_role, gap_category, reason, qpc_ticks,
                    start_offset_ms, end_offset_ms, starting_frame_pos, missing_frames,
                    missing_duration_ms, sample_rate, created_at
             FROM audio_gaps WHERE meeting_id = ?1 ORDER BY start_offset_ms ASC, created_at ASC",
        )?;
        let audio_gaps = gap_stmt
            .query_map(params![meeting_id], |row| {
                Ok(AudioGapRow {
                    id: row.get(0)?,
                    meeting_id: row.get(1)?,
                    track_id: row.get(2)?,
                    track_role: row.get(3)?,
                    gap_category: row.get(4)?,
                    reason: row.get(5)?,
                    qpc_ticks: row.get(6)?,
                    start_offset_ms: row.get(7)?,
                    end_offset_ms: row.get(8)?,
                    starting_frame_pos: row.get(9)?,
                    missing_frames: row.get(10)?,
                    missing_duration_ms: row.get(11)?,
                    sample_rate: row.get::<_, i64>(12)? as u32,
                    created_at: row.get(13)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

            (meeting, tracks, chunks, timeline_events, audio_gaps)
        };
        let segments = self.list_transcript_segments_for_meeting(meeting_id)?;

        Ok(MeetingDetail {
            meeting,
            tracks,
            chunks,
            timeline_events,
            audio_gaps,
            segments,
        })
    }

    pub fn get_chunk_file_path(&self, chunk_id: &str) -> AppResult<String> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT file_path FROM audio_chunks WHERE id = ?1",
            params![chunk_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("Chunk {} not found", chunk_id)))
    }

    pub fn delete_meeting(&self, meeting_id: &str) -> AppResult<()> {
        let conn = self.lock()?;
        let affected = conn.execute("DELETE FROM meetings WHERE id = ?1", params![meeting_id])?;
        if affected == 0 {
            return Err(AppError::NotFound(format!("Meeting {} not found", meeting_id)));
        }
        Ok(())
    }

    pub fn find_unfinished_meetings(&self) -> AppResult<Vec<String>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id FROM meetings WHERE status IN ('recording', 'paused', 'finalizing')",
        )?;
        let ids = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    pub fn list_all_meeting_ids(&self) -> AppResult<Vec<String>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare("SELECT id FROM meetings")?;
        let ids = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    pub fn find_chunk_by_path(&self, file_path: &str) -> AppResult<Option<String>> {
        let conn = self.lock()?;
        let id = conn
            .query_row(
                "SELECT id FROM audio_chunks WHERE file_path = ?1",
                params![file_path],
                |row| row.get(0),
            )
            .optional()?;
        Ok(id)
    }

    pub fn list_writing_chunks_for_meeting(
        &self,
        meeting_id: &str,
    ) -> AppResult<Vec<(String, String, i64)>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, file_path, start_offset_ms FROM audio_chunks WHERE meeting_id = ?1 AND finalization_state = 'writing'",
        )?;
        let rows = stmt
            .query_map(params![meeting_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_tracks_for_meeting(&self, meeting_id: &str) -> AppResult<Vec<AudioTrackRow>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, meeting_id, track_role, device_id, device_name, sample_rate, channels,
                    sample_format, started_offset_ms, ended_offset_ms, total_frames, duration_ms,
                    dropped_packets, buffer_overruns, silent_frames, estimated_drift_ppm, status, created_at
             FROM audio_tracks WHERE meeting_id = ?1",
        )?;
        let rows = stmt
            .query_map(params![meeting_id], |row| {
                Ok(AudioTrackRow {
                    id: row.get(0)?,
                    meeting_id: row.get(1)?,
                    track_role: row.get(2)?,
                    device_id: row.get(3)?,
                    device_name: row.get(4)?,
                    sample_rate: row.get::<_, i64>(5)? as u32,
                    channels: row.get::<_, i64>(6)? as u16,
                    sample_format: row.get(7)?,
                    started_offset_ms: row.get(8)?,
                    ended_offset_ms: row.get(9)?,
                    total_frames: row.get(10)?,
                    duration_ms: row.get(11)?,
                    dropped_packets: row.get(12)?,
                    buffer_overruns: row.get(13)?,
                    silent_frames: row.get(14)?,
                    estimated_drift_ppm: row.get(15)?,
                    status: row.get(16)?,
                    created_at: row.get(17)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn next_chunk_sequence(&self, track_id: &str) -> AppResult<i64> {
        let conn = self.lock()?;
        let next: i64 = conn.query_row(
            "SELECT COALESCE(MAX(sequence_no), 0) + 1 FROM audio_chunks WHERE track_id = ?1",
            params![track_id],
            |row| row.get(0),
        )?;
        Ok(next)
    }

    pub fn list_all_chunks_for_meeting(&self, meeting_id: &str) -> AppResult<Vec<AudioChunkRow>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, meeting_id, track_id, sequence_no, start_offset_ms, end_offset_ms, duration_ms,
                    sample_rate, channels, file_path, byte_size, frame_count, active_frames,
                    silent_frames, dropped_frames, drift_ppm, is_continuous, gap_before_ms, gap_reason,
                    finalization_state, processing_status, created_at
             FROM audio_chunks WHERE meeting_id = ?1",
        )?;
        let rows = stmt
            .query_map(params![meeting_id], |row| {
                Ok(AudioChunkRow {
                    id: row.get(0)?,
                    meeting_id: row.get(1)?,
                    track_id: row.get(2)?,
                    sequence_no: row.get(3)?,
                    start_offset_ms: row.get(4)?,
                    end_offset_ms: row.get(5)?,
                    duration_ms: row.get(6)?,
                    sample_rate: row.get::<_, i64>(7)? as u32,
                    channels: row.get::<_, i64>(8)? as u16,
                    file_name: {
                        let p: String = row.get(9)?;
                        std::path::Path::new(&p)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("chunk.wav")
                            .to_string()
                    },
                    file_path: row.get(9)?,
                    byte_size: row.get(10)?,
                    frame_count: row.get(11)?,
                    active_frames: row.get(12)?,
                    silent_frames: row.get(13)?,
                    dropped_frames: row.get(14)?,
                    drift_ppm: row.get(15)?,
                    is_continuous: row.get::<_, i64>(16)? == 1,
                    gap_before_ms: row.get(17)?,
                    gap_reason: row.get(18)?,
                    finalization_state: row.get(19)?,
                    processing_status: row.get(20)?,
                    created_at: row.get(21)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn mark_chunk_state(&self, chunk_id: &str, state: &str) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE audio_chunks SET finalization_state = ?2 WHERE id = ?1",
            params![chunk_id, state],
        )?;
        Ok(())
    }

    pub fn recompute_meeting_duration(&self, meeting_id: &str) -> AppResult<i64> {
        let conn = self.lock()?;
        let dur: i64 = conn.query_row(
            "SELECT COALESCE(MAX(end_offset_ms), 0) FROM audio_chunks WHERE meeting_id = ?1",
            params![meeting_id],
            |row| row.get(0),
        )?;
        conn.execute(
            "UPDATE meetings SET duration_ms = MAX(duration_ms, ?2) WHERE id = ?1",
            params![meeting_id, dur],
        )?;
        Ok(dur)
    }
}
