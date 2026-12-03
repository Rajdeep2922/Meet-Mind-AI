# Changelog

All notable changes to **MeetMind AI** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) (`MAJOR.MINOR.PATCH` with `alpha`, `beta`, and `rc` prerelease identifiers while in `0.x.x` development).

> **Release History Note**: As of `2026-12-03`, the repository is on untagged development version `0.1.0` (displayed in-app as `Local Desktop v0.1.0`), with **no published Git tags or GitHub Releases yet**. All verified repository work prior to the first tagged prerelease lives under `[Unreleased]` below. Every future tagged release will record an explicit **Version**, **Release Date**, **Breaking Changes** (where applicable), and **Known Limitations**.

---

## [Unreleased]

*(Targets next release candidate; version will move out of `Unreleased` only when verified, committed, and tagged.)*

### Added
- Semantic Versioning and release automation: canonical root [`VERSION`](VERSION) (`0.1.0`), validation/sync tooling [`scripts/version.mjs`](scripts/version.mjs) (`npm run version:check`, `npm run version:sync`, `npm run version:set`), unit test suite [`scripts/version.test.mjs`](scripts/version.test.mjs), and release guide [`docs/releasing.md`](docs/releasing.md).
- Tauri 2 + React/Vite (`.js`/`.jsx`) desktop shell with bundled SQLite (`WAL`, `foreign_keys = ON`, `busy_timeout = 5000`, FTS5, versioned migrations `0001`–`0010`) and DXGI/WASAPI hardware inspection (`apps/desktop`).
- Native Windows WASAPI dual-track capture (`Track A` loopback + `Track B` microphone) via Rust `windows` crate `0.58`, QPC timeline drift tracking, `1024`-slot bounded ring queues, decoupled `2048`-slot `TimelineEventWorker`, explicit `audio_gaps` logging, and `.wav.part` crash recovery (`30-min` soak verified).
- Pure-Rust `rubato` `16 kHz` resampling, in-process Silero VAD (`silero_vad.onnx`, ONNX Runtime CPU), and managed `whisper-server.exe` (`whisper.cpp` `b5907`) live transcript persistence.
- Post-meeting Map-Reduce AI intelligence (`llama-server.exe`, `llama.cpp` `b12859`, Qwen2.5 `1.5B`/`3B`), FK-backed `evidence` verification referencing SQLite `segment_id`s, non-overwrite report versioning (`0005`), deterministic review flagging (`flag_for_review` `0006`), and fast PID cancellation (`~2.13 s`).
- Google Meet AI Attendee workflow: signed-in Chrome profile discovery, unpacked MV3 extension (`extensions/meetmind-chrome`) paired over loopback WebSocket (`127.0.0.1:47821`), prejoin camera-OFF and mic-MUTED automation, and call state tracking (`prejoin`, `waiting_for_admission`, `joined`, `rejected`, `disconnected`).
- Local speaker diarization and attribution foundations: 3D-Speaker CAM++ (`ort` CPU) voice clustering, `sole_remote_roster` attribution for 1-remote sessions, People-drawer/tile/ARIA participant scraping (`extensions/meetmind-chrome/meet_content.js`), and reversible SQLite manual speaker corrections (`speaker_corrections` `0009`).
- Two-stage local English translation pipeline (`translator.rs` using adaptive CUDA/CPU `qwen2.5-3b-instruct-q4_k_m`) preserving raw source ASR internally in `segments.raw_text` (`0010`, optional `Show Source ASR (Debug)` toggle).

### Changed
- Updated default live Whisper model in migration `0010` to `ggml-large-v3-turbo-q5_0` (CUDA with Release CPU fallback, `-nfa`, `-ac 704`), raised Silero VAD `min_silence_ms` default to `750`, enabled `translate_to_english = true`, and extended `WhisperSidecar` startup budget from `20s` to `60s`.
- Configured execution backend per component for constrained Windows hardware (RTX/GTX `4 GB` VRAM + `8 GB` RAM): CPU ONNX for Silero VAD & CAM++, CUDA/CPU for Whisper and adaptive translator, and sequential post-meeting `llama-server.exe` unloading Whisper first.
- Replaced generic `Speaker N` user-facing transcript labels with detected Google Meet participant names where supported and honest `Unknown participant` fallback otherwise.

### Fixed
- Resolved silent fallback to slow CPU Whisper inference caused when `ggml-large-v3-turbo-q5_0` CUDA cold startup (`~26.03 s`) exceeded the prior `20s` readiness timeout.
- Mitigated Chrome OS profile name leakage (`"Work"`), corrected muted local self-tile detection (`isSelf`, `Turn on microphone`, `(You)`), and bypassed Turing GTX 1650 `-nfa` Whisper slowdowns (`~62.8 s` -> `~2.4–3.9 s`/window in CUDA).
- Disabled Vulkan `llama.cpp` by default to prevent dual-GPU ICD startup hangs and blocked concurrent recording/transcription starts while post-meeting LLM extraction runs.

### Removed
- None. *(No tagged releases were published prior to adopting this changelog.)*

### Security
- Scoped Chrome companion extension (`extensions/meetmind-chrome`) strictly to `https://meet.google.com/*`.
- Enforced Chrome extension origin checks on loopback WebSocket (`127.0.0.1:47821`); no external cloud uploads or stored Gmail credentials.
- Documented Git exclusion rules (`.gitignore`) preventing accidental commits of local `.db`, `.wav`, `.log`, `engines/`, and `models/` artifacts.

### Known Issues
- **Live Multi-Participant Validation Pending**: End-to-end Google Meet testing with `2`, `3`, and `5` consenting human participants is still pending for participant roster updates, join/leave tracking, and overlap attribution on the current `2026-12-03` build.
- **Live Multilingual Translation Accuracy Pending**: Human ground-truth evaluation in live Google Meet calls for Hindi-to-English, Bengali-to-English (notably short utterances `bn_short`), and EN–HI / EN–BN code-switching has not yet been completed.
- **Mixed Remote Audio Constraint**: Desktop `join_meeting()` currently captures `TrackRole::SystemLoopback` (`"mixed_wasapi_loopback"`) alongside Chrome telemetry because Google Meet typically pools remote WebRTC streams rather than exposing isolated tracks per speaker.
- **Long-Duration Dual-CUDA Soak Pending**: Combined Chrome + Whisper CUDA + Qwen2.5-3B translation (`~3,185–3,215 MiB` / `4,096 MiB` GTX 1650 VRAM ceiling) requires a sustained `30–60+ minute` live Meet stability soak test.

---

<!--
Release Section Template (copy when cutting a tagged release):

## [0.2.0-alpha.1] - YYYY-MM-DD

### Summary / Release Notes
Brief user-facing summary of this release and readiness scope.

### Added
- ...

### Changed
- ...

### Fixed
- ...

### Breaking Changes
- None (or list schema, CLI, extension protocol, or settings breaking changes).

### Known Limitations
- ...
-->
