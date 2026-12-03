# MeetMind AI

Local-first, offline-capable AI meeting companion for Windows.

> **Current Status**: **Milestone 4.1 — Product Validation, Quality & Optional CUDA 12.4** (Implemented & Verified)  
> Dual-stream WASAPI recording (`Track A` + `Track B`), pure-Rust 16 kHz resampling (`rubato`), in-process `Silero VAD` (`ort`), live multilingual `whisper-server.exe` transcription (`ggml-tiny-q5_1` default), and evidence-backed post-meeting intelligence (`llama-server.exe` CPU AVX2 default + `Qwen2.5-1.5B-Instruct Q4_K_M`, optional GTX 1650 CUDA 12.4 + `3B`, deterministic review flagging) are active. **Milestone 5 (Google Meet AI Attendee via pure-Rust bridge + MV3 Chrome Extension)** arrives next, ahead of cross-meeting commitment tracking (Milestone 6).

---

## Tech Stack

- **Desktop Shell**: Tauri 2 (`apps/desktop/src-tauri`)
- **Frontend**: React + Vite (JavaScript / JSX only)
- **Backend**: Rust (`windows` crate WASAPI dual capture, `rubato` pure-Rust resampling, `ort` ONNX Runtime for Silero VAD, `whisper-server.exe` & `llama-server.exe` loopback sidecars)
- **Database**: SQLite via `rusqlite` (`bundled`), WAL mode, foreign keys enabled, versioned SQL migrations (`0001`–`0006`)
- **Local Models & Runtimes** (not bundled in git; downloaded/managed locally in `models/` & `engines/`):
  - `engines/whisper/Release/whisper-server.exe` (`ggml-org/whisper.cpp` `b5907`, MIT)
  - `engines/onnxruntime/onnxruntime.dll` (`1.20.1`, MIT)
  - `engines/llama/cpu/llama-server.exe` (`ggml-org/llama.cpp` `b12859`, MIT)
  - `models/silero_vad.onnx` (Silero VAD MIT)
  - `models/ggml-tiny-q5_1.bin` (Default live STT, MIT), `models/ggml-base-q5_1.bin` (Optional live STT, MIT), `models/ggml-small-q5_1.bin` (Post-meeting eval candidate, MIT)
  - `models/qwen2.5-3b-instruct-q4_k_m.gguf` & `models/qwen2.5-1.5b-instruct-q4_k_m.gguf` (Apache-2.0)

---

## Documentation

- [System Architecture](docs/architecture.md)
- [Relational Data Model](docs/data-model.md)
- [Privacy & Security](docs/privacy.md)
- [Development Roadmap](docs/development-roadmap.md)
- [Development Status](DEVELOPMENT_STATUS.md)

---

## Prerequisites (Windows)

- Node.js `v22+` and `npm`
- Rust toolchain (`rustup` targeting `x86_64-pc-windows-msvc`)
- Visual Studio Build Tools (MSVC + Windows 10/11 SDK)
- Microsoft Edge WebView2 Runtime

---

## Commands to Run, Test, and Build

All desktop commands run from `apps/desktop`:

```powershell
cd apps/desktop

# 1. Install frontend dependencies
npm install

# 2. Run frontend production build (Vite)
npm run build

# 3. Run Rust unit & integration tests (SQLite, migrations, hardware, device discovery)
cd src-tauri
cargo test
cd ..

# 4. Run Tauri desktop app in development mode
npm run tauri dev

# 5. Build Tauri Windows release executable
npm run tauri build -- --no-bundle

# 6. Build full Windows installer bundles (NSIS / MSI)
npm run tauri build
```
