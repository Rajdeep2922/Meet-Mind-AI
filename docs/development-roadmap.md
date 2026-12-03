# MeetMind AI — Development Roadmap

This roadmap enforces strict milestone gating: no milestone is marked complete until its implementation builds cleanly, passes automated/manual verification on the target Windows machine, and updates `DEVELOPMENT_STATUS.md`.

---

## Milestone 0 — Environment & Architecture Validation *(Current)*
**Objectives**:
- Inspect workspace, OS, RAM, CPU, GPU/VRAM, storage, audio endpoints, and build toolchains.
- Identify technical blockers (missing Rust toolchain, missing CMake/libclang/CUDA Toolkit, 7.37 GiB usable RAM constraint, GPLv3 FFmpeg licensing boundary).
- Finalize system architecture, SQLite schema, privacy specification, and milestone plan.

**Exit Criteria**:
- [x] `docs/architecture.md`, `docs/data-model.md`, `docs/privacy.md`, `docs/development-roadmap.md`, and `DEVELOPMENT_STATUS.md` created.
- [ ] User approves architecture and installs prerequisite Rust toolchain (`rustup`).

---

## Milestone 1 — Desktop Foundation
**Scope**:
- Initialize `apps/desktop` with Tauri 2 + React + Vite (strictly `.js` / `.jsx`).
- Structure Rust backend modules (`commands`, `database`, `devices`, `hardware`, `storage`, `session`).
- Implement SQLite database connection (WAL mode, FK enforcement) and deterministic migration runner.
- Implement Windows hardware profiler (RAM, CPU cores, GPU/VRAM via DXGI/WMI, disk space) and audio endpoint discovery (`IMMDeviceEnumerator`).
- Build clean multi-view navigation shell (Dashboard, New Meeting, History, Settings: Audio/AI/Privacy) with genuine device/hardware inspection data.

**Verification**:
- `cargo test` passes migration, settings, and hardware/device discovery tests.
- `npm run build` and `cargo tauri dev` launch cleanly on Windows 10.

---

## Milestone 2 — Dual Audio Recording *(Critical Gate)*
**Scope**:
- Native Windows WASAPI capture engine (`windows` crate):
  - Track A: WASAPI Loopback (`eRender`) with QPC-aligned silence handling.
  - Track B: Microphone (`eCapture`) event-driven capture.
  - Shared `QueryPerformanceCounter` session timeline.
  - `IMMNotificationClient` device disconnect & default-device-change handling.
- Bounded ring buffers feeding crash-safe disk writers (raw/WAV segments with periodic header flush).
- Start / Pause / Resume / Stop lifecycle, recording timer, live VU meters, active recording indicator, and device error banners.
- Startup crash recovery for interrupted sessions.

**Verification**:
- Automated unit/integration tests for QPC timeline alignment, ring buffer overflow behavior, WAV finalization, and crash recovery.
- Hardware tests on Nitro AN515-44: Mic-only, Loopback-only, Dual-stream simultaneous (short, 30-min, and 60-min stability runs), mid-recording USB/Bluetooth disconnect recovery, and forced-kill restart recovery.

---

## Milestone 3 — Live Transcription Pipeline
**Scope**:
- Pure-Rust 16 kHz mono resampling (`rubato`) for AI chunk preparation.
- Silero VAD v5 integration to discard silence and short non-speech bursts before STT/language ID.
- Managed multilingual `whisper.cpp` sidecar lifecycle (evaluating `ggml-tiny-q5_1` and `ggml-base-q5_1`; never defaulting to `.en` models) with health checks and crash auto-recovery.
- Language-aware pipeline: auto-detection with speech-context accumulation and anti-flapping hysteresis, manual language mode, preferred language hints, `NULL`/unknown fallback for low-confidence segments, and strict `translate = false` (preserve original spoken language).
- Durable SQLite job queue (`pending -> processing -> completed/retry/failed`) decoupled from audio capture.
- Real-time transcript streaming to the Live Meeting Workspace with provisional speaker labels (`You (Mic)` vs `Remote Audio`) and unobtrusive detected-language indicators (no settings clutter).

**Verification**:
- Audio capture remains uninterrupted when Whisper sidecar is forcibly killed mid-meeting, and when running concurrently with Google Meet / Zoom.
- Benchmark `ggml-tiny-q5_1` vs `ggml-base-q5_1` on Ryzen 5 4600H + 8 GB RAM across: English, Hindi, Bengali, mixed-language (code-switching), language detection reliability, CPU %, RAM RSS (<600 MB target), and latency.
- Multilingual fixture tests (EN-only, HI-only, BN-only, EN-HI, EN-BN, multi-speaker different languages, short ambiguous speech, noisy audio, overlapping speech) — never mark a language as verified until tested with actual audio.

---

## Milestone 4 — Post-Meeting AI & Evidence Engine
**Scope**:
- Sequential post-meeting orchestrator (unloads live STT before running final passes):
  1. Final multilingual `whisper.cpp` transcription pass (evaluating `ggml-small-q5_1` runtime memory & speed on 8 GB RAM before making default), storing `detected_language` and `language_confidence` per segment.
  2. Track-aware + ONNX speaker embedding diarization (`Speaker 1`, `Speaker 2`, ...) with echo-bleed flagging.
  3. Timeline alignment merging Track A and Track B segments while preserving original spoken text and language transitions.
  4. Managed multilingual `llama.cpp` sidecar inference (evaluating `Qwen2.5-3B-Instruct Q4_K_M` primary and `Qwen2.5-1.5B-Instruct Q4_K_M` fallback) with strict JSON schema extraction and user-selected `report_language`.
- Generate structured summary, decisions, action items (state machine: `detected` / `awaiting_confirmation`), blockers, and unresolved questions.
- Every extracted item linked in `evidence` table to exact `segment_id` + quote (in original spoken language) + timestamp; clickable evidence jump in UI.
- Per-segment manual language correction UI and report output language selector.
- Offline full-text search (`FTS5` `unicode61`) across meeting history in EN/HI/BN scripts.

**Verification**:
- Schema validation tests ensuring null owners/deadlines when unstated (no hallucinated defaults) and verifying cross-lingual evidence quotes match source segments verbatim.
- Separate LLM benchmark across English, Hindi, Bengali, and mixed-language transcripts for summary quality, decision/action/owner/deadline extraction, evidence accuracy, and JSON reliability.
- End-to-end post-meeting memory & latency benchmark on 8 GB RAM / 4 GB GTX 1650 (VRAM & pagefile monitoring).

---

## Milestone 5 — Google Meet AI Attendee & Existing-Profile Chrome Integration *(Next Milestone)*
**Product Shift & Architecture**:
- MeetMind opens Google Meet directly inside the user's **existing logged-in Chrome profile** (`chrome.exe --profile-directory=...`) rather than a separate isolated browser window, paired with a **pure-Rust** backend and a lightweight unpacked **MV3 Chrome Extension (`extensions/meetmind-chrome`)** scoped strictly to `https://meet.google.com/*` (zero Node.js runtime).
- Does **not** depend on Google's deprecated Meet Media API (announced Oct 28, 2026; shutdown Jan 15, 2027) or external virtual audio drivers; user chooses their logged-in Chrome profile (`Default`, `Profile 3`, etc.) in MeetMind (no Gmail passwords ever stored in MeetMind).
- Because Chrome 136+ disables CDP on the default `User Data` directory and Windows 10 Build `19045` lacks WASAPI Process Loopback (`Build 20348+`), the extension taps isolated remote WebRTC audio inside the armed Meet tab (`"world": "MAIN"`) and streams `16 kHz` PCM over a Chrome-extension-only `127.0.0.1` WebSocket straight into Rust's existing `AtomicChunkWriter` → `Silero VAD` → `whisper-server.exe` → `SQLite` pipeline.

**Phase 1 — Five Foundational Proofs (Required Before Full UI Expansion)**:
1. Open the pasted Meet link in the user's selected existing logged-in Chrome profile (retaining login without a separate Chrome window).
2. Enforce camera OFF + microphone MUTED by default on prejoin when armed by MeetMind and click Join / Ask to join.
3. Accurately detect admission & call states: `waiting_for_admission`, `joined`, `rejected` / `denied`, and `disconnected` / `ended` without bypassing host admission controls.
4. Capture isolated remote meeting audio with zero unrelated desktop audio bleed and zero acoustic feedback.
5. Stream captured audio into MeetMind's existing `Silero VAD` + `whisper-server.exe` + `SQLite` pipeline to emit live transcript segments.

**Phase 2 — Live AI Attendee Workspace & Minutes**:
- Connect live minutes, rolling action-item/blocker extraction, active speaker participant cues from Meet DOM, and full M4/M4.1 post-meeting evidence report UI.

---

## Milestone 6 — Cross-Meeting Commitment State Machine & Accountability
**Scope**:
- Action item confirmation workflow (edit, confirm, reject, reassign, complete, cancel).
- Overdue detection against explicit `due_at` timestamps.
- Cross-meeting commitment tracking: surface open/overdue commitments from prior meetings in new meeting pre-briefs and post-meeting checks.
- Dedicated Commitments & Accountability view.

**Verification**:
- State machine transition tests and multi-meeting linkage tests.

---

## Milestone 7 — Performance & Optimization
**Scope**:
- Built-in CPU vs CUDA micro-benchmark on first run to recommend optimal backend/model tier for the user's RAM & VRAM (with Vulkan disabled by default on conflicting dual-GPU hosts).
- Adaptive memory guardrails (checks available physical RAM/VRAM before spawning LLM/Whisper).
- Queue batching optimizations, 60+ minute soak tests, and fault-injection recovery tests.

---

## Milestone 8 — Release Preparation
**Scope**:
- Tauri Windows installer (NSIS/MSI) with WebView2 bootstrapper check.
- Onboarding wizard + transparent Model Manager (checksum-verified downloads, license display).
- Storage cleanup tools, diagnostic log bundle exporter (transcript-redacted), and user documentation.
