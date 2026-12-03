import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import {
  checkVersions,
  replaceCargoPackageVersion,
  setVersion,
  syncVersions,
  validateSemver,
} from "./version.mjs";

function createTempRepo(initialVersion = "0.1.0") {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "meetmind-ver-"));
  fs.mkdirSync(path.join(dir, "apps", "desktop", "src-tauri"), { recursive: true });
  fs.mkdirSync(path.join(dir, "extensions", "meetmind-chrome"), { recursive: true });

  fs.writeFileSync(path.join(dir, "VERSION"), `${initialVersion}\n`, "utf8");
  fs.writeFileSync(
    path.join(dir, "apps", "desktop", "package.json"),
    JSON.stringify({ name: "meetmind-desktop", version: initialVersion }, null, 2) + "\n",
    "utf8",
  );
  fs.writeFileSync(
    path.join(dir, "apps", "desktop", "package-lock.json"),
    JSON.stringify(
      {
        name: "meetmind-desktop",
        version: initialVersion,
        packages: { "": { name: "meetmind-desktop", version: initialVersion } },
      },
      null,
      2,
    ) + "\n",
    "utf8",
  );
  fs.writeFileSync(
    path.join(dir, "apps", "desktop", "src-tauri", "tauri.conf.json"),
    JSON.stringify({ productName: "MeetMind AI", version: initialVersion }, null, 2) + "\n",
    "utf8",
  );
  fs.writeFileSync(
    path.join(dir, "apps", "desktop", "src-tauri", "Cargo.toml"),
    [
      "[package]",
      'name = "meetmind-desktop"',
      `version = "${initialVersion}"`,
      'edition = "2021"',
      "",
      "[dependencies]",
      'tauri = { version = "2", features = [] }',
      'serde = { version = "1", features = ["derive"] }',
      "",
    ].join("\n"),
    "utf8",
  );
  fs.writeFileSync(
    path.join(dir, "extensions", "meetmind-chrome", "manifest.json"),
    JSON.stringify({ manifest_version: 3, version: "0.1.0" }, null, 2) + "\n",
    "utf8",
  );

  return dir;
}

test("validates SemVer rules including alpha/beta/rc prereleases", () => {
  assert.equal(validateSemver("0.1.0").valid, true);
  assert.equal(validateSemver("0.2.0-alpha.1").valid, true);
  assert.equal(validateSemver("0.2.0-beta.2").valid, true);
  assert.equal(validateSemver("0.2.0-rc.1").valid, true);
  assert.equal(validateSemver("1.0.0").valid, true);

  for (const invalid of ["v0.1.0", "0.2", "0.2.0-alpha.0", "0.2.0-dev.1", "01.0.0", "M5"]) {
    assert.equal(validateSemver(invalid).valid, false, `Expected invalid: ${invalid}`);
  }
});

test("detects drift across any manifest and repairs via syncVersions", () => {
  const repo = createTempRepo("0.1.0");
  try {
    assert.equal(checkVersions(repo).ok, true);

    const tauriPath = path.join(repo, "apps", "desktop", "src-tauri", "tauri.conf.json");
    fs.writeFileSync(
      tauriPath,
      JSON.stringify({ productName: "MeetMind AI", version: "0.9.9" }, null, 2) + "\n",
      "utf8",
    );

    const failed = checkVersions(repo);
    assert.equal(failed.ok, false);
    assert.equal(failed.mismatches.length, 1);
    assert.equal(failed.mismatches[0].path, "apps/desktop/src-tauri/tauri.conf.json");

    syncVersions(repo);
    assert.equal(checkVersions(repo).ok, true);
  } finally {
    fs.rmSync(repo, { recursive: true, force: true });
  }
});

test("setVersion updates all targets cleanly while keeping Cargo dependency versions intact", () => {
  const repo = createTempRepo("0.1.0");
  try {
    setVersion("0.2.0-alpha.1", repo);
    const checked = checkVersions(repo);
    assert.equal(checked.ok, true);
    assert.equal(checked.expected, "0.2.0-alpha.1");

    const cargo = fs.readFileSync(
      path.join(repo, "apps", "desktop", "src-tauri", "Cargo.toml"),
      "utf8",
    );
    assert.match(cargo, /\[package\][\s\S]*version = "0\.2\.0-alpha\.1"/);
    assert.match(cargo, /serde = \{ version = "1"/);
  } finally {
    fs.rmSync(repo, { recursive: true, force: true });
  }
});

test("replaceCargoPackageVersion handles CRLF and ignores non-package sections", () => {
  const sample =
    '[dependencies]\r\nserde = "1.0"\r\n\r\n[package]\r\nname = "meetmind-desktop"\r\nversion = "0.1.0"\r\n';
  const next = replaceCargoPackageVersion(sample, "0.2.0-beta.1");
  assert.ok(next.includes('serde = "1.0"\r\n'));
  assert.ok(next.includes('version = "0.2.0-beta.1"\r\n'));
});
