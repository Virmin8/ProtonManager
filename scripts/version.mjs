#!/usr/bin/env node
// Sets the version everywhere it is written, before a release:
//   npm run version:set -- 1.9.0
// Without a version it shows the versions in use and fails when they differ.
// Committing, tagging and pushing stay manual; the release workflow starts at the tag.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const path = (p) => join(root, p);
const read = (p) => readFileSync(path(p), "utf8");

/** Each file: how to read its version and how to write a new one. */
const FILES = {
  "package.json": {
    get: (t) => JSON.parse(t).version,
    set: (t, v) => t.replace(/^(  "version": )"[^"]*"/m, `$1"${v}"`),
  },
  "package-lock.json": {
    get: (t) => JSON.parse(t).version,
    set: (t, v) => {
      const j = JSON.parse(t);
      j.version = v;
      j.packages[""].version = v;
      return JSON.stringify(j, null, 2) + "\n";
    },
  },
  "src-tauri/Cargo.toml": {
    get: (t) => /^version = "([^"]*)"/m.exec(t)?.[1],
    set: (t, v) => t.replace(/^version = "[^"]*"/m, `version = "${v}"`),
  },
  "src-tauri/tauri.conf.json": {
    get: (t) => JSON.parse(t).version,
    set: (t, v) => t.replace(/^(  "version": )"[^"]*"/m, `$1"${v}"`),
  },
  "packaging/arch/PKGBUILD": {
    get: (t) => /^pkgver=(.*)$/m.exec(t)?.[1],
    set: (t, v) => t.replace(/^pkgver=.*$/m, `pkgver=${v}`).replace(/^pkgrel=.*$/m, "pkgrel=1"),
  },
};

function versions() {
  return Object.fromEntries(Object.entries(FILES).map(([f, h]) => [f, h.get(read(f))]));
}

const next = process.argv[2];
if (!next) {
  const now = versions();
  for (const [f, v] of Object.entries(now)) console.log(`${v ?? "(none)"}\t${f}`);
  if (new Set(Object.values(now)).size !== 1) {
    console.error("The versions differ.");
    process.exit(1);
  }
  process.exit(0);
}

if (!/^\d+\.\d+\.\d+$/.test(next)) {
  console.error(`"${next}" is not a version like 1.9.0.`);
  process.exit(1);
}

for (const [f, h] of Object.entries(FILES)) {
  const before = read(f);
  const after = h.set(before, next);
  if (h.get(after) !== next) {
    console.error(`Could not set the version in ${f}.`);
    process.exit(1);
  }
  if (after !== before) writeFileSync(path(f), after);
}
// Cargo.lock carries the package's own version too
execFileSync("cargo", ["update", "-p", "proton-manager", "--offline"], { cwd: path("src-tauri"), stdio: "inherit" });
console.log(`Version set to ${next}.`);

if (!read("CHANGELOG.md").includes(`## [${next}]`)) console.log(`CHANGELOG.md has no "## [${next}]" entry yet.`);
console.log(`Then: commit, git tag -a v${next} -m v${next}, git push origin main v${next}`);
