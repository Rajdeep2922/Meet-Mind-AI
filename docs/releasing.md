# MeetMind AI — Release & Versioning Guide

This guide defines the Semantic Versioning policy, single-source version synchronization tooling, changelog maintenance rules, and step-by-step release procedure for **MeetMind AI**.

---

## 1. Versioning Policy

MeetMind AI follows [Semantic Versioning 2.0.0](https://semver.org/):

```text
MAJOR.MINOR.PATCH[-PRERELEASE]
```

### Current Series (`0.x.x`)

Until MeetMind AI reaches its first stable public `1.0.0` release, all releases remain in the **`0.x.x` development series** (`0.1.0`, `0.2.0-alpha.1`, `0.2.0-beta.1`, `0.2.0-rc.1`, `0.2.0`, etc.).

### When to Increment Each Number

| Component | Rule | MeetMind AI Examples |
|---|---|---|
| **`MAJOR`** (`X.0.0`) | Incompatible API/data-model breaking changes, or graduation to the first public stable release (`1.0.0`). | `0.x.y` -> `1.0.0` (first stable public release); `1.0.0` -> `2.0.0` (breaking DB/extension protocol rewrite). |
| **`MINOR`** (`0.Y.0`) | New user-facing features or significant backward-compatible architecture/pipeline upgrades. | `0.1.0` -> `0.2.0-alpha.1` (adding Milestone 5 AI Attendee, CAM++ diarization, two-stage English translation, CUDA pipeline). |
| **`PATCH`** (`0.Y.Z`) | Backward-compatible bug fixes, stability patches, prompt/validator fixes, or documentation fixes inside a release line. | `0.2.0` -> `0.2.1` (fixing a Chrome selector regression, sidecar timeout bug, or packaging fix). |

> **Critical Rule — Milestones Are NOT Software Versions**:
> Milestone labels (`Milestone 5`, `Milestone 6`, `M4.1`) track engineering scope in [`docs/development-roadmap.md`](development-roadmap.md). Never bump `VERSION` purely because work moves into a new milestone, and never use milestone identifiers such as `v5` or `M5` as Git tags or package versions.

---

## 2. Prerelease Naming Convention

MeetMind AI supports three SemVer prerelease identifiers during validation before promoting a `MINOR` or `MAJOR` release:

| Identifier | Meaning & Entry Gate | Examples |
|---|---|---|
| **`-alpha.N`** | Feature-complete in code and automated tests pass; real-world hardware or multi-participant QA is still underway. Expected for early tester builds. | `0.2.0-alpha.1`, `0.2.0-alpha.2` |
| **`-beta.N`** | Major core workflows validated in real Google Meet sessions; edge-case bugs, long-duration stability, and UI polish remain under test. | `0.2.0-beta.1`, `0.2.0-beta.2` |
| **`-rc.N`** | Release candidate frozen for final regression verification and Windows installer sanity checks (`1`+ final pass, no known blocker regressions). | `0.2.0-rc.1`, `0.2.0-rc.2` |
| *(none)* | Promoted stable `MAJOR.MINOR.PATCH` release passing full release acceptance gates. | `0.2.0`, `0.2.1`, `1.0.0` |

*Prerelease counters always start at `1` (`alpha.1`, never `alpha.0`).*

---

## 3. Single Source of Truth & Version Sync Tooling

The desktop app reads its runtime display version (`Local Desktop v...`) from `CARGO_PKG_VERSION` inside `apps/desktop/src-tauri/Cargo.toml`, while Vite/npm reads `apps/desktop/package.json` and Tauri bundler reads `apps/desktop/src-tauri/tauri.conf.json`.

To keep all manifests synchronized without adding third-party dependencies:

- **Single Source of Truth**: [`VERSION`](../VERSION) at the repository root (currently `0.1.0`).
- **Sync & Validation Script**: [`scripts/version.mjs`](../scripts/version.mjs) checks and updates:
  1. `VERSION` (canonical source)
  2. `apps/desktop/package.json`
  3. `apps/desktop/package-lock.json` (root package entries)
  4. `apps/desktop/src-tauri/tauri.conf.json`
  5. `apps/desktop/src-tauri/Cargo.toml` (`[package]` `version` only — `[dependencies]` are never modified)

### Version Commands (PowerShell, run inside `apps/desktop`)

```powershell
cd d:\Meet-Mind-AI\apps\desktop

# Verify all manifests match VERSION (exits non-zero on drift or invalid SemVer)
npm run version:check

# Re-align all manifests with root VERSION if any file drifted
npm run version:sync

# Set a new version across VERSION + package.json + package-lock.json + tauri.conf.json + Cargo.toml
npm run version:set -- 0.2.0-alpha.1
```

You can also test the versioning script logic itself from the repository root:

```powershell
cd d:\Meet-Mind-AI
node --test scripts/version.test.mjs
```

### Platform Notes (Chrome Extension & Windows Installers)

- **Chrome MV3 Extension (`extensions/meetmind-chrome/manifest.json`)**: Chrome requires numeric dot-separated digits (`0.1.0`, `0.2.0`) and **rejects** SemVer prerelease suffixes like `-alpha.1`. `npm run version:check` prints an informational notice if `manifest.json` differs from the `MAJOR.MINOR.PATCH` core; update `manifest.json` (and matching `extension_hello` version if needed) only with numeric `MAJOR.MINOR.PATCH` when releasing extension updates.
- **Windows Installers (`NSIS` vs `WiX MSI`)**: WiX MSI requires strictly numeric `ProductVersion` identifiers (`optional pre-release identifier in app version must be numeric-only... for msi target`) and rejects `-alpha.N` / `-beta.N` / `-rc.N` suffixes unless `bundle.windows.wix.version` is overridden. Therefore, build prereleases (`-alpha`, `-beta`, `-rc`) with **`npx tauri build --bundles nsis`** (verified producing `MeetMind AI_0.2.0-alpha.1_x64-setup.exe`), and use `npx tauri build` (NSIS + MSI) on numeric `MAJOR.MINOR.PATCH` releases.

---

## 4. Changelog Maintenance (`CHANGELOG.md`)

[`CHANGELOG.md`](../CHANGELOG.md) is maintained alongside every meaningful change:

1. During regular development, add bullet points under `## [Unreleased]` using the standard headings:
   - `Added`
   - `Changed`
   - `Fixed`
   - `Removed`
   - `Security`
   - `Known Issues`
2. Never add fabricated release dates or claim unverified features as working; distinguish automated/synthetic passes from real multi-participant Google Meet verification.
3. When cutting a release `X.Y.Z` (or `X.Y.Z-alpha.N`):
   - Create a new heading directly below `## [Unreleased]`:
     `## [0.2.0-alpha.1] - YYYY-MM-DD`
   - Move only the completed/included entries from `[Unreleased]` into that release heading.
   - Always include **User-facing changes** (`Added`/`Changed`/`Fixed`), **Important fixes**, **Breaking Changes** (state `None` if none), and **Known Limitations** (`Known Issues`).
   - Leave an empty `## [Unreleased]` section at the top ready for subsequent work.

---

## 5. Step-by-Step Release Procedure

Follow these 13 steps in order for every release:

1. **Complete & Test Intended Changes**: Ensure all code, UI, extension, and documentation updates for the target release are complete and manually checked on target Windows hardware.
2. **Update `CHANGELOG.md`**: Finalize entries for the release with accurate date (`YYYY-MM-DD`), fixes, breaking changes (if any), and honest known limitations.
3. **Select the SemVer Increment**: Choose the exact SemVer string (`MAJOR.MINOR.PATCH` or `-alpha.N` / `-beta.N` / `-rc.N` prerelease) using Sections 1–2.
4. **Update & Validate Version Values**:
   ```powershell
   cd d:\Meet-Mind-AI\apps\desktop
   npm run version:set -- 0.2.0-alpha.1
   npm run version:check
   ```
   Also update [`README.md`](../README.md) and [`DEVELOPMENT_STATUS.md`](../DEVELOPMENT_STATUS.md) so documented current version and release status match [`VERSION`](../VERSION).
5. **Run Frontend Build**:
   ```powershell
   cd d:\Meet-Mind-AI\apps\desktop
   npm run build
   ```
6. **Run Rust Tests** *(also updates `src-tauri/Cargo.lock` with the new `Cargo.toml` version)*:
   ```powershell
   cd d:\Meet-Mind-AI\apps\desktop\src-tauri
   cargo test --lib
   ```
   And run extension syntax check + version script tests from repo root:
   ```powershell
   cd d:\Meet-Mind-AI
   node --check extensions/meetmind-chrome/background.js
   node --check extensions/meetmind-chrome/main_audio_hook.js
   node --check extensions/meetmind-chrome/meet_content.js
   node --test scripts/version.test.mjs
   ```
7. **Run Tauri Release Build**:
   ```powershell
   cd d:\Meet-Mind-AI\apps\desktop
   # Verify release executable compiles cleanly:
   npx tauri build --no-bundle
   # For prereleases (-alpha / -beta / -rc), build NSIS setup installer:
   npx tauri build --bundles nsis
   # For stable MAJOR.MINOR.PATCH releases, build both NSIS & MSI installers:
   npx tauri build
   ```
8. **Review Git Changes**:
   ```powershell
   cd d:\Meet-Mind-AI
   git status
   git diff --check
   git diff
   ```
   Confirm zero unintended binary, `.db`, `.wav`, `engines/`, or `models/` files are staged.
9. **Commit the Release**:
   ```powershell
   git add VERSION CHANGELOG.md README.md DEVELOPMENT_STATUS.md apps/desktop/package.json apps/desktop/package-lock.json apps/desktop/src-tauri/Cargo.toml apps/desktop/src-tauri/Cargo.lock apps/desktop/src-tauri/tauri.conf.json
   git commit -m "chore(release): prepare v0.2.0-alpha.1"
   ```
10. **Create an Annotated Git Tag (`vVERSION`)**:
    *(Only after Steps 5–9 succeed!)*
    ```powershell
    git tag -a v0.2.0-alpha.1 -m "Release MeetMind AI v0.2.0-alpha.1"
    ```
11. **Push Commit and Tag**:
    ```powershell
    git push origin main
    git push origin v0.2.0-alpha.1
    ```
12. **Create a Corresponding GitHub Release**:
    - On GitHub (`Releases -> Draft a new release`), select the existing tag `v0.2.0-alpha.1`.
    - Title it `MeetMind AI v0.2.0-alpha.1` and paste the exact matching section from [`CHANGELOG.md`](../CHANGELOG.md).
    - Check **"Set as a pre-release"** for any `-alpha`, `-beta`, or `-rc` tag; leave unchecked only for stable `X.Y.Z` releases.
13. **Attach Windows Release Artifacts**:
    - Attach verified Windows build artifacts from `apps/desktop/src-tauri/target/release/` (such as `meetmind-desktop.exe` and `bundle/nsis/*.exe` or `bundle/msi/*.msi` installers), and include a zipped copy of `extensions/meetmind-chrome/` (excluding dev clutter) plus SHA-256 checksums (`Get-FileHash -Algorithm SHA256 <file>`) in the release notes.

---

## 6. Strict Tagging Guardrails

- **Tag Format**: Always prefix annotated tags with lowercase `v` followed immediately by the exact [`VERSION`](../VERSION) value (`v0.2.0-alpha.1`, `v0.2.0`). Lightweight tags (`git tag v...` without `-a`) are discouraged.
- **No Uncommitted Builds**: Never create a release tag before all changes are committed, built, and verified cleanly.
- **Never Rewrite Published Tags**: Once `vVERSION` is pushed or attached to a GitHub Release, **never delete, move, or `git push --force` that tag**. Doing so breaks build reproducibility and user checksum trust.

---

## 7. Rollback & Hotfix Conventions

- **Never Roll Back by Deleting a Tag**: If a published release (`e.g. v0.2.0`) ships with a regression:
  1. Immediately mark the faulty GitHub Release description with a clear warning banner pointing to the replacement release.
  2. Branch or patch forward from `main` using `git revert <bad-commit>` or apply a targeted fix.
  3. Update `CHANGELOG.md` under `Fixed` / `Known Issues`.
  4. Increment **forward**:
     - For stable releases: bump `PATCH` (`0.2.0` -> `0.2.1`).
     - For active prereleases: increment the prerelease counter (`0.2.0-alpha.1` -> `0.2.0-alpha.2`, or `0.2.0-rc.1` -> `0.2.0-rc.2`).
  5. Run Steps 4–13 cleanly and publish the new tag (`v0.2.1` or `v0.2.0-alpha.2`).
- **Out-of-Band Hotfix on an Older Release Line**: If a critical patch must ship without unreleased `main` features, branch `hotfix/v0.2.x` from the shipped tag `v0.2.0`, apply and verify the minimal fix, bump to `0.2.1`, release `v0.2.1`, and cherry-pick the fix back into `main`.
