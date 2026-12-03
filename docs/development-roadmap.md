# MeetMind AI — Development Roadmap

**Current Application Version**: `0.1.0` *(Untagged `0.x.x` development series — see [`VERSION`](../VERSION), [`CHANGELOG.md`](../CHANGELOG.md), and [`releasing.md`](releasing.md))* · **Last Updated**: `2026-12-03`

This roadmap enforces strict milestone gating and keeps **engineering milestones completely separate from software release version numbers (`MAJOR.MINOR.PATCH`)**: entering or completing a milestone does not automatically bump [`VERSION`](../VERSION). No milestone or phase is marked verified complete simply because UI elements exist; code implementation, automated tests, controlled hardware benchmarks, and real multi-participant Google Meet validation are tracked separately, while detailed benchmark logs live in [`DEVELOPMENT_STATUS.md`](../DEVELOPMENT_STATUS.md).

---

## Milestone Status Overview

| Milestone | Title | Status | Notes |
|---|---|---|---|
| **Milestone 0** | Environment & Architecture Validation | **Completed** | Architecture, schema (`0001` baseline), privacy spec, and licensing boundaries verified |
| **Milestone 1** | Desktop Application Foundation | **Completed** | Tauri 2 + React/Vite (`.js`/`.jsx`), SQLite WAL/FK, DXGI + WASAPI discovery |
| **Milestone 2** | Dual-Stream WASAPI Recording | **Completed** | Separate Track A loopback + Track B mic capture on QPC timeline |
| **Milestone 2.1** | Audio Queue Reliability & Recovery | **Completed** | `1024`-slot ring buffers, decoupled gap worker, crash recovery, `30-min` soak verified |
| **Milestone 3** | Live Transcription Pipeline | **Completed** | `rubato` `16 kHz` resampling, Silero VAD, `whisper-server.exe` *(multilingual accuracy/translation tracked in M5 Phase 4)* |
| **Milestone 4** | Post-Meeting Intelligence & Evidence | **Completed** | `llama-server.exe`, Map-Reduce extraction, grounded `evidence` linking, report versioning |
| **Milestone 4.1** | Product Validation & Intelligence Quality | **Completed** | Deterministic validator (`flag_for_review`), instant PID cancel, optional CUDA evaluation |
| **Milestone 5** | Google Meet AI Attendee & Participant Intelligence | **Current Milestone (In Progress)** | Phases 1–5 implemented in code & unit-tested; Phase 6 live multi-participant Meet validation pending |
| **Milestone 6** | Cross-Meeting Commitment Tracking | **Planned** | Not implemented yet |
| **Milestone 7** | Performance & Optimization | **Planned** | Not implemented yet |
| **Milestone 8** | Release Preparation | **Planned** | Not implemented yet |

---

## Completed Milestones (Milestones 0 – 4.1)

### Milestone 0 — Environment & Architecture Validation *(Completed)*
- [x] Verify Windows 10 target machine, build toolchains (`rustc`, `cargo`, Node.js, MSVC Build Tools), memory ceiling (`~7.37 GiB` usable RAM, GTX 1650 `4 GB` VRAM), and licensing constraints (GPL FFmpeg excluded).
- [x] Finalize [`architecture.md`](architecture.md), [`data-model.md`](data-model.md), and [`privacy.md`](privacy.md).

### Milestone 1 — Desktop Application Foundation *(Completed)*
- [x] Build Tauri 2 + React/Vite desktop shell (`apps/desktop`) using strictly `.js`/`.jsx`.
- [x] Implement SQLite connection management (`WAL`, `foreign_keys = ON`, `busy_timeout = 5000`), versioned migrations, DXGI GPU profiling, and read-only WASAPI endpoint enumeration.

### Milestone 2 — Dual-Stream WASAPI Recording *(Completed)*
- [x] Implement native Windows WASAPI Track A (System Loopback) and Track B (Microphone) capture (`windows` `0.58`) with QPC-aligned `DriftTracker` and `IMMNotificationClient` endpoint disconnect monitoring.

### Milestone 2.1 — Audio Queue Reliability & Recovery *(Completed)*
- [x] Harden `1024`-slot bounded ring writers with buffer recycling, non-blocking page flushes, decoupled `TimelineEventWorker` (`2048`-slot `audio_gaps` persistence), gap-aware chunk boundaries, and `.wav.part` startup recovery (`30-min` soak verified with `0` overruns).

### Milestone 3 — Live Transcription Pipeline *(Completed — Multilingual Quality Tracked in M5)*
- [x] Implement pure-Rust `16 kHz` `rubato` resampling, in-process Silero VAD v5 (`ort` CPU), gap-safe `SpeechWindowQueue`, `whisper-server.exe` sidecar, SQLite `0004` + FTS5, and live transcript UI (`15-min` soak verified).
- *Follow-up tracked in M5 Phase 4*: Initial `tiny`/`base`/`small` Whisper models showed poor Hindi/Bengali script fidelity and lacked user-facing English translation.

### Milestone 4 — Post-Meeting AI & Evidence Engine *(Completed)*
- [x] Implement managed `llama-server.exe` orchestration (unloading live Whisper first), overlapped Map-Reduce context partitioning, grounded `evidence` verification, non-overwrite report versioning (`0005`), and interactive History evidence UI.

### Milestone 4.1 — Product Validation & Intelligence Quality *(Completed)*
- [x] Add deterministic validation rules (`flag_for_review` `0006` + EN/HI/BN weekday checks + owner/numeric/contradiction flagging), instant PID cancellation (`~2.13 s`), and verified optional CUDA 12.4 `llama.cpp` support alongside CPU fallback.

---

## Current Milestone: Milestone 5 — Google Meet AI Attendee & Participant Intelligence *(In Progress)*

MeetMind joins Google Meet inside the user's selected signed-in Chrome profile (`chrome.exe --profile-directory=...`), enforces local privacy defaults (`camera off`, `mic muted`), pairs an unpacked MV3 extension (`extensions/meetmind-chrome`) over `127.0.0.1:47821`, separates voices locally, and aims to deliver unified **English** transcripts attributed to **actual Google Meet participant names**.

### Phase 1: Meeting Integration *(Implemented; Live Single/Two-Person Join Tested)*
- [x] **Existing Chrome Profile Integration**: Enumerate local Chrome profiles (`Default`, `Profile N`, display names, emails) without requesting or storing Gmail passwords.
- [x] **Google Meet Link Handling**: Validate and canonicalize `meet.google.com` URLs/codes (`attendee/chrome.rs`).
- [x] **Extension Connection**: MV3 service worker pairs reliably to pure-Rust WebSocket bridge on `127.0.0.1:47821` with Chrome extension origin enforcement.
- [x] **Camera-Off & Mic-Muted Defaults**: Enforce camera OFF and mic MUTED on prejoin (`meet_content.js`), clicking `Join now` / `Ask to join`.
- [x] **Join & Admission Detection**: Track `prejoin`, `waiting_for_admission`, `joined`, `rejected`, and `disconnected` states cleanly.

### Phase 2: Remote Audio Pipeline *(Implemented; Automated PCM & Desktop Loopback Tested)*
- [x] **Remote Audio Capture**: Capture WebRTC audio in `"world": "MAIN"` (`MediaStreamTrackProcessor` + `AudioContext` fallback) alongside Windows WASAPI Track A meeting capture (`attendee/mod.rs`).
- [x] **PCM & Telemetry Transport to Rust**: Stream `meet_state`, participant rosters, WebRTC `trackIds`/`ssrcs`, and optional `16 kHz` `i16le` PCM frames to Rust.
- [x] **Stable Audio Processing**: Reuse bounded disk chunk writers (`AtomicChunkWriter`) and `rubato` `16 kHz` resampling without dropping frames.
- [x] **VAD & Live Whisper Integration**: Harden Silero VAD (`min_silence_ms = 750`, `< 1.8 s` burst coalescing) and connect `ggml-large-v3-turbo-q5_0` CUDA (`60s` startup budget).
- [x] **Transcript Persistence**: Store segments, track continuity flags, VAD probabilities, and FTS5 index entries in SQLite (`0004`–`0010`).

### Phase 3: Participant Intelligence *(Implemented in Code & Unit-Tested; Real Multi-Person Validation Pending)*
- [x] **Actual Participant-Name Extraction (Code Implemented)**: Multi-selector tile, `[role="listitem"]` People drawer auto-sync, and accessibility ARIA extraction (`meet_content.js`) plus `isSelf` separation (`(You)`, `visual_effects`, `Turn on microphone` label checks) and exclusion of Chrome OS profile names (`"Work"`).
- [x] **Participant Join & Leave Detection (Code Implemented)**: Sync `meeting_participants` (`join_count`, `is_currently_present`, `first_seen_offset_ms`, `last_seen_offset_ms`) in SQLite.
- [x] **Track-to-Participant Inspection**: Collect WebRTC `webrtcTrackIds` and active receiver `ssrcs` via `RTCRtpReceiver::getSynchronizationSources()`; document honest mixed-audio limitation where Chrome merges remote streams.
- [x] **Speaker-to-Name Mapping & Diarization Fallback (Code Implemented)**: Internal 3D-Speaker CAM++ ONNX clustering (`192-dim`) combined with `sole_remote_roster` (`1`-remote calls) and active DOM/caption corroboration (`captions`, `tile_ring`, `pulse`, `single_unmuted`); generic `Speaker N` labels hidden from normal user-facing labels.
- [x] **Unknown Identity Handling**: Display `Unknown participant` whenever reliable attribution is unavailable or voices collide.
- [x] **Manual Corrections**: Inline cluster-wide and single-segment renaming (`assign_speaker_name`, `reassign_segment_speaker`) persisted with reversible audit history (`speaker_corrections`).
- [ ] **Live Multi-Participant Verification**: Confirm zero `Detected Participants (0)` regressions and reliable real-name mapping across live `2`-, `3`-, and `5`-participant Google Meet sessions.

### Phase 4: Multilingual English Output *(Code & Synthetic Benchmark Verified; Real-Call Ground Truth Pending)*
- [x] **Multilingual ASR Selection**: Configure `ggml-large-v3-turbo-q5_0` (`-nfa -ac 704`) + script-preserving custom vocabulary prompts (`custom_vocabulary`) and Devanagari-vs-Bengali disambiguation (`language.rs`).
- [x] **Local English Translation Pipeline**: Preserve pure English directly (`0 ms` passthrough) and translate Hindi, Bengali, non-Latin scripts, and Romanized Hinglish/Banglish into English (`translator.rs` using `qwen2.5-3b-instruct-q4_k_m`).
- [x] **Internal Evidence Retention**: Persist original ASR text internally in `segments.raw_text` (`Show Source ASR (Debug)` toggle, hidden in normal transcript UI).
- [x] **Synthetic & Pre-Recorded Evaluation**: Verified `0` Indic script leaks across controlled synthetic/pre-recorded corpus (`end_to_end_upgraded_multilingual_diarization_benchmark`).
- [ ] **Live Ground-Truth Evaluation**: Measure Hindi-to-English, Bengali-to-English, short-utterance Bengali, and EN–HI / EN–BN code-switching accuracy, names, dates, and numbers in live human Google Meet calls.

### Phase 5: GPU and Resource Optimization *(Implemented & Component-Verified; Long Soak Pending)*
- [x] **Component-Level Acceleration**: Whisper CUDA (`engines/whisper/cuda/`, `-nfa`, `-ac 704`) + adaptive Qwen2.5-3B translator (`-ngl 99` / `-ngl 22` / CPU) + CPU ONNX for Silero VAD & CAM++ (`0 MiB` VRAM contention).
- [x] **CPU Fallback Without Silent Misconfiguration**: Automatic fallback to `engines/whisper/Release/whisper-server.exe` and `engines/llama/cpu/llama-server.exe` when GPU startup/headroom is unavailable, surfaced via backend telemetry (`executionBackend`).
- [x] **RAM & VRAM Monitoring**: Live NVIDIA VRAM / GPU utilization (`nvidia-smi`) and child process `WorkingSetSize` telemetry exposed in `ReadinessPage.jsx`, `MeetAttendeePage.jsx`, and `MeetingIntelligenceSections.jsx`.
- [x] **Sequential Scheduling & Mutual Exclusion**: `IntelligenceManager` drains and unloads Whisper + Translator before launching LLM extraction; concurrent recording/transcription blocked during active LLM jobs.
- [ ] **Long-Duration Call Resource Stability**: Verify memory/VRAM bounds and zero sidecar leakage over sustained `30–60+ minute` active Google Meet sessions.

### Phase 6: Real-World Validation *(Pending)*
Test controlled Google Meet sessions with consenting participants across **two**, **three**, and **five** speakers:
- [x] **Automated Unit & Offline Pipeline Checks Passed** *(not live Meet calls)*: `39` Rust unit/integration tests, WS `16 kHz` PCM end-to-end test, and synthetic/pre-recorded sequential CUDA tests passed.
- [ ] **Controlled `2`-Participant Meet Session**: Verify mic-muted self separation (`is_self`), remote participant detection, real speaker name on live English transcript segments, and post-meeting report generation.
- [ ] **Controlled `3`-Participant Meet Session**: Verify participant join/leave state transitions, turn switches, mixed English + Hindi utterances translated to English, and accurate attribution without speaking-order guessing.
- [ ] **Controlled `5`-Participant Meet Session**: Verify Spotlight/grid off-screen participant detection, overlapping speech (`Unknown participant` honest fallback when ambiguous), Bengali + Hindi + EN code-switching translation quality, CUDA VRAM stability under Chrome video load, and manual speaker correction workflow.

### Milestone 5 Final Acceptance Criteria
Milestone 5 is complete only when **all 11 criteria** below are verified on actual sessions (noting that `Unknown participant` remains the expected honest result whenever Google Meet does not expose sufficient signal to attribute mixed audio reliably):

1. [x] Reliable meeting joining inside the chosen signed-in Chrome profile *(verified in live test calls)*.
2. [ ] Consistent camera-OFF and microphone-MUTED prejoin/in-call state reporting *(updated in `meet_content.js`; awaiting live multi-call re-confirmation)*.
3. [x] Stable remote audio capture without unrelated desktop bleed or crashes *(verified across capture tests and real sessions)*.
4. [ ] Responsive GPU-accelerated live transcription (`60s` CUDA cold-start fix verified in unit/integration tests; awaiting live Meet re-confirmation).
5. [ ] Actual participant-name extraction verified across `2`-, `3`-, and `5`-person Meet views (`Detected Participants` count matches roster).
6. [ ] Reliable identity-to-voice mapping where Meet metadata supports it (and `Unknown participant` instead of `Speaker 1`/`Speaker 2` or fabricated names when ambiguous).
7. [ ] English-only user-facing transcript, summary, decisions, action items, and reports *(code & synthetic verified; live Meet verification pending)*.
8. [ ] Verified Hindi-to-English and Bengali-to-English translation accuracy backed by controlled live ground-truth evaluation.
9. [x] Verified component GPU execution, sequential VRAM bounds (`<= 4 GB` GTX 1650 ceiling), and CPU fallback behavior *(verified on target hardware)*.
10. [ ] Completed real multi-participant (`2`, `3`, and `5` consenting participants) Google Meet validation.
11. [x] Zero regressions in prior M2–M4.1 recording, gap integrity, crash recovery, and evidence-linked report workflows *(verified via `cargo test --lib` & release builds)*.

---

## Future Milestones (Planned, Not Implemented)

### Milestone 6 — Cross-Meeting Commitment State Machine & Accountability *(Planned)*
- Action item confirmation workflow (confirm, edit, reassign, complete, cancel) and overdue detection against explicit `due_at` timestamps.
- Cross-meeting lineage (`origin_action_item_id`) surfacing open/overdue commitments into new meeting briefs.

### Milestone 7 — Performance & Optimization *(Planned)*
- First-run automated CPU vs. CUDA micro-benchmark recommending hardware tiers, adaptive RAM/VRAM throttling, and `60+` minute soak + fault-injection suites.

### Milestone 8 — Release Preparation *(Planned)*
- Signed Windows NSIS/MSI installer with WebView2 check, onboarding & transparent Model Manager UI, storage cleanup utilities, and redacted diagnostic exporter.
