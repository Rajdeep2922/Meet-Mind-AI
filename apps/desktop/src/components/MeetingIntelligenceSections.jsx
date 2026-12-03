import { StatusBadge } from "./StatusBadge";
import { formatDurationMs } from "../utils/format";

function certaintyBadge(certainty) {
  if (certainty === "explicit") return <StatusBadge tone="success">Explicit</StatusBadge>;
  if (certainty === "inferred") return <StatusBadge tone="warning">Inferred</StatusBadge>;
  return <StatusBadge tone="neutral">Unknown</StatusBadge>;
}

function decisionClassBadge(cls) {
  if (cls === "confirmed") return <StatusBadge tone="success">Confirmed</StatusBadge>;
  if (cls === "proposed") return <StatusBadge tone="info">Proposed</StatusBadge>;
  return <StatusBadge tone="warning">Unresolved</StatusBadge>;
}

function commitmentBadge(type) {
  if (type === "explicit_commitment") return <StatusBadge tone="success">Explicit Commitment</StatusBadge>;
  if (type === "suggested_task") return <StatusBadge tone="info">Suggested Task</StatusBadge>;
  if (type === "possible_responsibility") return <StatusBadge tone="warning">Possible Ownership</StatusBadge>;
  return <StatusBadge tone="neutral">Unconfirmed</StatusBadge>;
}

function reviewFlagBadge(flagForReview) {
  if (!flagForReview) return null;
  return <StatusBadge tone="warning">⚠ Needs Review</StatusBadge>;
}

export function EvidencePills({ evidence, onJumpToSegment }) {
  if (!evidence || evidence.length === 0) {
    return <span className="muted-text" style={{ fontSize: "12px" }}>No linked segment evidence</span>;
  }

  return (
    <div className="evidence-list">
      {evidence.map((ev) => (
        <div key={ev.id} className="evidence-card">
          <div className="evidence-header">
            <button
              type="button"
              className="btn btn-secondary btn-sm"
              onClick={() => onJumpToSegment(ev.segmentId)}
            >
              Jump to {formatDurationMs(ev.startOffsetMs)}
              {ev.trackRole ? ` · ${ev.trackRole === "microphone" ? "Track B" : "Track A"}` : ""}
            </button>
          </div>
          <blockquote className="evidence-quote">“{ev.quote}”</blockquote>
        </div>
      ))}
    </div>
  );
}

export function IntelligenceOverviewSection({
  detail,
  bundle,
  settings,
  readiness,
  liveStatus,
  selectedReportId,
  reportLang,
  onChangeReportLang,
  onSelectVersion,
  onGenerate,
  onCancel,
  onNavigateSettings,
}) {
  const report = bundle?.activeReport;
  const isRunning =
    liveStatus?.active && liveStatus?.meetingId === detail?.meeting?.id;
  const flaggedCount =
    (bundle?.decisions || []).filter((d) => d.flagForReview).length +
    (bundle?.actionItems || []).filter((a) => a.flagForReview).length +
    (bundle?.blockers || []).filter((b) => b.flagForReview).length;

  return (
    <div className="form-stack">
      {readiness && !readiness.ready && (
        <div className="notice-box notice-warning">
          <div className="notice-header">
            <strong>Local Post-Meeting LLM Not Ready</strong>
          </div>
          <p className="notice-text">
            {readiness.guidance}{" "}
            {onNavigateSettings && (
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                onClick={() => onNavigateSettings("settings")}
              >
                Open Model Setup
              </button>
            )}
          </p>
        </div>
      )}

      {isRunning && (
        <div className="notice-box notice-info">
          <div className="notice-header" style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: "8px", flexWrap: "wrap" }}>
            <span>
              <strong>Local Analysis Running:</strong> {liveStatus.state} — {liveStatus.progressMessage}
              {liveStatus.executionBackend ? ` [${liveStatus.executionBackend.toUpperCase()}]` : ""}
              {liveStatus.activeVramMb != null ? ` · VRAM ${liveStatus.activeVramMb} MB` : ""}
              {liveStatus.processRamMb != null ? ` · RAM ${liveStatus.processRamMb} MB` : ""}
            </span>
            <button type="button" className="btn btn-danger btn-sm" onClick={onCancel}>
              Cancel Analysis
            </button>
          </div>
        </div>
      )}

      {!isRunning && report?.status === "failed" && (
        <div className="notice-box notice-error">
          <strong>Previous Analysis v{report.versionNo} Failed:</strong>{" "}
          {report.errorMessage || "Unknown error"}
        </div>
      )}

      {report?.gapLimitations?.length > 0 && (
        <div className="notice-box notice-warning">
          <strong>Recorded Audio Gap Limitations:</strong>
          <ul className="compact-list">
            {report.gapLimitations.map((g, i) => (
              <li key={i}>{g}</li>
            ))}
          </ul>
        </div>
      )}

      {flaggedCount > 0 && (
        <div className="notice-box notice-warning">
          <strong>⚠ {flaggedCount} Extracted Item(s) Flagged for Verification:</strong>{" "}
          Deterministic checks detected potential date/weekday mismatches, unverified owners, missing numbers, or contradictory claims. Review items marked <em>Needs Review</em> against the linked transcript quotes.
        </div>
      )}

      <div className="card-subtle" style={{ padding: "12px", border: "1px solid var(--border-subtle)", borderRadius: "var(--radius-sm)" }}>
        <div className="row-actions" style={{ flexWrap: "wrap", justifyContent: "space-between", alignItems: "center", gap: "10px" }}>
          <div className="row-actions" style={{ alignItems: "center", gap: "8px", flexWrap: "wrap" }}>
            <label className="muted-text" htmlFor="intel-report-lang" style={{ fontSize: "12.5px" }}>
              Report Language:
            </label>
            <select
              id="intel-report-lang"
              className="input"
              style={{ width: "auto" }}
              value={reportLang}
              onChange={(e) => onChangeReportLang(e.target.value)}
            >
              <option value="en">English (en)</option>
              <option value="hi">Hindi (hi)</option>
              <option value="bn">Bengali (bn)</option>
            </select>

            {bundle?.versions?.length > 0 && (
              <>
                <label className="muted-text" htmlFor="intel-version-select" style={{ fontSize: "12.5px" }}>
                  Version:
                </label>
                <select
                  id="intel-version-select"
                  className="input"
                  style={{ width: "auto" }}
                  value={selectedReportId || report?.id || ""}
                  onChange={(e) => onSelectVersion(e.target.value)}
                >
                  {bundle.versions.map((v) => (
                    <option key={v.id} value={v.id}>
                      v{v.versionNo} · {v.status} ({v.modelId})
                    </option>
                  ))}
                </select>
              </>
            )}
          </div>

          <div className="row-actions">
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={
                isRunning ||
                !readiness?.ready ||
                (detail?.segments || []).length === 0 ||
                detail?.meeting?.status === "recording"
              }
              onClick={onGenerate}
            >
              {report
                ? report.status === "failed"
                  ? "Retry Failed Analysis"
                  : "Regenerate Report (New Version)"
                : "Generate Local Intelligence Report"}
            </button>
          </div>
        </div>
      </div>

      <dl className="detail-list">
        <div className="detail-row">
          <dt>Meeting Status / Duration</dt>
          <dd>
            {detail.meeting.status} · {formatDurationMs(detail.meeting.durationMs)}
          </dd>
        </div>
        <div className="detail-row">
          <dt>Transcript Coverage</dt>
          <dd>
            {(detail.segments || []).length} segment(s) · {(detail.audioGaps || []).length} logged gap(s)
          </dd>
        </div>
        <div className="detail-row">
          <dt>Active LLM Model / Backend</dt>
          <dd>
            {report
              ? `${report.modelId} (${report.backend}) · v${report.versionNo} · ${report.status}`
              : `${settings?.llmModel || "qwen2.5-1.5b-instruct-q4_k_m"} (${settings?.llmBackend || "cpu"}) · Not yet analyzed`}
          </dd>
        </div>
        {report?.inferenceMs && (
          <div className="detail-row">
            <dt>Analysis Latency / Context Chunks</dt>
            <dd>
              {(report.inferenceMs / 1000).toFixed(2)} s · {report.chunkCount} chunk(s) ·{" "}
              {report.tokensGenerated || 0} tokens
            </dd>
          </div>
        )}
        {report?.rawValidationNotes && (
          <div className="detail-row">
            <dt>Evidence Grounding Guardrails</dt>
            <dd>{report.rawValidationNotes}</dd>
          </div>
        )}
      </dl>
    </div>
  );
}

export function IntelligenceSummarySection({ bundle }) {
  const report = bundle?.activeReport;
  if (!report || report.status !== "completed") {
    return (
      <p className="muted-text">
        No completed summary for the selected version yet. Generate a report in the Overview tab.
      </p>
    );
  }

  return (
    <div className="form-stack">
      <div className="card-subtle" style={{ padding: "12px", borderRadius: "var(--radius-sm)", border: "1px solid var(--border-subtle)" }}>
        <h4 style={{ margin: "0 0 6px" }}>Executive Summary ({report.reportLanguage?.toUpperCase()})</h4>
        <p style={{ margin: 0, lineHeight: 1.6 }}>{report.executiveSummary}</p>
      </div>

      <div className="two-col-grid">
        <BulletCard title="Main Discussion Topics" items={report.topics} emptyText="None extracted." />
        <BulletCard title="Key Outcomes" items={report.outcomes} emptyText="No explicit outcomes recorded." />
        <BulletCard title="Important Points" items={report.importantPoints} emptyText="None recorded." />
        <BulletCard title="Unresolved Questions" items={report.unresolvedQuestions} emptyText="None raised." />
      </div>
    </div>
  );
}

function BulletCard({ title, items, emptyText }) {
  return (
    <div className="card-subtle" style={{ padding: "12px", borderRadius: "var(--radius-sm)", border: "1px solid var(--border-subtle)" }}>
      <h4 style={{ margin: "0 0 8px", fontSize: "13.5px" }}>{title}</h4>
      {!items || items.length === 0 ? (
        <p className="muted-text" style={{ margin: 0, fontSize: "13px" }}>{emptyText}</p>
      ) : (
        <ul className="compact-list">
          {items.map((it, idx) => (
            <li key={idx}>{it}</li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function DecisionsSection({ decisions, onJumpToSegment }) {
  if (!decisions || decisions.length === 0) {
    return <p className="muted-text">No grounded decisions or proposals extracted for this report.</p>;
  }
  return (
    <div className="form-stack">
      {decisions.map((d) => (
        <div key={d.id} className={`intel-item-card${d.flagForReview ? " needs-review" : ""}`}>
          <div className="intel-item-header">
            <strong>{d.title}</strong>
            <div className="row-actions">
              {reviewFlagBadge(d.flagForReview)}
              {decisionClassBadge(d.classification)}
              {certaintyBadge(d.certainty)}
            </div>
          </div>
          <p className="intel-item-desc">{d.description}</p>
          <EvidencePills evidence={d.evidence} onJumpToSegment={onJumpToSegment} />
        </div>
      ))}
    </div>
  );
}

export function ActionItemsSection({ actionItems, onJumpToSegment }) {
  if (!actionItems || actionItems.length === 0) {
    return <p className="muted-text">No grounded action items extracted for this report.</p>;
  }
  return (
    <div className="form-stack">
      {actionItems.map((a) => (
        <div key={a.id} className={`intel-item-card${a.flagForReview ? " needs-review" : ""}`}>
          <div className="intel-item-header">
            <strong>{a.description}</strong>
            <div className="row-actions">
              {reviewFlagBadge(a.flagForReview)}
              {commitmentBadge(a.commitmentType)}
              {certaintyBadge(a.certainty)}
            </div>
          </div>
          <div className="intel-meta-row">
            <span>
              <strong>Owner:</strong>{" "}
              {a.assignedOwner ? (
                <>
                  {a.assignedOwner}
                  {!a.isOwnerConfirmed && <span className="muted-text"> (unconfirmed in segment)</span>}
                </>
              ) : (
                <span className="muted-text">Unassigned (unclear)</span>
              )}
            </span>
            <span>
              <strong>Deadline:</strong>{" "}
              {a.dueAt ? (
                <>
                  {a.dueAt}
                  {!a.isDueConfirmed && <span className="muted-text"> (unconfirmed in segment)</span>}
                </>
              ) : (
                <span className="muted-text">Unspecified</span>
              )}
            </span>
            {a.priority && (
              <span>
                <strong>Priority:</strong> {a.priority}
              </span>
            )}
          </div>
          <EvidencePills evidence={a.evidence} onJumpToSegment={onJumpToSegment} />
        </div>
      ))}
    </div>
  );
}

export function BlockersSection({ blockers, onJumpToSegment }) {
  if (!blockers || blockers.length === 0) {
    return <p className="muted-text">No blockers or risks with transcript evidence detected.</p>;
  }
  return (
    <div className="form-stack">
      {blockers.map((b) => (
        <div key={b.id} className={`intel-item-card${b.flagForReview ? " needs-review" : ""}`}>
          <div className="intel-item-header">
            <strong>{b.title}</strong>
            <div className="row-actions">
              {reviewFlagBadge(b.flagForReview)}
              <StatusBadge tone={b.severity === "high" ? "error" : "warning"}>
                {b.category} · {b.severity}
              </StatusBadge>
              {certaintyBadge(b.certainty)}
            </div>
          </div>
          <p className="intel-item-desc">{b.description}</p>
          <EvidencePills evidence={b.evidence} onJumpToSegment={onJumpToSegment} />
        </div>
      ))}
    </div>
  );
}

export function FollowupQuestionsSection({ questions, onJumpToSegment }) {
  if (!questions || questions.length === 0) {
    return <p className="muted-text">No grounded follow-up questions raised in this report.</p>;
  }
  return (
    <div className="form-stack">
      {questions.map((q) => (
        <div key={q.id} className="intel-item-card">
          <div className="intel-item-header">
            <strong>{q.question}</strong>
            <div className="row-actions">
              <StatusBadge tone="info">{q.priority}</StatusBadge>
              {certaintyBadge(q.certainty)}
            </div>
          </div>
          {q.contextNote && <p className="intel-item-desc">{q.contextNote}</p>}
          <EvidencePills evidence={q.evidence} onJumpToSegment={onJumpToSegment} />
        </div>
      ))}
    </div>
  );
}
