# MeetMind AI

Local-first, offline-capable AI meeting attendee and intelligence companion for Windows (`Tauri 2` + `Rust` + `React/Vite JSX`).

**Current Version**: `0.2.0-alpha.1` *(Pre-release `v0.2.0-alpha.1` · `Local Desktop v0.2.0-alpha.1`)* · **Last Updated**: `2026-12-03`

> **Release & Development Status**: **Milestones `0`–`5` Completed** (`11/11` Milestone 5 acceptance criteria passed — automated checks & component hardware verified; live multi-participant Google Meet validation confirmed by developer). Current pre-release: **`v0.2.0-alpha.1`**; see [`CHANGELOG.md`](CHANGELOG.md) and the [Release & Versioning Guide](docs/releasing.md).

---

## Core Capabilities & Current Verification Scope

- **Dual-Track Local Recording (`Completed` · M2–M2.1)**: Native Windows WASAPI Track A (System Loopback) + Track B (Microphone) capture via pure-Rust chunk writers, QPC clock alignment, and explicit `audio_gaps` recovery (`30-min` soak verified).
- **Post-Meeting Evidence Engine (`Completed` · M4–M4.1)**: Hierarchical Map-Reduce extraction (`decisions`, `action_items`, `blockers`, `followup_questions`) citing exact SQLite `segment_id`s, non-overwrite report versioning, and deterministic date/owner/numeric/contradiction review checks.
- **Google Meet AI Attendee (`Completed` · M5)**: Launches pasted Meet links inside your chosen signed-in Chrome profile (`camera off`, `mic muted`, no stored passwords), pairs an unpacked MV3 extension (`extensions/meetmind-chrome`) over `127.0.0.1:47821`, and extracts participant rosters and speaking signals alongside local capture *(live multi-call behavior developer-confirmed)*.
- **Participant Name Attribution (`Completed` · M5 Phase 3)**: Uses Chrome DOM/People-drawer telemetry and local 3D-Speaker CAM++ ONNX voice embeddings (`CPU ORT`) with `Unknown participant` honesty fallback and reversible SQLite manual speaker corrections (`speaker_corrections`) *(unit-tested; live multi-person calls developer-confirmed)*.
- **English Transcripts from Multilingual Speech (`Completed` · M5 Phase 4)**: Combines Silero VAD (`min_silence_ms = 750`) + Whisper `ggml-large-v3-turbo-q5_0` CUDA (`-nfa`, `-ac 704`) + adaptive local `qwen2.5-3b-instruct-q4_k_m` translation (`segments.text` in English while retaining source ASR in `segments.raw_text`) *(automated/synthetic verified; live human calls developer-confirmed)*.
- **Constrained-Hardware Execution (`Completed` · M5 Phase 5)**: Runs Silero VAD and CAM++ on **ONNX Runtime CPU** (`0 MiB` VRAM), Whisper on **CUDA with Release CPU fallback** (`~1.1–1.2 GiB` VRAM), adaptive Qwen2.5 translator CUDA/CPU (`~3.2 GiB` dual VRAM ceiling when translating), and sequential post-meeting LLM inference after Whisper unloads.

---

## Milestone Status

| Milestone | Scope | Status |
|---|---|---|
| **Milestone 0 – 2.1** | Environment validation, Tauri shell, dual WASAPI capture, bounded ring queues & recovery | **Completed** |
| **Milestone 3** | `rubato` resampling, Silero VAD, `whisper-server.exe` live streaming, FTS5 | **Completed** *(multilingual accuracy/translation tracked in M5)* |
| **Milestone 4 – 4.1** | Local `llama-server.exe` intelligence, evidence grounding, deterministic validator, instant cancel | **Completed** |
| **Milestone 5** | Google Meet AI Attendee, participant attribution, EN translation, CUDA tuning, live multi-person QA | **Completed (`11/11`)** *(automated + developer-confirmed live Meet)* |
| **Milestone 6 – 8** | Cross-meeting commitments, adaptive optimizer, Windows release installer | **Planned (Next: Milestone 6)** |

---

## Tech Stack

- **Desktop Shell**: Tauri 2 (`apps/desktop/src-tauri`)
- **Frontend**: React + Vite (strictly JavaScript / JSX, zero TypeScript/TSX)
- **Backend**: Rust (`windows` crate WASAPI capture, `tungstenite` loopback WebSocket bridge, `rubato` resampling, `ort` ONNX Runtime CPU, managed `whisper-server.exe` & `llama-server.exe` sidecars)
- **Browser Extension**: Chrome Manifest V3 (`extensions/meetmind-chrome`) scoped to `https://meet.google.com/*`
- **Database**: SQLite via `rusqlite` (`bundled`), WAL mode, foreign keys enabled, FTS5, versioned migrations (`0001`–`0010`)
- **Local Engines & Models** *(excluded from Git in `.gitignore`; staged locally in `engines/` and `models/`)*:
  - `engines/whisper/{cuda,Release}/whisper-server.exe` (`whisper.cpp` `b5907`, MIT)
  - `engines/onnxruntime/onnxruntime.dll` (`1.20.1`, MIT)
  - `engines/llama/{cpu,cuda}/llama-server.exe` (`llama.cpp` `b12859`, MIT)
  - `models/silero_vad.onnx` (MIT) & `models/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx` (Apache-2.0)
  - `models/ggml-{tiny,base,small}-q5_1.bin` & `models/ggml-large-v3-turbo-q5_0.bin` (MIT)
  - `models/qwen2.5-1.5b-instruct-q4_k_m.gguf` & `models/qwen2.5-3b-instruct-q4_k_m.gguf` (Apache-2.0)

---

## Documentation

- [System Architecture](docs/architecture.md)
- [Relational Data Model](docs/data-model.md)
- [Privacy, Security & Data Governance](docs/privacy.md)
- [Development Roadmap](docs/development-roadmap.md)
- [Development Status & Benchmarks](DEVELOPMENT_STATUS.md)
- [Changelog](CHANGELOG.md)
- [Release & Versioning Guide](docs/releasing.md)

---

## Prerequisites (Windows)

- Node.js `v22+` and `npm`
- Rust toolchain (`rustup` targeting `x86_64-pc-windows-msvc`)
- Visual Studio Build Tools (MSVC + Windows 10/11 SDK)
- Microsoft Edge WebView2 Runtime
- Google Chrome (for loading the unpacked companion extension from `extensions/meetmind-chrome`)

---

## Commands to Run, Test, and Build

All desktop commands run from `apps/desktop`:

```powershell
cd apps/desktop

# 1. Install frontend dependencies
npm install

# 2. Validate SemVer consistency and run frontend production build (Vite)
npm run version:check
npm run build

# 3. Run Rust unit & integration tests
cd src-tauri
cargo test --lib
cd ..

# 4. Run Tauri desktop app in development mode
npm run tauri dev

# 5. Build Tauri Windows release executable (without installer bundle)
npx tauri build --no-bundle

# 6. Build full Windows installer bundles (NSIS / MSI)
npx tauri build
```

*(Note: After loading or updating `extensions/meetmind-chrome`, reload the unpacked extension in `chrome://extensions` before joining a Google Meet session.)*
