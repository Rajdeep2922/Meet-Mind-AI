import { useState } from "react";
import { StatusBadge } from "./StatusBadge";
import { tauriApi } from "../services/tauriApi";

export function speakerConfidenceTone(confidence, isUserCorrected) {
  if (isUserCorrected || confidence === "identified") return "success";
  if (confidence === "probable") return "warning";
  return "neutral";
}

export function speakerConfidenceLabel(confidence, isUserCorrected) {
  if (isUserCorrected) return "Manual";
  switch (confidence) {
    case "identified":
      return "Identified";
    case "probable":
      return "Probable";
    case "unmatched":
      return "Unmatched";
    case "unknown":
    default:
      return "Unknown";
  }
}

export function attributionSourceTitle(source) {
  switch (source) {
    case "manual_correction":
      return "Manually assigned by user (original attribution preserved)";
    case "separate_track":
      return "Identified via isolated audio track";
    case "webrtc_corroborated":
      return "Corroborated from single active Meet participant + WebRTC activity";
    case "acoustic_cluster":
      return "Clustered locally via ONNX 3D-Speaker CAM++ voice embeddings";
    case "unmatched":
      return "Unmatched stream segment (honest unknown attribution)";
    default:
      return source || "Local attribution";
  }
}

export function sanitizeSpeakerLabel(rawName, trackRole) {
  const trimmed = (rawName || "").trim();
  if (!trimmed || /^speaker\s+\d+$/i.test(trimmed) || /^unmatched speaker$/i.test(trimmed) || /^overlapping \/ unmatched$/i.test(trimmed) || /^meet speaker$/i.test(trimmed)) {
    return trackRole === "microphone" ? "You (Microphone)" : "Unknown participant";
  }
  return trimmed;
}

export function SpeakerMetaBadges({ seg }) {
  const confidence = seg.speakerConfidence || "unknown";
  const corrected = Boolean(seg.isSpeakerUserCorrected);
  const label = sanitizeSpeakerLabel(seg.speakerName, seg.trackRole);
  const showConfidenceBadge =
    corrected || confidence === "probable" || confidence === "unmatched" || label === "Unknown participant";

  return (
    <>
      <StatusBadge tone={speakerConfidenceTone(confidence, corrected)}>
        {label}
      </StatusBadge>
      {showConfidenceBadge && (
        <span
          className="lang-pill"
          title={attributionSourceTitle(seg.speakerAttributionSource)}
        >
          {speakerConfidenceLabel(confidence, corrected)}
        </span>
      )}
      {seg.isOverlappingSpeech && <span className="gap-pill">Overlap</span>}
    </>
  );
}

export function InlineSpeakerCorrectionEditor({
  seg,
  meetingId,
  participants = [],
  allowSegmentScope = true,
  onApplied,
  onError,
}) {
  const [editing, setEditing] = useState(false);
  const [nameInput, setNameInput] = useState("");
  const [scope, setScope] = useState(seg?.speakerId ? "speaker_cluster" : "single_segment");
  const [saving, setSaving] = useState(false);

  if (!meetingId) return null;

  const participantNames = Array.from(
    new Set(
      (participants || [])
        .filter((p) => {
          if (!p) return false;
          if (typeof p === "string") return p.trim().length > 0 && p.trim().toLowerCase() !== "you";
          return !p.isSelf && p.displayName && p.displayName.trim().toLowerCase() !== "you";
        })
        .map((p) => (typeof p === "string" ? p.trim() : p.displayName.trim()))
    )
  );

  const openEditor = () => {
    const initial =
      seg.speakerName &&
      !/^speaker\s+\d+$/i.test(seg.speakerName) &&
      seg.speakerName !== "Unknown participant"
        ? seg.speakerName
        : "";
    setNameInput(initial);
    setScope(seg.speakerId ? "speaker_cluster" : "single_segment");
    setEditing(true);
  };

  const applyCorrection = async (chosenName) => {
    const clean = (chosenName || nameInput).trim();
    if (!clean) {
      onError?.("Enter a participant name before applying a speaker correction.");
      return;
    }
    setSaving(true);
    onError?.("");
    try {
      if (scope === "speaker_cluster" && seg.speakerId) {
        await tauriApi.assignSpeakerName(meetingId, seg.speakerId, clean);
      } else {
        await tauriApi.reassignSegmentSpeaker(meetingId, seg.id, clean);
      }
      setEditing(false);
      await onApplied?.();
    } catch (err) {
      onError?.(err?.message || "Failed saving speaker correction.");
    } finally {
      setSaving(false);
    }
  };

  if (!editing) {
    return (
      <button
        type="button"
        className="btn btn-ghost btn-sm"
        style={{ padding: "2px 6px", fontSize: "11.5px" }}
        onClick={openEditor}
      >
        Rename Speaker
      </button>
    );
  }

  return (
    <div
      className="card-subtle form-stack"
      style={{
        marginTop: "6px",
        padding: "8px 10px",
        borderRadius: "var(--radius-sm)",
        border: "1px solid var(--border-subtle)",
        gap: "6px",
      }}
    >
      <div className="row-actions" style={{ flexWrap: "wrap", gap: "6px", alignItems: "center" }}>
        <input
          type="text"
          className="input"
          style={{ maxWidth: "210px", padding: "4px 8px", fontSize: "12.5px" }}
          placeholder="Assign real name (e.g. Rajdeep)"
          value={nameInput}
          onChange={(e) => setNameInput(e.target.value)}
        />
        {seg.speakerId && allowSegmentScope && (
          <select
            aria-label="Correction scope"
            className="lang-select-inline"
            value={scope}
            onChange={(e) => setScope(e.target.value)}
          >
            <option value="speaker_cluster">
              All turns from this voice
            </option>
            <option value="single_segment">Only this segment</option>
          </select>
        )}
        <button
          type="button"
          className="btn btn-primary btn-sm"
          disabled={saving || !nameInput.trim()}
          onClick={() => applyCorrection()}
        >
          {saving ? "Saving..." : "Apply"}
        </button>
        <button
          type="button"
          className="btn btn-ghost btn-sm"
          disabled={saving}
          onClick={() => setEditing(false)}
        >
          Cancel
        </button>
      </div>
      {participantNames.length > 0 && (
        <div className="row-actions" style={{ flexWrap: "wrap", gap: "4px", alignItems: "center" }}>
          <span className="muted-text" style={{ fontSize: "11.5px" }}>
            Quick pick:
          </span>
          {participantNames.map((pName) => (
            <button
              key={pName}
              type="button"
              className="chip-toggle"
              style={{ padding: "2px 8px", fontSize: "11.5px" }}
              disabled={saving}
              onClick={() => {
                setNameInput(pName);
                applyCorrection(pName);
              }}
            >
              {pName}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export function LiveTelemetryBadges({ transcriptionStatus, attendee }) {
  const st = transcriptionStatus || {};
  const backend = (st.executionBackend || "").toLowerCase();

  return (
    <div className="row-actions" style={{ flexWrap: "wrap", gap: "6px", alignItems: "center" }}>
      <StatusBadge tone={st.state === "active" ? "success" : st.state === "degraded" ? "warning" : "neutral"}>
        {st.modelName || "Whisper"} · {st.state || "idle"}
      </StatusBadge>
      {backend && (
        <StatusBadge tone={backend === "cuda" ? "success" : "info"}>
          {backend === "cuda" ? "CUDA GPU" : backend.toUpperCase()}
        </StatusBadge>
      )}
      {st.diarizationActive && (
        <StatusBadge tone="info">
          CAM++ ONNX ({st.detectedSpeakerCount || 0} spk)
        </StatusBadge>
      )}
      {st.activeVramMb != null && (
        <span className="lang-pill">VRAM: {st.activeVramMb} MB</span>
      )}
      {st.processRamMb != null && (
        <span className="lang-pill">RAM: {st.processRamMb} MB</span>
      )}
      {attendee?.webrtcSsrcCount > 0 && (
        <span className="lang-pill" title={`Remote capture mode: ${attendee.remoteTrackMode || "mixed_loopback"}`}>
          WebRTC SSRCs: {attendee.webrtcSsrcCount}
        </span>
      )}
      {st.queuedWindows > 0 && (
        <StatusBadge tone={st.deferredChunks > 0 ? "warning" : "info"}>
          Queue: {st.queuedWindows}
        </StatusBadge>
      )}
    </div>
  );
}
