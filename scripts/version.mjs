import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
export const DEFAULT_REPO_ROOT = path.resolve(__dirname, "..");

/**
 * MeetMind AI SemVer pattern:
 * MAJOR.MINOR.PATCH with optional prerelease -(alpha|beta|rc).<N> (N >= 1).
 * Leading zeros in numeric components are rejected per SemVer 2.0.0.
 */
export const SEMVER_REGEX =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(alpha|beta|rc)\.([1-9]\d*))?$/;

export function validateSemver(version) {
  const trimmed = String(version ?? "").trim();
  const match = SEMVER_REGEX.exec(trimmed);
  if (!match) {
    return {
      valid: false,
      reason:
        `Invalid SemVer "${trimmed}". Expected MAJOR.MINOR.PATCH or ` +
        `MAJOR.MINOR.PATCH-(alpha|beta|rc).N (for example: 0.1.0, 0.2.0-alpha.1, 0.2.0-beta.1, 0.2.0-rc.1).`,
    };
  }
  return {
    valid: true,
    version: trimmed,
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
    core: `${match[1]}.${match[2]}.${match[3]}`,
    prerelease: match[4] ? `${match[4]}.${match[5]}` : null,
  };
}

function readJsonVersion(filePath) {
  const raw = fs.readFileSync(filePath, "utf8");
  const parsed = JSON.parse(raw);
  return { raw, parsed, version: parsed?.version ?? null };
}

function writeJsonWithLineEnding(filePath, obj, originalRaw) {
  const eol = originalRaw.includes("\r\n") ? "\r\n" : "\n";
  const trailingNewline = originalRaw.endsWith("\n") ? eol : "";
  const formatted = JSON.stringify(obj, null, 2).replace(/\n/g, eol) + trailingNewline;
  fs.writeFileSync(filePath, formatted, "utf8");
}

/**
 * Extracts the `version = "..."` field exclusively from `[package]` in Cargo.toml
 * so `[dependencies]` versions are never matched or rewritten.
 */
export function extractCargoPackageVersion(tomlText) {
  const lines = tomlText.split(/\r?\n/);
  let inPackage = false;
  for (let i = 0; i < lines.length; i++) {
    const trimmed = lines[i].trim();
    if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
      inPackage = trimmed === "[package]";
      continue;
    }
    if (inPackage) {
      const m = /^version\s*=\s*"([^"]+)"/.exec(trimmed);
      if (m) {
        return m[1];
      }
    }
  }
  return null;
}

export function replaceCargoPackageVersion(tomlText, nextVersion) {
  const eol = tomlText.includes("\r\n") ? "\r\n" : "\n";
  const lines = tomlText.split(/\r?\n/);
  let inPackage = false;
  let updated = false;

  for (let i = 0; i < lines.length; i++) {
    const trimmed = lines[i].trim();
    if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
      inPackage = trimmed === "[package]";
      continue;
    }
    if (inPackage && /^version\s*=\s*"[^"]+"/.test(trimmed)) {
      lines[i] = lines[i].replace(
        /^(\s*version\s*=\s*)"[^"]+"(.*)$/,
        `$1"${nextVersion}"$2`,
      );
      updated = true;
      break;
    }
  }

  if (!updated) {
    throw new Error("Could not find `version = \"...\"` under [package] in Cargo.toml.");
  }

  return lines.join(eol);
}

export function getTargetPaths(repoRoot = DEFAULT_REPO_ROOT) {
  return {
    versionFile: path.join(repoRoot, "VERSION"),
    packageJson: path.join(repoRoot, "apps", "desktop", "package.json"),
    packageLock: path.join(repoRoot, "apps", "desktop", "package-lock.json"),
    cargoToml: path.join(repoRoot, "apps", "desktop", "src-tauri", "Cargo.toml"),
    tauriConf: path.join(repoRoot, "apps", "desktop", "src-tauri", "tauri.conf.json"),
    cargoLock: path.join(repoRoot, "apps", "desktop", "src-tauri", "Cargo.lock"),
    chromeManifest: path.join(repoRoot, "extensions", "meetmind-chrome", "manifest.json"),
  };
}

export function readSourceVersion(repoRoot = DEFAULT_REPO_ROOT) {
  const { versionFile } = getTargetPaths(repoRoot);
  if (!fs.existsSync(versionFile)) {
    throw new Error(`Missing single version source file: ${versionFile}`);
  }
  const raw = fs.readFileSync(versionFile, "utf8").trim();
  const parsed = validateSemver(raw);
  if (!parsed.valid) {
    throw new Error(`Invalid VERSION file (${versionFile}): ${parsed.reason}`);
  }
  return parsed;
}

export function checkVersions(repoRoot = DEFAULT_REPO_ROOT) {
  const paths = getTargetPaths(repoRoot);
  const source = readSourceVersion(repoRoot);
  const expected = source.version;

  const pkg = readJsonVersion(paths.packageJson);
  const tauri = readJsonVersion(paths.tauriConf);
  const cargoRaw = fs.readFileSync(paths.cargoToml, "utf8");
  const cargoVersion = extractCargoPackageVersion(cargoRaw);

  const checks = [
    { name: "VERSION (source)", path: "VERSION", actual: expected, expected },
    { name: "package.json", path: "apps/desktop/package.json", actual: pkg.version, expected },
    {
      name: "tauri.conf.json",
      path: "apps/desktop/src-tauri/tauri.conf.json",
      actual: tauri.version,
      expected,
    },
    {
      name: "Cargo.toml [package]",
      path: "apps/desktop/src-tauri/Cargo.toml",
      actual: cargoVersion,
      expected,
    },
  ];

  if (fs.existsSync(paths.packageLock)) {
    const lock = readJsonVersion(paths.packageLock);
    const lockRootPkg = lock.parsed?.packages?.[""]?.version ?? null;
    checks.push({
      name: "package-lock.json",
      path: "apps/desktop/package-lock.json",
      actual:
        lock.version === lockRootPkg
          ? lock.version
          : `${lock.version} (packages[""]=${lockRootPkg})`,
      expected,
    });
  }

  const mismatches = checks.filter((c) => c.actual !== c.expected);

  const advisories = [];
  if (fs.existsSync(paths.chromeManifest)) {
    const chrome = readJsonVersion(paths.chromeManifest);
    if (chrome.version !== source.core) {
      advisories.push(
        `Chrome MV3 manifest (${chrome.version}) differs from core MAJOR.MINOR.PATCH (${source.core}); MV3 manifests require numeric dot-separated digits without prerelease suffixes.`,
      );
    }
  }

  if (fs.existsSync(paths.cargoLock)) {
    const lockText = fs.readFileSync(paths.cargoLock, "utf8");
    const match = /\[\[package\]\]\r?\nname = "meetmind-desktop"\r?\nversion = "([^"]+)"/.exec(
      lockText,
    );
    if (match && match[1] !== expected) {
      advisories.push(
        `Cargo.lock meetmind-desktop is "${match[1]}" (run \`cargo check\` inside apps/desktop/src-tauri to refresh after a version bump).`,
      );
    }
  }

  return {
    ok: mismatches.length === 0,
    expected,
    parsed: source,
    checks,
    mismatches,
    advisories,
  };
}

export function syncVersions(repoRoot = DEFAULT_REPO_ROOT) {
  const paths = getTargetPaths(repoRoot);
  const source = readSourceVersion(repoRoot);
  const next = source.version;
  const changed = [];

  const pkg = readJsonVersion(paths.packageJson);
  if (pkg.parsed.version !== next) {
    pkg.parsed.version = next;
    writeJsonWithLineEnding(paths.packageJson, pkg.parsed, pkg.raw);
    changed.push("apps/desktop/package.json");
  }

  if (fs.existsSync(paths.packageLock)) {
    const lock = readJsonVersion(paths.packageLock);
    let lockChanged = false;
    if (lock.parsed.version !== next) {
      lock.parsed.version = next;
      lockChanged = true;
    }
    if (lock.parsed.packages?.[""] && lock.parsed.packages[""].version !== next) {
      lock.parsed.packages[""].version = next;
      lockChanged = true;
    }
    if (lockChanged) {
      writeJsonWithLineEnding(paths.packageLock, lock.parsed, lock.raw);
      changed.push("apps/desktop/package-lock.json");
    }
  }

  const tauri = readJsonVersion(paths.tauriConf);
  if (tauri.parsed.version !== next) {
    tauri.parsed.version = next;
    writeJsonWithLineEnding(paths.tauriConf, tauri.parsed, tauri.raw);
    changed.push("apps/desktop/src-tauri/tauri.conf.json");
  }

  const cargoRaw = fs.readFileSync(paths.cargoToml, "utf8");
  const currentCargo = extractCargoPackageVersion(cargoRaw);
  if (currentCargo !== next) {
    const nextCargoRaw = replaceCargoPackageVersion(cargoRaw, next);
    fs.writeFileSync(paths.cargoToml, nextCargoRaw, "utf8");
    changed.push("apps/desktop/src-tauri/Cargo.toml");
  }

  return { version: next, changed };
}

export function setVersion(nextVersion, repoRoot = DEFAULT_REPO_ROOT) {
  const parsed = validateSemver(nextVersion);
  if (!parsed.valid) {
    throw new Error(parsed.reason);
  }
  const { versionFile } = getTargetPaths(repoRoot);
  const existingRaw = fs.existsSync(versionFile)
    ? fs.readFileSync(versionFile, "utf8")
    : "\n";
  const eol = existingRaw.includes("\r\n") ? "\r\n" : "\n";
  fs.writeFileSync(versionFile, `${parsed.version}${eol}`, "utf8");
  const syncResult = syncVersions(repoRoot);
  return { ...syncResult, sourceUpdated: true };
}

function printUsage() {
  console.log("Usage:");
  console.log("  node scripts/version.mjs check");
  console.log("  node scripts/version.mjs sync");
  console.log("  node scripts/version.mjs set <MAJOR.MINOR.PATCH[-(alpha|beta|rc).N]>");
}

function main() {
  const args = process.argv.slice(2);
  const cmd = args[0] ?? "check";

  try {
    if (cmd === "check") {
      const result = checkVersions();
      for (const item of result.checks) {
        const status = item.actual === item.expected ? "OK" : "MISMATCH";
        console.log(`[${status}] ${item.path}: ${item.actual} (expected ${item.expected})`);
      }
      for (const note of result.advisories) {
        console.log(`[NOTE] ${note}`);
      }
      if (!result.ok) {
        console.error(
          `\nVersion mismatch detected across ${result.mismatches.length} target(s). ` +
            `Run \`npm run version:sync\` (in apps/desktop) to restore alignment with VERSION (${result.expected}).`,
        );
        process.exit(1);
      }
      console.log(`\nVersion check passed: ${result.expected}`);
      return;
    }

    if (cmd === "sync") {
      const result = syncVersions();
      console.log(
        result.changed.length === 0
          ? `All target manifests already match VERSION (${result.version}).`
          : `Synchronized ${result.version} to: ${result.changed.join(", ")}`,
      );
      return;
    }

    if (cmd === "set") {
      const target = args[1];
      if (!target) {
        console.error("Missing version argument.");
        printUsage();
        process.exit(1);
      }
      const result = setVersion(target);
      console.log(`Updated VERSION to ${result.version}.`);
      if (result.changed.length > 0) {
        console.log(`Synchronized: ${result.changed.join(", ")}`);
      }
      console.log("Next: update CHANGELOG.md and run `cargo test --lib` to refresh Cargo.lock.");
      return;
    }

    console.error(`Unknown subcommand: ${cmd}`);
    printUsage();
    process.exit(1);
  } catch (err) {
    console.error(`Error: ${err.message}`);
    process.exit(1);
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(__filename)) {
  main();
}
