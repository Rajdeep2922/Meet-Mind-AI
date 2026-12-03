# Changelog

All notable changes to **MeetMind AI** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) (`MAJOR.MINOR.PATCH` with `alpha`, `beta`, and `rc` prerelease identifiers while in `0.x.x` development).

> **Release History Note**: Latest pre-release is **`v0.2.0-alpha.1`** (`2026-12-03`, `alpha` channel). Every tagged release records an explicit **Version**, **Release Date**, **Breaking Changes** *(where applicable)*, and **Known Limitations**.

---

## [Unreleased]

*(Future changes beyond `0.2.0-alpha.1` will be tracked here.)*

---

## [0.2.0-alpha.1] - 2026-12-03

*Pre-release (`alpha` channel). Milestone 5 closure combines independently verified repository tests/builds with developer-confirmed real-world Google Meet validation.*

### Added
- Google Meet Chrome companion extension (`extensions/meetmind-chrome`) scoped strictly to `https://meet.google.com/*` with signed-in profile launching (`Default`, `Profile N`), privacy-first prejoin defaults (`camera off`, `mic muted`), and admission state tracking (`prejoin`, `waiting_for_admission`, `joined`, `rejected`, `disconnected`).
- Desktop-to-extension loopback WebSocket bridge (`127.0.0.1:47821`) streaming Google Meet call telemetry (`participantEntries`, `activeSpeaker`, `speakerSource`, `webrtcTrackIds`, `webrtcSsrcs`) and optional `16 kHz` `i16le` PCM frames.
- Dual-stream Windows WASAPI (`Track A` system loopback + `Track B` microphone) and Google Meet audio capture pipeline (`windows` `0.58`, QPC drift tracking, `1024`-slot bounded ring queues, `TimelineEventWorker`, explicit `audio_gaps`, `.wav.part` crash recovery, `rubato` `16 kHz` resampling, in-process Silero VAD `min_silence_ms = 750`).
- Live CUDA-accelerated Whisper transcription (`ggml-large-v3-turbo-q5_0` via `whisper-server.exe` CUDA with Release CPU fallback, `60s` startup timeout).
- Local speaker identification and attribution combining Chrome DOM/People-drawer telemetry, 3D-Speaker CAM++ ONNX voice embeddings (`ort` CPU), `sole_remote_roster` for 1-remote calls, and honest `Unknown participant` fallback on uncorroborated or overlapping turns.
- Reversible inline cluster-wide and single-segment manual speaker corrections and renaming (`speaker_corrections` `0009`).
- Local English translation pipeline (`LocalEnglishTranslator` via adaptive `qwen2.5-3b-instruct-q4_k_m` CUDA/CPU) supporting Hindi, Bengali, and Romanized Hinglish/Banglish code-switching while retaining internal source ASR in `segments.raw_text` (`0010`, optional `Show Source ASR (Debug)` toggle).
- Meeting transcript persistence, SQLite WAL + FTS5 history search (`0001`–`0010`), and Map-Reduce post-meeting intelligence (`llama-server.exe`, evidence-linked decisions/action items/blockers/follow-ups, non-overwrite report versioning, deterministic `flag_for_review` checks, fast PID cancellation).
- Semantic Versioning tooling and documentation: root [`VERSION`](VERSION), [`scripts/version.mjs`](scripts/version.mjs) (`npm run version:check` / `version:sync` / `version:set`), [`scripts/version.test.mjs`](scripts/version.test.mjs), [`CHANGELOG.md`](CHANGELOG.md), and [`docs/releasing.md`](docs/releasing.md).

### Changed
- Improved Chrome Google Meet participant detection across tile containers, `[role="listitem"]` People drawer roster syncing, accessibility labels, and local self-tile mute inspection.
- Strengthened speaker attribution safeguards to exclude Chrome OS profile labels (`"Work"`), hide generic `Speaker 1`/`Speaker 2` labels from normal transcript UI, and revert conflicting cluster assignments conservatively to `Unknown participant`.
- Tuned Whisper live defaults (`-nfa`, `-ac 704`), Silero VAD silence/coalescing windows, and Qwen2.5-3B translation prompts/cleanup for multilingual transcripts.
- Improved local GPU/CPU workload management on constrained hardware: Silero VAD and CAM++ pinned to ONNX Runtime CPU (`0 MiB` VRAM), adaptive VRAM checks (`nvidia-smi`) for `Qwen2.5-3B` translation (`-ngl 99` / `-ngl 22` / CPU), and sequential post-meeting `llama-server.exe` inference after Whisper unloads.

### Fixed
- Resolved `20s` readiness timeout causing silent fallback to slow CPU Whisper inference when `ggml-large-v3-turbo-q5_0` CUDA cold initialization took `~26.03 s` (raised startup timeout to `60s`).
- Mitigated Chrome OS profile bleed (`"Work"`), self-tile mute misdetection (`isSelf`, `Turn on microphone`, `(You)`), and Turing GTX 1650 `-nfa` Whisper slowdowns (`~62.8 s` -> `~2.4–3.9 s`/window).
- Disabled Vulkan `llama.cpp` by default due to dual-GPU ICD hangs and enforced mutual exclusion so LLM analysis cannot run concurrently with active recording/transcription.

### Removed
- None.

### Security
- Chrome companion extension scoped strictly to `https://meet.google.com/*`; WebSocket bridge (`127.0.0.1:47821`) enforces extension origin checks; zero Gmail passwords stored or requested; local-first execution with `.gitignore` safeguards excluding `.db`, `.wav`, `engines/`, and `models/`.

### Known Issues
- **Multilingual Speech Recognition Nuance**: Live Google Meet translation and transcription across Hindi, Bengali (especially very short utterances `bn_short`), and dense Hinglish/Banglish code-switching can still exhibit occasional word errors, accent substitutions, or language-tag edge cases; manual editing/speaker correction and `segments.raw_text` debug inspection remain available.
- **Constrained Hardware Limits (`4 GB` VRAM / `8 GB` RAM)**: Combined Whisper CUDA + `Qwen2.5-3B` translation peaks near `~3,185–3,215 MiB` / `4,096 MiB` VRAM on GTX 1650 and automatically steps down (`-ngl 22` / CPU fallback) under heavy VRAM pressure, trading latency for stability.
- **Mixed Remote Audio Delivery**: Google Meet typically delivers remote participants as a pooled/mixed stream (`TrackRole::SystemLoopback` `"mixed_wasapi_loopback"` with Chrome DOM/WebRTC telemetry) rather than guaranteed isolated per-speaker audio tracks; overlapping simultaneous speech without clear DOM dominance defaults honestly to `Unknown participant`.
- **Alpha Channel Scope**: `0.2.0-alpha.1` is an early pre-release ahead of Milestone `6`–`8` (cross-meeting commitments, automated hardware tuning wizard, and signed Windows installer bundles).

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
