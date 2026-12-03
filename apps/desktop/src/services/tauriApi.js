import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

function normalizeError(err) {
  if (err && typeof err === "object" && "message" in err) {
    return {
      code: err.code || "IPC_ERROR",
      message: String(err.message),
    };
  }
  return {
    code: "IPC_ERROR",
    message: typeof err === "string" ? err : "Unexpected desktop backend error.",
  };
}

async function callBackend(command, args = {}) {
  try {
    return await invoke(command, args);
  } catch (err) {
    throw normalizeError(err);
  }
}

export const tauriApi = {
  getAppOverview: () => callBackend("get_app_overview"),
  getSettings: () => callBackend("get_settings"),
  saveSettings: (settings) => callBackend("save_settings", { settings }),
  resetSettings: () => callBackend("reset_settings"),
  listMeetings: (search = "") => callBackend("list_meetings", { search }),
  getMeetingDetail: (meetingId) => callBackend("get_meeting_detail", { meetingId }),
  inspectMeetingAudio: (meetingId) => callBackend("inspect_meeting_audio", { meetingId }),
  readChunkAudioBuffer: (chunkId) => callBackend("read_chunk_audio", { chunkId }),
  deleteMeeting: (meetingId) => callBackend("delete_meeting", { meetingId }),
  getHardwareProfile: () => callBackend("get_hardware_profile"),
  listAudioDevices: () => callBackend("list_audio_devices"),
  startRecording: (request) => callBackend("start_recording", { request }),
  pauseRecording: () => callBackend("pause_recording"),
  resumeRecording: () => callBackend("resume_recording"),
  stopRecording: () => callBackend("stop_recording"),
  getRecordingStatus: () => callBackend("get_recording_status"),
  getStartupRecoveryReport: () => callBackend("get_startup_recovery_report"),
  runRecoveryScan: () => callBackend("run_recovery_scan"),
  getTranscriptionReadiness: () => callBackend("get_transcription_readiness"),
  getTranscriptionStatus: () => callBackend("get_transcription_status"),
  listMeetingSegments: (meetingId) => callBackend("list_meeting_segments", { meetingId }),
  overrideSegmentLanguage: (segmentId, language) =>
    callBackend("override_segment_language", { segmentId, language }),
  listMeetingSpeakers: (meetingId) => callBackend("list_meeting_speakers", { meetingId }),
  listMeetingParticipants: (meetingId) => callBackend("list_meeting_participants", { meetingId }),
  listSpeakerCorrections: (meetingId) => callBackend("list_speaker_corrections", { meetingId }),
  assignSpeakerName: (meetingId, speakerId, newDisplayName) =>
    callBackend("assign_speaker_name", { meetingId, speakerId, newDisplayName }),
  reassignSegmentSpeaker: (meetingId, segmentId, newDisplayName) =>
    callBackend("reassign_segment_speaker", { meetingId, segmentId, newDisplayName }),
  revertSpeakerCorrection: (correctionId) =>
    callBackend("revert_speaker_correction", { correctionId }),
  transcribeRecordedMeeting: (meetingId, reprocessFromScratch = false) =>
    callBackend("transcribe_recorded_meeting", { meetingId, reprocessFromScratch }),
  downloadTranscriptionModel: (assetId) =>
    callBackend("download_transcription_model", { assetId }),
  getIntelligenceReadiness: () => callBackend("get_intelligence_readiness"),
  getIntelligenceStatus: () => callBackend("get_intelligence_status"),
  getMeetingIntelligence: (meetingId, reportId = null) =>
    callBackend("get_meeting_intelligence", { meetingId, reportId }),
  generateMeetingIntelligence: (meetingId, modelId = null, reportLanguage = null) =>
    callBackend("generate_meeting_intelligence", { meetingId, modelId, reportLanguage }),
  cancelMeetingIntelligence: () => callBackend("cancel_meeting_intelligence"),
  downloadLlmModel: (assetId) => callBackend("download_llm_model", { assetId }),
  cancelLlmDownload: (assetId) => callBackend("cancel_llm_download", { assetId }),
  getChromeAttendeeEnvironment: () => callBackend("get_chrome_attendee_environment"),
  getAttendeeStatus: () => callBackend("get_attendee_status"),
  joinGoogleMeet: (req) => callBackend("join_google_meet", { req }),
  leaveGoogleMeet: () => callBackend("leave_google_meet"),
  onRecordingStatus: (handler) => listen("recording://status", (event) => handler(event.payload)),
  onAttendeeStatus: (handler) => listen("attendee://status", (event) => handler(event.payload)),
  onTranscriptionSegment: (handler) =>
    listen("transcription://segment", (event) => handler(event.payload)),
  onTranscriptionStatus: (handler) =>
    listen("transcription://status", (event) => handler(event.payload)),
  onIntelligenceStatus: (handler) =>
    listen("intelligence://status", (event) => handler(event.payload)),
  onLlmDownloadProgress: (handler) =>
    listen("intelligence://download-progress", (event) => handler(event.payload)),
};
