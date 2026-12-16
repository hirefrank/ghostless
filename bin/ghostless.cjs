#!/usr/bin/env node
// Cross-platform npm entry point for the native ghostless binary.
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const baseEnv = {
  ...process.env,
  GHOSTLESS_SUITE: root,
  GHOSTLESS_LAUNCHER: 'npm',
};

function isExecutableFile(candidate) {
  try {
    const stat = fs.statSync(candidate);
    if (!stat.isFile()) return false;
    fs.accessSync(candidate, fs.constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

function resolveNativeBinary() {
  if (process.env.GHOSTLESS_BIN) {
    return { bin: process.env.GHOSTLESS_BIN, explicit: true };
  }
  const osName = process.platform === 'darwin' ? 'darwin' : process.platform === 'linux' ? 'linux' : null;
  if (!osName) return null;
  const archName = process.arch === 'x64' ? 'x64' : process.arch === 'arm64' ? 'arm64' : null;
  const candidates = [];
  if (archName) {
    candidates.push(path.join(root, 'native', `${osName}-${archName}`, 'ghostless'));
  }
  candidates.push(
    path.join(root, 'target', 'release', 'ghostless'),
    path.join(root, 'target', 'debug', 'ghostless'),
  );
  for (const candidate of candidates) {
    if (isExecutableFile(candidate)) {
      return { bin: candidate, explicit: false };
    }
  }
  return null;
}

const resolved = resolveNativeBinary();
if (!resolved) {
  console.error(
    "ghostless: no native binary found; build one with 'cargo build --release -p ghostless-cmd' or install a release.",
  );
  process.exit(1);
}

if (resolved.explicit && (resolved.bin.includes('/') || resolved.bin.includes(path.sep))) {
  if (!isExecutableFile(resolved.bin)) {
    console.error(`ghostless: GHOSTLESS_BIN is not an executable file: ${resolved.bin}`);
    process.exit(1);
  }
}

const child = spawnSync(resolved.bin, process.argv.slice(2), {
  env: baseEnv,
  stdio: 'inherit',
});
if (child.error) {
  console.error(`ghostless: could not start native binary: ${child.error.message}`);
  process.exit(1);
}
if (child.signal) {
  console.error(`ghostless: native binary stopped on signal ${child.signal}`);
  process.exit(1);
}
process.exit(child.status ?? 1);
