# MeetMind AI — System Architecture

> **Status**: Milestone 0–4.1 Verified · Milestone 5 Pivoted to Google Meet AI Attendee (Pure-Rust + MV3 Chrome Extension)  
> **Target Platform**: Windows 10/11 (x86_64)  
> **Baseline Hardware Target**: Acer Nitro AN515-44 — AMD Ryzen 5 4600H (6C/12T), 8 GB DDR4-3200 (~7.37 GiB usable), NVIDIA GeForce GTX 1650 (4 GB VRAM, Driver 580.88), ~727 GiB free on `D:\` / ~127 GiB free on `C:\`.

---

## 1. Architectural Principles

1. **Local-First & Offline-Capable**: All audio capture, VAD, transcription, diarization, and LLM intelligence run locally on the user's machine. Zero mandatory cloud APIs or hidden uploads.
2. **Capture-First Reliability**: Audio recording is completely decoupled from AI inference. If Whisper, diarization, or llama.cpp stalls, crashes, or runs out of memory, both raw audio tracks continue recording uninterrupted to disk and jobs remain durable in SQLite.
3. **Dual-Stream Independence**: System audio (WASAPI loopback) and microphone audio are captured as two separate tracks on a shared monotonic clock—never mixed at capture time.
4. **Multilingual & Code-Switching Ready**: MeetMind does not assume English-only meetings or a single language per meeting. It targets **English (`en`), Hindi (`hi`), Bengali (`bn`), and other Whisper-supported languages**, preserving original spoken text without forced translation while allowing an independent `report_language`. Language detection is treated as probabilistic—never claiming perfect accuracy on short, noisy, or code-switched speech.
5. **Constrained-Memory Design (~7.37 GiB Usable RAM, 4 GB VRAM)**:
   - Never hold Whisper + Diarization + LLM resident simultaneously.
   - Use **managed native sidecar processes** for heavy C++ AI engines (`whisper.cpp`, `llama.cpp`) so OS memory and VRAM are 100% reclaimed when a stage finishes or models swap.
   - Keep live-meeting AI footprint under **~600 MB RAM** (`Silero VAD` + multilingual `Whisper tiny/base` quantized).
   - Run post-meeting refinement, diarization, and LLM extraction sequentially after the meeting ends.
6. **Evidence-Backed Intelligence**: Every extracted decision, action item, blocker, and deadline must link via foreign keys to exact transcript segments, timestamps, and verbatim evidence quotes (in the original spoken language, even if the summary is generated in another `report_language`).

---

## 2. High-Level Component Architecture

MeetMind AI combines two meeting acquisition modes feeding the same local transcription and evidence-backed intelligence engine:
1. **Primary Mode (Milestone 5+) — Google Meet AI Attendee (Existing Chrome Profile + Pure-Rust Backend)**: Because Chrome 136+ blocks `--remote-debugging-port` on Chrome's default `User Data` directory and ignores debugging flags when Chrome is already running, MeetMind opens Google Meet directly inside the user's **existing logged-in Chrome profile** (`chrome.exe --profile-directory=...`, no separate unauthenticated Chrome window and no Node.js runtime). A lightweight unpacked MV3 Chrome Extension (`extensions/meetmind-chrome`, scoped strictly to `https://meet.google.com/*`) enforces prejoin camera OFF + microphone MUTED when explicitly armed by MeetMind, tracks admission/call state (`waiting_for_admission` / `joined` / `rejected` / `disconnected`), and taps isolated remote WebRTC audio (`AudioWorklet`/MediaStream in page `"world": "MAIN"`) over a Chrome-extension-only loopback WebSocket (`127.0.0.1:47821`) directly into Rust — eliminating unrelated desktop audio bleed even on Windows 10 Build `19045` (which lacks Windows 11 Process Loopback `Build 20348+`). Note: Google announced deprecation of the Meet Media API (Oct 28, 2026; shutdown Jan 15, 2027), and the GA Meet REST API provides no live media stream.
2. **Retained Companion / Fallback Mode (M2–M2.1) — Local WASAPI Dual-Track Capture**: Direct Track A (Loopback) + Track B (Microphone) recording remains intact for manual/offline calls.

```text
+-------------------------------------------------------------------------+
|                        React + Vite Frontend (JSX)                      |
|  Dashboard | AI Attendee | Live Minutes | History & Reports | Settings  |
|                     Tauri 2 IPC (Commands & Events)                     |
+------------------------------------+------------------------------------+
                                     |
+------------------------------------v------------------------------------+
|                         Tauri 2 Rust Core (Backend)                     |
|                                                                         |
|  +---------------------------+      +--------------------------------+  |
|  | Pure-Rust Attendee Bridge |      | Hardware Profiler & SQLite     |  |
|  | Chrome Profile Picker     |      | WAL Mode · Migrations · Jobs   |  |
|  | Loopback WS (127.0.0.1)   |      +----------------+---------------+  |
|  | <- MV3 Meet Extension     |                       ^                  |
|  +-------------+-------------+                       |                  |
|                | Isolated 16 kHz PCM                 |                  |
|                v                                     |                  |
|  +-------------------------------------------+       |                  |
|  | Local Audio & Chunk Engine (Retained M2+) +-------+                  |
|  | WASAPI Fallback · Atomic WAV · rubato     |                          |
|  +--------------------+----------------------+                          |
|                       |                                                 |
|  +--------------------v----------------------------------------------+  |
|  |               Durable Job Scheduler & AI Orchestrator             |  |
|  |  Live Queue (VAD -> Whisper) | Live & Post-Meeting LLM Pipeline   |  |
|  +------+------------------------+-------------------------+---------+  |
+---------|------------------------|-------------------------|------------+
          |                        |                         |
          v                        v                         v
+-------------------+   +--------------------+   +----------------------+
| Silero VAD (ONNX) |   | whisper.cpp        |   | llama.cpp            |
| In-process (`ort`)|   | Managed Sidecar    |   | CPU AVX2 / CUDA 12.4 |
| ~2 MB model       |   | CPU (`tiny-q5_1`)  |   | `1.5B` / `3B` Q4_K_M |
+-------------------+   +--------------------+   +----------------------+
```

---

## 3. Core Subsystems

### 3.1 Desktop Shell & Frontend (`apps/desktop/src`)
- **Framework**: Tauri 2 + React + Vite (strictly JavaScript & JSX, no TypeScript/TSX, no Next.js).
- **WebView**: Windows Edge WebView2 Runtime (verified installed: `158.0.4370.45`).
- **Responsibilities**:
  - Live meeting dashboard, recording indicator, consent banner, device selectors, VU audio level meters.
  - Real-time transcript stream fed by Tauri backend events (not polling), showing minimal, unobtrusive detected-language indicators without cluttering the live workspace with configuration controls.
  - Pre-meeting / Settings language controls: automatic vs. manual language mode, preferred language hints (e.g., English, Hindi, Bengali), and report output language selection.
  - Post-meeting report viewer with per-segment detected language badges, confidence/uncertainty cues, manual language correction controls, and clickable action items/decisions jumping to supporting transcript evidence & timestamps.
  - Cross-meeting commitment state machine UI.
  - Model manager, storage inspector, and hardware benchmark screen.

### 3.2 Native Windows Audio Architecture (`src-tauri/src/audio` & `devices`)
**Library Evaluation**:
- *Evaluated `cpal` vs direct `windows` / `wasapi` crate*:
  - `cpal` abstracts away WASAPI internals, making it difficult to access `IAudioCaptureClient` QPC hardware timestamps (`pu64QPCPosition`), handle Windows loopback zero-packet silence gaps cleanly, or receive `IMMNotificationClient` device hot-plug/disconnect callbacks.
  - **Decision**: Implemented directly via the Rust `windows` crate (`0.58`) for Windows WASAPI.

**Dual-Stream Design (Implemented in Milestone 2)**:
- **Track A (System Audio)**: `IAudioClient` initialized in shared mode with `AUDCLNT_STREAMFLAGS_LOOPBACK` on the selected render endpoint (`eRender`).
  - *Truthful Loopback Idle & Silence Handling*: When no application plays audio, WASAPI loopback delivers zero packets; after 500 ms of healthy zero-packet idle, Track A closes the active chunk atomically and logs a `loopback_idle` interval rather than fabricating silence. Packets carrying `AUDCLNT_BUFFERFLAGS_SILENT` are counted in `silent_frames`, while `AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY` (after stream start) increments `dropped_packets` and logs `discontinuity` events.
- **Track B (Microphone Audio)**: `IAudioClient` initialized in shared event-driven mode (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`, with timer-driven fallback if rejected by driver) on the selected capture endpoint (`eCapture`).
  - *Bluetooth HFP Awareness*: Bluetooth headsets expose separate `Stereo` (A2DP) and `Hands-Free AG Audio` (HFP 8/16 kHz mono) endpoints. MeetMind detects endpoint format/profile changes via `IMMNotificationClient::OnPropertyValueChanged`, closes the active `audio_tracks` segment cleanly, logs `bluetooth_profile_change` / `format_changed`, and opens a new track segment in the updated native format.
- **Shared Timeline, Drift Tracking & Sync**:
  - Session creation records `qpc_origin` (`QueryPerformanceCounter`) and `qpc_frequency` (`QueryPerformanceFrequency`).
  - Capture threads convert WASAPI's 100-nanosecond `pu64QPCPosition` timestamps onto the shared session timeline via `offset_ms_from_wasapi_100ns`, faithfully capturing each endpoint's independent stream-start latency (observed `~89–95 ms` on Microphone vs `~141–253 ms` on System Loopback) so playback/alignment can anchor chunks by `start_offset_ms`.
  - `DriftTracker` measures hardware sample-clock drift against QPC over contiguous intervals ($\ge 2.0\ \text{s}$ between discontinuities): $\Delta t_{\text{QPC}} = (\text{qpc}_n - \text{qpc}_0)/10^7$, $\Delta t_{\text{dev}} = (\text{dev}_n - \text{dev}_0)/\text{sample\_rate}$, $\text{ppm} = \frac{\Delta t_{\text{dev}} - \Delta t_{\text{QPC}}}{\Delta t_{\text{QPC}}} \times 10^6$.
  - Device disconnects (`AUDCLNT_E_DEVICE_INVALIDATED` / `OnDeviceStateChanged`) and default-device switches (`OnDefaultDeviceChanged`) isolate failure to the affected track, preserve missing timeline intervals in `track_timeline_events`, and auto-reconnect without interrupting the other track.
- **Audio Storage & Crash-Safe Chunk Writer (Hardened in Milestone 2.1)**:
  - **Bounded Audio Queues (`BOUNDED_QUEUE_CAPACITY = 1024`)**: Each track (`Track A` and `Track B`) has an independent `BoundedDiskWriter` with a `1024`-packet non-blocking channel (`~10.24 s` headroom at 10 ms WASAPI cadence; `~4.0 MB` max buffered PCM per track at 48 kHz stereo `f32le`, `~8.0 MB` total dual-track) plus a bounded buffer-recycling channel (`recycle_tx`/`recycle_rx`) that eliminates steady-state heap allocations in the capture thread.
  - **Non-Blocking Flush Strategy**: `AtomicChunkWriter` writes 10-second RIFF/WAV chunks to `chunk_XXXXXX.wav.part`, flushes OS page-cache buffers every ~100 ms (`WriteFile`), patches RIFF header sizes in page cache every ~1s **without** calling synchronous `FlushFileBuffers` (`sync_data()`) mid-chunk, and calls `sync_all()` + atomic `.wav.part` → `.wav` rename once per chunk finalization. This keeps crash audio loss under ~100 ms while preventing multi-second NTFS flush stalls.
  - **Independent Timeline & Gap Worker (`TimelineEventWorker`)**: Critical timeline events (`track_timeline_events`) and structured gap intervals (`audio_gaps`) persist through an independent `2048`-slot channel (`TimelineEventHandle`), completely decoupled from audio frame queues so audio saturation can never drop gap/discontinuity/disconnect telemetry.
  - **Truthful Gap & Continuity Metadata**: On any `buffer_overrun` or mid-stream `DATA_DISCONTINUITY`, the capture worker coalesces missing frames (`starting_frame_pos`, `missing_frames`, `missing_duration_ms`, `qpc_ticks`, `reason`), records an explicit `audio_gaps` row (`genuine_silence` | `missing_audio` | `device_disconnected` | `capture_failure`), and rolls to a new `.wav` chunk tagged with `gap_before_ms` and `gap_reason`—guaranteeing every WAV chunk file is continuous for Milestone 3 transcription consumers.
  - On startup, `recover_unfinished_recordings` transitions interrupted sessions to `interrupted_recoverable`, repairs incomplete `.wav.part` headers (trimming partial frames), adopts valid orphaned `.wav` files, and flags missing files.
  - Pure-Rust resampling (`rubato`) for 16 kHz AI chunks arrives in Milestone 3; `FFmpeg` (`9.0.2-full_build`, GPLv3) remains an optional external verification/export tool only.

### 3.3 Fault-Tolerant Storage & Job Queue (`src-tauri/src/database`, `storage`, `scheduler`)
- **Database**: SQLite via `rusqlite` (`bundled` feature, WAL journal mode, `PRAGMA foreign_keys = ON`, `busy_timeout = 5000`).
- **Crash Recovery**:
  - Chunks are persisted to disk first, then registered transactionally in `audio_chunks` and `jobs` with deterministic unique IDs (`chunk_id` / `(session_id, track_id, sequence_no)`).
  - Audio capture writes raw PCM frames sequentially and updates headers/index atomically so an unexpected app kill loses at most the last in-flight OS audio buffer (<100 ms), never an entire meeting.
  - On startup, any session left in `recording` state transitions to `interrupted_recoverable`, finalizes unclosed PCM/WAV headers, and re-queues `processing` jobs back to `pending` (respecting `retry_count` / `max_retries`).

### 3.4 Hybrid AI Engine Layer (`engines/` & `src-tauri/src/pipeline`)

**Why Managed Sidecars for `whisper.cpp` & `llama.cpp` instead of in-process Rust FFI (`whisper-rs` / `llama-cpp-2`)**:
1. **Verified Environment Gap**: This machine has VS 2019 Build Tools (`MSVC 14.29.30133`) and Windows SDK `10.0.19041.0`, but **no `libclang.dll`**, **no `cmake`**, and **no CUDA Toolkit (`nvcc`)**. Rust `bindgen` crates fail without `libclang`, and CUDA 13.0 compilation typically rejects older VS 2019 toolsets.
2. **Process & Memory Isolation**: On a 7.37 GiB RAM laptop, a C++ OOM or Vulkan/GPU driver TDR crash inside an in-process FFI crate would terminate the entire Tauri app and interrupt active audio recording. A managed sidecar process (`whisper-server`/`whisper-cli` and `llama-server`/`llama-cli`) fails safely, can be restarted, and guarantees 100% RAM/VRAM release when stopped.
3. **Hardware Flexibility**: Sidecar binaries can be selected dynamically (CPU AVX2 vs Vulkan GPU on GTX 1650 vs CUDA) based on runtime benchmarks.

#### Hardware-Constrained Multilingual Model Strategy (Ryzen 5 4600H + GTX 1650 4 GB + 8 GB RAM)

> **Important**: English-only `.en` Whisper models are **not** used as defaults. All initial Whisper candidates below are **multilingual** models and remain subject to real-audio benchmarking on this machine before final selection.

- **Live Meeting Budget (must coexist with browser/Meet/Zoom in <8 GB RAM)**:
  - **VAD**: `Silero VAD v5` ONNX (~2 MB model, <30 MB runtime RAM via `ort` or lightweight native wrapper). Filters silence and short noise bursts before STT or language detection runs.
  - **Live STT Candidates (Multilingual)**: `whisper.cpp` with **`ggml-tiny-q5_1`** (~32 MB) or **`ggml-base-q5_1`** (~57 MB) (~150–350 MB process RSS). Chunk window: 5–8 seconds of voiced speech (with 0.5–1.0s overlap / VAD boundary splitting) processed sequentially across Track B (Mic) and Track A (System).
  - **Live Fallback Rule**: If `base` multilingual cannot maintain real-time latency or RAM headroom while Google Meet/Zoom is active, fall back to `tiny` multilingual or defer transcription to post-meeting—never compromise audio recording.
  - **No Live LLM**: LLM stays completely unloaded during the meeting.
- **Post-Meeting Sequential Pipeline (runs one stage at a time, unloading the previous model)**:
  1. **Audio Validation & Finalization**: Verify chunk integrity, compute acoustic echo suppression / mic-vs-loopback overlap markers.
  2. **Final Transcription Refinement**: Unload live model; evaluate `whisper.cpp` multilingual **`ggml-small-q5_1`** (~190 MB) on VAD-segmented speech. Benchmark actual RAM usage, CPU (12 threads AVX2) vs GTX 1650 (Vulkan / CUDA prebuilt), and per-language accuracy (EN / HI / BN / mixed) before making `small` the default. Do not assume `medium` or `large` models are viable on 8 GB RAM.
  3. **Speaker Diarization**:
     - Track B segments -> attributed to `Local User` (after cross-track energy comparison to filter speaker bleed).
     - Track A segments -> Silero VAD + lightweight ONNX speaker embedding (`wespeaker` / `3dspeaker` ~25–40 MB via `sherpa-onnx` or `ort`) + agglomerative clustering -> neutral labels (`Speaker 1`, `Speaker 2`, ...). Never fabricates names unless the user manually assigns them or a clear self-introduction is confirmed.
  4. **Timeline Alignment**: Merge Track A & Track B utterances into a unified chronological transcript ordered by `start_offset_ms`, preserving each segment's original language and text.
  5. **Multilingual Local LLM Intelligence (`llama.cpp`)**:
     - Unload Whisper & Diarization first!
     - **Primary Candidate**: **Qwen2.5-3B-Instruct (`Q4_K_M`, ~2.0 GB GGUF, Apache-2.0)** — selected over English-centric 3B models (`Phi-4-mini`, `Llama 3.2 3B`) because Qwen2.5 explicitly covers English, Hindi, and Bengali with strong structured JSON output at 3B scale, fitting inside GTX 1650 4 GB VRAM (with WDDM display headroom) or CPU RAM fallback.
     - **Low-Memory Fallback Candidate**: **Qwen2.5-1.5B-Instruct (`Q4_K_M`, ~1.0 GB GGUF, Apache-2.0)** for severely RAM-constrained sessions (requires separate quality benchmarking on Hindi/Bengali extraction).
     - **Optional High-Quality Evaluation Candidate**: **Qwen3-4B / Gemma 3 4B (`Q4_K_M`, ~2.5–3.0 GB)** — evaluate only if VRAM + KV cache fits safely under 4 GB WDDM limit without CPU/pagefile thrashing.
     - For long meetings (>context window), use hierarchical map-reduce chunking (windowed transcript chunks with segment IDs -> structured JSON extraction -> final synthesis in the user's chosen `report_language`), enforcing strict JSON schema with segment ID citations (`seg_123`) and verbatim quotes in the original spoken language.

#### Language Detection & Code-Switching Pipeline Design

1. **No Auto-Translation**: Always run Whisper in transcription mode (`translate = false`), preserving the original spoken language (Devanagari for Hindi, Bengali script for Bengali, Latin for English, or natural code-switched output).
2. **Auto vs. Manual & Preferred Languages**:
   - In `auto` mode, Whisper performs language identification per speech segment/window, optionally guided by user-configured `preferred_languages_json` (e.g., `["en", "hi", "bn"]`) as soft priors/scoring constraints where supported, without locking the entire meeting to one language.
   - In `manual` mode, the user forces a known single language (e.g., `hi` or `bn`) when desired for higher accuracy on noisy/accented audio.
3. **Speech-Context & Anti-Flapping Guardrails**:
   - Short or noisy clips (<2–3 seconds of voiced speech) cause unreliable Whisper language IDs. Silero VAD gates out silence/noise, and the pipeline accumulates sufficient voiced context (e.g., >=3–5 seconds or utterance-bounded windows) before running language ID.
   - Hysteresis / smoothing prevents oscillating language tags on brief interjections ("ok", "haan", "achha").
   - **Explicit Uncertainty**: If language probability falls below a calibrated confidence threshold or audio is too short/noisy, store `detected_language = NULL` (`unknown`) and record the low `language_confidence`—never fabricate a language tag.
4. **Code-Switching Limitations (Known Risks)**:
   - Whisper decodes each window under a single language token; rapid intra-sentence code-switching (Hinglish / Banglish) may be transcribed with mixed scripts, phonetic English transliteration, or minor word drops—especially in `tiny` and `base` multilingual models.
   - `tiny` and `base` multilingual models historically exhibit significantly higher Word/Character Error Rates on Hindi and especially Bengali compared to English. Actual per-language benchmarks are mandatory in Milestone 3/4 before claiming reliable support.
   - Users can manually correct `detected_language` per segment in the transcript UI.

- **Hardware-Constrained Audio/Echo Guardrails**: `IMMNotificationClient`, `DriftTracker`, `AudioGap` preservation, and `AudioInspector` keep Track A and Track B strictly separated on shared QPC time.

---

### 3.5 Live Transcription Pipeline Architecture & Data Flow (Milestone 3)

Milestone 3 adds live, capture-isolated multilingual transcription without modifying or slowing WASAPI capture callbacks or `BoundedDiskWriter`.

```text
  Track A / Track B Capture Workers (WASAPI + QPC)
       │  (1024-slot non-blocking ring channel — NEVER waits on AI)
       ▼
  BoundedDiskWriter (atomic .wav.part -> .wav finalization + SQLite audio_chunks)
       │  non-blocking try_send(ChunkReadySignal) onto bounded(64) queue
       │  + 750 ms SQLite sweep fallback for finalized un-transcribed chunks
       ▼
  TranscriptionScheduler
       ├─ Checks track continuity & audio_gaps (NEVER merges across gaps)
       ├─ Pure-Rust downmix + rubato resampling -> 16,000 Hz mono f32
       ├─ In-process Silero VAD (ort, 512-sample = 32 ms frames, per-track RNN state)
       ├─ Bounded per-track speech carryover tail (<= 8 s max; flushed on gap/stop)
       │  enqueues VoicedWindow onto bounded(32) SpeechWindowQueue (~24 MB ceiling)
       ▼
  WhisperSidecarWorker (whisper-server.exe on 127.0.0.1:<ephemeral_port>)
       ├─ HTTP POST /inference (verbose_json, translate=false, temperature=0.0)
       ├─ Auto / Manual / Preferred language scoring + hysteresis + NULL on uncertain
       ├─ Persists jobs + segments (with track_id, chunk_id, start/end_offset_ms) to SQLite
       └─ Emits Tauri events: transcription://segment & transcription://status
```

#### 1. Input Audio Format & Pure-Rust Resampling
- Capture tracks record in each Windows endpoint's native mix format (`44.1 kHz` / `48 kHz` / `8 kHz`–`16 kHz` Bluetooth HFP, 1–8 channels, `f32le` or `i16le` RIFF/WAV).
- `TranscriptionScheduler` reads finalized continuous WAV chunks via `hound`/RIFF reader, normalizes integer PCM (`i16`) to `f32` in `[-1.0, 1.0]`, downmixes multi-channel audio cleanly to mono by channel averaging, and resamples in pure Rust via `rubato` (`FFT`/`Sinc` resampler) to strict **`16,000 Hz` mono `f32`**.
- Resampler instances are maintained per track and **reset immediately** on any sample-rate/format switch or continuity break (`gap_before_ms > 0` or `!is_continuous`).

#### 2. Silero VAD Segmentation Parameters
- **Engine**: In-process `Silero VAD` ONNX (`silero_vad.onnx`, MIT, ~2.2 MB) running on CPU via `ort`.
- **Framing**: `512` samples (`32 ms` @ 16 kHz) per step (+ 64-sample context + `[2, 1, 128]` recurrent state carried across consecutive frames within continuous chunks and zero-reset at every gap).
- **Default Thresholds** (user-configurable in Settings):
  - `speech_threshold`: **`0.50`** (hysteresis release threshold: **`0.35`**)
  - `min_speech_duration_ms`: **`250 ms`** (rejects transient clicks/keystrokes)
  - `min_silence_duration_ms`: **`450 ms`** (splits natural conversational turns without chopping brief pauses)
  - `speech_pad_ms`: **`120 ms`** pre-roll and post-roll hangover padding
  - `max_speech_window_ms`: **`12,000 ms` (`12 s`)** ceiling so continuous monologues still stream segments in bounded time (`500 ms` tail overlap carried only when splitting inside a continuous voiced run)
- Chunks containing zero VAD-active windows complete as `'done'` cleanly without invoking Whisper.

#### 3. Whisper Chunk Window, Carryover & Overlap Behavior
- **10 s Finalized Chunk Cadence + Bounded Carryover**: Reading finalized `.wav` chunks guarantees zero file-read races with `BoundedDiskWriter` while `<= 8 s` (`<= 512 KB`) per-track carryover coalesces utterances straddling a chunk boundary whenever continuity holds.
- **Hot Sidecar Reuse**: `whisper-server.exe` (`ggml-org/whisper.cpp`, MIT) keeps weights loaded on loopback `127.0.0.1:<port>`, eliminating per-window cold load overhead. Process crashes or HTTP timeouts (>30 s) auto-restart the sidecar cleanly without interrupting WASAPI audio capture.

#### 4. Bounded Queues & Backpressure Behavior
- **Stage 1 (`ChunkReadyQueue`)**: `crossbeam_channel::bounded(64)` (~12 KB) using non-blocking `try_send` from `BoundedDiskWriter`; disk writing never pauses if scheduling lags.
- **Stage 2 (`SpeechWindowQueue`)**: `crossbeam_channel::bounded(32)` (~24 MB worst-case PCM cap).
- **Overflow / Delay Handling**:
  - Raw audio files (`audio_chunks`) are **never dropped** when AI inference lags.
  - When `SpeechWindowQueue` is full (`32` queued windows), newly scanned chunks mark their SQLite job `'deferred'` (`deferredChunks += 1`, emitting `state = "delayed"` + `processingDelayMs` to the UI) rather than growing memory unboundedly. Deferred chunks drain automatically when CPU load drops or post-meeting.

#### 5. Language Detection Flow, Code-Switching & Uncertainty Rules
- **`translate = false` Always**: Output preserves the speaker's original language and native script (Latin / Devanagari / Bengali script / mixed code-switching). Never silently translated to English.
- **Auto vs. Manual Modes**:
  - `manual`: Passes `-l <preferred_languages[0]>` explicitly to Whisper for deterministic single-language decoding.
  - `auto`: Uses Whisper's per-window `language=auto` probabilities (`language_probabilities` in `verbose_json`).
- **Anti-Flapping & Priors**:
  - Clips shorter than `2,500 ms` voiced speech (or `< 3` tokens) cannot flip a track's active language unless detection probability `>= 0.80`.
  - User `preferred_languages` receive a mild scoring prior (`+0.10`), and the track's previous confident language receives sticky hysteresis (`+0.12`) to prevent flapping on brief interjections (`"ok"`, `"haan"`, `"achha"`), while allowing sustained multi-second language shifts (`>= 0.58`).
- **Explicit Uncertainty (`NULL` / `unknown`)**: If top calibrated probability `< 0.50`, or voiced duration `< 1,200 ms` with probability `< 0.65`, or `no_speech_prob > 0.75`, `segments.detected_language` is stored as **`NULL`** (displayed as `unknown`) along with numeric `language_confidence`.

#### 6. Gap-Aware Handling & Non-Merging Rules
- Two adjacent chunks `chunk[n-1]` and `chunk[n]` on the same track are treated as continuous **only** if all conditions hold:
  1. `chunk[n].is_continuous == true`
  2. `chunk[n].gap_before_ms == 0` and `chunk[n].gap_reason.is_none()`
  3. `|chunk[n].start_offset_ms - chunk[n-1].end_offset_ms| <= 20 ms` and no `audio_gaps` row intersects `(chunk[n-1].end_offset_ms, chunk[n].start_offset_ms)`
- On any discontinuity (`missing_audio`, `device_disconnected`, `loopback_idle`, `bluetooth_profile_change`, `paused`), any buffered carryover tail is transcribed immediately up to `chunk[n-1].end_offset_ms`, VAD/resampler states reset, and segments adjacent to a gap carry `is_gap_interrupted = true` so timeline breaks stay transparent.
- **Timeline Mapping**: Each decoded Whisper sub-segment `[s.start, s.end]` maps to `start_offset_ms = window_start_ms + (s.start * 1000.0).round()` and `end_offset_ms`, strictly clamped to `[chunk_min_offset_ms, chunk_max_offset_ms]` so transcript timestamps never span missing audio intervals.

#### 7. UI Event Stream & SQLite Persistence Flow
- **SQLite**: Session start creates an active `transcripts` row (`pass_type = 'live'`, `is_active = 1`). Every finalized non-empty utterance writes transactionally into `segments` (automatically indexed by `segments_fts`) and updates `jobs` (`job_type = 'transcribe_live'`).
- **Tauri Events**:
  - `transcription://segment`: Streams new `TranscriptSegmentDto` rows to the Live Workspace in real time without polling.
  - `transcription://status`: Publishes `LiveTranscriptionSnapshot` (`state`, `modelName`, `languageMode`, `queuedWindows`, `deferredChunks`, `droppedLiveWindows`, `lastInferenceMs`, `avgRtf`, `processingDelayMs`, `warning`, `lastError`).

---

### 3.6 Post-Meeting Intelligence Pipeline Architecture & Data Flow (Milestone 4)

Post-meeting intelligence extracts structured, evidence-linked meeting intelligence strictly after capture stops (never touching WASAPI capture or live transcription headroom).

```text
  Persisted SQLite Transcript Segments + audio_gaps + Track Roles
       │
       ▼  (Unloads active whisper-server.exe first via TranscriptionManager::stop_and_drain)
  IntelligenceManager (Single bounded worker thread,AtomicBool cancel_flag)
       ├─ Formats segments: [SEG_ID=<id> | <start>ms..<end>ms | Track A/B | lang=<lang|unknown>]
       ├─ If <= 6,500 chars: Single-pass JSON extraction (`response_format: json_object`)
       ├─ If > 6,500 chars: Hierarchical Map-Reduce (`<= 4,200`-char slices, 2-seg overlap)
       │     ├─ Map chunks extract items citing exact original SEG_IDs
       │     └─ Reduce synthesizes unified executive summary & outcomes without dropping early items
       ├─ Managed llama-server.exe sidecar (127.0.0.1:<port>, CPU AVX2 default, -c 4096)
       │     ├─ Optional CUDA 12.4 backend (`engines/llama/cuda/`, `-ngl 99`, auto-fallback to CPU on error)
       │     └─ Bounded repair: at most 1 JSON retry; immediate PID termination on cancel + cleanup
       ├─ Validator & Grounder (validator.rs · Milestone 4.1 Hardened)
       │     ├─ Rejects fabricated/missing segment_ids; re-anchors timestamps/quotes from DB
       │     ├─ Sanitizes placeholder owners/deadlines ("unknown", "TBD", "someone") -> NULL
       │     ├─ Cross-checks EN/HI/BN weekdays, deadlines, owner names, and numeric values vs evidence
       │     ├─ Downgrades unowned/tentative explicit commitments & flags shared-segment contradictions
       │     ├─ Sets `flag_for_review` (migration 0006) + `is_owner_confirmed`/`is_due_confirmed`
       │     ├─ Deduplicates decisions/actions/blockers via token Jaccard similarity (>= 0.72)
       │     └─ Appends recorded audio_gaps into gap_limitations
       └─ Atomic SQLite Commit (intelligence_repo.rs)
             ├─ Versioned meeting_reports (v1, v2, ...): failed/cancelled retries never overwrite v_prev
             └─ Writes decisions, action_items, meeting_blockers, meeting_followup_questions, evidence
```

### 3.7 Real Speaker Diarization, Multilingual Accuracy & GTX 1650 GPU Pipeline (Upgrade)

1. **Honest Remote Capture Diagnostics & Participant Tracking**:
   - In active Google Meet sessions, Meet sends mixed remote playback across pooled Chromium WebRTC receivers (`RTCRtpReceiver::getSynchronizationSources()`) and Windows WASAPI remote capture (`Track A`).
   - `main_audio_hook.js` and `meet_content.js` track participant identities (`[data-participant-id]`, `[data-requested-participant-id]`, tile fallbacks), muted-self detection (`"You"` separated cleanly via `isSelf` so muted self never hijacks remote speakers), WebRTC `trackIds`, and active `ssrcs`.
   - When multiple remote participants are present on a single mixed stream, MeetMind **never** guesses participant names by speaking order. Instead it assigns honest confidence states (`identified` | `probable` | `unknown` | `unmatched`) and neutral labels (`Speaker 1`, `Speaker 2`, ...).
2. **Local 3D-Speaker CAM++ ONNX Diarization (CPU ORT)**:
   - `src-tauri/src/transcription/diarization.rs` computes pure-Rust 512-pt FFT, 80-bin Kaldi Povey Fbank features + CMN, and runs `3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx` (`192-dim` embeddings, Apache-2.0, `92.6 ms` release mean inference on CPU) sharing the process ONNX Runtime (`ort`) environment (`0 MB` extra VRAM).
   - Supports turn splitting within long chunks (`detect_internal_turn_split`), overlap marking (`is_overlapping_speech`), and centroid clustering (`cosine >= 0.62`), while recording `evidence_json` and preserving diarization cluster IDs independently from user corrections.
   - Manual corrections (`Speaker 2 → Name` cluster-wide or single-segment) persist in SQLite (`speaker_corrections`) and remain completely reversible while keeping `original_speaker_id` and `original_speaker_name`.
3. **Multilingual Hindi / Bengali / Code-Switched Accuracy & VAD Tuning**:
   - VAD hardened (`min_silence_ms = 750`, `speech_pad_ms = 140`, `< 1.8 s` burst coalescing across `<= 1.2 s` gaps) to avoid cutting Indic pauses or triggering low-context hallucinations.
   - `language.rs` adds script/grammar heuristic `looks_like_bengali_in_devanagari` to catch Bengali transliterated into Devanagari by multilingual models and re-decode with Bengali priors, plus `build_whisper_prompt` combining `custom_vocabulary` and script anchors (`raw_text` preserved verbatim alongside loop/echo-cleaned `text`).
   - Repetition-loop and prompt-echo filters clean pathological decoding loops without modifying `raw_text`.
4. **GTX 1650 (4 GB VRAM / Turing) CUDA Scheduling & Mutual Exclusion**:
   - `whisper-server.exe` CUDA runs with `-nfa` (critical on Turing `compute_75` without Tensor Cores: reduces latency from >60s with Flash-Attn to ~2.4–3.9s on `large-v3-turbo-q5_0`) and `-ac 704` on `large`/`medium` models (~1.1 GB VRAM), with automatic fallback to `engines/whisper/Release/whisper-server.exe` on failure or `"cpu"` selection.
   - `llama-server.exe` CUDA runs `-ngl 99` (~1.2 GB VRAM for Qwen2.5-1.5B, ~2.2 GB VRAM for Qwen2.5-3B).
   - Strict sequential VRAM scheduling: `IntelligenceManager` drains and unloads `WhisperSidecar` before starting `LlamaSidecar`, and `commands/{attendee,recording,transcription}.rs` reject concurrent capture/transcription while local LLM inference is active. Live telemetry exposes NVIDIA VRAM/util (`nvidia-smi`) and child `WorkingSetSize` RAM (`Win32_System_ProcessStatus`).

---

## 4. Licensing Summary

| Component | License | Risk / Notes |
|---|---|---|
| Tauri 2 / React / Vite | MIT / Apache-2.0 | Permissive, safe for distribution. |
| SQLite (`rusqlite`) | Public Domain / MIT | Permissive. |
| `windows-rs` / `wasapi` / `rubato` / `hound` | MIT / Apache-2.0 | Permissive. |
| Silero VAD v5 | MIT | Permissive. |
| `whisper.cpp` + OpenAI Whisper models (multilingual) | MIT | Permissive. |
| `llama.cpp` | MIT | Permissive. |
| LLM Weights: Qwen2.5-1.5B / Qwen2.5-3B / Qwen3-4B | Apache-2.0 | Permissive, multilingual (EN/HI/BN); if evaluating Gemma 3, display custom Gemma Terms of Use in Model Manager. |
| `ort` / 3D-Speaker CAM++ (`3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx`) | Apache-2.0 / MIT | Permissive (`27.6 MB` local ONNX checkpoint, SHA-256 verified). |
| Installed `Gyan.FFmpeg` (`9.0.2-full_build`) | **GPL v3** | **Do NOT bundle** GPL FFmpeg inside a non-GPL installer. Keep core audio pure-Rust; treat system FFmpeg as optional external CLI only. |

---

## 5. Identified Risks & Mitigations

| Risk | Severity | Mitigation |
|---|---|---|
| **Only ~7.37 GiB usable RAM (~757 MB free observed under desktop load)** | **High** | Strict sequential post-meeting stages, sidecar process unloading, quantized multilingual `tiny`/`base` live STT, 1.5B–3B Q4 LLM, hard memory guardrails before launching inference. |
| **Multilingual `tiny`/`base` accuracy on Hindi, Bengali & code-switching** | **High** | Do not claim accuracy unverified; gate with VAD + longer speech context, allow manual/preferred language hints, evaluate `small-q5_1` post-meeting, and benchmark against real EN/HI/BN fixtures. |
| **Multilingual LLM quality asymmetry (EN vs HI/BN extraction & cross-lingual quotes)** | **Medium** | Benchmark Qwen2.5-3B Q4_K_M separately on EN, HI, BN, and mixed-language transcripts for JSON schema reliability and verbatim evidence citations before finalizing default. |
| **Missing Rust toolchain (`rustc`/`cargo`) & `cmake` on dev machine** | **Blocker for M1** | Install `rustup` (`x86_64-pc-windows-msvc`) before Milestone 1; use sidecars to avoid needing `libclang` and CUDA Toolkit (`nvcc`). |
| **GTX 1650 (4 GB VRAM) shared with Windows WDDM display** | **Medium** | Reserve ~700 MB VRAM headroom for Windows/Chrome/Meet; cap LLM context (`n_ctx=4096`) and offloaded layers; auto-fallback to CPU on OOM/error. |
| **Bluetooth HFP/A2DP profile switching & device disconnects** | **Medium** | `IMMNotificationClient` monitoring, independent per-track error handling, sample-rate agnostic resampler, clear UI warnings. |
| **Acoustic echo / mic picking up speakers** | **Medium** | Recommend headphones in onboarding; compute Track A vs Track B timestamped energy correlation to flag/suppress loopback bleed before attributing to Local User. |
