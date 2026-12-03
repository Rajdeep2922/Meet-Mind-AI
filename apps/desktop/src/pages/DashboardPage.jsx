import { StatusBadge } from "../components/StatusBadge";
import { IconRefresh } from "../components/Icons";
import { formatBytes, formatDurationMs, formatMb, languageLabel } from "../utils/format";
import { PROJECT_MILESTONE } from "../utils/projectStatus";

export function DashboardPage({
  overview,
  settings,
  hardware,
  devices,
  meetings,
  recording,
  startupRecovery,
  transcriptionReadiness,
  intelligenceReadiness,
  onNavigate,
  onOpenMeetingInHistory,
  onRefreshAll,
  refreshing,
}) {
  const defaultOut =
    devices?.outputDevices?.find((d) => d.id === settings?.selectedOutputDeviceId) ||
    devices?.outputDevices?.find((d) => d.isDefault);
  const defaultIn =
    devices?.inputDevices?.find((d) => d.id === settings?.selectedInputDeviceId) ||
    devices?.inputDevices?.find((d) => d.isDefault);

  const primaryGpu = (hardware?.gpus || []).reduce(
    (best, g) => (!best || g.dedicatedVramMb > best.dedicatedVramMb ? g : best),
    null
  );

  const hasRecoveryActivity =
    startupRecovery &&
    (startupRecovery.interruptedMeetings > 0 ||
      startupRecovery.recoveredChunks > 0 ||
      startupRecovery.adoptedOrphanChunks > 0 ||
      startupRecovery.corruptedChunks > 0 ||
      startupRecovery.missingChunkFiles > 0);

  const advisories = hardware?.advisories || [];
  const cudaAvailable = Boolean(
    transcriptionReadiness?.whisperCudaAvailable || intelligenceReadiness?.cudaServerAvailable
  );

  let hardwareProfileLabel = "Checking";
  let hardwareProfileTone = "neutral";
  if (hardware?.readinessLevel === "constrained") {
    hardwareProfileLabel = "Constrained RAM";
    hardwareProfileTone = "warning";
  } else if (hardware?.readinessLevel === "ready") {
    hardwareProfileLabel = "Normal";
    hardwareProfileTone = "success";
  } else if (hardware?.readinessLevel === "limited") {
    hardwareProfileLabel = "Limited";
    hardwareProfileTone = "warning";
  }

  let inferenceReadinessLabel = "Inspecting...";
  let inferenceReadinessTone = "neutral";
  if (transcriptionReadiness && intelligenceReadiness) {
    if (transcriptionReadiness.liveReady && intelligenceReadiness.ready) {
      inferenceReadinessLabel = "Live STT & Post-Meeting LLM Ready";
      inferenceReadinessTone = "success";
    } else if (transcriptionReadiness.liveReady) {
      inferenceReadinessLabel = "Live STT Ready · LLM Setup Needed";
      inferenceReadinessTone = "warning";
    } else if (intelligenceReadiness.ready) {
      inferenceReadinessLabel = "LLM Ready · Live STT Setup Needed";
      inferenceReadinessTone = "warning";
    } else {
      inferenceReadinessLabel = "Local Model Setup Needed";
      inferenceReadinessTone = "warning";
    }
  }

  const pendingJobs = overview?.database?.pendingJobCount ?? 0;

  return (
    <div className="page">
      <header className="page-header">
        <div>
          <h1 className="page-title">Dashboard</h1>
          <p className="page-subtitle">
            Local meeting overview, audio profile, and system readiness at a glance.
          </p>
        </div>
        <div className="page-actions">
          <button
            type="button"
            className="btn btn-secondary"
            onClick={onRefreshAll}
            disabled={refreshing}
          >
            <IconRefresh />
            <span>{refreshing ? "Refreshing..." : "Refresh Diagnostics"}</span>
          </button>
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => onNavigate("new-meeting")}
          >
            {recording?.active ? "Return to Live Capture" : "Start Meeting Assistant"}
          </button>
        </div>
      </header>

      {hasRecoveryActivity && (
        <div className="notice-box notice-warning">
          <div className="notice-header">
            <strong>Startup Crash Recovery Executed</strong>
          </div>
          <p className="notice-text">
            Recovered {startupRecovery.recoveredChunks} incomplete chunk(s), adopted{" "}
            {startupRecovery.adoptedOrphanChunks} orphan chunk(s), flagged{" "}
            {startupRecovery.interruptedMeetings} interrupted meeting(s) as recoverable,{" "}
            {startupRecovery.missingChunkFiles} missing file(s).
          </p>
        </div>
      )}

      {advisories.length > 0 && (
        <div className="notice-box notice-warning compact notice-row-between">
          <div>
            <strong>Hardware Notice:</strong>{" "}
            {advisories.length === 1
              ? advisories[0]
              : `${advisories.length} resource constraints active (system RAM / GPU VRAM headroom). Sequential quantized AI execution is active.`}
          </div>
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            onClick={() => onNavigate("readiness")}
          >
            View Details
          </button>
        </div>
      )}

      <section className="kpi-grid" aria-label="System Overview">
        <div className="card kpi-card">
          <div className="kpi-label">Meetings Recorded</div>
          <div className="kpi-value">{overview?.database?.meetingCount ?? 0}</div>
          <div className="kpi-meta">Stored locally on device</div>
        </div>

        <div className="card kpi-card">
          <div className="kpi-label">Active Audio Endpoints</div>
          <div className="kpi-value">
            {(devices?.outputDevices?.length ?? 0) + (devices?.inputDevices?.length ?? 0)}
          </div>
          <div className="kpi-meta">
            {devices?.outputDevices?.length ?? 0} output · {devices?.inputDevices?.length ?? 0} input
          </div>
        </div>

        <div className="card kpi-card">
          <div className="kpi-label">Available System RAM</div>
          <div className="kpi-value">{hardware ? formatMb(hardware.availableRamMb) : "—"}</div>
          <div className="kpi-meta">
            {hardware
              ? `${formatMb(hardware.totalRamMb)} total (${hardware.memoryLoadPercent}% used)`
              : "Inspecting memory"}
          </div>
        </div>

        <div className="card kpi-card">
          <div className="kpi-label">Database &amp; Storage</div>
          <div className="kpi-value">
            {overview?.storage ? formatBytes(overview.storage.dbSizeBytes) : "—"}
          </div>
          <div className="kpi-meta">
            {overview?.storage
              ? `${overview.storage.dbInitialized ? "Local store ready" : "Initializing"} · Drive ${overview.storage.storageDriveLabel}`
              : "Initializing"}
          </div>
        </div>
      </section>

      <section className="two-col-grid">
        <div className="card">
          <div className="card-header">
            <h2 className="card-title">Audio &amp; Language Profile</h2>
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              onClick={() => onNavigate("settings")}
            >
              Edit Settings
            </button>
          </div>
          <dl className="detail-list">
            <div className="detail-row">
              <dt>System Output (Track A)</dt>
              <dd>{defaultOut ? defaultOut.name : "No active output endpoint"}</dd>
            </div>
            <div className="detail-row">
              <dt>Microphone (Track B)</dt>
              <dd>{defaultIn ? defaultIn.name : "No active input endpoint"}</dd>
            </div>
            <div className="detail-row">
              <dt>Transcription Language Mode</dt>
              <dd>
                <StatusBadge tone="info">
                  {settings?.languageMode === "manual" ? "Manual Lock" : "Auto-Detect"}
                </StatusBadge>
              </dd>
            </div>
            <div className="detail-row">
              <dt>Preferred Languages</dt>
              <dd>
                <div className="tag-list">
                  {(settings?.preferredLanguages || []).map((code) => (
                    <StatusBadge key={code} tone="neutral">
                      {languageLabel(code)}
                    </StatusBadge>
                  ))}
                </div>
              </dd>
            </div>
            <div className="detail-row">
              <dt>Report Output Language</dt>
              <dd>{languageLabel(settings?.reportLanguage || "en")}</dd>
            </div>
          </dl>
        </div>

        <div className="card">
          <div className="card-header">
            <h2 className="card-title">System Readiness Summary</h2>
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              onClick={() => onNavigate("readiness")}
            >
              Open System Readiness
            </button>
          </div>
          <dl className="detail-list">
            <div className="detail-row">
              <dt>Hardware Profile</dt>
              <dd>
                <StatusBadge tone={hardwareProfileTone}>{hardwareProfileLabel}</StatusBadge>
              </dd>
            </div>
            <div className="detail-row">
              <dt>CPU Readiness</dt>
              <dd>{hardware ? `Ready (${hardware.logicalCores} threads)` : "Detecting..."}</dd>
            </div>
            <div className="detail-row">
              <dt>GPU Readiness</dt>
              <dd>
                {primaryGpu ? (
                  <StatusBadge tone={cudaAvailable ? "success" : "neutral"}>
                    {cudaAvailable ? "CUDA Available" : "CPU Fallback"}
                  </StatusBadge>
                ) : (
                  <StatusBadge tone="neutral">CPU Only</StatusBadge>
                )}
              </dd>
            </div>
            <div className="detail-row">
              <dt>Available RAM</dt>
              <dd>
                {hardware
                  ? `${formatMb(hardware.availableRamMb)} / ${formatMb(hardware.totalRamMb)} (${hardware.memoryLoadPercent}% used)`
                  : "Detecting..."}
              </dd>
            </div>
            <div className="detail-row">
              <dt>AI Inference Readiness</dt>
              <dd>
                <StatusBadge tone={inferenceReadinessTone}>{inferenceReadinessLabel}</StatusBadge>
              </dd>
            </div>
            <div className="detail-row">
              <dt>Project Milestone</dt>
              <dd>
                <StatusBadge tone="success">{PROJECT_MILESTONE.label}</StatusBadge>
              </dd>
            </div>
            <div className="detail-row">
              <dt>Pending AI Jobs</dt>
              <dd>
                <span>{pendingJobs}</span>
                {pendingJobs > 0 && (
                  <div className="subtext-note">DB queue (pending / processing / retry)</div>
                )}
              </dd>
            </div>
          </dl>
        </div>
      </section>

      <section className="card">
        <div className="card-header">
          <h2 className="card-title">Recent Meetings</h2>
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            onClick={() => onNavigate("history")}
          >
            Open History
          </button>
        </div>

        {meetings.length === 0 ? (
          <div className="empty-state">
            <p className="empty-title">No recorded meetings yet</p>
            <p className="empty-subtitle">
              Click Start Meeting Assistant to capture independent system audio and microphone tracks.
            </p>
          </div>
        ) : (
          <div className="table-wrap">
            <table className="data-table">
              <thead>
                <tr>
                  <th>Title</th>
                  <th>Platform</th>
                  <th>Status</th>
                  <th>Duration</th>
                  <th>Started</th>
                  <th></th>
                </tr>
              </thead>
              <tbody>
                {meetings.slice(0, 5).map((m) => (
                  <tr key={m.id}>
                    <td>{m.title}</td>
                    <td>{m.platformHint || "Manual"}</td>
                    <td>
                      <StatusBadge tone={m.status === "completed" ? "success" : "warning"}>
                        {m.status}
                      </StatusBadge>
                    </td>
                    <td>{formatDurationMs(m.durationMs)}</td>
                    <td>{new Date(m.startedAt).toLocaleString()}</td>
                    <td>
                      <button
                        type="button"
                        className="btn btn-ghost btn-sm"
                        onClick={() => onOpenMeetingInHistory(m.id)}
                      >
                        Inspect
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>
    </div>
  );
}
