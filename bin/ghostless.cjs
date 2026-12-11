#!/usr/bin/env node
// Cross-platform npm entry point. Prefers the Rust binary when available,
// falling back to the Python voice engine during the transition.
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

if (process.env.GHOSTLESS_ENGINE !== 'python') {
  const resolved = resolveNativeBinary();
  if (resolved) {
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
  }
}

const env = {
  ...baseEnv,
  PYTHONUTF8: '1',
  PYTHONIOENCODING: 'utf-8',
  PYTHONPATH: [path.join(root, 'lib'), process.env.PYTHONPATH].filter(Boolean).join(path.delimiter),
};

const candidates = process.env.GHOSTLESS_PYTHON
  ? [[process.env.GHOSTLESS_PYTHON, []]]
  : process.platform === 'win32'
    ? [['py', ['-3']], ['python', []], ['python3', []]]
    : [['python3', []], ['python', []]];

for (const [program, prefix] of candidates) {
  const probe = spawnSync(program, [...prefix, '-c', 'import sys; sys.exit(sys.version_info < (3, 11))'], {
    env,
    stdio: 'ignore',
  });
  if (probe.error || probe.status !== 0) continue;

  const child = spawnSync(program, [...prefix, '-m', 'ghostless', ...process.argv.slice(2)], {
    env,
    stdio: 'inherit',
  });
  if (child.error) {
    console.error(`ghostless: could not start Python: ${child.error.message}`);
    process.exit(1);
  }
  if (child.signal) {
    console.error(`ghostless: Python stopped on signal ${child.signal}`);
    process.exit(1);
  }
  process.exit(child.status ?? 1);
}

console.error('ghostless: Python 3.11 or newer is required. Set GHOSTLESS_PYTHON to its executable path.');
process.exit(1);
