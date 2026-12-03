import { useEffect, useState } from "react";
import { ConsentBanner } from "../components/ConsentBanner";
import { StatusBadge } from "../components/StatusBadge";
import {
  LiveTelemetryBadges,
  SpeakerMetaBadges,
} from "../components/SpeakerAttributionControls";
import { IconRefresh } from "../components/Icons";
import { formatDurationMs } from "../utils/format";

const PLATFORMS = ["Google Meet", "Zoom", "Microsoft Teams", "Discord", "Manual / Other"];

function trackTone(status) {
  if (status === "active") return "success";
  if (status === "idle" || status === "paused" || status === "starting") return "info";
  if (status === "disconnected" || status === "reconnecting") return "warning";
  if (status === "error") return "error";
  return "neutral";
}

function TrackLiveCard({ label, track }) {
  const rmsPct = Math.round(Math.min(1, Math.max(0, track.levelRms || 0)) * 100);
  const peakPct = Math.round(Math.min(1, Math.max(0, track.levelPeak || 0)) * 100);

  return (
    <div className="card">
      <div className="card-header">
        <div>
          <h2 className="card-title">{label}</h2>
          <div className="muted-text" style={{ fontSize: "12.5px" }}>
            {track.deviceName || "Not active"}
          </div>
        </div>
        <StatusBadge tone={trackTone(track.status)}>{track.status}</StatusBadge>
      </div>

      {!track.enabled ? (
        <p className="muted-text">Track disabled for this recording mode.</p>
      ) : (
        <>
          <div className="meter-block">
            <div className="meter-header">
              <span>Input Level</span>
              <span>{track.levelDb <= -95 ? "-∞ dBFS" : `${track.levelDb.toFixed(1)} dBFS`}</span>
            </div>
            <div className="meter-track" aria-label={`${label} audio level`}>
              <div className="meter-fill" style={{ width: `${rmsPct}%` }} />
              {peakPct > 1 && <div className="meter-peak" style={{ left: `${peakPct}%` }} />}
            </div>
          </div>

          <dl className="detail-list" style={{ marginTop: "12px" }}>
            <div className="detail-row">
              <dt>Capture Format</dt>
              <dd>
                {track.sampleRate > 0
                  ? `${track.sampleRate} Hz · ${track.channels} ch · ${track.sampleFormat}`
                  : "Initializing..."}
              </dd>
            </div>
            <div className="detail-row">
              <dt>Captured / Silent Frames</dt>
              <dd>
                {track.activeFrames.toLocaleString()} / {track.silentFrames.toLocaleString()}
              </dd>
            </div>
            <div className="detail-row">
              <dt>Dropped Packets / Overruns</dt>
              <dd>
                {track.droppedPackets} / {track.bufferOverruns}
              </dd>
            </div>
            <div className="detail-row">
              <dt>Reconnects / Format Changes</dt>
              <dd>
                {track.reconnections} / {track.formatChanges}
              </dd>
            </div>
            <div className="detail-row">
              <dt>Clock Drift vs QPC</dt>
              <dd>
                {track.estimatedDriftPpm !== null && track.estimatedDriftPpm !== undefined
                  ? `${track.estimatedDriftPpm.toFixed(1)} ppm (${track.driftMs.toFixed(1)} ms)`
                  : "Measuring (≥2s)..."}
              </dd>
            </div>
          </dl>

          {track.warning && (
            <div className="notice-box notice-warning compact" style={{ marginTop: "10px" }}>
              {track.warning}
            </div>
          )}
          {track.lastError && !track.warning && (
            <div className="notice-box notice-error compact" style={{ marginTop: "10px" }}>
              {track.lastError}
            </div>
          )}
        </>
      )}
    </div>
  );
}

export function NewMeetingPage({
  settings,
  devices,
  recording,
  transcriptionReadiness,
  transcriptionStatus,
  liveSegments,
  onStartRecording,
  onPauseRecording,
  onResumeRecording,
  onStopRecording,
  onRefreshDevices,
  onOpenMeetingInHistory,
  onNavigate,
}) {
  const [title, setTitle] = useState(() => `Meeting ${new Date().toLocaleDateString()}`);
  const [platformHint, setPlatformHint] = useState("Google Meet");
  const [captureMode, setCaptureMode] = useState("both");
  const [outputId, setOutputId] = useState(settings?.selectedOutputDeviceId || "");
  const [inputId, setInputId] = useState(settings?.selectedInputDeviceId || "");
  const [consentChecked, setConsentChecked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState("");
  const [lastCompletedId, setLastCompletedId] = useState(null);

  useEffect(() => {
    setOutputId(settings?.selectedOutputDeviceId || "");
    setInputId(settings?.selectedInputDeviceId || "");
  }, [settings]);

  const handleStart = async (e) => {
    e.preventDefault();
    setErrorMsg("");
    setLastCompletedId(null);
    setBusy(true);
    try {
      await onStartRecording({
        title,
        platformHint,
        captureMode,
        outputDeviceId: outputId || null,
        inputDeviceId: inputId || null,
        consentAcknowledged: settings?.requireConsentAck ? consentChecked : true,
        reportLanguage: settings?.reportLanguage || "en",
      });
    } catch (err) {
      setErrorMsg(err.message || "Failed to start recording.");
    } finally {
      setBusy(false);
    }
  };

  const handlePauseResume = async () => {
    setErrorMsg("");
    setBusy(true);
    try {
      if (recording.status === "paused") {
        await onResumeRecording();
      } else {
        await onPauseRecording();
      }
    } catch (err) {
      setErrorMsg(err.message || "Failed to toggle pause.");
    } finally {
      setBusy(false);
    }
  };

  const handleStop = async () => {
    setErrorMsg("");
    setBusy(true);
    try {
      const done = await onStopRecording();
      if (done?.meetingId) {
        setLastCompletedId(done.meetingId);
      }
    } catch (err) {
      setErrorMsg(err.message || "Failed to stop recording.");
    } finally {
      setBusy(false);
    }
  };

  if (recording?.active) {
    return (
      <div className="page">
        <header className="page-header">
          <div>
            <div className="live-title-row">
              <span
                className={`live-indicator ${
                  recording.status === "paused" ? "is-paused" : "is-live"
                }`}
              >
                <span className="rec-dot" />
                {recording.status === "paused" ? "RECORDING PAUSED" : "RECORDING ACTIVE"}
              </span>
              <span className="live-timer">{formatDurationMs(recording.elapsedMs)}</span>
            </div>
            <h1 className="page-title" style={{ marginTop: "6px" }}>
              {recording.title}
            </h1>
            <p className="page-subtitle">
              Dual-stream independent WASAPI capture · Mode: {recording.captureMode} · Free disk:{" "}
              {recording.freeDiskGb} GB
            </p>
          </div>

          <div className="page-actions">
            <button
              type="button"
              className="btn btn-secondary"
              onClick={handlePauseResume}
              disabled={busy}
            >
              {recording.status === "paused" ? "Resume Recording" : "Pause Recording"}
            </button>
            <button
              type="button"
              className="btn btn-danger"
              onClick={handleStop}
              disabled={busy}
            >
              {busy ? "Finalizing..." : "Stop & Finalize"}
            </button>
          </div>
        </header>

        {recording.diskWarning && (
          <div className="notice-box notice-warning compact">{recording.diskWarning}</div>
        )}
        {errorMsg && <div className="notice-box notice-error compact">{errorMsg}</div>}

        <div className="two-col-grid">
          <TrackLiveCard label="Track A — System Audio (WASAPI Loopback)" track={recording.trackA} />
          <TrackLiveCard label="Track B — Microphone Audio" track={recording.trackB} />
        </div>

        <LiveTranscriptPanel
          status={transcriptionStatus}
          segments={liveSegments || []}
        />
      </div>
    );
  }

  const selectedOutObj =
    devices?.outputDevices?.find((d) => d.id === outputId) ||
    devices?.outputDevices?.find((d) => d.isDefault);
  const selectedInObj =
    devices?.inputDevices?.find((d) => d.id === inputId) ||
    devices?.inputDevices?.find((d) => d.isDefault);

  return (
    <div className="page">
      <header className="page-header">
        <div>
          <h1 className="page-title">Meeting Capture</h1>
          <p className="page-subtitle">
            Record Windows system audio and your microphone as independent QPC-synchronized tracks.
          </p>
        </div>
        <div className="page-actions">
          <button type="button" className="btn btn-secondary" onClick={onRefreshDevices}>
            <IconRefresh />
            <span>Refresh Devices</span>
          </button>
        </div>
      </header>

      {lastCompletedId && (
        <div className="notice-box notice-success">
          <div className="notice-header">
            <strong>Recording finalized safely</strong>
          </div>
          <p className="notice-text">
            Audio chunks were atomically finalized and saved locally.{" "}
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              onClick={() => onOpenMeetingInHistory(lastCompletedId)}
            >
              Inspect & Play Recorded Tracks
            </button>
          </p>
        </div>
      )}

      {recording?.diskWarning && (
        <div className="notice-box notice-warning compact">{recording.diskWarning}</div>
      )}

      {transcriptionReadiness && !settings?.liveTranscriptionEnabled && (
        <div className="notice-box notice-info compact">
          Live transcription is currently disabled in Settings. Audio will record normally cleanly to local WAV chunks.
        </div>
      )}

      {transcriptionReadiness && settings?.liveTranscriptionEnabled && !transcriptionReadiness.liveReady && (
        <div className="notice-box notice-warning">
          <div className="notice-header">
            <strong>Live transcription models not ready</strong>
          </div>
          <p className="notice-text">
            {transcriptionReadiness.guidance}{" "}
            {onNavigate && (
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                onClick={() => onNavigate("settings")}
              >
                Open Model Settings
              </button>
            )}
          </p>
        </div>
      )}

      <ConsentBanner />

      <form className="card form-stack" onSubmit={handleStart}>
        <section className="form-section" aria-label="Session Details">
          <div className="form-section-header">
            <h2 className="form-section-title">Session Details</h2>
            <span className="form-section-desc">Label this recording for meeting history</span>
          </div>
          <div className="two-col-grid">
            <div className="field-group">
              <label className="field-label" htmlFor="meeting-title">
                Meeting Title
              </label>
              <input
                id="meeting-title"
                className="input"
                type="text"
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                placeholder="e.g., Weekly Engineering Sync"
                required
              />
            </div>

            <div className="field-group">
              <label className="field-label" htmlFor="platform-hint">
                Meeting Platform (Optional Tag)
              </label>
              <select
                id="platform-hint"
                className="input"
                value={platformHint}
                onChange={(e) => setPlatformHint(e.target.value)}
              >
                {PLATFORMS.map((p) => (
                  <option key={p} value={p}>
                    {p}
                  </option>
                ))}
              </select>
            </div>
          </div>
        </section>

        <section className="form-section" aria-label="Capture Streams and Devices">
          <div className="form-section-header">
            <h2 className="form-section-title">Audio Stream &amp; Devices</h2>
            <span className="form-section-desc">Independent WASAPI tracks aligned on QPC time</span>
          </div>

          <div className="field-group">
            <span className="field-label">Capture Stream Mode</span>
            <div className="chip-group">
              {[
                { id: "both", label: "Dual Stream (System Audio + Microphone)" },
                { id: "system_only", label: "System Audio Only (Track A)" },
                { id: "mic_only", label: "Microphone Only (Track B)" },
              ].map((mode) => (
                <button
                  key={mode.id}
                  type="button"
                  className={`chip-toggle ${captureMode === mode.id ? "is-selected" : ""}`}
                  onClick={() => setCaptureMode(mode.id)}
                >
                  {mode.label}
                </button>
              ))}
            </div>
          </div>

          <div className="two-col-grid">
            <div className="field-group">
              <label className="field-label" htmlFor="cap-output">
                Track A — System Output (Loopback)
              </label>
              <select
                id="cap-output"
                className="input"
                value={outputId}
                disabled={captureMode === "mic_only"}
                onChange={(e) => setOutputId(e.target.value)}
              >
                <option value="">Follow System Default Output</option>
                {(devices?.outputDevices || []).map((dev) => (
                  <option key={dev.id} value={dev.id}>
                    {dev.name}
                    {dev.isDefault ? " (Default)" : ""}
                    {dev.sampleRate ? ` · ${dev.sampleRate} Hz` : ""}
                  </option>
                ))}
              </select>
              {selectedOutObj?.advisory && (
                <p className="field-hint warning-text">{selectedOutObj.advisory}</p>
              )}
            </div>

            <div className="field-group">
              <label className="field-label" htmlFor="cap-input">
                Track B — Microphone Input
              </label>
              <select
                id="cap-input"
                className="input"
                value={inputId}
                disabled={captureMode === "system_only"}
                onChange={(e) => setInputId(e.target.value)}
              >
                <option value="">Follow System Default Microphone</option>
                {(devices?.inputDevices || []).map((dev) => (
                  <option key={dev.id} value={dev.id}>
                    {dev.name}
                    {dev.isDefault ? " (Default)" : ""}
                    {dev.sampleRate ? ` · ${dev.sampleRate} Hz` : ""}
                  </option>
                ))}
              </select>
              {selectedInObj?.advisory && (
                <p className="field-hint warning-text">{selectedInObj.advisory}</p>
              )}
            </div>
          </div>
        </section>

        <section className="form-section" aria-label="Confirmation and Launch">
          {settings?.requireConsentAck && (
            <label className="checkbox-row" style={{ marginTop: 0 }}>
              <input
                type="checkbox"
                checked={consentChecked}
                onChange={(e) => setConsentChecked(e.target.checked)}
              />
              <span>
                I confirm participants are aware local recording is taking place (required before start).
              </span>
            </label>
          )}

          {errorMsg && <div className="notice-box notice-error compact">{errorMsg}</div>}

          <div className="form-actions-bar">
            <button
              type="submit"
              className="btn btn-primary"
              disabled={busy || (settings?.requireConsentAck && !consentChecked)}
            >
              {busy ? "Starting Capture..." : "Start Meeting Assistant"}
            </button>
            <span className="muted-text" style={{ fontSize: "12.5px" }}>
              Storage free: {recording?.freeDiskGb ?? "—"} GB
            </span>
          </div>
        </section>
      </form>
    </div>
  );
}

function transcriptionTone(state) {
  if (state === "active") return "success";
  if (state === "starting" || state === "draining" || state === "idle") return "info";
  if (state === "delayed" || state === "models_missing" || state === "degraded") return "warning";
  return "neutral";
}

function LiveTranscriptPanel({ status, segments }) {
  const st = status || {
    state: "idle",
    modelName: null,
    languageMode: "auto",
    queuedWindows: 0,
    processedChunks: 0,
    deferredChunks: 0,
    processingDelayMs: 0,
    avgRtf: null,
    warning: null,
  };

  return (
    <section className="card form-stack" aria-label="Live Transcript Stream">
      <div className="card-header">
        <div>
          <h2 className="card-title">Live Transcript Stream</h2>
          <div className="muted-text" style={{ fontSize: "12.5px" }}>
            {st.modelName ? `Model: ${st.modelName} · Mode: ${st.languageMode}` : "Local Whisper + Silero VAD"}
            {st.processedChunks > 0 ? ` · ${st.processedChunks} chunk(s)` : ""}
            {st.processingDelayMs > 0 ? ` · Delay: ${(st.processingDelayMs / 1000).toFixed(1)}s` : ""}
            {st.avgRtf ? ` · RTF ${st.avgRtf}` : ""}
          </div>
        </div>
        <div className="row-actions" style={{ alignItems: "center", flexWrap: "wrap" }}>
          <LiveTelemetryBadges transcriptionStatus={st} />
        </div>
      </div>

      {st.warning && (
        <div className="notice-box notice-warning compact">{st.warning}</div>
      )}

      {segments.length === 0 ? (
        <p className="muted-text">
          Listening cleanly via Silero VAD... Finalized 10-second continuous audio chunks stream
          transcribed utterances here as they complete without blocking recording.
        </p>
      ) : (
        <div className="transcript-stream">
          {segments.map((seg) => (
            <div key={seg.id} className="transcript-row">
              <div className="transcript-meta">
                <span className="transcript-time">
                  {formatDurationMs(seg.startOffsetMs)} – {formatDurationMs(seg.endOffsetMs)}
                </span>
                <SpeakerMetaBadges seg={seg} />
                <span className="lang-pill" title={seg.languageConfidence ? `Confidence ${(seg.languageConfidence * 100).toFixed(0)}%` : "Uncertain"}>
                  {seg.detectedLanguage ? seg.detectedLanguage.toUpperCase() : "UNKNOWN"}
                </span>
                {seg.isGapInterrupted && (
                  <span className="gap-pill">Gap Boundary</span>
                )}
              </div>
              <p className="transcript-text">{seg.text}</p>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
