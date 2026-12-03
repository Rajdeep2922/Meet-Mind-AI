import {
  BrandMark,
  IconBot,
  IconCpu,
  IconDashboard,
  IconHistory,
  IconMic,
  IconSettings,
} from "./Icons";
import { StatusBadge } from "./StatusBadge";
import { formatDurationMs } from "../utils/format";

const NAV_ITEMS = [
  { id: "dashboard", label: "Dashboard", shortcut: "Alt+1", Icon: IconDashboard },
  { id: "attendee", label: "Meet AI Attendee", shortcut: "Alt+2", Icon: IconBot },
  { id: "new-meeting", label: "Meeting Capture", shortcut: "Alt+3", Icon: IconMic },
  { id: "history", label: "Meeting History", shortcut: "Alt+4", Icon: IconHistory },
  { id: "readiness", label: "System Readiness", shortcut: "Alt+5", Icon: IconCpu },
  { id: "settings", label: "Settings", shortcut: "Alt+6", Icon: IconSettings },
];

export function Sidebar({ activePage, onNavigate, overview, hardware, recording, attendee }) {
  const readinessTone =
    hardware?.readinessLevel === "ready"
      ? "success"
      : hardware?.readinessLevel === "constrained"
        ? "warning"
        : "neutral";

  return (
    <aside className="sidebar" aria-label="Primary Navigation">
      <div className="sidebar-brand">
        <BrandMark />
        <div>
          <div className="brand-title">MeetMind AI</div>
          <div className="brand-subtitle">
            Local Desktop {overview?.version ? `v${overview.version}` : ""}
          </div>
        </div>
      </div>

      {recording?.active && (
        <button
          type="button"
          className={`rec-sidebar-pill ${recording.status === "paused" ? "is-paused" : "is-live"}`}
          onClick={() => onNavigate("new-meeting")}
        >
          <span className="rec-dot" />
          <span>
            {recording.status === "paused" ? "PAUSED" : "REC"} ·{" "}
            {formatDurationMs(recording.elapsedMs)}
          </span>
        </button>
      )}

      {attendee?.active && (
        <button
          type="button"
          className="rec-sidebar-pill is-live"
          onClick={() => onNavigate("attendee")}
        >
          <span className="rec-dot" />
          <span>
            MEET · {attendee.callState} · {formatDurationMs(attendee.elapsedMs)}
          </span>
        </button>
      )}

      <nav className="sidebar-nav">
        {NAV_ITEMS.map(({ id, label, shortcut, Icon }) => {
          const active = activePage === id;
          return (
            <button
              key={id}
              type="button"
              className={`nav-item ${active ? "is-active" : ""}`}
              onClick={() => onNavigate(id)}
              aria-current={active ? "page" : undefined}
            >
              <span className="nav-item-left">
                <Icon />
                <span>{label}</span>
              </span>
              <span className="nav-shortcut">{shortcut}</span>
            </button>
          );
        })}
      </nav>

      <div className="sidebar-footer">
        <div className="sidebar-meta-row">
          <span className="meta-label">Database</span>
          <StatusBadge tone={overview?.database ? "success" : "neutral"}>
            {overview?.database
              ? `SQLite ${overview.database.journalMode.toUpperCase()} · v${overview.database.schemaVersion}`
              : "Checking"}
          </StatusBadge>
        </div>
        <div className="sidebar-meta-row">
          <span className="meta-label">Hardware</span>
          <StatusBadge tone={readinessTone}>
            {hardware?.readinessLevel === "ready"
              ? "Ready"
              : hardware?.readinessLevel === "constrained"
                ? "Constrained RAM"
                : "Checking"}
          </StatusBadge>
        </div>
        <div className="sidebar-foot-note">100% local · Zero cloud uploads</div>
      </div>
    </aside>
  );
}
