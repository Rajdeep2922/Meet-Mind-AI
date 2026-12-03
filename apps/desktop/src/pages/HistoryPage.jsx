import { useEffect, useState } from "react";
import { StatusBadge } from "../components/StatusBadge";
import {
  ActionItemsSection,
  BlockersSection,
  DecisionsSection,
  FollowupQuestionsSection,
  IntelligenceOverviewSection,
  IntelligenceSummarySection,
} from "../components/MeetingIntelligenceSections";
import {
  InlineSpeakerCorrectionEditor,
  SpeakerMetaBadges,
  sanitizeSpeakerLabel,
  speakerConfidenceLabel,
  speakerConfidenceTone,
} from "../components/SpeakerAttributionControls";
import { IconRefresh } from "../components/Icons";
import { tauriApi } from "../services/tauriApi";
import { formatBytes, formatDurationMs } from "../utils/format";

function statusTone(status) {
  if (status === "completed" || status === "finalized") return "success";
  if (status === "recording" || status === "active") return "info";
  if (status === "interrupted_recoverable" || status === "recovered" || status === "paused") {
    return "warning";
  }
  if (status === "failed" || status === "corrupted") return "error";
  return "neutral";
}

export function HistoryPage({
  meetings,
  selectedMeetingId,
  settings,
  intelligenceReadiness,
  intelligenceStatus,
  onSelectMeeting,
  onSearchMeetings,
  onDeleteMeeting,
  onNavigate,
}) {
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [detail, setDetail] = useState(null);
  const [intelligence, setIntelligence] = useState(null);
  const [selectedReportId, setSelectedReportId] = useState(null);
  const [reportLang, setReportLang] = useState(settings?.reportLanguage || "en");
  const [inspectorTab, setInspectorTab] = useState("overview");
  const [highlightedSegId, setHighlightedSegId] = useState(null);
  const [inspection, setInspection] = useState(null);
  const [playingChunkId, setPlayingChunkId] = useState(null);
  const [audioUrl, setAudioUrl] = useState("");
  const [detailError, setDetailError] = useState("");
  const [transcribing, setTranscribing] = useState(false);
  const [speakers, setSpeakers] = useState([]);
  const [participants, setParticipants] = useState([]);
  const [speakerCorrections, setSpeakerCorrections] = useState([]);
  const [clusterDrafts, setClusterDrafts] = useState({});
  const [showSourceAsr, setShowSourceAsr] = useState(false);

  const reloadMeetingDetail = async (meetingId) => {
    const [res, intel, spks, parts, corrs] = await Promise.all([
      tauriApi.getMeetingDetail(meetingId),
      tauriApi.getMeetingIntelligence(meetingId, null),
      tauriApi.listMeetingSpeakers(meetingId).catch(() => []),
      tauriApi.listMeetingParticipants(meetingId).catch(() => []),
      tauriApi.listSpeakerCorrections(meetingId).catch(() => []),
    ]);
    setDetail(res);
    setIntelligence(intel);
    setSelectedReportId(intel?.activeReport?.id || null);
    setSpeakers(spks || []);
    setParticipants(parts || []);
    setSpeakerCorrections(corrs || []);
  };

  useEffect(() => {
    if (settings?.reportLanguage) {
      setReportLang(settings.reportLanguage);
    }
  }, [settings]);

  useEffect(() => {
    let cancelled = false;
    async function load() {
      if (!selectedMeetingId) {
        setDetail(null);
        setIntelligence(null);
        setSelectedReportId(null);
        setInspection(null);
        setHighlightedSegId(null);
        setSpeakers([]);
        setParticipants([]);
        setSpeakerCorrections([]);
        return;
      }
      setDetailError("");
      setInspection(null);
      setHighlightedSegId(null);
      try {
        const [res, intel, spks, parts, corrs] = await Promise.all([
          tauriApi.getMeetingDetail(selectedMeetingId),
          tauriApi.getMeetingIntelligence(selectedMeetingId, null),
          tauriApi.listMeetingSpeakers(selectedMeetingId).catch(() => []),
          tauriApi.listMeetingParticipants(selectedMeetingId).catch(() => []),
          tauriApi.listSpeakerCorrections(selectedMeetingId).catch(() => []),
        ]);
        if (!cancelled) {
          setDetail(res);
          setIntelligence(intel);
          setSelectedReportId(intel?.activeReport?.id || null);
          setSpeakers(spks || []);
          setParticipants(parts || []);
          setSpeakerCorrections(corrs || []);
        }
      } catch (err) {
        if (!cancelled) setDetailError(err.message || "Could not load meeting details.");
      }
    }
    load();
    return () => {
      cancelled = true;
    };
  }, [selectedMeetingId]);

  // Refresh intelligence automatically when background job reaches terminal state
  useEffect(() => {
    if (
      !selectedMeetingId ||
      !intelligenceStatus ||
      intelligenceStatus.meetingId !== selectedMeetingId
    ) {
      return;
    }
    if (
      intelligenceStatus.state === "completed" ||
      intelligenceStatus.state === "failed" ||
      intelligenceStatus.state === "cancelled"
    ) {
      tauriApi
        .getMeetingIntelligence(selectedMeetingId, null)
        .then((intel) => {
          setIntelligence(intel);
          setSelectedReportId(intel?.activeReport?.id || null);
        })
        .catch(() => {});
    }
  }, [selectedMeetingId, intelligenceStatus]);

  useEffect(() => {
    if (inspectorTab === "transcript" && highlightedSegId) {
      const el = document.getElementById(`seg-${highlightedSegId}`);
      if (el) {
        el.scrollIntoView({ behavior: "smooth", block: "center" });
      }
    }
  }, [inspectorTab, highlightedSegId]);

  useEffect(() => {
    return () => {
      if (audioUrl) URL.revokeObjectURL(audioUrl);
    };
  }, [audioUrl]);

  const handleSubmit = async (e) => {
    e.preventDefault();
    setSearching(true);
    try {
      await onSearchMeetings(query);
    } finally {
      setSearching(false);
    }
  };

  const handleClear = async () => {
    setQuery("");
    setSearching(true);
    try {
      await onSearchMeetings("");
    } finally {
      setSearching(false);
    }
  };

  const handleInspectAudio = async () => {
    if (!detail?.meeting?.id) return;
    setDetailError("");
    try {
      const report = await tauriApi.inspectMeetingAudio(detail.meeting.id);
      setInspection(report);
    } catch (err) {
      setDetailError(err.message || "Audio inspection failed.");
    }
  };

  const handlePlayChunk = async (chunkId) => {
    setDetailError("");
    try {
      const raw = await tauriApi.readChunkAudioBuffer(chunkId);
      const blob = new Blob([raw], { type: "audio/wav" });
      if (audioUrl) URL.revokeObjectURL(audioUrl);
      const nextUrl = URL.createObjectURL(blob);
      setAudioUrl(nextUrl);
      setPlayingChunkId(chunkId);
    } catch (err) {
      setDetailError(err.message || "Failed to load audio chunk for playback.");
    }
  };

  const handleDelete = async (id) => {
    setDetailError("");
    try {
      await onDeleteMeeting(id);
      if (selectedMeetingId === id) {
        onSelectMeeting(null);
      }
    } catch (err) {
      setDetailError(err.message || "Failed to delete meeting.");
    }
  };

  const handleTranscribeBatch = async (reprocess = false) => {
    if (!detail?.meeting?.id) return;
    setDetailError("");
    setTranscribing(true);
    try {
      await tauriApi.transcribeRecordedMeeting(detail.meeting.id, reprocess);
      await reloadMeetingDetail(detail.meeting.id);
    } catch (err) {
      setDetailError(err.message || "Failed running local transcription on recorded audio.");
    } finally {
      setTranscribing(false);
    }
  };

  const handleAssignClusterSpeaker = async (speakerId, draftName) => {
    if (!detail?.meeting?.id) return;
    const clean = (draftName ?? clusterDrafts[speakerId] ?? "").trim();
    if (!clean) return;
    setDetailError("");
    try {
      await tauriApi.assignSpeakerName(detail.meeting.id, speakerId, clean);
      setClusterDrafts((prev) => ({ ...prev, [speakerId]: "" }));
      await reloadMeetingDetail(detail.meeting.id);
    } catch (err) {
      setDetailError(err.message || "Failed assigning speaker identity.");
    }
  };

  const handleRevertCorrection = async (correctionId) => {
    if (!detail?.meeting?.id) return;
    setDetailError("");
    try {
      await tauriApi.revertSpeakerCorrection(correctionId);
      await reloadMeetingDetail(detail.meeting.id);
    } catch (err) {
      setDetailError(err.message || "Failed reverting speaker correction.");
    }
  };

  const handleOverrideLang = async (segmentId, nextLang) => {
    setDetailError("");
    try {
      const value = nextLang === "unknown" ? null : nextLang;
      await tauriApi.overrideSegmentLanguage(segmentId, value);
      if (detail?.meeting?.id) {
        await reloadMeetingDetail(detail.meeting.id);
      }
    } catch (err) {
      setDetailError(err.message || "Failed overriding segment language.");
    }
  };

  const handleGenerateIntelligence = async () => {
    if (!detail?.meeting?.id) return;
    setDetailError("");
    try {
      await tauriApi.generateMeetingIntelligence(detail.meeting.id, null, reportLang);
      const intel = await tauriApi.getMeetingIntelligence(detail.meeting.id, null);
      setIntelligence(intel);
      setSelectedReportId(intel?.activeReport?.id || null);
    } catch (err) {
      setDetailError(err.message || "Failed starting local LLM analysis.");
    }
  };

  const handleCancelIntelligence = async () => {
    setDetailError("");
    try {
      await tauriApi.cancelMeetingIntelligence();
    } catch (err) {
      setDetailError(err.message || "Failed cancelling analysis.");
    }
  };

  const handleSelectReportVersion = async (reportId) => {
    if (!detail?.meeting?.id) return;
    setSelectedReportId(reportId);
    try {
      const intel = await tauriApi.getMeetingIntelligence(detail.meeting.id, reportId);
      setIntelligence(intel);
    } catch (err) {
      setDetailError(err.message || "Failed loading selected report version.");
    }
  };

  const handleJumpToSegment = (segmentId) => {
    setHighlightedSegId(segmentId);
    setInspectorTab("transcript");
  };

  return (
    <div className="page">
      <header className="page-header">
        <div>
          <h1 className="page-title">Meeting History</h1>
          <p className="page-subtitle">
            Local SQLite meeting archive, WAV chunk playback, and timeline event inspection.
          </p>
        </div>
      </header>

      <div className="card">
        <form className="search-bar" onSubmit={handleSubmit}>
          <input
            type="search"
            className="input"
            placeholder="Search meetings by title or platform..."
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            aria-label="Search meetings"
          />
          <button type="submit" className="btn btn-secondary" disabled={searching}>
            <IconRefresh />
            <span>{searching ? "Querying..." : "Search SQLite"}</span>
          </button>
          {query && (
            <button type="button" className="btn btn-ghost" onClick={handleClear}>
              Clear
            </button>
          )}
        </form>

        {meetings.length === 0 ? (
          <div className="empty-state">
            <p className="empty-title">
              {query ? "No matching meetings found" : "Your meeting archive is empty"}
            </p>
            <p className="empty-subtitle">
              {query
                ? "Try clearing the search filter."
                : "Start a capture in Meeting Capture to record separate Track A and Track B audio."}
            </p>
          </div>
        ) : (
          <div className="table-wrap">
            <table className="data-table">
              <thead>
                <tr>
                  <th>Meeting</th>
                  <th>Platform</th>
                  <th>Status</th>
                  <th>Duration</th>
                  <th>Started</th>
                  <th>Actions</th>
                </tr>
              </thead>
              <tbody>
                {meetings.map((row) => (
                  <tr
                    key={row.id}
                    className={selectedMeetingId === row.id ? "row-selected" : ""}
                  >
                    <td>
                      <strong>{row.title}</strong>
                    </td>
                    <td>{row.platformHint || "Manual"}</td>
                    <td>
                      <StatusBadge tone={statusTone(row.status)}>{row.status}</StatusBadge>
                    </td>
                    <td>{formatDurationMs(row.durationMs)}</td>
                    <td>{new Date(row.startedAt).toLocaleString()}</td>
                    <td>
                      <div className="row-actions">
                        <button
                          type="button"
                          className="btn btn-secondary btn-sm"
                          onClick={() => onSelectMeeting(row.id)}
                        >
                          Inspect
                        </button>
                        <button
                          type="button"
                          className="btn btn-ghost btn-sm"
                          onClick={() => handleDelete(row.id)}
                        >
                          Delete
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>

      {detailError && <div className="notice-box notice-error compact">{detailError}</div>}

      {detail && (
        <section className="card form-stack" aria-label="Meeting Audio Inspector">
          <div className="card-header">
            <div>
              <h2 className="card-title">{detail.meeting.title} — Recording & Timeline Inspector</h2>
              <div className="muted-text" style={{ fontSize: "12.5px" }}>
                Duration: {formatDurationMs(detail.meeting.durationMs)} ·{" "}
                {detail.tracks.length} track segment(s) · {detail.chunks.length} chunk(s)
              </div>
            </div>
            <div className="page-actions">
              <button
                type="button"
                className="btn btn-secondary btn-sm"
                disabled={transcribing || detail.meeting.status === "recording"}
                onClick={() => handleTranscribeBatch(false)}
              >
                {transcribing ? "Transcribing..." : "Transcribe Pending Audio"}
              </button>
              <button
                type="button"
                className="btn btn-secondary btn-sm"
                disabled={transcribing || detail.meeting.status === "recording" || detail.chunks.length === 0}
                onClick={() => handleTranscribeBatch(true)}
                title="Re-runs diarization + transcription across recorded WAV chunks using Final Model"
              >
                Re-Transcribe with Final Model
              </button>
              <button type="button" className="btn btn-secondary btn-sm" onClick={handleInspectAudio}>
                Verify WAV Integrity
              </button>
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                onClick={() => onSelectMeeting(null)}
              >
                Close
              </button>
            </div>
          </div>

          {inspection && (
            <div
              className={`notice-box compact ${
                inspection.invalidChunks === 0 ? "notice-success" : "notice-warning"
              }`}
            >
              WAV Verification: <strong>{inspection.playableChunks}</strong> /{" "}
              {inspection.totalChunks} playable chunks ({formatDurationMs(inspection.totalDurationMs)}
              ), {inspection.invalidChunks} invalid.
            </div>
          )}

          {audioUrl && (
            <div className="audio-player-bar">
              <span className="muted-text" style={{ fontSize: "12.5px" }}>
                Playing chunk: {playingChunkId?.slice(0, 8)}
              </span>
              <audio controls autoPlay src={audioUrl} style={{ width: "100%" }} />
            </div>
          )}

          <div className="tabs" role="tablist" aria-label="Meeting Intelligence Sections">
            {[
              { id: "overview", label: "Overview" },
              { id: "summary", label: "Summary" },
              { id: "decisions", label: `Decisions (${intelligence?.decisions?.length ?? 0})` },
              { id: "actions", label: `Action Items (${intelligence?.actionItems?.length ?? 0})` },
              { id: "blockers", label: `Blockers (${intelligence?.blockers?.length ?? 0})` },
              { id: "followups", label: `Follow-ups (${intelligence?.followupQuestions?.length ?? 0})` },
              { id: "transcript", label: `Full Transcript (${(detail.segments || []).length})` },
            ].map((t) => (
              <button
                key={t.id}
                type="button"
                role="tab"
                aria-selected={inspectorTab === t.id}
                className={`tab-btn ${inspectorTab === t.id ? "is-active" : ""}`}
                onClick={() => setInspectorTab(t.id)}
              >
                {t.label}
              </button>
            ))}
          </div>

          {inspectorTab === "overview" && (
            <IntelligenceOverviewSection
              detail={detail}
              bundle={intelligence}
              settings={settings}
              readiness={intelligenceReadiness}
              liveStatus={intelligenceStatus}
              selectedReportId={selectedReportId}
              reportLang={reportLang}
              onChangeReportLang={setReportLang}
              onSelectVersion={handleSelectReportVersion}
              onGenerate={handleGenerateIntelligence}
              onCancel={handleCancelIntelligence}
              onNavigateSettings={onNavigate}
            />
          )}

          {inspectorTab === "summary" && <IntelligenceSummarySection bundle={intelligence} />}

          {inspectorTab === "decisions" && (
            <DecisionsSection
              decisions={intelligence?.decisions || []}
              onJumpToSegment={handleJumpToSegment}
            />
          )}

          {inspectorTab === "actions" && (
            <ActionItemsSection
              actionItems={intelligence?.actionItems || []}
              onJumpToSegment={handleJumpToSegment}
            />
          )}

          {inspectorTab === "blockers" && (
            <BlockersSection
              blockers={intelligence?.blockers || []}
              onJumpToSegment={handleJumpToSegment}
            />
          )}

          {inspectorTab === "followups" && (
            <FollowupQuestionsSection
              questions={intelligence?.followupQuestions || []}
              onJumpToSegment={handleJumpToSegment}
            />
          )}

          {inspectorTab === "transcript" && (
            <>
              {(speakers.length > 0 || participants.length > 0 || speakerCorrections.length > 0) && (
                <div className="card-subtle form-stack" style={{ padding: "12px", borderRadius: "var(--radius-sm)", border: "1px solid var(--border-subtle)" }}>
                  <div className="card-header" style={{ marginBottom: "6px" }}>
                    <strong style={{ fontSize: "13px" }}>
                      Speaker Diarization &amp; Participant Mapping
                    </strong>
                    <span className="muted-text" style={{ fontSize: "12px" }}>
                      {speakers.length} voice profile(s) · {participants.length} logged participant(s)
                    </span>
                  </div>

                  {speakers.length > 0 && (
                    <div className="form-stack" style={{ gap: "6px" }}>
                      {speakers.map((spk, idx) => {
                        const friendlyName = sanitizeSpeakerLabel(spk.displayName, spk.sourceRole);
                        return (
                        <div
                          key={spk.id}
                          className="row-actions"
                          style={{ flexWrap: "wrap", gap: "8px", alignItems: "center", justifyContent: "space-between" }}
                        >
                          <div className="row-actions" style={{ flexWrap: "wrap", gap: "6px", alignItems: "center" }}>
                            <StatusBadge tone={speakerConfidenceTone(spk.identityConfidence, spk.isManualOverride)}>
                              {friendlyName}
                            </StatusBadge>
                            {friendlyName === "Unknown participant" && (
                              <span className="muted-text" style={{ fontSize: "11.5px" }}>
                                voice #{idx + 1}
                              </span>
                            )}
                            <span className="lang-pill">
                              {speakerConfidenceLabel(spk.identityConfidence, spk.isManualOverride)}
                            </span>
                            {spk.isManualOverride && spk.originalDisplayName && (
                              <span className="muted-text" style={{ fontSize: "11.5px" }}>
                                Original: {sanitizeSpeakerLabel(spk.originalDisplayName, spk.sourceRole)}
                              </span>
                            )}
                            <span className="muted-text" style={{ fontSize: "11.5px" }}>
                              {spk.segmentCount} seg(s) · {formatDurationMs(spk.totalVoicedMs || 0)}
                            </span>
                          </div>
                          {spk.sourceRole !== "local_mic" && (
                            <div className="row-actions" style={{ gap: "4px", alignItems: "center" }}>
                              <input
                                type="text"
                                className="input"
                                style={{ maxWidth: "170px", padding: "3px 8px", fontSize: "12px" }}
                                placeholder={`Assign real name →`}
                                value={clusterDrafts[spk.id] ?? ""}
                                onChange={(e) =>
                                  setClusterDrafts((prev) => ({ ...prev, [spk.id]: e.target.value }))
                                }
                              />
                              <button
                                type="button"
                                className="btn btn-secondary btn-sm"
                                disabled={!(clusterDrafts[spk.id] || "").trim()}
                                onClick={() => handleAssignClusterSpeaker(spk.id)}
                              >
                                Assign
                              </button>
                            </div>
                          )}
                        </div>
                        );
                      })}
                    </div>
                  )}

                  {participants.length > 0 && (
                    <div className="row-actions" style={{ flexWrap: "wrap", gap: "6px", alignItems: "center", marginTop: "4px" }}>
                      <span className="muted-text" style={{ fontSize: "11.5px" }}>Meet roster:</span>
                      {participants.map((p) => (
                        <StatusBadge key={p.id} tone={p.isSelf ? "info" : p.isCurrentlyPresent ? "neutral" : "warning"}>
                          {p.displayName}
                          {p.isSelf ? " (Self)" : p.joinCount > 1 ? ` · ${p.joinCount}x` : ""}
                        </StatusBadge>
                      ))}
                    </div>
                  )}

                  {speakerCorrections.length > 0 && (
                    <div className="form-stack" style={{ gap: "4px", marginTop: "4px" }}>
                      <span className="muted-text" style={{ fontSize: "11.5px" }}>
                        Manual speaker corrections (reversible, original attribution preserved):
                      </span>
                      {speakerCorrections.map((corr) => (
                        <div key={corr.id} className="row-actions" style={{ gap: "8px", alignItems: "center", flexWrap: "wrap", fontSize: "12px" }}>
                          <span>
                            <strong>{corr.previousDisplayName || "Unknown"}</strong> →{" "}
                            <strong>{corr.newDisplayName}</strong> ({corr.affectedSegmentCount} segs · {corr.scope})
                          </span>
                          {corr.isReverted ? (
                            <span className="muted-text">Reverted</span>
                          ) : (
                            <button
                              type="button"
                              className="btn btn-ghost btn-sm"
                              style={{ padding: "2px 6px", fontSize: "11.5px" }}
                              onClick={() => handleRevertCorrection(corr.id)}
                            >
                              Revert
                            </button>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}

              <div className="card-header">
                <h3 className="section-subhead" style={{ margin: 0 }}>
                  English Transcript ({(detail.segments || []).length})
                </h3>
                <label className="checkbox-row" style={{ fontSize: "12px", gap: "6px" }}>
                  <input
                    type="checkbox"
                    checked={showSourceAsr}
                    onChange={(e) => setShowSourceAsr(e.target.checked)}
                  />
                  <span>Show Source ASR (Debug)</span>
                </label>
              </div>
              {(!detail.segments || detail.segments.length === 0) ? (
                <p className="muted-text">
                  No transcript segments recorded for this meeting yet. Ensure local models are ready and click{" "}
                  <strong>Transcribe Pending Audio</strong> above if finalized chunks remain.
                </p>
              ) : (
                <div className="transcript-stream">
                  {detail.segments.map((seg) => (
                    <div
                      key={seg.id}
                      id={`seg-${seg.id}`}
                      className={`transcript-row ${highlightedSegId === seg.id ? "is-highlighted" : ""}`}
                    >
                      <div className="transcript-meta">
                        <span className="transcript-time">
                          {formatDurationMs(seg.startOffsetMs)} – {formatDurationMs(seg.endOffsetMs)}
                        </span>
                        <SpeakerMetaBadges seg={seg} />
                        <select
                          aria-label="Override detected language"
                          className="lang-select-inline"
                          value={seg.detectedLanguage || "unknown"}
                          onChange={(e) => handleOverrideLang(seg.id, e.target.value)}
                        >
                          <option value="unknown">UNKNOWN</option>
                          <option value="en">EN</option>
                          <option value="hi">HI</option>
                          <option value="bn">BN</option>
                          <option value="es">ES</option>
                          <option value="fr">FR</option>
                          <option value="de">DE</option>
                          <option value="ja">JA</option>
                          <option value="zh">ZH</option>
                        </select>
                        {seg.languageConfidence !== null && seg.languageConfidence !== undefined && (
                          <span className="muted-text" style={{ fontSize: "11.5px" }}>
                            {(seg.languageConfidence * 100).toFixed(0)}% conf
                          </span>
                        )}
                        {seg.isGapInterrupted && <span className="gap-pill">Gap Boundary</span>}
                        <InlineSpeakerCorrectionEditor
                          seg={seg}
                          meetingId={detail.meeting.id}
                          participants={participants}
                          allowSegmentScope={true}
                          onApplied={() => reloadMeetingDetail(detail.meeting.id)}
                          onError={setDetailError}
                        />
                      </div>
                      <p className="transcript-text">{seg.text}</p>
                      {showSourceAsr && seg.rawText && seg.rawText !== seg.text && (
                        <p className="muted-text" style={{ fontSize: "11.5px", margin: "2px 0 0" }}>
                          Source ASR ({seg.detectedLanguage || "auto"}): {seg.rawText}
                        </p>
                      )}
                    </div>
                  ))}
                </div>
              )}

              <h3 className="section-subhead">Audio Tracks</h3>
          <div className="table-wrap">
            <table className="data-table">
              <thead>
                <tr>
                  <th>Role</th>
                  <th>Device</th>
                  <th>Format</th>
                  <th>Duration</th>
                  <th>Drops / Overruns</th>
                  <th>Drift</th>
                  <th>Status</th>
                </tr>
              </thead>
              <tbody>
                {detail.tracks.map((tr) => (
                  <tr key={tr.id}>
                    <td>
                      <StatusBadge tone="info">
                        {tr.trackRole === "system_loopback" ? "Track A (System)" : "Track B (Mic)"}
                      </StatusBadge>
                    </td>
                    <td>{tr.deviceName}</td>
                    <td>
                      {tr.sampleRate} Hz · {tr.channels} ch · {tr.sampleFormat}
                    </td>
                    <td>{formatDurationMs(tr.durationMs)}</td>
                    <td>
                      {tr.droppedPackets} / {tr.bufferOverruns}
                    </td>
                    <td>
                      {tr.estimatedDriftPpm !== null && tr.estimatedDriftPpm !== undefined
                        ? `${tr.estimatedDriftPpm.toFixed(1)} ppm`
                        : "—"}
                    </td>
                    <td>
                      <StatusBadge tone={statusTone(tr.status)}>{tr.status}</StatusBadge>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>

          <h3 className="section-subhead">Recorded Audio Chunks</h3>
          <div className="table-wrap">
            <table className="data-table">
              <thead>
                <tr>
                  <th>Chunk</th>
                  <th>Timeline Offset</th>
                  <th>Duration</th>
                  <th>Frames (Active / Silent)</th>
                  <th>Size</th>
                  <th>State</th>
                  <th>Playback</th>
                </tr>
              </thead>
              <tbody>
                {detail.chunks.map((ch) => (
                  <tr key={ch.id}>
                    <td>{ch.fileName}</td>
                    <td>
                      {formatDurationMs(ch.startOffsetMs)} → {formatDurationMs(ch.endOffsetMs)}
                    </td>
                    <td>{ch.durationMs} ms</td>
                    <td>
                      {ch.activeFrames.toLocaleString()} / {ch.silentFrames.toLocaleString()}
                    </td>
                    <td>{formatBytes(ch.byteSize)}</td>
                    <td>
                      <StatusBadge tone={statusTone(ch.finalizationState)}>
                        {ch.finalizationState}
                      </StatusBadge>
                    </td>
                    <td>
                      <button
                        type="button"
                        className="btn btn-secondary btn-sm"
                        disabled={ch.finalizationState === "corrupted"}
                        onClick={() => handlePlayChunk(ch.id)}
                      >
                        Play
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>

          <h3 className="section-subhead">
            Audio Gaps & Silence Intervals ({(detail.audioGaps || []).length})
          </h3>
          {(detail.audioGaps || []).length === 0 ? (
            <p className="muted-text" style={{ margin: 0, fontSize: "13px" }}>
              No missing intervals, disconnections, or silent runs recorded.
            </p>
          ) : (
            <div className="table-wrap">
              <table className="data-table">
                <thead>
                  <tr>
                    <th>Track</th>
                    <th>Category</th>
                    <th>Reason</th>
                    <th>Offset</th>
                    <th>Start Frame</th>
                    <th>Missing Frames / Duration</th>
                  </tr>
                </thead>
                <tbody>
                  {(detail.audioGaps || []).map((gap) => (
                    <tr key={gap.id}>
                      <td>{gap.trackRole}</td>
                      <td>
                        <StatusBadge
                          tone={
                            gap.gapCategory === "genuine_silence"
                              ? "neutral"
                              : gap.gapCategory === "missing_audio"
                                ? "warning"
                                : "error"
                          }
                        >
                          {gap.gapCategory}
                        </StatusBadge>
                      </td>
                      <td>{gap.reason}</td>
                      <td>
                        {gap.startOffsetMs} ms → {gap.endOffsetMs} ms
                      </td>
                      <td>{gap.startingFramePos.toLocaleString()}</td>
                      <td>
                        {gap.missingFrames.toLocaleString()} frames ({gap.missingDurationMs} ms)
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
            </>
          )}

          <h3 className="section-subhead">Timeline & Sync Events ({detail.timelineEvents.length})</h3>
          <div className="table-wrap">
            <table className="data-table">
              <thead>
                <tr>
                  <th>Track</th>
                  <th>Event</th>
                  <th>Offset</th>
                  <th>QPC Ticks</th>
                </tr>
              </thead>
              <tbody>
                {detail.timelineEvents.map((ev) => (
                  <tr key={ev.id}>
                    <td>{ev.trackRole}</td>
                    <td>
                      <StatusBadge tone="neutral">{ev.eventType}</StatusBadge>
                    </td>
                    <td>
                      {ev.startOffsetMs} ms
                      {ev.endOffsetMs !== null && ev.endOffsetMs !== undefined
                        ? ` → ${ev.endOffsetMs} ms`
                        : ""}
                    </td>
                    <td>{ev.qpcTicks}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}
    </div>
  );
}
