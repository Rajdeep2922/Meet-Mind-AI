# MeetMind AI — Development Status

- **Project Name**: MeetMind AI *(Local-First AI Meeting Attendee & Intelligence Companion for Windows)*
- **Current Application Version**: `0.1.0` *(canonical source [`VERSION`](VERSION); displayed in-app as `Local Desktop v0.1.0`; untagged `0.x.x` development baseline with no GitHub Releases published yet — see [`CHANGELOG.md`](CHANGELOG.md) and [`docs/releasing.md`](docs/releasing.md))*
- **Last Updated**: 2026-12-03
- **Current Milestone**: **Milestone 5 — Google Meet AI Attendee & Participant Intelligence** *(milestone numbers are separate from SemVer software versions)*
- **Current Phase**: Implemented in Code (Chrome Extension + Rust/SQLite + React JSX + CUDA Pipeline) · **Real Multi-Participant Google Meet Validation & Ground-Truth Translation Verification In Progress**
- **Overall Development Status**: Core desktop capture, live transcription, post-meeting intelligence (Milestones 0–4.1), Chrome Meet Attendee join/bridge, local ONNX diarization, and two-stage English translation are built and pass automated unit/integration checks; reliable live multi-participant (`2`/`3`/`5`-person) speaker name attribution and live Hindi/Bengali-to-English accuracy require controlled real-world Google Meet validation before Milestone 5 can be marked complete.

---

## 1. Verified Development Environment

- **OS**: Windows 10 Home Single Language 64-bit (`10.0.19045`, Build `19045`)
- **Hardware (Acer Nitro AN515-44)**:
  - **CPU**: AMD Ryzen 5 4600H with Radeon Graphics (`6` cores / `12` logical cores)
  - **RAM**: `8 GB` DDR4-3200 (`~7.37 GiB` / `~7,549 MiB` usable physical memory)
  - **GPUs (DXGI)**: NVIDIA GeForce GTX 1650 (`3,935 MB` / `4,095 MiB` dedicated VRAM, CUDA Driver `580.88`) + AMD Radeon(TM) Graphics (`496 MB` dedicated VRAM)
  - **Storage**: `C:\` `~130 GB` free; `D:\` `~735+ GB` free
  - **Active Audio Endpoints**: `Speakers (Realtek(R) Audio)` (`48000 Hz · 2 ch · f32le`), `Microphone Array (Realtek(R) Audio)` (`48000 Hz · 2 ch · f32le`)
- **Verified Toolchain & Runtimes**:
  - `rustc 1.100.1` / `cargo 1.100.1` (`x86_64-pc-windows-msvc`), Node.js `v22.21.0`, Edge WebView2 `158.0.4370.45`
  - **Local AI Sidecars & ONNX Runtime** (`engines/` & `models/`, excluded from Git):
    - `whisper-server.exe` (`ggml-org/whisper.cpp` `b5907`, MIT — CUDA & Release CPU builds)
    - `llama-server.exe` (`ggml-org/llama.cpp` `b12859`, MIT — CUDA 12.4 & CPU AVX2 builds; Vulkan disabled due to dual-GPU ICD hang)
    - `onnxruntime.dll` (`1.20.1`, MIT, dynamic CPU runtime via `ort`)
    - Models staged locally: `silero_vad.onnx` (MIT, `2.2 MB`), `3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx` (Apache-2.0, `28.3 MB`), `ggml-{tiny,base,small}-q5_1.bin`, `ggml-large-v3-turbo-q5_0.bin` (`574 MB`), `qwen2.5-1.5b-instruct-q4_k_m.gguf` (`1.12 GB`, Apache-2.0), `qwen2.5-3b-instruct-q4_k_m.gguf` (`2.10 GB`, Apache-2.0)

---

## 2. Completed Milestones (Milestones 0 – 4.1)

| Milestone | Scope Summary | Verification State |
|---|---|---|
| **Milestone 0** | Architecture (`docs/architecture.md`), SQLite schema (`docs/data-model.md`), privacy model (`docs/privacy.md`), and hardware/licensing constraints | Completed |
| **Milestone 1** | Tauri 2 + React/Vite (`.js`/`.jsx`) shell, bundled SQLite (`WAL`, FK, `busy_timeout = 5000`), DXGI + WASAPI hardware/endpoint inspection | Completed |
| **Milestone 2** | Native Windows WASAPI (`windows` crate `0.58`) dual-track capture (`Track A` system loopback + `Track B` mic) on QPC timeline | Completed |
| **Milestone 2.1** | `1024`-slot bounded ring queues, buffer recycling, non-blocking `100 ms` page flushes, decoupled `2048`-slot `TimelineEventWorker`, gap continuity, crash `.wav.part` recovery | Completed (`30-min` soak verified) |
| **Milestone 3** | Pure-Rust `rubato` `16 kHz` resampler, in-process Silero VAD v5 (`ort` CPU), gap-aware speech window scheduler, managed `whisper-server.exe` sidecar, SQLite `0004` + FTS5 + UI streaming | Completed *(indic accuracy/translation tracked in M5)* |
| **Milestone 4** | Managed `llama-server.exe`, sequential Whisper unload prior to LLM, overlapped hierarchical Map-Reduce (`context.rs`), evidence grounding (`validator.rs`), non-overwrite report versioning (`0005`) | Completed |
| **Milestone 4.1** | Strengthened deterministic validator (`flag_for_review` `0006` + EN/HI/BN weekday checks + owner/numeric/contradiction guards), instant PID cancel (`~2.13 s`), optional CUDA 12.4 evaluation | Completed |

### Key Implementation Highlights (Milestones 1–4.1 Preserved)
- **Capture-First Reliability**: `BoundedDiskWriter` (`BOUNDED_QUEUE_CAPACITY = 1024`, `~10.24 s` headroom per track) writes `44`-byte RIFF/WAV chunks via `.wav.part` atomic rename and records explicit `audio_gaps` (`genuine_silence`, `missing_audio`, `device_disconnected`, `capture_failure`) plus hardware clock drift via `DriftTracker`.
- **Evidence-Backed Post-Meeting Intelligence**: Every `decision`, `action_item`, `meeting_blocker`, and `meeting_followup_question` links via FK in `evidence` to real SQLite `segment_id`s and verbatim quotes, deduplicates near-duplicates (`Jaccard >= 0.72`), preserves older reports when retries fail/cancel, and flags unverified owners, due dates, weekdays, numbers, or contradictions (`flag_for_review`).

---

## 3. Milestone 5 — Google Meet AI Attendee (Detailed Current State)

Milestone 5 extends MeetMind AI with Chrome-integrated Google Meet joining, participant discovery, speaker diarization, English translation, and GTX 1650 CUDA execution. Items below explicitly distinguish **Implemented in Code / Automated Tests** vs **Real Google Meet Validation**.

### Meeting Setup & Lifecycle
- **Chrome Profile & Link Normalization** (`src-tauri/src/attendee/chrome.rs`, `commands/attendee.rs`, `MeetAttendeePage.jsx`):
  - Enumerates existing signed-in local Chrome profiles (`Default`, `Profile N`, display names, emails) and opens validated `https://meet.google.com/<code>` URLs via `chrome.exe --profile-directory=...` (zero Gmail passwords stored or requested).
  - *State*: Implemented in code; URL normalization unit-tested; confirmed opening live Meet tabs.
- **Prejoin Defaults & Admission States** (`extensions/meetmind-chrome/meet_content.js`, `attendee/mod.rs`):
  - Enforces **camera OFF** and **microphone MUTED** on prejoin when explicitly armed (`ArmSession` via WebSocket bridge), clicks `Join now` / `Ask to join`, and tracks `prejoin`, `waiting_for_admission`, `joined`, `rejected`, and `disconnected` without bypassing host admission controls.
  - *State*: Implemented in code; validated in live test calls (`qxp-fuie-hrv`, `nqe-ityx-gcd`, `zdo-dxsj-khu`).

### Audio Capture & Local Bridge
- **MV3 Chrome Extension + Pure-Rust Bridge** (`extensions/meetmind-chrome/{manifest.json,background.js,main_audio_hook.js,meet_content.js}`, `attendee/ws_bridge.rs`):
  - Extension injects `main_audio_hook.js` (`"world": "MAIN"`) hooking `RTCPeerConnection`, `HTMLMediaElement.srcObject`, and `MediaStreamTrackProcessor` (with muted `<audio>` pull sink + `AudioContext` fallback) inside `https://meet.google.com/*`.
  - Streams JSON telemetry (`meet_state`, `participantEntries`, `activeSpeaker`, `speakerSource`, `webrtcTrackIds`, `webrtcSsrcs`) and optional binary `16 kHz` `i16le` PCM frames to Rust WebSocket bridge at **`127.0.0.1:47821`** (rejecting non-extension origins).
  - **Actual Active Desktop Acquisition Path (`attendee/mod.rs`)**: In `AttendeeManager::join_meeting()`, live desktop Meet capture currently spawns `TrackCaptureWorker` on **`TrackRole::SystemLoopback` (Windows WASAPI output loopback)** alongside the Chrome extension telemetry stream (`remote_track_mode = "mixed_wasapi_loopback"`), while the isolated `BridgeInboundEvent::PcmAudio -> BoundedDiskWriter` path (`remote_track_mode = "webrtc_track_processor"`) is also implemented and verified via automated integration test (`end_to_end_chrome_pcm_to_whisper_transcript`).
  - **Capture Reality**: Google Meet typically delivers remote participants mixed/pooled over WebRTC receivers rather than exposing guaranteed per-participant isolated audio tracks.

### Live Transcription Pipeline
- **VAD, Sidecar & Persistence** (`transcription/{resampler.rs,vad.rs,whisper_sidecar.rs,worker.rs,language.rs,translator.rs}`):
  - `rubato` downmixes/resamples WASAPI `48 kHz` audio to `16 kHz` mono `f32`; in-process `SileroVad` (`silero_vad.onnx`) filters silence with `min_silence_ms = 750` (hardened from `450 ms`) and coalesces `< 1.8 s` speech bursts across `<= 1.2 s` pauses.
  - Migration `0010` defaults `live_whisper_model` to `ggml-large-v3-turbo-q5_0` (replacing `tiny`/`small`), `vad_min_silence_ms` to `750`, and `translate_to_english` to `true`.
  - `WhisperSidecar` startup timeout was raised from `20s` to `60s` (with `.stderr(Stdio::null())` and `90s` request timeout) after diagnostics showed `ggml-large-v3-turbo-q5_0` CUDA cold initialization took `26.03s`, which previously caused `20s` timeouts and silent fallback to slow CPU inference.

### GPU Acceleration (Verified Actual Component Configuration)
Unlike earlier Milestone 4.1 documentation (which listed CPU AVX2 as the sole default), current implementation configures execution **per component** with explicit GTX 1650 `4 GB` VRAM / `~7.37 GiB` RAM safeguards:

| Pipeline Component | Actual Configured Backend | Measured VRAM / RAM Footprint | Fallback / Scheduling Rules |
|---|---|---|---|
| **Silero VAD (`silero_vad.onnx`)** | **ONNX Runtime CPU** (`ort`) | `0 MiB` VRAM, `<30 MB` RAM (`0.25 s` release test) | Runs in-process CPU so `0 MiB` VRAM competes with Whisper/LLM |
| **3D-Speaker CAM++ (`3dspeaker...onnx`)** | **ONNX Runtime CPU** (`ort`) | `0 MiB` VRAM (`92.6 ms`/infer `--release`) | CPU ONNX (`28.3 MB` model); intentionally avoids GPU contention |
| **Whisper Live & Final STT (`whisper-server.exe`)** | **`whisper_backend = "auto"` → CUDA 12.4** (`engines/whisper/cuda/`, `-nfa`, `-ac 704` for large/medium) | `ggml-large-v3-turbo-q5_0`: `1,110–1,182 MiB` VRAM, `~292–442 MB` RAM | `-nfa` cuts Turing GTX 1650 time from `~62.8 s` to `~2.4–3.9 s`/window; falls back to `engines/whisper/Release/whisper-server.exe` (`cpu`) if CUDA unavailable/fails |
| **Live / Batch English Translator (`translator.rs`)** | **Adaptive CUDA / CPU (`llama-server.exe`)** (`qwen2.5-3b-instruct-q4_k_m` preferred, `-c 512`) | Combined with Whisper Turbo CUDA: **`3,185–3,215 MiB` / `4,096 MiB` VRAM** (`-ngl 99`) | Sleeps at `0 MiB` on pure English; queries `nvidia-smi` free VRAM (`>=2,100 MiB` → `-ngl 99`; `>=1,350 MiB` → `-ngl 22`; else CPU); terminates on stop |
| **Post-Meeting Intelligence (`intelligence/mod.rs`)** | `AppSettings::default` sets **`llm_backend = "cpu"`**; UI/user DB supports **`"cuda"` (`-ngl 99`)**; Vulkan disabled by default | Sequential after Whisper unload (`15 MiB` idle → `1,200 MiB` VRAM `1.5B` / `2,203 MiB` VRAM `3B` → `15 MiB` after unload) | `IntelligenceManager` drains/stops `TranscriptionManager` before starting `llama-server.exe`; recording/transcription commands reject starting while LLM analysis is active |

*(Summary: Not every component uses GPU—VAD and CAM++ speaker embeddings run on CPU ONNX, and dual CUDA loading (`Whisper Turbo` + `Qwen2.5-3B` translator) reaches `~3.2 GB / 4.0 GB` VRAM only while non-English translation is active, unloading back to `15 MiB` afterward.)*

---

## 4. Current Critical Issues & Active Requirements

Although supporting code has been implemented and unit-tested, **the following two core product requirements remain open pending successful multi-participant real-world Google Meet validation**:

### 1. Actual Google Meet Participant Identification
- **Observed Production Problem**:
  - Earlier real Meet sessions (`6d835698`, `bcb77cba`) displayed `Detected Participants (0)` or generic diarization labels (`Speaker 1`, `Speaker 2`, `Speaker 3`), leaked Chrome OS profile label `"Work"` across remote segments when `participants = []`, misread the local user's muted mic (`Deep Kumar`) as `is_self = false` / `mic unmuted`, and fell back to `Unknown participant` when Meet equalizer DOM pulses paused (`51s`, `82s`).
- **Implemented Code (Needs Live Multi-Participant Proof)**:
  - Upgraded DOM scraping (`[data-participant-id]`, `[data-requested-participant-id]`, People roster auto-sync, ARIA fallbacks), self-tile/mute fixes (`Turn on microphone`, `(you)`, `visual_effects`), CAM++ voice clustering (`Speaker 1`/`2` kept internal-only in DB), deterministic `sole_remote_roster` for 1-remote calls, `Unknown participant` honest fallback (`0` generic `Speaker N` exposed in UI), and SQLite `speaker_corrections` manual overrides (`0009`).
- **Remaining Outstanding Verification**:
  - [ ] Participant roster extraction & join/leave accuracy verified in live `2`-, `3`-, and `5`-person Google Meet calls.
  - [ ] Reliable mapping between mixed/pooled remote audio and actual Google Meet display names across turn switches without order guessing.
  - [ ] Multi-speaker attribution stability during overlapping speech and interruptions (CAM++ acoustic separation vs DOM lag).
  - [ ] Confirmation that unknown/ambiguous turns honestly render `Unknown participant` rather than misattributing names.
  - [ ] End-to-end manual speaker identity correction UX during/after real multi-person Meet calls.

### 2. English-Only User-Facing Transcript Output
- **Observed Production Problem**:
  - Earlier live calls using `ggml-small-q5_1` output broken Devanagari text (`"रहाँ, मेरना राज दिर्सिंगे..."`) instead of English; `ggml-large-v3-turbo-q5_0` does not support `whisper.cpp` native `-tr` (`translate=true`), emitting Hindi/garbled characters when `-tr` was tested; `Qwen2.5-1.5B` hallucinated times (`5 AM` for `"शाम 5 बजे"`) and names during translation tests.
- **Implemented Code (Needs Real-Call Ground-Truth Verification)**:
  - Added two-stage `LocalEnglishTranslator` (`qwen2.5-3b-instruct-q4_k_m` adaptive CUDA/CPU) converting Hindi, Bengali, mixed scripts, and Romanized Hinglish/Banglish into English (`segments.text`) while retaining internal source ASR in `segments.raw_text` (`Show Source ASR (Debug)` toggle, off by default).
- **Remaining Outstanding Verification**:
  - [ ] Verified Hindi-to-English accuracy on live spoken Google Meet conversations (zero Devanagari leakage, exact times/dates/names).
  - [ ] Verified Bengali-to-English accuracy on live spoken Google Meet conversations (noting `bn_short` and heavy Banglish code-switching still showed Whisper ASR errors in controlled benchmarks).
  - [ ] Mixed EN–HI and EN–BN real-call translation latency/quality measurement without dropping technical terms or commitments.

---

## 5. Verification & Test Results

> **Strict Separation Notice**: Synthetic TTS / offline WAV benchmarks validate pipeline components only and **do not** substitute for real multi-participant Google Meet testing with human speakers.

### A. Automated Unit & Integration Tests (`cargo test --lib`)
- **Latest Verified Result (2026-12-03, post final edits)**: **`39 passed; 0 failed; 3 ignored`** (`5.00 s` debug build), plus **`cargo check --tests --bins`** (`26.19 s`, 0 errors):
  - SQLite WAL/FK/busy_timeout/migration v10 (`initializes_wal_fk_busy_timeout_and_migrations`), multilingual FTS5 (`enforces_foreign_keys_and_multilingual_fts`), versioned report recovery (`persists_versioned_reports_evidence_fk_and_recovery`).
  - Diarization & correction suite: 512-pt FFT peak test, `maps_five_google_meet_participants_without_self_or_chrome_profile_bleed` (including `sole_remote_roster` 2-person test vs 5-person non-guessing guard), `persists_diarization_confidence_and_reversible_manual_correction`.
  - Language, translator & VAD tests: `detects_bengali_transliterated_in_devanagari_without_false_positiving_hindi`, `skips_clean_english_and_flags_hindi_bengali_and_hinglish`, `cleans_llm_translation_wrappers_faithfully`, Silero VAD silence/hangover/gap non-merging tests, Chrome URL normalization & WS origin/PCM bridge test (`rejects_non_extension_origin_and_streams_pcm_from_extension`).

### B. Frontend & Desktop Release Builds
- **Chrome Extension (`node --check`)**: Passed on `background.js`, `main_audio_hook.js`, `meet_content.js`.
- **Vite Production Build (`npm run build`)**: Passed (`33` modules transformed, `dist/` built in `934 ms` on `2026-12-03`).
- **Tauri Release Build (`npx tauri build --no-bundle`)**: Passed (`2 m 36 s` on `2026-12-03`, produced `apps/desktop/src-tauri/target/release/meetmind-desktop.exe`).

### C. SQLite Migrations & Audio Capture Reliability (Historical M2.1–M4.1 Preserved)
- **30-Minute Dual-Track Audio Soak (`capture_probe.exe ... both 1800`, M2.1)**: `1,800,366 ms` recorded (`86,413,312` Track A frames, `86,413,440` Track B frames), **`0` overruns / `0` dropped packets** (down from `57` / `76` pre-hardening overruns), **`361 / 361` valid WAV chunks** (`ffprobe` errors `0`), drift **`+0.22 ppm`** per track, `13.26 MB` peak RSS, `0.046%` system CPU.
- **15-Minute Live Dual-Track + Whisper Soak (`capture_probe live 905 ggml-base-q5_1`, M3)**: `182 / 182` playable WAV chunks, `0` overruns/drops, `133` persisted segments, `~237.3 MB` total RSS (`44.43 MB` capture + `192.88 MB` Whisper).
- **Crash & Forced-Kill Recovery**: Verified `crash_hold` (`13.5 s` kill → `9 / 9` recovered valid chunks) and `crash_hold_live` (`4 / 4` chunks repaired + transcribed); verified M4.1 cancellation teardown (`2.13 s`) and report version preservation (`v1`/`v3` preserved when `v4` cancelled).

### D. Controlled Audio Transcription & Translation Benchmarks (Synthetic / Pre-Recorded Only)
- **Ignored Integration Tests (`cargo test -- --ignored`, run during M5 upgrade verification)**:
  - `end_to_end_chrome_pcm_to_whisper_transcript`: **Passed** (`6` chunks injected over loopback WS → Silero VAD → CUDA Whisper, `4` EN segments emitted, `26.47 s`, `0` errors).
  - `end_to_end_sequential_whisper_and_qwen_cuda_pipeline` *(temp DB, pre-recorded `0079b0ab` WAV chunks)*: **Passed** (`65.31 s`; Whisper `large-v3-turbo-q5_0` CUDA peak `1,110 MiB` VRAM → unloaded to `15 MiB` → manual correction applied → Qwen2.5-1.5B CUDA `1,200 MiB` peak VRAM → unloaded to `15 MiB`, `completed` report).
  - `end_to_end_upgraded_multilingual_diarization_benchmark` *(synthetic Edge-TTS fixtures + `qwen2.5-3b` CUDA translation, `--release`)*: **Passed** (`385.45 s`; `15` segments on `multi_5spk_meeting` synthetic mix, all English without Indic characters, all `Unknown participant`, Azure TTS voices collapsed into `3` clusters due to shared male/female vocoder timbre whereas real human `0079b0ab` chunks separated at `0.716–0.953` intra-speaker vs `0.230–0.380` cross-speaker cosine).

**Whisper Baseline vs. Upgraded Two-Stage Pipeline (Controlled Corpus, Pre- vs Post-Upgrade)**:

| Benchmark Mode / Model | Backend | Findings & Measured Metrics |
|---|---|---|
| `ggml-tiny-q5_1` (~31 MB) | CPU (`0.136–0.195` RTF) / CUDA (`0.08` avg RTF) | Baseline avg **`91.1%` WER / `87.3%` CER** on clean+noisy EN/HI/BN suite; transliterates HI/BN into broken Latin script. |
| `ggml-base-q5_1` (~57 MB) | CPU (`0.257–0.528` RTF) / CUDA (`0.12` avg RTF) | Baseline avg **`102.2%` WER / `81.2%` CER**; emits Perso-Arabic script hallucinations on Hindi/Bengali. |
| `ggml-small-q5_1` (~181 MB) | CPU (`0.96–4.85` RTF, `366.6 MB` RSS) / CUDA (`0.75` avg RTF) | Baseline avg **`98.6%` WER / `82.2%` CER** CUDA (`76.4%` CPU); acceptable on `en_tech` (`33.3%`) & `hi_native` (`45.5%` WER / `10.0%` CER), fails Bengali (`100%–300%` WER). `-tr` distorted technical names (`"Kubernetes"` → `"Cuban Eats"`). |
| `ggml-large-v3-turbo-q5_0` (No prompt/VAD tuning) | CUDA (`-nfa`, `1.18` avg RTF) | Strong English (`10.0%` WER) & Hindi (`4.5%` WER / `2.2%` CER); unguided `auto` misclassified Bengali as `"hi"` (`bn_native`: `105.9%` WER); `-tr` flag unsupported (kept Devanagari). |
| **Upgraded: `large-v3-turbo-q5_0` CUDA (`-nfa -ac 704`) + VAD Coalesce + `qwen2.5-3b` CUDA Translate** | CUDA + CPU ONNX VAD/CAM++ | Pure English output across all 7 single cases + 15 multi-speaker turns (`1,180–3,215 MiB` VRAM). Improved ASR prior to translation: `bn_short` `300% → 20.0% WER (7.4% CER)`, `bn_native` `100% → 76.5% WER (31.6% CER)`, `en_hi_mix` `72.2% → 27.8% WER`. **Known gaps**: `bn_short` phrasing misrecognized (`"25"`), Banglish `en_bn_mix` still auto-detected as `en`/`hi`. |

**Local LLM Benchmarks (Qwen2.5-1.5B & 3B Q4_K_M — CPU vs CUDA 12.4)**:

| Model / Backend | Load Time | Peak RAM / VRAM | Measured Results |
|---|---|---|---|
| `Qwen2.5-1.5B` CPU AVX2 | `2.86 s` | `1,735.8 MB` RSS / `76 MiB` VRAM | `7/7` M4 report fixtures completed (`11.5–96.1 s`); weak BN reasoning (`"wednesday"` vs বৃহস্পতিবার) & hallucinated `"5 AM"`/`"Anindita"` when tested as translator. |
| `Qwen2.5-1.5B` CUDA (`-ngl 99`) | `19.2–29.4 s` | `~1,372–1,424 MB` RSS / `1,200–1,268 MiB` VRAM | `~17.5 tok/s` (`llama-bench` `440.59 pp128 / 101.05 tg64`), `~413–898 ms` short translation (but inaccurate times/names). |
| `Qwen2.5-3B` CPU AVX2 | `46.5 s` cold | `3,015.8 MB` RSS / `76 MiB` VRAM | Triggers OS paging on 8 GB RAM (`78.6–160.6 s` reports); `5/5` zero ungrounded items. |
| `Qwen2.5-3B` CUDA (`-ngl 99`) | `29.5–36.2 s` | `~1,785–2,277 MB` RSS / `1,972–2,216 MiB` VRAM | `~18.2 tok/s` (`207.43 pp128 / 58.91 tg64`); `0.94–3.36 s` accurate EN/HI/BN translation (`5 PM`, `Subhankar`, `Kubernetes`, `Backend Server` preserved). |

### E. Actual Google Meet Testing Status
- **Real Calls Inspected (`0079b0ab`, `6d981a3f`, `93b1348f`, `6d835698`, `8455cb5c`, `bcb77cba`)**:
  - Verified Chrome profile launch, join/stop lifecycle, `track_a` loopback WAV capture (`0` drops), CUDA GPU activation after the `60s` startup fix, and `Rajdeep Singh` + `Deep Kumar` roster detection (`Detected Participants (2) · Roster Detected`).
  - Exposed real-world attribution and translation gaps that triggered the latest `is_self` / `findMicButton` / `sole_remote_roster` / `LocalEnglishTranslator` updates.
- **Controlled Multi-Participant Google Meet Validation (`2`, `3`, and `5` live human participants)**: **Pending** — not yet verified end-to-end on the latest `2026-12-03` build across live 2-, 3-, and 5-person sessions.

---

## 6. Remaining Work (Prioritized)

### Active Priority (Milestone 5 Completion)
1. **Reliable participant-name detection**: Verify [`meet_content.js`](extensions/meetmind-chrome/meet_content.js) across `2`-, `3`-, and `5`-person Meet layouts (including minimized/off-screen tiles, Spotlight view, and mid-call joins/leaves).
2. **Actual name-to-voice attribution**: Verify live self vs. remote separation (`is_self`), 1-remote `sole_remote_roster`, multi-remote DOM/caption corroboration (`captions`, `tile_ring`, `pulse`), and sticky voice enrollment in live calls.
3. **Accurate Hindi-to-English & Bengali-to-English transcription**: Evaluate live `large-v3-turbo-q5_0` + `qwen2.5-3b` output against human ground-truth recordings for pure HI, pure BN, short utterances, and EN–HI / EN–BN code-switching.
4. **English-only user-facing transcript verification**: Confirm zero Hindi/Bengali script leaks in live `MeetAttendeePage`, `HistoryPage`, `OverviewSection`, and exported reports while keeping internal `raw_text` auditability.
5. **Real multi-participant Google Meet validation**: Conduct consenting `2`-, `3`-, and `5`-participant sessions covering joins/leaves, interruptions, overlaps, and report evidence linking.
6. **GPU stability & resource monitoring**: Verify sustained stability under combined Chrome Meet + Whisper CUDA + Qwen3B translator (`~3.2 GB / 4.0 GB` VRAM, `7.37 GiB` RAM) including graceful `-ngl 22` / CPU fallback under memory pressure.
7. **Long-duration meeting stability**: Run `30–60+ minute` live Meet soak tests (with WebRTC video + CUDA transcription + translation active) verifying zero `whisper-server.exe` / `llama-server.exe` leaks and bounded memory growth.

### Future Milestones (Planned, Not Implemented)
- **Milestone 6**: Cross-meeting commitment state machine & overdue accountability view (`origin_action_item_id` lineage, pre-meeting open-commitment surfacing).
- **Milestone 7**: Adaptive first-run CPU/CUDA hardware tuner, automated RAM/VRAM throttling guardrails, and fault-injection soak suite.
- **Milestone 8**: Windows NSIS/MSI release installer, transparent Model Manager checksums/UI, storage cleanup, and diagnostic bundle exporter.
