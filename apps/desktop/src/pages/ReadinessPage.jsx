import { StatusBadge } from "../components/StatusBadge";
import { IconRefresh } from "../components/Icons";
import { formatBytes, formatMb } from "../utils/format";

export function ReadinessPage({
  hardware,
  devices,
  overview,
  transcriptionReadiness,
  intelligenceReadiness,
  transcriptionStatus,
  intelligenceStatus,
  onRefreshAll,
  refreshing,
}) {
  const uniqueWarnings = Array.from(new Set(hardware?.advisories || []));
  const ramPct = hardware ? Math.min(100, Math.max(0, hardware.memoryLoadPercent || 0)) : 0;
  const lowRam =
    hardware?.readinessLevel === "constrained" ||
    (typeof hardware?.availableRamMb === "number" && hardware.availableRamMb < 1500);

  const primaryGpu = (hardware?.gpus || []).reduce(
    (best, g) => (!best || g.dedicatedVramMb > best.dedicatedVramMb ? g : best),
    null
  );

  const whisperActiveState = transcriptionStatus?.state || "idle";
  const whisperBackendRuntime =
    whisperActiveState === "active" || whisperActiveState === "starting" || whisperActiveState === "draining"
      ? `${(transcriptionStatus?.executionBackend || "idle").toUpperCase()} (${whisperActiveState})`
      : `Idle (configured: ${(transcriptionReadiness?.activeWhisperBackend || "cpu").toUpperCase()})`;

  const llmActiveState = intelligenceStatus?.state || "idle";
  const llmBackendRuntime =
    llmActiveState !== "idle"
      ? `${(intelligenceStatus?.executionBackend || "idle").toUpperCase()} (${llmActiveState})`
      : `Idle · Sequential (configured: ${(intelligenceReadiness?.selectedBackend || "cpu").toUpperCase()})`;

  return (
    <div className="page">
      <header className="page-header">
        <div>
          <h1 className="page-title">System Readiness &amp; Diagnostics</h1>
          <p className="page-subtitle">
            Centralized Windows compute, WASAPI audio endpoints, SQLite diagnostics, and local AI runtimes.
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
            <span>{refreshing ? "Scanning..." : "Rescan Hardware & Devices"}</span>
          </button>
        </div>
      </header>

      <section className="two-col-grid">
        <div className="card">
          <div className="card-header">
            <h2 className="card-title">Compute &amp; Memory Profile</h2>
            <StatusBadge tone={hardware?.readinessLevel === "ready" ? "success" : "warning"}>
              {hardware?.readinessLevel === "ready" ? "Ready" : "Constrained RAM"}
            </StatusBadge>
          </div>

          {hardware ? (
            <dl className="detail-list">
              <div className="detail-row">
                <dt>Operating System</dt>
                <dd>
                  {hardware.osName} · {hardware.osVersion}
                </dd>
              </div>
              <div className="detail-row">
                <dt>CPU</dt>
                <dd>
                  {hardware.cpuName} ({hardware.logicalCores} logical cores)
                </dd>
              </div>
              <div className="detail-row">
                <dt>Physical RAM</dt>
                <dd style={{ minWidth: "220px" }}>
                  <div>
                    <strong>{formatMb(hardware.availableRamMb)}</strong> available ·{" "}
                    {formatMb(hardware.totalRamMb)} total ({ramPct}% used)
                  </div>
                  <div className="meter-track" style={{ marginTop: "6px" }} aria-label="Physical RAM utilization">
                    <div
                      className={`meter-fill ${lowRam ? "is-warning" : ""}`}
                      style={{ width: `${ramPct}%` }}
                    />
                  </div>
                  {lowRam && (
                    <div className="subtext-note warning-text" style={{ marginTop: "4px" }}>
                      Low free RAM — close heavy background apps before local AI runs.
                    </div>
                  )}
                </dd>
              </div>
              <div className="detail-row">
                <dt>GPU Adapters</dt>
                <dd>
                  <div className="stack-xs">
                    {hardware.gpus.length === 0 ? (
                      <span>None detected</span>
                    ) : (
                      hardware.gpus.map((gpu, idx) => (
                        <div key={idx}>
                          <strong>{gpu.name}</strong> ({gpu.vendor}) —{" "}
                          {formatMb(gpu.dedicatedVramMb)} dedicated VRAM
                        </div>
                      ))
                    )}
                  </div>
                </dd>
              </div>
              <div className="detail-row">
                <dt>Live NVIDIA VRAM Usage</dt>
                <dd>
                  {hardware.liveGpuUsage ? (
                    <span>
                      <strong>{hardware.liveGpuUsage.vramUsedMb} MB</strong> /{" "}
                      {hardware.liveGpuUsage.vramTotalMb} MB ({hardware.liveGpuUsage.gpuUtilPercent}% GPU util)
                    </span>
                  ) : (
                    <span className="muted-text">
                      {primaryGpu ? "No active NVIDIA telemetry" : "No dedicated GPU"}
                    </span>
                  )}
                </dd>
              </div>
              <div className="detail-row">
                <dt>CUDA Availability vs. Active Backend</dt>
                <dd>
                  <div className="stack-xs">
                    <span>
                      Whisper CUDA:{" "}
                      <strong>
                        {transcriptionReadiness?.whisperCudaAvailable ? "Available" : "Unavailable"}
                      </strong>{" "}
                      · LLM CUDA:{" "}
                      <strong>
                        {intelligenceReadiness?.cudaServerAvailable ? "Available" : "Unavailable"}
                      </strong>
                    </span>
                    <span className="subtext-note">
                      Live Whisper: {whisperBackendRuntime} · Post-Meeting LLM: {llmBackendRuntime}
                    </span>
                  </div>
                </dd>
              </div>
              <div className="detail-row">
                <dt>Fixed Drives</dt>
                <dd>
                  <div className="stack-xs">
                    {hardware.drives.map((d) => (
                      <div key={d.drive}>
                        <strong>{d.drive}</strong> — {d.freeGb} GB free / {d.totalGb} GB total
                      </div>
                    ))}
                  </div>
                </dd>
              </div>
            </dl>
          ) : (
            <p className="muted-text">Loading hardware metrics...</p>
          )}
        </div>

        <div className="card">
          <div className="card-header">
            <h2 className="card-title">Database &amp; Storage Diagnostics</h2>
            <StatusBadge tone={overview?.storage?.dbInitialized ? "success" : "warning"}>
              {overview?.storage?.dbInitialized ? "Active" : "Initializing"}
            </StatusBadge>
          </div>

          {overview ? (
            <dl className="detail-list">
              <div className="detail-row">
                <dt>Database Status</dt>
                <dd>{overview.storage.dbInitialized ? "Connected (Initialized)" : "Not Initialized"}</dd>
              </div>
              <div className="detail-row">
                <dt>Schema Version</dt>
                <dd>v{overview.database.schemaVersion}</dd>
              </div>
              <div className="detail-row">
                <dt>Journal Mode</dt>
                <dd>{overview.database.journalMode.toUpperCase()}</dd>
              </div>
              <div className="detail-row">
                <dt>Foreign Keys</dt>
                <dd>{overview.database.foreignKeysEnabled ? "Enabled (ON)" : "Disabled"}</dd>
              </div>
              <div className="detail-row">
                <dt>Busy Timeout</dt>
                <dd>{overview.database.busyTimeoutMs} ms</dd>
              </div>
              <div className="detail-row">
                <dt>Pending AI Jobs</dt>
                <dd>
                  {overview.database.pendingJobCount ?? 0}
                  <div className="subtext-note">SQLite status IN (pending, processing, retry)</div>
                </dd>
              </div>
              <div className="detail-row">
                <dt>Database Size</dt>
                <dd>{formatBytes(overview.storage.dbSizeBytes)}</dd>
              </div>
              <div className="detail-row">
                <dt>Actual Database Location</dt>
                <dd>
                  <div>Volume {overview.storage.storageDriveLabel}</div>
                  <div className="subtext-note">
                    Stored as <code>meetmind.db</code> under app data root (full path field not exposed by backend overview)
                  </div>
                </dd>
              </div>
            </dl>
          ) : (
            <p className="muted-text">Inspecting database...</p>
          )}
        </div>
      </section>

      <section className="card">
        <div className="card-header">
          <h2 className="card-title">Live Transcription Engine &amp; Models</h2>
          <StatusBadge tone={transcriptionReadiness?.liveReady ? "success" : "warning"}>
            {transcriptionReadiness?.liveReady ? "Ready Locally" : "Setup Needed"}
          </StatusBadge>
        </div>
        {transcriptionReadiness ? (
          <dl className="detail-list">
            <div className="detail-row">
              <dt>Whisper Executable</dt>
              <dd className="mono-path">
                {transcriptionReadiness.whisperServerAvailable
                  ? transcriptionReadiness.whisperServerPath
                  : "Not Found"}
              </dd>
            </div>
            <div className="detail-row">
              <dt>Whisper Backend Routing</dt>
              <dd>
                <strong>{(transcriptionReadiness.activeWhisperBackend || "cpu").toUpperCase()}</strong>
              </dd>
            </div>
            <div className="detail-row">
              <dt>CUDA Availability</dt>
              <dd>{transcriptionReadiness.whisperCudaAvailable ? "Available" : "Missing"}</dd>
            </div>
            <div className="detail-row">
              <dt>CPU Fallback Availability</dt>
              <dd>{transcriptionReadiness.whisperCpuAvailable ? "Available" : "Missing"}</dd>
            </div>
            <div className="detail-row">
              <dt>ONNX Runtime</dt>
              <dd className="mono-path">
                {transcriptionReadiness.onnxruntimeAvailable
                  ? transcriptionReadiness.onnxruntimePath
                  : "Not Found"}
              </dd>
            </div>
            <div className="detail-row">
              <dt>Silero VAD</dt>
              <dd className="mono-path">
                {transcriptionReadiness.sileroVadAvailable
                  ? transcriptionReadiness.sileroVadPath
                  : "Not Found"}
              </dd>
            </div>
            <div className="detail-row">
              <dt>Speaker Diarizer</dt>
              <dd className="mono-path">
                {transcriptionReadiness.speakerEmbeddingAvailable
                  ? transcriptionReadiness.speakerEmbeddingPath
                  : "Not Found"}
              </dd>
            </div>
            <div className="detail-row">
              <dt>Active Whisper Model</dt>
              <dd>
                {transcriptionReadiness.selectedLiveModel}{" "}
                <StatusBadge
                  tone={transcriptionReadiness.selectedLiveModelInstalled ? "success" : "warning"}
                >
                  {transcriptionReadiness.selectedLiveModelInstalled ? "Installed" : "Missing"}
                </StatusBadge>
              </dd>
            </div>
            {(transcriptionStatus?.activeVramMb != null || transcriptionStatus?.processRamMb != null) && (
              <div className="detail-row">
                <dt>Live Transcription Footprint</dt>
                <dd>
                  Active Backend:{" "}
                  <strong>{(transcriptionStatus.executionBackend || "idle").toUpperCase()}</strong>
                  {transcriptionStatus.activeVramMb != null
                    ? ` · VRAM: ${transcriptionStatus.activeVramMb} MB`
                    : ""}
                  {transcriptionStatus.processRamMb != null
                    ? ` · RAM: ${transcriptionStatus.processRamMb} MB`
                    : ""}
                </dd>
              </div>
            )}
          </dl>
        ) : (
          <p className="muted-text">Inspecting local transcription runtime...</p>
        )}
      </section>

      <section className="card">
        <div className="card-header">
          <h2 className="card-title">Post-Meeting Local LLM Runtime</h2>
          <StatusBadge tone={intelligenceReadiness?.ready ? "success" : "warning"}>
            {intelligenceReadiness?.ready ? "Ready Locally" : "Setup Needed"}
          </StatusBadge>
        </div>
        {intelligenceReadiness ? (
          <dl className="detail-list">
            <div className="detail-row">
              <dt>CPU Server</dt>
              <dd className="mono-path">
                {intelligenceReadiness.cpuServerAvailable
                  ? intelligenceReadiness.cpuServerPath
                  : "Not Found"}
              </dd>
            </div>
            <div className="detail-row">
              <dt>CUDA GPU Server</dt>
              <dd className="mono-path">
                {intelligenceReadiness.cudaServerAvailable
                  ? intelligenceReadiness.cudaServerPath
                  : "Not Found"}
              </dd>
            </div>
            <div className="detail-row">
              <dt>Vulkan Server</dt>
              <dd className="mono-path">
                {intelligenceReadiness.vulkanServerAvailable
                  ? `${intelligenceReadiness.vulkanServerPath} (disabled by default)`
                  : "Not Found"}
              </dd>
            </div>
            <div className="detail-row">
              <dt>Active LLM</dt>
              <dd>
                {intelligenceReadiness.selectedModel}{" "}
                <StatusBadge
                  tone={intelligenceReadiness.selectedModelInstalled ? "success" : "warning"}
                >
                  {intelligenceReadiness.selectedModelInstalled ? "Installed" : "Missing"}
                </StatusBadge>
              </dd>
            </div>
            <div className="detail-row">
              <dt>Active Backend</dt>
              <dd>{llmBackendRuntime}</dd>
            </div>
            {(intelligenceStatus?.activeVramMb != null || intelligenceStatus?.processRamMb != null) && (
              <div className="detail-row">
                <dt>Live LLM Footprint</dt>
                <dd>
                  Active Backend:{" "}
                  <strong>{(intelligenceStatus.executionBackend || "idle").toUpperCase()}</strong>
                  {intelligenceStatus.activeVramMb != null
                    ? ` · VRAM: ${intelligenceStatus.activeVramMb} MB`
                    : ""}
                  {intelligenceStatus.processRamMb != null
                    ? ` · RAM: ${intelligenceStatus.processRamMb} MB`
                    : ""}
                </dd>
              </div>
            )}
          </dl>
        ) : (
          <p className="muted-text">Inspecting local LLM runtime...</p>
        )}
      </section>

      <section className="card">
        <div className="card-header">
          <h2 className="card-title">Audio Device Diagnostics</h2>
          <StatusBadge tone="neutral">
            {(devices?.outputDevices?.length ?? 0) + (devices?.inputDevices?.length ?? 0)} total
          </StatusBadge>
        </div>

        <div className="form-stack">
          <div className="form-section">
            <div className="form-section-header">
              <h3 className="form-section-title">Audio Output Devices (WASAPI Loopback)</h3>
              <StatusBadge tone="neutral">
                {devices?.outputDevices?.length ?? 0} detected
              </StatusBadge>
            </div>
            <DeviceTable
              devices={devices?.outputDevices || []}
              emptyLabel="No active audio outputs found."
            />
          </div>

          <div className="form-section">
            <div className="form-section-header">
              <h3 className="form-section-title">Microphone Input Devices (WASAPI Capture)</h3>
              <StatusBadge tone="neutral">
                {devices?.inputDevices?.length ?? 0} detected
              </StatusBadge>
            </div>
            <DeviceTable
              devices={devices?.inputDevices || []}
              emptyLabel="No active microphones found."
            />
          </div>
        </div>
      </section>

      <section className="card">
        <div className="card-header">
          <h2 className="card-title">Hardware Warnings</h2>
          <StatusBadge tone={uniqueWarnings.length > 0 ? "warning" : "success"}>
            {uniqueWarnings.length > 0 ? `${uniqueWarnings.length} active` : "Clear"}
          </StatusBadge>
        </div>
        {uniqueWarnings.length === 0 ? (
          <p className="muted-text">No hardware resource warnings reported for this system.</p>
        ) : (
          <div className="advisory-stack" style={{ marginTop: 0 }}>
            {uniqueWarnings.map((msg, i) => (
              <div key={i} className="notice-box notice-warning compact">
                {msg}
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}

function DeviceTable({ devices, emptyLabel }) {
  if (devices.length === 0) {
    return <p className="muted-text">{emptyLabel}</p>;
  }
  return (
    <div className="table-wrap">
      <table className="data-table">
        <thead>
          <tr>
            <th>Device Name</th>
            <th>Default</th>
            <th>Mix Format</th>
            <th>Notes</th>
          </tr>
        </thead>
        <tbody>
          {devices.map((dev) => (
            <tr key={dev.id}>
              <td>{dev.name}</td>
              <td>
                {dev.isDefault ? (
                  <StatusBadge tone="success">Default</StatusBadge>
                ) : (
                  <StatusBadge tone="neutral">Available</StatusBadge>
                )}
              </td>
              <td>
                {dev.sampleRate
                  ? `${dev.sampleRate} Hz · ${dev.channels ?? "?"} ch · ${dev.bitsPerSample ?? "?"}-bit`
                  : "Format unavailable"}
              </td>
              <td>
                {dev.isBluetoothHfp ? (
                  <StatusBadge tone="warning">Bluetooth HFP</StatusBadge>
                ) : (
                  <span className="muted-text">Standard endpoint</span>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
