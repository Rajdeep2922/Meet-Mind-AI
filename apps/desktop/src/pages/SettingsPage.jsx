import { useEffect, useState } from "react";
import { ConsentBanner } from "../components/ConsentBanner";
import { StatusBadge } from "../components/StatusBadge";
import { SUPPORTED_LANGUAGES, formatBytes } from "../utils/format";

const LIVE_WHISPER_CANDIDATES = [
  { id: "ggml-large-v3-turbo-q5_0", label: "Whisper Large-v3-Turbo Q5_0 (~547 MB · Best Multilingual Live CUDA Accuracy)" },
  { id: "ggml-small-q5_1", label: "Whisper Small Multilingual Q5_1 (~190 MB · Lighter GPU/CPU)" },
  { id: "ggml-base-q5_1", label: "Whisper Base Multilingual Q5_1 (~57 MB · Low-RAM Fallback)" },
  { id: "ggml-tiny-q5_1", label: "Whisper Tiny Multilingual Q5_1 (~32 MB · Ultra-Light CPU Only)" },
];

const FINAL_WHISPER_CANDIDATES = [
  { id: "ggml-base-q5_1", label: "Whisper Base Multilingual Q5_1 (~57 MB · Low RAM)" },
  { id: "ggml-small-q5_1", label: "Whisper Small Multilingual Q5_1 (~190 MB · Fast CUDA)" },
  { id: "ggml-large-v3-turbo-q5_0", label: "Whisper Large-v3-Turbo Q5_0 (~547 MB · Best Bengali/Hindi/EN Fidelity)" },
];

const LLM_CANDIDATES = [
  { id: "qwen2.5-1.5b-instruct-q4_k_m", label: "Qwen2.5-1.5B-Instruct Q4_K_M (~1.04 GB · Apache-2.0 · Recommended Default for 8 GB RAM)" },
  { id: "qwen2.5-3b-instruct-q4_k_m", label: "Qwen2.5-3B-Instruct Q4_K_M (~1.96 GB · Apache-2.0 · Higher-RAM Optional)" },
];

export function SettingsPage({
  settings,
  devices,
  overview,
  transcriptionReadiness,
  intelligenceReadiness,
  llmDownloadProgress,
  onDownloadModel,
  onDownloadLlm,
  onCancelLlmDownload,
  onRefreshReadiness,
  onSaveSettings,
  onResetSettings,
  saving,
}) {
  const [tab, setTab] = useState("audio");
  const [draft, setDraft] = useState(settings);
  const [feedback, setFeedback] = useState({ type: "", text: "" });
  const [downloadingId, setDownloadingId] = useState("");

  useEffect(() => {
    setDraft(settings);
  }, [settings]);

  if (!draft) {
    return (
      <div className="page">
        <div className="card">Loading settings...</div>
      </div>
    );
  }

  const togglePreferredLanguage = (code) => {
    const exists = draft.preferredLanguages.includes(code);
    const next = exists
      ? draft.preferredLanguages.filter((c) => c !== code)
      : [...draft.preferredLanguages, code];
    if (next.length === 0) {
      setFeedback({ type: "error", text: "Keep at least one preferred language selected." });
      return;
    }
    setFeedback({ type: "", text: "" });
    setDraft({ ...draft, preferredLanguages: next });
  };

  const handleSave = async (e) => {
    e.preventDefault();
    setFeedback({ type: "", text: "" });
    try {
      await onSaveSettings(draft);
      setFeedback({ type: "success", text: "Settings saved to local SQLite database." });
    } catch (err) {
      setFeedback({ type: "error", text: err.message || "Failed to save settings." });
    }
  };

  const handleReset = async () => {
    setFeedback({ type: "", text: "" });
    try {
      await onResetSettings();
      setFeedback({ type: "success", text: "Settings restored to defaults." });
    } catch (err) {
      setFeedback({ type: "error", text: err.message || "Failed to reset settings." });
    }
  };

  return (
    <div className="page">
      <header className="page-header">
        <div>
          <h1 className="page-title">Settings</h1>
          <p className="page-subtitle">
            All preferences persist locally in SQLite without external accounts or cloud sync.
          </p>
        </div>
      </header>

      <div className="tabs" role="tablist" aria-label="Settings Categories">
        <button
          type="button"
          role="tab"
          aria-selected={tab === "audio"}
          className={`tab-btn ${tab === "audio" ? "is-active" : ""}`}
          onClick={() => setTab("audio")}
        >
          Audio Devices
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "language-ai"}
          className={`tab-btn ${tab === "language-ai" ? "is-active" : ""}`}
          onClick={() => setTab("language-ai")}
        >
          Language & AI Candidates
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "privacy"}
          className={`tab-btn ${tab === "privacy" ? "is-active" : ""}`}
          onClick={() => setTab("privacy")}
        >
          Privacy & Storage
        </button>
      </div>

      <form className="card form-stack" onSubmit={handleSave}>
        {tab === "audio" && (
          <section className="form-section" aria-label="Audio Device Defaults">
            <div className="form-section-header">
              <h2 className="card-title">Default Audio Capture Endpoints</h2>
              <span className="form-section-desc">
                Choose the default Track A loopback output and Track B microphone input.
              </span>
            </div>
            <div className="two-col-grid">
              <div className="field-group">
                <label className="field-label" htmlFor="settings-output">
                  Default Output Device (System Audio Loopback)
                </label>
                <select
                  id="settings-output"
                  className="input"
                  value={draft.selectedOutputDeviceId || ""}
                  onChange={(e) =>
                    setDraft({ ...draft, selectedOutputDeviceId: e.target.value || null })
                  }
                >
                  <option value="">Follow Windows Default Output</option>
                  {(devices?.outputDevices || []).map((d) => (
                    <option key={d.id} value={d.id}>
                      {d.name} {d.isDefault ? "(Default)" : ""}
                    </option>
                  ))}
                </select>
              </div>

              <div className="field-group">
                <label className="field-label" htmlFor="settings-input">
                  Default Microphone Input
                </label>
                <select
                  id="settings-input"
                  className="input"
                  value={draft.selectedInputDeviceId || ""}
                  onChange={(e) =>
                    setDraft({ ...draft, selectedInputDeviceId: e.target.value || null })
                  }
                >
                  <option value="">Follow Windows Default Microphone</option>
                  {(devices?.inputDevices || []).map((d) => (
                    <option key={d.id} value={d.id}>
                      {d.name} {d.isDefault ? "(Default)" : ""}
                    </option>
                  ))}
                </select>
              </div>
            </div>
          </section>
        )}

        {tab === "language-ai" && (
          <>
            <section className="form-section" aria-label="Language Preferences">
              <div className="card-header" style={{ marginBottom: 0 }}>
                <h2 className="card-title">Language &amp; Vocabulary Preferences</h2>
                <StatusBadge tone="info">Local Inference</StatusBadge>
              </div>

              <div className="two-col-grid">
                <div className="field-group">
                  <label className="field-label" htmlFor="settings-lang-mode">
                    Default Language Detection Mode
                  </label>
                  <select
                    id="settings-lang-mode"
                    className="input"
                    value={draft.languageMode}
                    onChange={(e) => setDraft({ ...draft, languageMode: e.target.value })}
                  >
                    <option value="auto">Automatic Language Detection</option>
                    <option value="manual">Manual Single Language</option>
                  </select>
                </div>

                <div className="field-group">
                  <label className="field-label" htmlFor="settings-report-lang">
                    Default Report Language
                  </label>
                  <select
                    id="settings-report-lang"
                    className="input"
                    value={draft.reportLanguage}
                    onChange={(e) => setDraft({ ...draft, reportLanguage: e.target.value })}
                  >
                    {SUPPORTED_LANGUAGES.map((lang) => (
                      <option key={lang.code} value={lang.code}>
                        {lang.label} ({lang.nativeName})
                      </option>
                    ))}
                  </select>
                </div>
              </div>

              <div className="field-group">
                <span className="field-label">Preferred Languages (EN / HI / BN &amp; More)</span>
                <div className="chip-group">
                  {SUPPORTED_LANGUAGES.map((lang) => {
                    const active = draft.preferredLanguages.includes(lang.code);
                    return (
                      <button
                        key={lang.code}
                        type="button"
                        className={`chip-toggle ${active ? "is-selected" : ""}`}
                        onClick={() => togglePreferredLanguage(lang.code)}
                        aria-pressed={active}
                      >
                        {lang.label} ({lang.nativeName})
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="field-group">
                <label className="field-label" htmlFor="settings-custom-vocab">
                  Custom Vocabulary &amp; Domain Terms (EN / HI / BN Prompt)
                </label>
                <input
                  id="settings-custom-vocab"
                  type="text"
                  className="input"
                  placeholder="e.g., Rajdeep, Subhankar, Kubernetes, MeetMind, PostgreSQL"
                  value={draft.customVocabulary || ""}
                  onChange={(e) => setDraft({ ...draft, customVocabulary: e.target.value })}
                />
              </div>
            </section>

            <section className="form-section" aria-label="AI Model and Execution Backends">
              <div className="form-section-header">
                <h2 className="form-section-title">Model &amp; Backend Candidates</h2>
                <span className="form-section-desc">
                  Live Whisper unloads cleanly before post-meeting LLM extraction runs.
                </span>
              </div>

              <div className="two-col-grid">
                <div className="field-group">
                  <label className="field-label" htmlFor="settings-live-stt">
                    Live Transcription Candidate
                  </label>
                  <select
                    id="settings-live-stt"
                    className="input"
                    value={draft.liveWhisperModel}
                    onChange={(e) => setDraft({ ...draft, liveWhisperModel: e.target.value })}
                  >
                    {LIVE_WHISPER_CANDIDATES.map((m) => (
                      <option key={m.id} value={m.id}>
                        {m.label}
                      </option>
                    ))}
                  </select>
                </div>

                <div className="field-group">
                  <label className="field-label" htmlFor="settings-final-stt">
                    Post-Meeting Transcription Candidate
                  </label>
                  <select
                    id="settings-final-stt"
                    className="input"
                    value={draft.finalWhisperModel}
                    onChange={(e) => setDraft({ ...draft, finalWhisperModel: e.target.value })}
                  >
                    {FINAL_WHISPER_CANDIDATES.map((m) => (
                      <option key={m.id} value={m.id}>
                        {m.label}
                      </option>
                    ))}
                  </select>
                </div>
              </div>

              <div className="two-col-grid">
                <div className="field-group">
                  <label className="field-label" htmlFor="settings-whisper-backend">
                    Whisper Execution Backend (STT)
                  </label>
                  <select
                    id="settings-whisper-backend"
                    className="input"
                    value={draft.whisperBackend || "auto"}
                    onChange={(e) => setDraft({ ...draft, whisperBackend: e.target.value })}
                  >
                    <option value="auto">Auto (Prefer NVIDIA CUDA GPU, fallback CPU)</option>
                    <option value="cuda">NVIDIA CUDA GPU (GTX 1650 · Flash-Attn Disabled)</option>
                    <option value="cpu">CPU Only (Whisper Release)</option>
                  </select>
                </div>

                <div className="field-group">
                  <label className="field-label" htmlFor="settings-llm">
                    Post-Meeting Local LLM
                  </label>
                  <select
                    id="settings-llm"
                    className="input"
                    value={draft.llmModel}
                    onChange={(e) => setDraft({ ...draft, llmModel: e.target.value })}
                  >
                    {LLM_CANDIDATES.map((m) => (
                      <option key={m.id} value={m.id}>
                        {m.label}
                      </option>
                    ))}
                  </select>
                </div>
              </div>

              <div className="field-group">
                <label className="field-label" htmlFor="settings-llm-backend">
                  llama.cpp Execution Backend
                </label>
                <select
                  id="settings-llm-backend"
                  className="input"
                  value={draft.llmBackend || "cpu"}
                  onChange={(e) => setDraft({ ...draft, llmBackend: e.target.value })}
                >
                  <option value="cpu">CPU AVX2 (Default · Recommended)</option>
                  <option value="cuda">NVIDIA CUDA GPU (Optional GTX 1650 · 4 GB VRAM)</option>
                  <option value="vulkan">Vulkan GPU (Experimental · Disabled by Default)</option>
                </select>
              </div>
            </section>

            <section className="form-section" aria-label="Pipeline Options and Thresholds">
              <div className="form-section-header">
                <h2 className="form-section-title">Pipeline Behavior &amp; Thresholds</h2>
              </div>
              <div className="card-subtle form-stack" style={{ padding: "12px", border: "1px solid var(--border-subtle)", borderRadius: "var(--radius-sm)" }}>
                <label className="checkbox-row">
                  <input
                    type="checkbox"
                    checked={Boolean(draft.liveTranscriptionEnabled)}
                    onChange={(e) => setDraft({ ...draft, liveTranscriptionEnabled: e.target.checked })}
                  />
                  <span>Enable live Silero VAD + Whisper transcription during recording</span>
                </label>

                <label className="checkbox-row">
                  <input
                    type="checkbox"
                    checked={draft.speakerDiarizationEnabled !== false}
                    onChange={(e) => setDraft({ ...draft, speakerDiarizationEnabled: e.target.checked })}
                  />
                  <span>Enable local 3D-Speaker CAM++ ONNX diarization + Meet participant voice matching</span>
                </label>

                <label className="checkbox-row">
                  <input
                    type="checkbox"
                    checked={draft.translateToEnglish !== false}
                    onChange={(e) => setDraft({ ...draft, translateToEnglish: e.target.checked })}
                  />
                  <span>Translate all Hindi, Bengali, and mixed-language speech into unified English transcripts</span>
                </label>

                <div className="two-col-grid">
                  <div className="field-group">
                    <label className="field-label" htmlFor="vad-threshold">
                      Silero VAD Speech Threshold ({(draft.vadThreshold ?? 0.5).toFixed(2)})
                    </label>
                    <input
                      id="vad-threshold"
                      className="input"
                      type="number"
                      step="0.05"
                      min="0.10"
                      max="0.95"
                      value={draft.vadThreshold ?? 0.5}
                      onChange={(e) =>
                        setDraft({ ...draft, vadThreshold: parseFloat(e.target.value) || 0.5 })
                      }
                    />
                  </div>
                  <div className="field-group">
                    <label className="field-label" htmlFor="lang-conf-threshold">
                      Language Certainty Floor ({(draft.languageConfidenceThreshold ?? 0.5).toFixed(2)})
                    </label>
                    <input
                      id="lang-conf-threshold"
                      className="input"
                      type="number"
                      step="0.05"
                      min="0.10"
                      max="0.95"
                      value={draft.languageConfidenceThreshold ?? 0.5}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          languageConfidenceThreshold: parseFloat(e.target.value) || 0.5,
                        })
                      }
                    />
                  </div>
                </div>
              </div>
            </section>

            {transcriptionReadiness && (
              <div className="form-stack">
                <div className="card-header">
                  <span className="field-label">Local Transcription Engine & Model Status</span>
                  <button
                    type="button"
                    className="btn btn-ghost btn-sm"
                    onClick={() => onRefreshReadiness && onRefreshReadiness()}
                  >
                    Re-check Files
                  </button>
                </div>
                <div className="table-wrap">
                  <table className="data-table">
                    <thead>
                      <tr>
                        <th>Asset</th>
                        <th>Role</th>
                        <th>Status</th>
                        <th>Action</th>
                      </tr>
                    </thead>
                    <tbody>
                      <tr>
                        <td><code>whisper-server.exe</code></td>
                        <td>
                          Whisper Sidecar ({transcriptionReadiness.activeWhisperBackend?.toUpperCase() || "AUTO"}
                          {transcriptionReadiness.whisperCudaAvailable ? " · CUDA Ready" : ""}
                          {transcriptionReadiness.whisperCpuAvailable ? " · CPU Fallback" : ""})
                        </td>
                        <td>
                          <StatusBadge tone={transcriptionReadiness.whisperServerAvailable ? "success" : "warning"}>
                            {transcriptionReadiness.whisperServerAvailable ? "Installed" : "Missing"}
                          </StatusBadge>
                        </td>
                        <td className="muted-text" style={{ fontSize: "12px" }}>
                          {transcriptionReadiness.enginesDir}
                        </td>
                      </tr>
                      <tr>
                        <td><code>silero_vad.onnx</code></td>
                        <td>Local Speech VAD (MIT · ONNX CPU)</td>
                        <td>
                          <StatusBadge tone={transcriptionReadiness.sileroVadAvailable ? "success" : "warning"}>
                            {transcriptionReadiness.sileroVadAvailable ? "Installed" : "Missing"}
                          </StatusBadge>
                        </td>
                        <td>
                          {!transcriptionReadiness.sileroVadAvailable && onDownloadModel && (
                            <button
                              type="button"
                              className="btn btn-secondary btn-sm"
                              disabled={downloadingId !== ""}
                              onClick={async () => {
                                setDownloadingId("silero_vad");
                                try {
                                  await onDownloadModel("silero_vad");
                                } catch (err) {
                                  setFeedback({ type: "error", text: err.message || "Download failed." });
                                } finally {
                                  setDownloadingId("");
                                }
                              }}
                            >
                              {downloadingId === "silero_vad" ? "Downloading..." : "Download"}
                            </button>
                          )}
                        </td>
                      </tr>
                      <tr>
                        <td><code>3dspeaker_speech_campplus…onnx</code></td>
                        <td>Local Speaker Embeddings (Apache-2.0 · ONNX CPU)</td>
                        <td>
                          <StatusBadge tone={transcriptionReadiness.speakerEmbeddingAvailable ? "success" : "warning"}>
                            {transcriptionReadiness.speakerEmbeddingAvailable ? "Installed" : "Missing"}
                          </StatusBadge>
                        </td>
                        <td>
                          {!transcriptionReadiness.speakerEmbeddingAvailable && onDownloadModel && (
                            <button
                              type="button"
                              className="btn btn-secondary btn-sm"
                              disabled={downloadingId !== ""}
                              onClick={async () => {
                                setDownloadingId("speaker_embedding");
                                try {
                                  await onDownloadModel("speaker_embedding");
                                } catch (err) {
                                  setFeedback({ type: "error", text: err.message || "Download failed." });
                                } finally {
                                  setDownloadingId("");
                                }
                              }}
                            >
                              {downloadingId === "speaker_embedding" ? "Downloading..." : "Download (~28 MB)"}
                            </button>
                          )}
                        </td>
                      </tr>
                      {(transcriptionReadiness.whisperModels || []).map((m) => (
                        <tr key={m.id}>
                          <td>
                            <strong>{m.displayName}</strong>
                            <div className="muted-text" style={{ fontSize: "11.5px" }}>{m.fileName}</div>
                          </td>
                          <td>{m.role}</td>
                          <td>
                            <StatusBadge tone={m.installed ? "success" : "neutral"}>
                              {m.installed ? formatBytes(m.sizeBytes || 0) : "Not Downloaded"}
                            </StatusBadge>
                          </td>
                          <td>
                            {!m.installed && onDownloadModel ? (
                              <button
                                type="button"
                                className="btn btn-secondary btn-sm"
                                disabled={downloadingId !== ""}
                                onClick={async () => {
                                  setDownloadingId(m.id);
                                  try {
                                    await onDownloadModel(m.id);
                                  } catch (err) {
                                    setFeedback({ type: "error", text: err.message || "Download failed." });
                                  } finally {
                                    setDownloadingId("");
                                  }
                                }}
                              >
                                {downloadingId === m.id ? "Downloading..." : "Download"}
                              </button>
                            ) : (
                              <span className="muted-text" style={{ fontSize: "12px" }}>Ready locally</span>
                            )}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            )}

            {intelligenceReadiness && (
              <div className="form-stack">
                <span className="field-label">Post-Meeting Local LLM Runtime & Models (Apache-2.0)</span>
                {llmDownloadProgress && llmDownloadProgress.status === "downloading" && (
                  <div className="notice-box notice-info compact">
                    Downloading <strong>{llmDownloadProgress.assetId}</strong>:{" "}
                    {formatBytes(llmDownloadProgress.bytesDownloaded)}
                    {llmDownloadProgress.totalBytes
                      ? ` / ${formatBytes(llmDownloadProgress.totalBytes)} (${llmDownloadProgress.percent?.toFixed(1)}%)`
                      : ""}{" "}
                    <button
                      type="button"
                      className="btn btn-danger btn-sm"
                      onClick={() =>
                        onCancelLlmDownload && onCancelLlmDownload(llmDownloadProgress.assetId)
                      }
                    >
                      Cancel Download
                    </button>
                  </div>
                )}
                <div className="table-wrap">
                  <table className="data-table">
                    <thead>
                      <tr>
                        <th>LLM Asset</th>
                        <th>Role / License</th>
                        <th>Status</th>
                        <th>Action</th>
                      </tr>
                    </thead>
                    <tbody>
                      <tr>
                        <td><code>llama-server.exe</code></td>
                        <td>CPU + Optional CUDA / Vulkan Runtime (MIT)</td>
                        <td>
                          <StatusBadge
                            tone={
                              intelligenceReadiness.cpuServerAvailable ||
                              intelligenceReadiness.cudaServerAvailable ||
                              intelligenceReadiness.vulkanServerAvailable
                                ? "success"
                                : "warning"
                            }
                          >
                            {intelligenceReadiness.cpuServerAvailable && intelligenceReadiness.cudaServerAvailable
                              ? "CPU + CUDA Ready"
                              : intelligenceReadiness.cpuServerAvailable
                                ? "CPU Ready"
                                : intelligenceReadiness.cudaServerAvailable
                                  ? "CUDA Ready"
                                  : intelligenceReadiness.vulkanServerAvailable
                                    ? "Vulkan Ready"
                                    : "Missing"}
                          </StatusBadge>
                        </td>
                        <td className="muted-text" style={{ fontSize: "12px" }}>
                          {intelligenceReadiness.enginesDir}
                        </td>
                      </tr>
                      {(intelligenceReadiness.llmModels || []).map((m) => (
                        <tr key={m.id}>
                          <td>
                            <strong>{m.displayName}</strong>
                            <div className="muted-text" style={{ fontSize: "11.5px" }}>
                              {m.fileName} · Est. RAM ~{m.estimatedRamMb} MB
                            </div>
                          </td>
                          <td>
                            {m.role} ({m.license})
                          </td>
                          <td>
                            <StatusBadge tone={m.installed ? "success" : "neutral"}>
                              {m.installed ? formatBytes(m.sizeBytes || 0) : "Not Downloaded"}
                            </StatusBadge>
                          </td>
                          <td>
                            {!m.installed && onDownloadLlm ? (
                              <button
                                type="button"
                                className="btn btn-secondary btn-sm"
                                disabled={
                                  llmDownloadProgress?.status === "downloading"
                                }
                                onClick={async () => {
                                  try {
                                    await onDownloadLlm(m.id);
                                  } catch (err) {
                                    setFeedback({
                                      type: "error",
                                      text: err.message || "LLM download failed.",
                                    });
                                  }
                                }}
                              >
                                Download GGUF
                              </button>
                            ) : (
                              <span className="muted-text" style={{ fontSize: "12px" }}>
                                Ready locally
                              </span>
                            )}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            )}
          </>
        )}

        {tab === "privacy" && (
          <section className="form-section" aria-label="Privacy and Storage">
            <div className="form-section-header">
              <h2 className="card-title">Privacy &amp; Local Data</h2>
              <span className="form-section-desc">
                100% offline SQLite &amp; local disk storage — zero cloud uploads
              </span>
            </div>
            <ConsentBanner
              acknowledged={draft.requireConsentAck}
              onToggle={(checked) => setDraft({ ...draft, requireConsentAck: checked })}
            />
            <dl className="detail-list">
              <div className="detail-row">
                <dt>Data Volume</dt>
                <dd>{overview?.storage?.storageDriveLabel || "Local App Data"}</dd>
              </div>
              <div className="detail-row">
                <dt>SQLite Database Footprint</dt>
                <dd>{formatBytes(overview?.storage?.dbSizeBytes || 0)}</dd>
              </div>
              <div className="detail-row">
                <dt>Recorded Audio Files</dt>
                <dd>{overview?.storage?.recordingsCount ?? 0}</dd>
              </div>
              <div className="detail-row">
                <dt>Downloaded AI Models</dt>
                <dd>{overview?.storage?.modelsCount ?? 0}</dd>
              </div>
            </dl>
          </section>
        )}

        {feedback.text && (
          <div
            className={`notice-box compact ${
              feedback.type === "error" ? "notice-error" : "notice-success"
            }`}
          >
            {feedback.text}
          </div>
        )}

        <div className="form-actions">
          <button type="submit" className="btn btn-primary" disabled={saving}>
            {saving ? "Saving..." : "Save Settings"}
          </button>
          <button
            type="button"
            className="btn btn-secondary"
            onClick={handleReset}
            disabled={saving}
          >
            Reset to Defaults
          </button>
        </div>
      </form>
    </div>
  );
}
