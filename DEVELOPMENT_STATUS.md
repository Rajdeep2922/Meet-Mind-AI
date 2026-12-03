# MeetMind AI — Development Status

**Last Updated**: 2026-11-30  
**Current Milestone**: **Milestone 4.1 — Product Validation & Intelligence Quality** (Implemented & Verified — Awaiting Review)

---

## 1. Environment Inspection Summary (Verified on Machine)

- **OS**: Windows 10 Home Single Language 64-bit (`10.0.19045`, Build `19045`)
- **Hardware (Acer Nitro AN515-44)**:
  - **CPU**: AMD Ryzen 5 4600H with Radeon Graphics (12 logical cores)
  - **RAM**: 8 GB DDR4-3200 (~7.37 GiB usable)
  - **GPUs (DXGI)**: NVIDIA GeForce GTX 1650 (`3,935 MB` / `3.84 GB` dedicated VRAM) + AMD Radeon(TM) Graphics (`496 MB` dedicated VRAM)
  - **Storage**: `C:\` ~130 GB free; `D:\` ~735+ GB free
  - **Active Audio Endpoints**: `Speakers (Realtek(R) Audio)` (`48000 Hz · 2 ch · f32le`), `Microphone Array (Realtek(R) Audio)` (`48000 Hz · 2 ch · f32le`)

---

## 2. Completed Features

### Milestone 0 & Milestone 1
- [x] Architecture, relational schema, privacy spec, and roadmap documentation
- [x] Tauri 2 + React + Vite desktop foundation (JavaScript/JSX only)
- [x] Bundled SQLite (`rusqlite`) with WAL mode, foreign keys, `busy_timeout = 5000`, and versioned migrations (`0001_initial.sql`, `0002_milestone2_capture.sql`, `0003_milestone2_1_gaps.sql`)
- [x] Hardware profiling (`GlobalMemoryStatusEx`, DXGI GPUs, drives) and read-only WASAPI endpoint enumeration

### Milestone 2 & 2.1 — Dual Audio Recording & Queue Reliability Hardening
- [x] **Track A & Track B Independent Capture**: Native WASAPI loopback (`AUDCLNT_STREAMFLAGS_LOOPBACK`) and event-driven microphone (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`), writing separate chunked 44-byte RIFF/WAV files (`track_a/`, `track_b/`).
- [x] **Hardened Buffering (`BOUNDED_QUEUE_CAPACITY = 1024`)**: `10.24 s` headroom per track (`~4.0 MB` PCM max/track), buffer recycling (`recycle_tx`/`recycle_rx`) for zero steady-state capture heap allocations, and non-blocking `100 ms` page-cache flushes (removed 1s mid-chunk `sync_data()` `FlushFileBuffers` stalls while preserving `sync_all()` at chunk finalization).
- [x] **Independent Event & Gap Persistence (`TimelineEventWorker`)**: Dedicated `2048`-slot channel (`audio_gaps` + `track_timeline_events`) completely decoupled from audio frame queues.
- [x] **Truthful Gap & Transcription-Safe Continuity**: Distinguishes `genuine_silence`, `missing_audio`, `device_disconnected`, and `capture_failure`; records `starting_frame_pos`, `missing_frames`, `missing_duration_ms`, `qpc_ticks`, and `reason`; rolls chunks on overruns/discontinuities and tags post-gap chunks (`is_continuous`, `gap_before_ms`, `gap_reason`).
- [x] **Synchronization & Clock Drift**: Shared `QueryPerformanceCounter` + WASAPI 100-ns `pu64QPCPosition` timestamps and `DriftTracker` (`pu64DevicePosition` vs QPC `ppm` / `ms`).
- [x] **Device Lifecycle & Crash Recovery**: `IMMNotificationClient` watcher, startup `.wav.part` repair, orphan adoption, missing-file flagging, and UI playback/inspection including `audio_gaps`.

---

## 3. Pending Features

### Milestone 3 — Live Transcription Pipeline
- [x] **Design & Documentation First**: Documented complete live transcription data flow, resampling, Silero VAD thresholds, bounded queues (`64` chunk signals / `32` speech windows), carryover rules, anti-flapping hysteresis, gap non-merging invariants, and SQLite/UI event flows in `docs/architecture.md` Section 3.5.
- [x] **Pure-Rust Resampling (`src/transcription/resampler.rs`)**: Arbitrary RIFF/WAV (`i16`/`f32le`) mono downmix and `rubato::Fft` resampling to `16,000 Hz` mono float32 without bundling GPL FFmpeg.
- [x] **In-Process Silero VAD (`src/transcription/vad.rs`)**: `silero_vad.onnx` (`MIT`) running via dynamically loaded `onnxruntime.dll` (`1.20.1`, `ort` `load-dynamic` + `api-20`), `512`-sample (`32 ms`) windows with persistent RNN state, hangover hysteresis (`0.50`/`0.35`, `250 ms` min speech, `450 ms` min silence, `120 ms` padding, `12 s` max speech window), and unit tests on silence and boundary segmentation.
- [x] **Managed Multilingual `whisper.cpp` Sidecar (`src/transcription/whisper_sidecar.rs`)**: Runs `engines/whisper/Release/whisper-server.exe` (`b5907`, MIT) hidden on `127.0.0.1:<ephemeral_port>` with health polling, crash auto-restart, `translate = false`, and `verbose_json` language probability extraction.
- [x] **Gap-Aware Bounded Scheduler & Language Guardrails (`src/transcription/worker.rs`, `language.rs`)**: Decoupled non-blocking chunk signal queue (`try_send`, `64` slots) + bounded speech window queue (`32` slots, `<= 24 MB`), strict continuity validation (`is_continuous`, `gap_before_ms == 0`, `gap_reason.is_none()`, `audio_gaps` overlap check, `<= 20 ms` delta), per-track `<= 8 s` continuous carryover tail, preferred-language scoring, anti-flapping hysteresis, and explicit `NULL` (`unknown`) on uncertain segments.
- [x] **SQLite Migration & Crash Recovery (`0004_milestone3_transcription.sql`, `transcription_repo.rs`)**: Added `is_gap_interrupted`, `vad_probability`, `inference_ms`, FTS5-indexed multilingual segments, deferred/interrupted job recovery (`jobs.status` remains `'processing'` until Whisper inference commits segments), and manual language override.
- [x] **Desktop UI (`NewMeetingPage.jsx`, `HistoryPage.jsx`, `SettingsPage.jsx`, `ReadinessPage.jsx`)**: Real-time transcript stream (`transcription://segment` & `transcription://status`), track source indicator (`Track A` / `Track B`), language badges (`EN`/`HI`/`BN`/`UNKNOWN`), gap boundary markers, backlog/delay alerts, VAD/model readiness panel with explicit user-initiated downloads, and recorded transcript inspection/catch-up.

### Milestone 4 — Post-Meeting Intelligence
- [x] **Managed Local `llama.cpp` Runtime (`src/intelligence/llama_sidecar.rs`, `models.rs`)**: Runs `engines/llama/cpu/llama-server.exe` (`b12859`, MIT) cleanly on `127.0.0.1:<ephemeral_port>` (`CREATE_NO_WINDOW`), unloads active `whisper-server.exe` prior to LLM spawn, supports cancellation (`AtomicBool`), crash restart, clean unload/shutdown on finish, and explicit user-initiated cancellable GGUF downloads with `GGUF` magic-header integrity checks.
- [x] **SQLite Schema & Non-Overwrite Report Versioning (`0005_milestone4_intelligence.sql`, `intelligence_repo.rs`)**: Added `meeting_reports`, `meeting_blockers`, `meeting_followup_questions`, and extended `decisions`, `action_items`, and `evidence` with `report_id`, `classification`, `certainty`, confirmation flags, and `track_role`/`end_offset_ms`. Failed/cancelled retries preserve older completed reports intact (`is_active` updates transactionally only upon validated completion); crash/startup recovery marks interrupted `pending`/`processing` reports as `'failed'` (safe to retry).
- [x] **Evidence-First Grounding & Validation (`src/intelligence/validator.rs`)**: Verifies every cited `segment_id` against real SQLite segments, re-anchors timestamps/track roles/quotes, drops ungrounded items, sanitizes uncertain owners/deadlines (`unknown`/`TBD`/`someone` -> `NULL`), deduplicates near-identical items via Jaccard similarity (`>= 0.72`), and logs `audio_gaps` limitations (`gap_limitations`).
- [x] **Hierarchical Map-Reduce Long Context (`src/intelligence/context.rs`)**: Single-pass structured JSON extraction (`<= 6,500` chars) and overlapped hierarchical Map-Reduce (`<= 4,200`-char chunks, 2-segment boundary overlap) preserving original `SEG_ID` references end-to-end with max `1` JSON repair attempt.
- [x] **Post-Meeting UI (`HistoryPage.jsx`, `MeetingIntelligenceSections.jsx`, `SettingsPage.jsx`, `ReadinessPage.jsx`)**: 7 structured sections (`Overview`, `Summary`, `Decisions`, `Action Items`, `Blockers`, `Follow-ups`, `Full Transcript & Audio`), interactive transcript evidence jump & highlight (`#seg-<id>`), explicit certainty & status badges, version switcher, report language selector, analysis progress/cancel/retry controls, and GGUF download progress/cancel UI.

### Milestone 4.1 — Product Validation & Intelligence Quality
- [x] **Hardware-Appropriate Defaults (`database/mod.rs`, `models.rs`, `SettingsPage.jsx`)**: Set `qwen2.5-1.5b-instruct-q4_k_m` (`~1.04 GiB`, CPU AVX2) and `ggml-tiny-q5_1` as approved defaults for 8 GB RAM laptops; kept Vulkan GPU disabled by default due to verified dual-GPU ICD deadlock on this hardware.
- [x] **Strengthened Deterministic Validator & Migration `0006` (`validator.rs`, `0006_milestone4_1_flag_for_review.sql`)**: Added weekday/date/deadline cross-checking (including Bengali & Hindi weekday tables), owner confirmation (`is_owner_confirmed`) & due-date confirmation (`is_due_confirmed`), numeric-value verification against cited segments, explicit-commitment downgrading on tentative/unowned segments, and cross-item contradiction flagging on shared `segment_id`s, persisted via `flag_for_review` (`decisions`, `action_items`, `meeting_blockers`).
- [x] **Prompt & UI Guardrail Surfacing (`context.rs` `m4.1.v2`, `MeetingIntelligenceSections.jsx`)**: Added explicit Bengali/Hindi weekday calendar preservation instructions (`m4.1.v2`) and surfaced `⚠ Needs Review` badges + Overview warning banners whenever deterministic checks trigger.
- [x] **Immediate Analysis Cancellation (`intelligence/mod.rs`, `llama_sidecar.rs`)**: Fixed HTTP inference wait blocking cancellation — `cancel_active()` now immediately terminates the active `llama-server.exe` PID (`~2.1 s` observed end-to-end cleanup including DB state update & process exit) instead of waiting for token generation to finish.
- [x] **Optional NVIDIA CUDA Backend with CPU Fallback (`models.rs`, `intelligence/mod.rs`, `SettingsPage.jsx`, `ReadinessPage.jsx`)**: Evaluated `llama-b12859` CUDA 12.4 + `cudart` (`engines/llama/cuda/llama-server.exe`) on the GTX 1650 (`4095 MiB` VRAM, Driver `580.88`). Added `cuda` as an optional Settings choice (offloading `-ngl 99`, with automatic CPU AVX2 fallback on start failure), while keeping **CPU AVX2 (`cpu`) + `1.5B` as the approved default**.

---

## 3. Pending Features

- [ ] **Milestone 5**: **Google Meet AI Attendee & Existing-Profile Chrome Integration** (next priority — Phase 1 proves opening Meet in chosen existing Chrome profile, prejoin mute/cam-off + join, admission/join/rejection state detection, isolated WebRTC tab-audio capture via MV3 extension + pure-Rust WebSocket bridge on Windows 10 Build `19045`, and live Whisper feeding; Phase 2 wires live minutes UI)
- [ ] **Milestone 6**: Cross-meeting commitment state machine & accountability
- [ ] **Milestone 7**: Adaptive CPU/CUDA benchmarking & constrained-RAM optimization
- [ ] **Milestone 8**: Windows installer, Model Manager, storage & diagnostic polish

---

## 4. Test & Benchmark Results

### Milestone 4.1 Verification Results (2026-11-30)
- **Live Tauri Windows Desktop App Verification (`meetmind-desktop.exe`)**:
  - **SQLite Upgrade & Defaults**: Existing v2 database upgraded cleanly through migrations `0003`–`0006` (`WAL` active, `foreign_keys = ON`); `Reset to Defaults` set `qwen2.5-1.5b-instruct-q4_k_m` (`cpu`) + `ggml-tiny-q5_1`.
  - **Live Recording & Transcription Regression**: Captured `00:46` simultaneous Track A (`Speakers`, `0` drops/`0` overruns, `0.1 ppm` drift) and Track B (`Microphone`, `0` drops/`0` overruns, `0.1 ppm` drift) with Windows TTS audio, producing `9` Whisper `ggml-tiny-q5_1` segments cleanly.
  - **Intelligence Lifecycle & UI Verification**: Generated `v1` (`completed` with Summary, `2` Decisions, `1` Action Item, `1` Blocker, `1` Follow-up), verified `whisper-server.exe` remained unloaded while `llama-server.exe` ran, verified UI responsiveness during inference (`167.6 ms` tab switches), verified clickable evidence navigation (`Jump to 00:05 · Track A` -> switched to `Full Transcript (9)` and highlighted `.is-highlighted` target segment), regenerated `v3` (`completed`, preserving `v1` in version selector), and clicked `Cancel Analysis` on `v4` (`2.13 s` total teardown to `cancelled`, `llama-server.exe` terminated, active `v3` report intact).
  - **Missing-Model State, Readiness & GGUF Download Cancel**: Verified `Setup Needed` + `Not Downloaded` states when `1.5B` GGUF was absent, triggered `Download GGUF`, observed live progress banner (`4.0 MB / 1.0 GB (0.4%)`), and cancelled cleanly back to `Not Downloaded` (note: an immediate script-timed check 2s after click observed the async `.part` file before TCP read unwinding completed; file cleaned up).
- **Multilingual Re-Test (`1.5B` CPU, prompt `m4.1.v2` + strengthened validator)**:
  - `bn_fixture.json` (`79.9 s`): Validator deterministically detected LLM's hallucinated `"wednesday"` vs transcript `"thursday"` (`বৃহস্পতিবার`), downgraded decision certainty to `inferred`, downgraded unowned `explicit_commitment`, and set `flagForReview = true` on both.
  - `hi_fixture.json` (`33.9 s`): Accurately extracted `v1.2 on Friday` (resolved previous `शुक्रवार` -> Monday misread) and filtered `3` ungrounded hallucinated items.
  - `mixed_en_bn.json` (`55.6 s`): Contradiction detector flagged confirmed vs unresolved claims citing the same segment (`flagForReview = true`).
  - `mixed_en_hi.json` (`47.4 s`): Extracted Redis cache decision & action item (`flagForReview = true` on unowned explicit downgrade); `short_en.json` (`29.1 s`): Clean offline summary + expired signing cert blocker.
- **Optional NVIDIA CUDA 12.4 Evaluation (`engines/llama/cuda/llama-server.exe`, GTX 1650 `4095 MiB` VRAM, `-c 4096 -ngl 99`)**:
  - `llama-bench`: `1.5B` hit `440.59 tok/s` (`pp128`) / `101.05 tok/s` (`tg64`); `3B` hit `207.43 tok/s` (`pp128`) / `58.91 tok/s` (`tg64`).
  - `llama-server` standalone HTTP (`2,500`-char prompt): `1.5B` loaded in `19.2 s` (`1,268 MiB` VRAM, `1,372 MB` RSS, `5.05 s` inference); `3B` loaded in `29.5 s` (`2,216 MiB` VRAM, `2,277 MB` RSS, `8.78 s` inference).
  - `capture_probe intel_eval` CUDA: `1.5B` completed `short_en` in `31.5 s` (`9.9 s` inf) and `mixed_en_hi` in `13.7 s` (`9.6 s` inf); `3B` completed `short_en` in `51.4 s` (`18.6 s` inf), `mixed_en_hi` in `23.5 s` (`17.2 s` inf, `dec=2 act=1 blk=1 q=1`), and `bn_fixture` in `30.1 s` (`26.8 s` inf, accurately reading `Thursday` + `tomorrow afternoon` with conservative evidence-segment warning on `Thursday`).
  - Live UI CUDA verification: Verified `CUDA GPU Server` readiness row, ran `v5 · completed (cuda)` in History, and restored `cpu` + `1.5B` default cleanly; `cargo test --lib` **27 passed, 0 failed** (`0.48 s`), `npm run build` (`1.38 s`), and `npx tauri build --no-bundle` (`59.42 s`) all passed.

### Milestone 4 Verification Results (2026-11-30)
- `npm run build` (`vite build`): Passed (`31` modules, `1.53 s`).
- `cargo test --lib`: **25 passed, 0 failed** (`0.56 s`), adding `intelligence_repo` versioned persistence/FK/recovery tests, `validator` fake-segment rejection + uncertainty sanitization + deduplication tests, and `context` long-transcript overlapped chunking tests.
- `npx tauri build --no-bundle`: Passed (`1 m 39 s`, built `meetmind-desktop.exe`).

#### LLM Model Benchmark (Ryzen 5 4600H · ~7.37 GiB Usable RAM · Win10 x64)
| Model / Backend | Load Time | Peak RSS / VRAM | Measured Speed & Fixture Results |
|---|---|---|---|
| `Qwen2.5-1.5B-Instruct Q4_K_M` (~1.04 GiB, CPU AVX2) | **`2,860 ms`** | **`1,735.8 MB` RSS**, `76 MiB` VRAM | `2.28 s` tiny prompt (`11.5–94.4 s` full reports). **7/7 fixtures completed**: `long_meeting` (54 segs, 4-chunk Map-Reduce, `96.1 s`) kept both early decision (`s-long-early`) & late blocker (`s-long-late`); `short_en` documented missing audio gap; `uncertain_dups` kept `assignedOwner: null, dueAt: null`. **Limitations**: weaker HI/BN reasoning (`hi_fixture`: `शुक्रवार` misread as Monday + `3` hallucinated items filtered; `bn_fixture`: hallucinated `"Vespa on Wednesday"`). |
| `Qwen2.5-3B-Instruct Q4_K_M` (~1.96 GiB, CPU AVX2) | **`46,454 ms`** (cold) | **`3,015.8 MB` RSS** (triggers OS paging), `76 MiB` VRAM | `2.37 s` tiny prompt (`78.6–160.6 s` full reports, ~7.2 tok/s). **5/5 fixtures completed with 0 ungrounded items**: cleanly extracted `short_en` (SQLite v5 freeze, expired cert, backup retention), `hi_fixture` (`Friday` + `Priya` + Server Downtime), `mixed_en_hi` (`Enable Redis cache` + `Ankit`), and `mixed_en_bn` (WASAPI QA suite + BN afternoon commitment + BT blocker). **Limitation on pure BN (`bn_fixture`)**: misread `বৃহস্পতিবার`->Tuesday, `আগামীকাল`->Monday, `এপিআই কী`->`EPIC`. |
| `llama-b12859-bin-win-vulkan-x64` (GTX 1650 + Radeon iGPU) | Hung (`--list-devices`) | N/A | Dual-GPU Vulkan ICD enumeration deadlocked indefinitely on this Win10 laptop; **CPU AVX2 (`engines/llama/cpu/llama-server.exe`) is enforced as the safe default**. |

### Milestone 3 Verification Results (2026-11-30)
- `npm run build` (`vite build`): Passed (`dist/` built in `1.27 s`).
- `cargo test --lib`: **22 passed, 0 failed** (`0.24 s`), including `rubato` `48/44.1/8 -> 16 kHz` resampling tests, `SileroVad` real ONNX silence test, hysteresis segmentation test, language anti-flapping/`unknown` test, gap non-merging against SQLite `audio_gaps` test, and `transcription_repo` multilingual FTS + crash recovery tests.
- `npx tauri build --no-bundle`: Passed (`59.43 s`, built `meetmind-desktop.exe`).

#### Hardware-Aware Model Benchmark (Ryzen 5 4600H · 8 GB RAM · Win10 x64 CPU)
| Model | Binary / Load | Peak RSS (`whisper-server.exe`) | Measured Audio Inference Latency & RTF | Notes on Actual EN / HI / BN Fixtures |
|---|---|---|---|---|
| `ggml-tiny-q5_1` (~30.7 MB) | `~564–726 ms` | **`122.48 MB`** | `904–1470 ms`/seg · **`0.136–0.195` RTF** (speech); `0.226` avg RTF in live dual-track | Fast dual-track live headroom; detects `en` (`0.998`), `hi` (`0.80–0.98`), `bn` (`0.66–0.95`), & switches on `mixed_en_hi`; transliterates HI/BN mostly into Latin script at tiny scale. |
| `ggml-base-q5_1` (~57.0 MB) | `~556–581 ms` | **`171.11 MB`** idle-bench (`192.88 MB` 15-min soak) | `2042–3601 ms`/seg · **`0.257–0.528` RTF** on clean speech | Strong English accuracy; `hi` (`0.95–0.97` conf, mixed Perso-Arabic/Devanagari tokens on `q5_1`); uncertain on clean `bn` (`0.32–0.38`, safely marked **`unknown`**); manual hint `[bn]` Romanizes phonetically; `mixed_en_bn` second turn switched to `bn` (`0.52`). |
| `ggml-small-q5_1` (~181.3 MB) | `~562–570 ms` | **`366.63 MB`** | `8406 ms` (`en`, `0.957` RTF); `18.58 s` (`hi`, `1.47` RTF); `54.58 s` (`bn`, `4.85` RTF) | Too slow on CPU for live dual-track real-time streaming; cleanly preserves Devanagari on Hindi (`0.97–0.999` conf), hallucinates on Bengali (`25–28 s`). Reserved for post-meeting evaluation only. |

- **38s Live Dual-Track + Playback Test (`capture_probe live 38 ggml-tiny-q5_1`)**: Captured simultaneous Track A + Track B (`8/8` playable chunks, `0` overruns, `0` drops) while playing `en_clean`, `hi_clean`, and `mixed_en_hi`; emitted `10` live segments switching accurately `en -> hi -> en -> hi` (`0.226` avg RTF).
- **15-Minute Sustained Dual-Track + Live Transcription Soak (`capture_probe live 905 ggml-base-q5_1`)**:
  - **Recorded Duration**: `905,338 ms` (`947.90 s` script wall including final queue drain), periodic EN/HI/BN/mixed speaker playback + continuous microphone capture.
  - **Capture Overruns & Drops**: **`0` Track A / `0` Track B buffer overruns**, **`0` Track A / `0` Track B dropped packets**.
  - **WAV & Segment Integrity**: `182 / 182` playable WAV chunks (`FFPROBE_ERRORS = 0`, `1,809,654 ms` combined track audio), `182` chunks processed, **`133` transcript segments persisted** (`detectedLanguage = null` properly emitted on ambiguous low-confidence ambient mic noise), `0` deferred chunks, `0` dropped live windows.
  - **Peak RAM & Backlog**: `44.43 MB` `capture_probe` + `192.88 MB` `whisper-server.exe` (`~237.3 MB` total RSS); under noisy dual-track VAD bursts with `ggml-base-q5_1`, `avgRtf = 1.263` created up to `11` queued windows (`44.9 s` tail delay) that drained cleanly without blocking capture (`ggml-tiny-q5_1` recommended when zero live lag is prioritized).
- **Forced Termination (`crash_hold_live` killed via `Stop-Process -Force` + `transcribe_recover`)**: Recovered `4 / 4` WAV chunks (`2` finalized + `2` repaired `.wav.part` tails) and completed pending `vad_done`/recovered transcription (`4 / 4` English segments covering Chunk 1 and Chunk 2 seamlessly).

### Original Issue & Milestone 2.1 Reference Results
- Original 30-min soak (`BOUNDED_QUEUE_CAPACITY = 128`, ~1.28s headroom, 1s `sync_data()` `FlushFileBuffers` calls, shared queue for audio + timeline events) suffered `57` Track A (`0.608 s`) and `76` Track B (`0.760 s`) queue overruns during minutes 15–19, and dropped `buffer_overrun` timeline events on the full queue.

### Post-Hardening Results (Milestone 2.1)
- `npm run build` (`vite build`): Passed (`dist/` built cleanly).
- `cargo test`: **11 passed, 0 failed** (`0.12s`), including independent `TimelineEventWorker` gap/event persistence and `BoundedDiskWriter` buffer recycling + `gap_before_ms`/`gap_reason` metadata tests.
- `npx tauri build --no-bundle`: Passed (`43.92s`, `meetmind-desktop.exe` built cleanly).
- **30-Minute Dual-Track Soak (`capture_probe.exe ... both 1800`)**:
  - **Duration**: `1,831.22 s` script wall (`1,800,366 ms` recorded session duration, `60` samples collected).
  - **Overruns & Drops**: **`0` buffer overruns** and **`0` dropped packets** on BOTH Track A and Track B (down from `57` / `76` overruns!).
  - **Per-Track Frame Integrity**:
    - **Track A (`Speakers (Realtek(R) Audio)`)**: `86,413,312` captured == `86,413,312` written (`diff: 0`), `180` finalized WAV chunks, `1,800.277 s` via `ffprobe`, initial offset `+8 ms` (`18 ms` track start), final end `1,800,284 ms`.
    - **Track B (`Microphone Array (Realtek(R) Audio)`)**: `86,413,440` captured == `86,413,440` written (`diff: 0`), `181` finalized WAV chunks, `1,800.280 s` via `ffprobe`, initial offset `+86 ms` (`85 ms` track start), final end `1,800,366 ms`.
  - **WAV Verification**: `361 / 361` chunks valid (`AUDIO_INSPECTION` `invalidChunks: 0`, `ffprobe` `FFPROBE_ERRORS: 0`).
  - **30-Minute Drift** (continuous `~1,800.1 s` interval, `0` discontinuities): Track A **`+0.22 ppm`** (`+0.397 ms`), Track B **`+0.22 ppm`** (`+0.406 ms`; `+0.23 ppm` in snapshot).
  - **CPU / RAM / Disk**: `10.078 s` CPU time (**`0.046%` system CPU**, `0.55%` single-core equiv.), **`13.26 MB` peak working set** (`12.43 MB` → `12.35 MB`), `1,382,629,900` bytes written at **`737.34 KB/s`**.
- **Forced Termination (`crash_hold` killed at `13.5s` + `recover`)**:
  - Recovered both tracks independently: Track A (`7` chunks including `138 ms` recovered tail, plus `wasapi_data_discontinuity` gaps logged during initial playback startup), Track B (`2` chunks: `10,000 ms` finalized + `3,130 ms` recovered), `9 / 9` `ffprobe`-valid.

---

## 5. Remaining Risks & Unverified Hardware Scenarios

1. **Physical Device Lifecycle & Mismatched Sample Rates**: Physical unplug/replug, live default-output switching, Bluetooth A2DP ↔ HFP profile switching, and mismatched sample rates remain **unverified on physical external hardware** (no external USB or active Bluetooth headset was connected).
2. **Quantized STT & Local 1.5B/3B Multilingual Limits**: `tiny-q5_1` / `base-q5_1` frequently transliterate Hindi/Bengali; even with `m4.1.v2` prompt guardrails and deterministic `flag_for_review` checks, pure Bengali (`bn_fixture`) still exhibits LLM weekday/proper-noun drift on `Qwen2.5-1.5B-Q4_K_M` (e.g., outputting Wednesday vs transcript বৃহস্পতিবার) and `Qwen2.5-3B-Q4_K_M` (`~3.02 GB` RSS, `46.5 s` cold load). The validator catches and flags date/owner/numeric/contradiction mismatches for human review, rather than silently accepting them or guaranteeing semantic translation accuracy.
3. **Vulkan GPU Deadlock on Dual-GPU Laptop**: Prebuilt `llama-b12859-bin-win-vulkan-x64` hung during ICD enumeration across Radeon Graphics + GTX 1650; CPU AVX2 remains the verified stable backend unless single-GPU CUDA or an isolated ICD workaround is verified later.

---

## 6. Next Recommended Task

Begin **Milestone 5 — Phase 1 Proof-of-Concept (Google Meet AI Attendee via Pure-Rust Bridge + MV3 Chrome Extension)**: verify all 5 core proofs (`existing logged-in Chrome profile launch`, `test Meet join`, `waiting/joined/rejected/disconnected state detection`, `isolated in-browser audio capture without Windows 10 19045 desktop bleed`, and `live Whisper transcription integration`).
