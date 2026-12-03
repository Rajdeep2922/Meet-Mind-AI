import { useEffect, useRef, useState } from "react";
import { StatusBadge } from "../components/StatusBadge";
import {
  InlineSpeakerCorrectionEditor,
  LiveTelemetryBadges,
  SpeakerMetaBadges,
} from "../components/SpeakerAttributionControls";
import { IconRefresh } from "../components/Icons";
import { SUPPORTED_LANGUAGES, formatDurationMs } from "../utils/format";

function callStateBadge(state) {
  switch (state) {
    case "joined":
      return <StatusBadge tone="success">Joined · Listening</StatusBadge>;
    case "waiting_for_admission":
      return <StatusBadge tone="warning">Waiting for Host Admission</StatusBadge>;
    case "prejoin":
    case "launching":
    case "loading":
      return <StatusBadge tone="info">{state.replaceAll("_", " ")}</StatusBadge>;
    case "rejected":
      return <StatusBadge tone="error">Rejected / Denied</StatusBadge>;
    case "disconnected":
      return <StatusBadge tone="neutral">Disconnected</StatusBadge>;
    default:
      return <StatusBadge tone="neutral">Idle</StatusBadge>;
  }
}

export function MeetAttendeePage({
  chromeEnv,
  attendee,
  settings,
  transcriptionReadiness,
  transcriptionStatus,
  liveSegments,
  onJoinMeet,
  onLeaveMeet,
  onRefreshChrome,
  onOpenMeetingInHistory,
  onRefreshLiveSegments,
}) {
  const profiles = chromeEnv?.profiles || [];
  const [meetUrl, setMeetUrl] = useState("");
  const [title, setTitle] = useState("");
  const [selectedProfile, setSelectedProfile] = useState("");
  const [reportLang, setReportLang] = useState(settings?.reportLanguage || "en");
  const [busy, setBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState("");
  const [lastFinishedMeetingId, setLastFinishedMeetingId] = useState(null);
  const autoStoppingRef = useRef(false);

  useEffect(() => {
    if (!selectedProfile && profiles.length > 0) {
      setSelectedProfile(profiles[0].profileDir);
    }
  }, [profiles, selectedProfile]);

  useEffect(() => {
    if (settings?.reportLanguage) setReportLang(settings.reportLanguage);
  }, [settings?.reportLanguage]);

  const active = Boolean(attendee?.active);

  useEffect(() => {
    if (!active) {
      autoStoppingRef.current = false;
      return;
    }
    if (attendee?.callState === "disconnected" && !autoStoppingRef.current && !busy) {
      autoStoppingRef.current = true;
      const prevId = attendee?.meetingId || lastFinishedMeetingId;
      onLeaveMeet()
        .then(() => {
          if (prevId) setLastFinishedMeetingId(prevId);
        })
        .catch(() => {});
    }
  }, [active, attendee?.callState, attendee?.meetingId, busy, lastFinishedMeetingId, onLeaveMeet]);
  const chosenObj = profiles.find((p) => p.profileDir === selectedProfile) || profiles[0];
  const rmsPct = Math.min(100, Math.round((attendee?.audioRms || 0) * 320));

  const handleJoin = async (e) => {
    e.preventDefault();
    setErrorMsg("");
    setBusy(true);
    try {
      const snap = await onJoinMeet({
        title: title.trim() || null,
        meetUrl: meetUrl.trim(),
        chromeProfileDir: chosenObj?.profileDir || "Default",
        chromeProfileName: chosenObj?.displayName || null,
        chromeProfileEmail: chosenObj?.email || null,
        reportLanguage: reportLang,
      });
      if (snap?.meetingId) {
        setLastFinishedMeetingId(snap.meetingId);
      }
    } catch (err) {
      setErrorMsg(err.message || "Failed launching Google Meet attendee.");
    } finally {
      setBusy(false);
    }
  };

  const handleLeave = async () => {
    setErrorMsg("");
    setBusy(true);
    try {
      const prevId = attendee?.meetingId || lastFinishedMeetingId;
      await onLeaveMeet();
      if (prevId) setLastFinishedMeetingId(prevId);
    } catch (err) {
      setErrorMsg(err.message || "Failed stopping Google Meet attendee.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="page-stack">
      <header className="page-header">
        <div>
          <h1 className="page-title">Google Meet AI Attendee</h1>
          <p className="page-subtitle">
            Opens a pasted Google Meet link inside your existing logged-in Chrome profile (camera off, mic muted) with isolated meeting-tab audio and live Whisper transcription.
          </p>
        </div>
        <div className="row-actions">
          <StatusBadge tone={attendee?.extensionConnected ? "success" : "warning"}>
            {attendee?.extensionConnected ? "Chrome Extension Connected" : "Extension Not Connected"}
          </StatusBadge>
          <button type="button" className="btn btn-secondary" onClick={onRefreshChrome}>
            <IconRefresh />
            Refresh Chrome
          </button>
        </div>
      </header>

      {attendee?.bridgeError && (
        <div className="notice-box notice-error compact">
          <strong>Local Extension Bridge Issue:</strong> {attendee.bridgeError} (Ensure only one MeetMind AI window is open.)
        </div>
      )}

      {!attendee?.extensionConnected && (
        <div className="notice-box notice-warning">
          <strong>One-Time Chrome Extension Setup (Existing Profile · Zero Passwords Stored):</strong>
          <ol className="compact-list" style={{ marginTop: "6px" }}>
            <li>Open <code>chrome://extensions</code> inside your logged-in Chrome profile and enable <strong>Developer mode</strong>.</li>
            <li>Click <strong>Load unpacked</strong> and select: <code>{chromeEnv?.extensionDir || "extensions\\meetmind-chrome"}</code>.</li>
            <li>The extension connects automatically over local WebSocket <code>127.0.0.1:47821</code> only for armed Meet links.</li>
          </ol>
        </div>
      )}

      {transcriptionReadiness && !transcriptionReadiness.liveReady && (
        <div className="notice-box notice-warning">
          <strong>Live Transcription Models Missing:</strong> {transcriptionReadiness.guidance}
        </div>
      )}

      {active ? (
        <section className="card form-stack">
          <div className="card-header">
            <div>
              <h2 className="card-title">
                {attendee.meetCode ? `Google Meet · ${attendee.meetCode}` : "Active Meet Attendee"}
              </h2>
              <p className="muted-text" style={{ margin: "4px 0 0" }}>
                Profile: <strong>{attendee.chromeProfileName || attendee.chromeProfileDir}</strong>
                {attendee.chromeProfileEmail ? ` (${attendee.chromeProfileEmail})` : ""} · Camera OFF · Mic MUTED
              </p>
            </div>
            <div className="row-actions">
              {callStateBadge(attendee.callState)}
              {attendee.currentSpeaker && (
                <StatusBadge tone="info">Speaking: {attendee.currentSpeaker}</StatusBadge>
              )}
              <StatusBadge tone="info">{formatDurationMs(attendee.elapsedMs || 0)}</StatusBadge>
              <button
                type="button"
                className="btn btn-danger"
                onClick={handleLeave}
                disabled={busy}
              >
                {busy ? "Finalizing..." : "Stop & Save Meeting"}
              </button>
            </div>
          </div>

          {attendee.detailMessage && (
            <div className={`notice-box compact ${attendee.callState === "rejected" ? "notice-error" : attendee.detailMessage.includes("AudioContext: suspended") ? "notice-warning" : "notice-info"}`}>
              <div>{attendee.detailMessage}</div>
              {attendee.detailMessage.includes("AudioContext: suspended") && (
                <div style={{ marginTop: "4px", fontSize: "12.5px" }}>
                  <strong>Action needed:</strong> Click once anywhere inside the Google Meet Chrome tab so Chrome unlocks WebAudio capture.
                </div>
              )}
            </div>
          )}

          <div className="two-col-grid">
            <div className="card-subtle" style={{ padding: "12px", borderRadius: "var(--radius-sm)", border: "1px solid var(--border-subtle)" }}>
              <div className="card-header" style={{ marginBottom: "8px" }}>
                <strong style={{ fontSize: "13px" }}>Meeting Audio Capture (Windows WASAPI)</strong>
                <span className="muted-text" style={{ fontSize: "12px" }}>
                  {(attendee.totalFramesWritten || 0).toLocaleString()} frame(s)
                </span>
              </div>
              <div className="vu-meter" aria-label="Meeting audio level">
                <div className="vu-meter-fill" style={{ width: `${rmsPct}%` }} />
              </div>
              <p className="field-hint" style={{ marginTop: "6px" }}>
                {attendee.remoteTrackMode === "webrtc_track"
                  ? "Chrome remote WebRTC track bridge active with ONNX speaker diarization."
                  : "Capturing Google Meet audio via isolated Chrome WebRTC / Windows WASAPI + local ONNX CAM++ speaker diarization."}
                {attendee.webrtcSsrcCount > 0 ? ` (${attendee.webrtcSsrcCount} active WebRTC SSRC(s))` : ""}
              </p>
            </div>

            <div className="card-subtle" style={{ padding: "12px", borderRadius: "var(--radius-sm)", border: "1px solid var(--border-subtle)" }}>
              <div className="card-header" style={{ marginBottom: "8px" }}>
                <strong style={{ fontSize: "13px" }}>Detected Participants ({(attendee.participants || []).length})</strong>
                <StatusBadge tone={attendee.participants?.length > 0 ? "success" : "neutral"}>
                  {attendee.participants?.length > 0 ? "Roster Detected" : "Scanning Meet DOM"}
                </StatusBadge>
              </div>
              {attendee.participants?.length > 0 ? (
                <div className="row-actions" style={{ flexWrap: "wrap", gap: "6px" }}>
                  {attendee.participants.map((name, i) => (
                    <StatusBadge key={i} tone="neutral">{name}</StatusBadge>
                  ))}
                </div>
              ) : (
                <p className="muted-text" style={{ margin: 0, fontSize: "12.5px" }}>
                  Scanning Google Meet tiles and People roster after admission...
                </p>
              )}
            </div>
          </div>

          <section className="form-stack">
            <div className="card-header">
              <h3 className="card-title" style={{ fontSize: "14px" }}>
                Live English Transcript ({(liveSegments || []).length})
              </h3>
              <LiveTelemetryBadges transcriptionStatus={transcriptionStatus} attendee={attendee} />
            </div>
            {(liveSegments || []).length === 0 ? (
              <p className="muted-text">
                Waiting for remote participant speech above Silero VAD threshold...
              </p>
            ) : (
              <div className="transcript-stream">
                {liveSegments.map((seg) => (
                  <div key={seg.id} className="transcript-line">
                    <div className="transcript-meta">
                      <span>{formatDurationMs(seg.startOffsetMs)} – {formatDurationMs(seg.endOffsetMs)}</span>
                      <SpeakerMetaBadges seg={seg} />
                      <StatusBadge tone={seg.detectedLanguage ? "neutral" : "warning"}>
                        {seg.detectedLanguage ? seg.detectedLanguage.toUpperCase() : "UNKNOWN"}
                      </StatusBadge>
                      <InlineSpeakerCorrectionEditor
                        seg={seg}
                        meetingId={attendee.meetingId}
                        participants={attendee.participants || []}
                        allowSegmentScope={true}
                        onApplied={() => onRefreshLiveSegments?.(attendee.meetingId)}
                        onError={setErrorMsg}
                      />
                    </div>
                    <div className="transcript-text">{seg.text}</div>
                  </div>
                ))}
              </div>
            )}
          </section>
        </section>
      ) : (
        <form className="card form-stack" onSubmit={handleJoin}>
          <div className="two-col-grid">
            <div className="field-group">
              <label className="field-label" htmlFor="attendee-meet-url">
                Step 1 · Google Meet Link or Code
              </label>
              <input
                id="attendee-meet-url"
                className="input"
                type="text"
                placeholder="https://meet.google.com/abc-defg-hij"
                value={meetUrl}
                onChange={(e) => setMeetUrl(e.target.value)}
                required
              />
              <p className="field-hint">
                Paste a Google Meet link or 10-letter code (e.g. <code>abc-defg-hij</code>).
              </p>
            </div>

            <div className="field-group">
              <label className="field-label" htmlFor="attendee-title">
                Optional Session Title
              </label>
              <input
                id="attendee-title"
                className="input"
                type="text"
                placeholder="e.g., Architecture Sync"
                value={title}
                onChange={(e) => setTitle(e.target.value)}
              />
            </div>
          </div>

          <div className="two-col-grid">
            <div className="field-group">
              <label className="field-label" htmlFor="attendee-profile">
                Step 2 · Logged-In Chrome Profile (No Passwords Stored)
              </label>
              <select
                id="attendee-profile"
                className="input"
                value={selectedProfile}
                onChange={(e) => setSelectedProfile(e.target.value)}
                disabled={profiles.length === 0}
              >
                {profiles.length === 0 ? (
                  <option value="Default">Default Chrome Profile</option>
                ) : (
                  profiles.map((p) => (
                    <option key={p.profileDir} value={p.profileDir}>
                      {p.displayName}
                      {p.email ? ` (${p.email})` : ""} [{p.profileDir}]
                    </option>
                  ))
                )}
              </select>
              <p className="field-hint">
                Opens directly inside this Chrome profile window (not a separate unauthenticated Chrome window).
              </p>
            </div>

            <div className="field-group">
              <label className="field-label" htmlFor="attendee-report-lang">
                Target Summary Report Language
              </label>
              <select
                id="attendee-report-lang"
                className="input"
                value={reportLang}
                onChange={(e) => setReportLang(e.target.value)}
              >
                {SUPPORTED_LANGUAGES.map((l) => (
                  <option key={l.code} value={l.code}>
                    {l.label} ({l.nativeName})
                  </option>
                ))}
              </select>
            </div>
          </div>

          {errorMsg && <div className="notice-box notice-error compact">{errorMsg}</div>}
          {attendee?.detailMessage && !errorMsg && (
            <div className="notice-box notice-info compact">{attendee.detailMessage}</div>
          )}

          <div className="form-actions">
            <button
              type="submit"
              className="btn btn-primary"
              disabled={busy || !chromeEnv?.chromeInstalled}
            >
              {busy ? "Launching in Chrome..." : "Join Meeting in Chrome (Camera Off · Mic Muted)"}
            </button>
            {lastFinishedMeetingId && (
              <button
                type="button"
                className="btn btn-secondary"
                onClick={() => onOpenMeetingInHistory(lastFinishedMeetingId)}
              >
                Open Last Meet Report in History
              </button>
            )}
          </div>
        </form>
      )}
    </div>
  );
}
