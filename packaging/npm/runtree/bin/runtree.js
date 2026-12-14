#!/usr/bin/env node
'use strict';

const { spawnSync } = require('node:child_process');
const path = require('node:path');

const PLATFORM_MAP = {
  'darwin-arm64': '@runtree/darwin-arm64',
  'darwin-x64': '@runtree/darwin-x64',
  'linux-x64': '@runtree/linux-x64',
  'linux-arm64': '@runtree/linux-arm64',
};

const key = `${process.platform}-${process.arch}`;
const pkgName = PLATFORM_MAP[key];

if (!pkgName) {
  if (process.platform === 'win32') {
    console.error(
      `runtree: native Windows ("${key}") is not supported directly — run inside WSL2 (Ubuntu/Debian/etc.) on Windows instead.`
    );
  } else {
    console.error(`runtree: unsupported platform "${key}". Supported: ${Object.keys(PLATFORM_MAP).join(', ')}`);
  }
  process.exit(1);
}

let binPath;
try {
  const pkgJsonPath = require.resolve(`${pkgName}/package.json`);
  binPath = path.join(path.dirname(pkgJsonPath), 'bin', 'runtree');
} catch {
  console.error(
    `runtree: native binary package "${pkgName}" is not installed.\n` +
      `Reinstall without --no-optional, or install via Homebrew: \`brew install chandruscm/tap/runtree\`.`
  );
  process.exit(1);
}

const result = spawnSync(binPath, process.argv.slice(2), { stdio: 'inherit' });
if (result.error) {
  console.error(`runtree: failed executing ${binPath}: ${result.error.message}`);
  process.exit(1);
}
process.exit(result.status === null ? 1 : result.status);
