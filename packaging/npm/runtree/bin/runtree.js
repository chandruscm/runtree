#!/usr/bin/env node
'use strict';

const { spawn } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const PLATFORM_MAP = {
  'darwin-arm64': '@runtree/darwin-arm64',
  'darwin-x64': '@runtree/darwin-x64',
  'linux-x64': '@runtree/linux-x64',
  'linux-arm64': '@runtree/linux-arm64',
};

function resolveBinary() {
  const override = process.env.RUNTREE_BINARY_PATH;
  if (override && override.trim().length > 0) {
    return override;
  }

  const key = `${process.platform}-${process.arch}`;
  const pkgName = PLATFORM_MAP[key];

  if (!pkgName) {
    if (process.platform === 'win32') {
      console.error(
        `runtree: native Windows ("${key}") is not supported directly — run inside WSL2 (Ubuntu/Debian/etc.) on Windows instead.`
      );
    } else {
      console.error(
        `runtree: unsupported platform "${key}". Supported: ${Object.keys(PLATFORM_MAP).join(', ')}`
      );
    }
    process.exit(1);
  }

  try {
    const pkgJsonPath = require.resolve(`${pkgName}/package.json`);
    const binPath = path.join(path.dirname(pkgJsonPath), 'bin', 'runtree');
    if (fs.existsSync(binPath)) {
      return binPath;
    }
  } catch {
    // Fall through to actionable error below.
  }

  console.error(
    `runtree: native binary package "${pkgName}" is not installed.\n` +
      `Reinstall without --no-optional (or --omit=optional), or install via Homebrew: \`brew install chandruscm/tap/runtree\`.`
  );
  process.exit(1);
}

const binPath = resolveBinary();
const child = spawn(binPath, process.argv.slice(2), { stdio: 'inherit' });

// Let the native child handle Ctrl+C (it already receives SIGINT as part of the foreground
// process group) so interactive TUI raw-mode teardown and log streaming shut down cleanly.
const ignoreSigint = () => {};
process.on('SIGINT', ignoreSigint);

const forwardSignal = (signal) => {
  if (!child.killed && child.pid) {
    try {
      child.kill(signal);
    } catch {
      // Child already exited.
    }
  }
};
process.on('SIGTERM', () => forwardSignal('SIGTERM'));
process.on('SIGHUP', () => forwardSignal('SIGHUP'));

child.on('error', (err) => {
  if (err && err.code === 'EACCES') {
    console.error(`runtree: permission denied executing ${binPath} (${err.message}).`);
  } else {
    console.error(`runtree: failed executing ${binPath}: ${err.message}`);
  }
  process.exit(1);
});

child.on('exit', (code, signal) => {
  process.removeListener('SIGINT', ignoreSigint);
  if (signal) {
    process.removeAllListeners(signal);
    process.kill(process.pid, signal);
    return;
  }
  process.exit(code === null ? 1 : code);
});
