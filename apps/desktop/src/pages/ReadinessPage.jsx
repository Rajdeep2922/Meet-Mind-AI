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
  return (
    <div className="page">
      <header className="page-header">
        <div>
          <h1 className="page-title">System Readiness & Hardware</h1>
          <p className="page-subtitle">
            Live Windows hardware profiling and read-only WASAPI endpoint enumeration.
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
            <h2 className="card-title">Compute & Memory Profile</h2>
            <StatusBadge
              tone={hardware?.readinessLevel === "ready" ? "success" : "warning"}
            >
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
                <dd>
                  {formatMb(hardware.availableRamMb)} free / {formatMb(hardware.totalRamMb)} total (
                  {hardware.memoryLoadPercent}% load)
                </dd>
              </div>
              <div className="detail-row">
                <dt>GPU Adapters (DXGI)</dt>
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
                    {hardware.liveGpuUsage && (
                      <div className="muted-text" style={{ fontSize: "12.5px" }}>
                        Live NVIDIA VRAM: <strong>{hardware.liveGpuUsage.vramUsedMb} MB</strong> /{" "}
                        {hardware.liveGpuUsage.vramTotalMb} MB ({hardware.liveGpuUsage.gpuUtilPercent}% GPU util)
                      </div>
                    )}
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
            <h2 className="card-title">SQLite & Storage Diagnostics</h2>
            <StatusBadge tone="success">Active</StatusBadge>
          </div>

          {overview ? (
            <dl className="detail-list">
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
                <dt>Database Size</dt>
                <dd>{formatBytes(overview.storage.dbSizeBytes)}</dd>
              </div>
              <div className="detail-row">
                <dt>Data Volume</dt>
                <dd>{overview.storage.storageDriveLabel}</dd>
              </div>
            </dl>
          ) : (
            <p className="muted-text">Inspecting database...</p>
          )}

          {hardware?.advisories?.length > 0 && (
            <div className="advisory-stack">
              {hardware.advisories.map((msg, i) => (
                <div key={i} className="notice-box notice-warning compact">
                  {msg}
                </div>
              ))}
            </div>
          )}
        </div>
      </section>

      <section className="card">
        <div className="card-header">
          <h2 className="card-title">Live Transcription Engine & Local Models</h2>
          <StatusBadge tone={transcriptionReadiness?.liveReady ? "success" : "warning"}>
            {transcriptionReadiness?.liveReady ? "Ready Locally" : "Setup Needed"}
          </StatusBadge>
        </div>
        {transcriptionReadiness ? (
          <dl className="detail-list">
            <div className="detail-row">
              <dt>Whisper Sidecar (whisper-server.exe)</dt>
              <dd>{transcriptionReadiness.whisperServerAvailable ? transcriptionReadiness.whisperServerPath : "Not Found"}</dd>
            </div>
            <div className="detail-row">
              <dt>Whisper Backend Routing</dt>
              <dd>
                <strong>{(transcriptionReadiness.activeWhisperBackend || "cpu").toUpperCase()}</strong> · CUDA:{" "}
                {transcriptionReadiness.whisperCudaAvailable ? "Available" : "Missing"} · CPU Fallback:{" "}
                {transcriptionReadiness.whisperCpuAvailable ? "Available" : "Missing"}
              </dd>
            </div>
            <div className="detail-row">
              <dt>ONNX Runtime (onnxruntime.dll)</dt>
              <dd>{transcriptionReadiness.onnxruntimeAvailable ? transcriptionReadiness.onnxruntimePath : "Not Found"}</dd>
            </div>
            <div className="detail-row">
              <dt>Silero VAD (silero_vad.onnx)</dt>
              <dd>{transcriptionReadiness.sileroVadAvailable ? transcriptionReadiness.sileroVadPath : "Not Found"}</dd>
            </div>
            <div className="detail-row">
              <dt>Speaker Diarizer (3D-Speaker CAM++ ONNX)</dt>
              <dd>{transcriptionReadiness.speakerEmbeddingAvailable ? transcriptionReadiness.speakerEmbeddingPath : "Not Found"}</dd>
            </div>
            <div className="detail-row">
              <dt>Active Live Whisper Model</dt>
              <dd>
                {transcriptionReadiness.selectedLiveModel}{" "}
                <StatusBadge tone={transcriptionReadiness.selectedLiveModelInstalled ? "success" : "warning"}>
                  {transcriptionReadiness.selectedLiveModelInstalled ? "Installed" : "Missing"}
                </StatusBadge>
              </dd>
            </div>
            {(transcriptionStatus?.activeVramMb != null || transcriptionStatus?.processRamMb != null) && (
              <div className="detail-row">
                <dt>Live Transcription Resource Footprint</dt>
                <dd>
                  Backend: <strong>{(transcriptionStatus.executionBackend || "idle").toUpperCase()}</strong>
                  {transcriptionStatus.activeVramMb != null ? ` · VRAM: ${transcriptionStatus.activeVramMb} MB` : ""}
                  {transcriptionStatus.processRamMb != null ? ` · RAM: ${transcriptionStatus.processRamMb} MB` : ""}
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
          <h2 className="card-title">Post-Meeting Local LLM Runtime (llama.cpp)</h2>
          <StatusBadge tone={intelligenceReadiness?.ready ? "success" : "warning"}>
            {intelligenceReadiness?.ready ? "Ready Locally" : "Setup Needed"}
          </StatusBadge>
        </div>
        {intelligenceReadiness ? (
          <dl className="detail-list">
            <div className="detail-row">
              <dt>CPU Server (llama-server.exe)</dt>
              <dd>{intelligenceReadiness.cpuServerAvailable ? intelligenceReadiness.cpuServerPath : "Not Found"}</dd>
            </div>
            <div className="detail-row">
              <dt>CUDA GPU Server (Optional GTX 1650)</dt>
              <dd>{intelligenceReadiness.cudaServerAvailable ? intelligenceReadiness.cudaServerPath : "Not Found"}</dd>
            </div>
            <div className="detail-row">
              <dt>Vulkan GPU Server (Disabled by Default)</dt>
              <dd>{intelligenceReadiness.vulkanServerAvailable ? intelligenceReadiness.vulkanServerPath : "Not Found"}</dd>
            </div>
            <div className="detail-row">
              <dt>Active LLM / Backend</dt>
              <dd>
                {intelligenceReadiness.selectedModel} ({intelligenceReadiness.selectedBackend}){" "}
                <StatusBadge tone={intelligenceReadiness.selectedModelInstalled ? "success" : "warning"}>
                  {intelligenceReadiness.selectedModelInstalled ? "Installed" : "Missing"}
                </StatusBadge>
              </dd>
            </div>
            {(intelligenceStatus?.activeVramMb != null || intelligenceStatus?.processRamMb != null) && (
              <div className="detail-row">
                <dt>Live LLM Resource Footprint</dt>
                <dd>
                  Backend: <strong>{(intelligenceStatus.executionBackend || "idle").toUpperCase()}</strong>
                  {intelligenceStatus.activeVramMb != null ? ` · VRAM: ${intelligenceStatus.activeVramMb} MB` : ""}
                  {intelligenceStatus.processRamMb != null ? ` · RAM: ${intelligenceStatus.processRamMb} MB` : ""}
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
          <h2 className="card-title">Audio Output Devices (Loopback Candidates)</h2>
          <StatusBadge tone="neutral">
            {devices?.outputDevices?.length ?? 0} detected
          </StatusBadge>
        </div>
        <DeviceTable devices={devices?.outputDevices || []} emptyLabel="No active audio outputs found." />
      </section>

      <section className="card">
        <div className="card-header">
          <h2 className="card-title">Audio Input Devices (Microphones)</h2>
          <StatusBadge tone="neutral">
            {devices?.inputDevices?.length ?? 0} detected
          </StatusBadge>
        </div>
        <DeviceTable devices={devices?.inputDevices || []} emptyLabel="No active microphones found." />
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
