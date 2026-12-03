/**
 * Repository-aligned project milestone summary synchronized with
 * `docs/development-roadmap.md` and `DEVELOPMENT_STATUS.md`.
 *
 * Kept separate from application software SemVer (`overview.version`) and
 * centralized here so milestone labels are not duplicated across UI views.
 * (Backend `get_app_overview().milestone` currently returns an older static
 * string and is not modified in UI-only tasks.)
 */
export const PROJECT_MILESTONE = {
  code: "Milestone 5",
  label: "Milestone 5 — Completed (Google Meet AI Attendee)",
  summary: "11/11 acceptance criteria passed · Next planned: Milestone 6",
};
