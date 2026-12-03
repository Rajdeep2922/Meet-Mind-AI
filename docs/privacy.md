# MeetMind AI — Privacy, Security & Data Governance

## 1. Local-First Guarantees

1. **Local Processing & Zero Cloud AI Uploads**: Audio recording, voice activity detection, transcription, and LLM summarization/extraction execute 100% locally on the user's Windows device (`whisper-server.exe`, `Silero VAD`, `llama-server.exe`). No third-party cloud transcription or LLM APIs are used.
2. **Zero Hidden Telemetry**: MeetMind contains no background telemetry, analytics beacons, or hidden external uploads.
3. **Existing Logged-In Chrome Profile & Explicit Arming (No Stored Passwords — Milestone 5)**: When joining Google Meet calls, MeetMind opens the link inside the user's chosen existing logged-in Chrome profile (`chrome.exe --profile-directory=...`) rather than asking for credentials. MeetMind **never** asks for, handles, or stores Gmail passwords or cookies in SQLite, only activates tab capture/joining when explicitly armed by the user in MeetMind, joins with camera OFF and microphone MUTED by default, and respects host admission/denial controls without attempting bypasses.

---

## 2. Explicit Recording & Consent Controls

- **Explicit User Action Required**: Audio capture (both WASAPI loopback and microphone) starts **only** when the user explicitly clicks **Start Meeting Assistant**. Never auto-record on app launch or meeting detection.
- **Persistent Active Indicator**: Whenever recording or paused-with-session-open is active, both the navigation sidebar pill (`REC` / `PAUSED` + elapsed timer) and the live Meeting Capture workspace display an unmistakable active status indicator, selected device names, and live audio level meters.
- **Participant Consent Reminder**: By default (`require_consent_ack = true`), MeetMind enforces an explicit participant consent acknowledgment checkbox before enabling **Start Meeting Assistant**, reminding the user that local laws and workplace policies may require notifying participants before recording.
- **Path & Data Minimization in UI**: Recorded WAV chunks (`track_a` and `track_b`) remain strictly on local disk; frontend inspection views expose chunk filenames, playback blobs, `audio_gaps` metadata, and integrity diagnostics without unnecessarily exposing full internal user-directory paths. Users can delete any meeting (removing both SQLite records and on-disk WAV folders). Diagnostic CLI/soak probes (`capture_probe`) operate strictly on local directories with zero network calls.

---

## 3. Data Storage, Isolation & Deletion

- **Separation of Concerns**:
  - Application configuration (`settings` table) is separated from meeting content (`meetings`, `segments`, audio files on disk).
  - User-selectable storage root (e.g., `D:\MeetMindData`) allows keeping large audio files off the `C:\` OS drive.
- **User-Controlled Deletion**:
  - Users can delete individual audio tracks (e.g., purge raw WAVs after verifying transcript), single meetings (cascading SQLite rows + securely unlinking disk files), or clear all local history.
- **Safe Logging**:
  - Application diagnostic traces record device errors, queue transitions, VAD/inference timings, and memory metrics, **never** uploading raw transcript text or user conversation quotes to external servers. Local SQLite `segments` and `segments_fts` store user transcripts strictly in local AppData storage.
- **Pure-Rust Resampling & Local AI Sidecars**:
  - Live resampling to 16 kHz mono uses pure-Rust `rubato` and in-process `Silero VAD` (`silero_vad.onnx`, MIT) + local `whisper-server.exe` sidecar (`127.0.0.1`, MIT). Any system `ffmpeg`/`ffprobe` binary on the developer machine is used only for offline verification and is never bundled.
  - Post-meeting intelligence (`llama-server.exe`, MIT, with `Qwen2.5-3B-Instruct Q4_K_M` / `Qwen2.5-1.5B-Instruct Q4_K_M`, Apache-2.0) binds strictly to `127.0.0.1:<ephemeral_port>`, executes offline with zero external LLM APIs, unloads Whisper before starting and terminates cleanly after completion or cancellation.
  - GGUF model downloads are strictly user-initiated (`download_llm_model` / `cancel_llm_download`) with live progress, atomic cancellation cleanup (removing partial `.part` files), `Content-Length` check, and `GGUF` magic-header validation. Users delete both meetings and all associated reports/decisions/action items/blockers/evidence atomically via SQLite `ON DELETE CASCADE`.

---

## 4. Model Downloads & Supply Chain Transparency

- Models are **not** downloaded silently in the background.
- The **Model & AI Settings** screen displays:
  - Model name, quantization, disk size, estimated RAM/VRAM requirement, and **exact software/model license** (e.g., MIT, Apache-2.0).
  - Download source URL and SHA-256 checksum verification before activation.
- Once models are downloaded, the entire recording and AI pipeline operates completely offline.

---

## 5. Account Sessions & Security

- MeetMind local recording & post-meeting AI stages require no API keys or external accounts.
- For Milestone 5 Google Meet attendance, dedicated AI Google account authentication happens interactively inside Chrome's isolated `user-data-dir` profile managed locally by the user. Passwords or recovery secrets must **never** be stored in plaintext SQLite or configuration files. Any future optional export tokens must use **Windows Credential Manager** via a native Rust keyring crate.
