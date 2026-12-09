#!/usr/bin/env node
// Run the Python suite with a portable interpreter selection and smoke both launcher paths.
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const env = {
  ...process.env,
  GHOSTLESS_NO_UPDATE: '1',
  PYTHONPATH: [path.join(root, 'lib'), process.env.PYTHONPATH].filter(Boolean).join(path.delimiter),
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

function runChecked(command, args, options) {
  const result = spawnSync(command, args, options);
  if (result.error) {
    console.error(`ghostless tests: failed to run ${command}: ${result.error.message}`);
    process.exit(1);
  }
  if (result.status !== 0) {
    process.exit(result.status ?? 1);
  }
}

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

  runChecked(program, [...prefix, '-m', 'unittest', 'discover', '-s', path.join(root, 'tests'), '-p', 'test_*.py'], {
    cwd: root,
    env,
    stdio: 'inherit',
  });

  runChecked(process.execPath, ['--check', path.join(root, 'bin', 'ghostless.cjs')], {
    cwd: root,
    env,
    stdio: 'inherit',
  });
  runChecked(process.execPath, ['--check', path.join(root, 'tests', 'run.cjs')], {
    cwd: root,
    env,
    stdio: 'inherit',
  });

  const pyLauncherEnv = { ...env, GHOSTLESS_ENGINE: 'python' };
  delete pyLauncherEnv.GHOSTLESS_BIN;
  runChecked(process.execPath, [path.join(root, 'bin', 'ghostless.cjs'), '--version'], {
    cwd: root,
    env: pyLauncherEnv,
    stdio: 'ignore',
  });

  const hasBuiltRust =
    (process.platform === 'darwin' || process.platform === 'linux') &&
    (isExecutableFile(path.join(root, 'target', 'release', 'ghostless')) ||
      isExecutableFile(path.join(root, 'target', 'debug', 'ghostless')));
  if (hasBuiltRust) {
    const rustLauncherEnv = { ...env, GHOSTLESS_PYTHON: '/nonexistent-ghostless-python' };
    delete rustLauncherEnv.GHOSTLESS_BIN;
    delete rustLauncherEnv.GHOSTLESS_ENGINE;
    runChecked(process.execPath, [path.join(root, 'bin', 'ghostless.cjs'), '--version'], {
      cwd: root,
      env: rustLauncherEnv,
      stdio: 'ignore',
    });
  }

  process.exit(0);
}

console.error('ghostless tests require Python 3.11 or newer.');
process.exit(1);
