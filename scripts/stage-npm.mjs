#!/usr/bin/env node

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, '..');
const WRAPPER_DIR = path.join(REPO_ROOT, 'packaging', 'npm', 'runtree');
const CARGO_TOML_PATH = path.join(REPO_ROOT, 'Cargo.toml');
const LICENSE_FILES = ['LICENSE-APACHE', 'LICENSE-MIT'];
const README_PATH = path.join(REPO_ROOT, 'README.md');

function copyLicenseFiles(destDir) {
  for (const filename of LICENSE_FILES) {
    fs.copyFileSync(path.join(REPO_ROOT, filename), path.join(destDir, filename));
  }
}

const SEMVER_RE = /^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$/;

const PLATFORMS = [
  {
    key: 'darwin-arm64',
    packageName: '@runtree/darwin-arm64',
    os: 'darwin',
    cpu: 'arm64',
    target: 'aarch64-apple-darwin',
  },
  {
    key: 'darwin-x64',
    packageName: '@runtree/darwin-x64',
    os: 'darwin',
    cpu: 'x64',
    target: 'x86_64-apple-darwin',
  },
  {
    key: 'linux-x64',
    packageName: '@runtree/linux-x64',
    os: 'linux',
    cpu: 'x64',
    target: 'x86_64-unknown-linux-musl',
  },
  {
    key: 'linux-arm64',
    packageName: '@runtree/linux-arm64',
    os: 'linux',
    cpu: 'arm64',
    target: 'aarch64-unknown-linux-musl',
  },
];

function usage() {
  console.log(`Usage:
  node scripts/stage-npm.mjs [options]

Options:
  --version <semver>       Release version without leading "v" (defaults to Cargo.toml version)
  --dist-dir <dir>         Directory with runtree-v<ver>-<target>.tar.gz archives (default: dist-all)
  --out-dir <dir>          Output directory for staged npm packages (default: dist-npm, or dist-npm-stubs)
  --binary <path>          Local binary path for single-platform smoke testing (requires --platform)
  --platform <key>         Platform key for --binary (${PLATFORMS.map((p) => p.key).join(', ')})
  --bootstrap-stubs        Stage 0.0.0-bootstrap.0 placeholder packages for initial npm Trusted Publishing setup
  --skip-cargo-check       Do not require --version to match Cargo.toml
  -h, --help               Show this help`);
}

function parseArgs(argv) {
  const opts = {
    version: null,
    distDir: 'dist-all',
    outDir: null,
    binary: null,
    platform: null,
    bootstrapStubs: false,
    skipCargoCheck: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    switch (arg) {
      case '--version':
        opts.version = argv[++i];
        break;
      case '--dist-dir':
        opts.distDir = argv[++i];
        break;
      case '--out-dir':
        opts.outDir = argv[++i];
        break;
      case '--binary':
        opts.binary = argv[++i];
        break;
      case '--platform':
        opts.platform = argv[++i];
        break;
      case '--bootstrap-stubs':
        opts.bootstrapStubs = true;
        break;
      case '--skip-cargo-check':
        opts.skipCargoCheck = true;
        break;
      case '-h':
      case '--help':
        usage();
        process.exit(0);
        break;
      default:
        console.error(`Unknown argument: ${arg}`);
        usage();
        process.exit(2);
    }
  }

  return opts;
}

function readCargoVersion() {
  const content = fs.readFileSync(CARGO_TOML_PATH, 'utf8');
  const match = content.match(/^version\s*=\s*"([^"]+)"/m);
  if (!match) {
    throw new Error(`Could not find workspace version in ${CARGO_TOML_PATH}`);
  }
  return match[1];
}

function readWrapperTemplate() {
  const pkgPath = path.join(WRAPPER_DIR, 'package.json');
  return JSON.parse(fs.readFileSync(pkgPath, 'utf8'));
}

function writeJson(filePath, data) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, `${JSON.stringify(data, null, 2)}\n`, 'utf8');
}

function buildPlatformPackageJson(baseMeta, platform, version, isStub) {
  const pkg = {
    name: platform.packageName,
    version,
    description: isStub
      ? `Temporary placeholder for ${platform.packageName} to configure npm Trusted Publishing.`
      : `Prebuilt runtree binary for ${platform.os} ${platform.cpu}. Install ${baseMeta.name} instead.`,
    license: baseMeta.license,
    author: baseMeta.author,
    homepage: baseMeta.homepage,
    bugs: baseMeta.bugs,
    repository: baseMeta.repository,
    os: [platform.os],
    cpu: [platform.cpu],
    preferUnplugged: true,
    publishConfig: {
      access: 'public',
    },
  };

  if (isStub) {
    pkg.files = [...LICENSE_FILES];
  } else {
    pkg.files = ['bin/runtree', ...LICENSE_FILES];
  }

  return pkg;
}

function extractBinaryFromArchive(archivePath, destBinPath) {
  if (!fs.existsSync(archivePath)) {
    throw new Error(`Missing release archive: ${archivePath}`);
  }
  const destDir = path.dirname(destBinPath);
  fs.mkdirSync(destDir, { recursive: true });
  execFileSync('tar', ['-xzf', archivePath, '-C', destDir, 'runtree'], {
    stdio: 'inherit',
  });
  if (!fs.existsSync(destBinPath)) {
    throw new Error(`Archive ${archivePath} did not contain expected "runtree" binary`);
  }
  fs.chmodSync(destBinPath, 0o755);
}

function stageBootstrapStubs(baseMeta, outDir) {
  const stubVersion = '0.0.0-bootstrap.0';
  fs.rmSync(outDir, { recursive: true, force: true });
  fs.mkdirSync(outDir, { recursive: true });

  const publishOrder = [];

  for (const platform of PLATFORMS) {
    const relDir = path.join('platforms', platform.key);
    const pkgDir = path.join(outDir, relDir);
    writeJson(
      path.join(pkgDir, 'package.json'),
      buildPlatformPackageJson(baseMeta, platform, stubVersion, true)
    );
    copyLicenseFiles(pkgDir);
    publishOrder.push(relDir);
  }

  const rootRelDir = 'cli';
  const rootDir = path.join(outDir, rootRelDir);
  const rootStub = {
    name: baseMeta.name,
    version: stubVersion,
    description: 'Temporary placeholder package to configure npm Trusted Publishing.',
    license: baseMeta.license,
    author: baseMeta.author,
    homepage: baseMeta.homepage,
    bugs: baseMeta.bugs,
    repository: baseMeta.repository,
    files: ['README.md', ...LICENSE_FILES],
    publishConfig: {
      access: 'public',
    },
  };
  writeJson(path.join(rootDir, 'package.json'), rootStub);
  copyLicenseFiles(rootDir);
  fs.copyFileSync(README_PATH, path.join(rootDir, 'README.md'));
  publishOrder.push(rootRelDir);

  fs.writeFileSync(path.join(outDir, 'publish-order.txt'), `${publishOrder.join('\n')}\n`, 'utf8');

  console.log(`Staged ${publishOrder.length} bootstrap stub packages (${stubVersion}) in ${outDir}:`);
  for (const rel of publishOrder) {
    console.log(`  - ${rel}`);
  }
  console.log(`
Next steps for one-time npm Trusted Publishing setup:
  1. Ensure you are logged in to npm (\`npm login\`) and have created the \`@runtree\` org on npmjs.com.
  2. Publish each stub package once:
       for dir in ${publishOrder.join(' ')}; do npm publish "${outDir}/$dir" --access public --tag bootstrap; done
  3. On npmjs.com, open Settings -> Trusted Publishing for all 5 packages and add GitHub Actions:
       Owner: chandruscm | Repository: runtree | Workflow: release.yml
  4. In GitHub repo Settings -> Secrets and variables -> Actions -> Variables, set:
       NPM_PUBLISH_ENABLED = true
  5. Push your next v* release tag (or run the Release workflow) to publish real binaries with OIDC provenance.`);
}

function stageRelease(baseMeta, opts) {
  const cargoVersion = readCargoVersion();
  const version = opts.version || cargoVersion;

  if (!SEMVER_RE.test(version)) {
    throw new Error(`Invalid semantic version: "${version}"`);
  }
  if (!opts.skipCargoCheck && version !== cargoVersion) {
    throw new Error(
      `Version mismatch: requested "${version}" does not match Cargo.toml version "${cargoVersion}"`
    );
  }

  const outDir = path.resolve(REPO_ROOT, opts.outDir || 'dist-npm');
  fs.rmSync(outDir, { recursive: true, force: true });
  fs.mkdirSync(outDir, { recursive: true });

  const singleBinaryMode = Boolean(opts.binary || opts.platform);
  if (singleBinaryMode && (!opts.binary || !opts.platform)) {
    throw new Error('--binary and --platform must be provided together');
  }

  const selectedPlatforms = singleBinaryMode
    ? PLATFORMS.filter((p) => p.key === opts.platform)
    : PLATFORMS;

  if (selectedPlatforms.length === 0) {
    throw new Error(
      `Unknown platform "${opts.platform}". Expected one of: ${PLATFORMS.map((p) => p.key).join(', ')}`
    );
  }

  const distDir = path.resolve(REPO_ROOT, opts.distDir);
  const publishOrder = [];

  for (const platform of selectedPlatforms) {
    const relDir = path.join('platforms', platform.key);
    const pkgDir = path.join(outDir, relDir);
    const binDest = path.join(pkgDir, 'bin', 'runtree');

    if (singleBinaryMode) {
      const binarySrc = path.resolve(REPO_ROOT, opts.binary);
      if (!fs.existsSync(binarySrc)) {
        throw new Error(`Missing binary: ${binarySrc}`);
      }
      fs.mkdirSync(path.dirname(binDest), { recursive: true });
      fs.copyFileSync(binarySrc, binDest);
      fs.chmodSync(binDest, 0o755);
    } else {
      const archivePath = path.join(distDir, `runtree-v${version}-${platform.target}.tar.gz`);
      extractBinaryFromArchive(archivePath, binDest);
    }

    writeJson(
      path.join(pkgDir, 'package.json'),
      buildPlatformPackageJson(baseMeta, platform, version, false)
    );
    copyLicenseFiles(pkgDir);
    publishOrder.push(relDir);
  }

  const rootRelDir = 'cli';
  const rootDir = path.join(outDir, rootRelDir);
  const optionalDependencies = {};
  for (const platform of PLATFORMS) {
    optionalDependencies[platform.packageName] = version;
  }

  const rootPkg = {
    ...baseMeta,
    version,
    optionalDependencies,
    publishConfig: {
      access: 'public',
    },
  };

  writeJson(path.join(rootDir, 'package.json'), rootPkg);
  fs.mkdirSync(path.join(rootDir, 'bin'), { recursive: true });
  const wrapperSrc = path.join(WRAPPER_DIR, 'bin', 'runtree.js');
  const wrapperDest = path.join(rootDir, 'bin', 'runtree.js');
  fs.copyFileSync(wrapperSrc, wrapperDest);
  fs.chmodSync(wrapperDest, 0o755);
  fs.copyFileSync(README_PATH, path.join(rootDir, 'README.md'));
  copyLicenseFiles(rootDir);
  publishOrder.push(rootRelDir);

  fs.writeFileSync(path.join(outDir, 'publish-order.txt'), `${publishOrder.join('\n')}\n`, 'utf8');

  console.log(`Staged ${publishOrder.length} npm package(s) for v${version} in ${outDir}:`);
  for (const rel of publishOrder) {
    console.log(`  - ${rel}`);
  }
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  const baseMeta = readWrapperTemplate();

  // Guard against drift between packaging/npm/runtree/bin/runtree.js and this staging script.
  const wrapperCode = fs.readFileSync(path.join(WRAPPER_DIR, 'bin', 'runtree.js'), 'utf8');
  for (const platform of PLATFORMS) {
    if (!wrapperCode.includes(`'${platform.key}': '${platform.packageName}'`)) {
      throw new Error(
        `packaging/npm/runtree/bin/runtree.js is missing mapping '${platform.key}': '${platform.packageName}'`
      );
    }
  }

  if (opts.bootstrapStubs) {
    const outDir = path.resolve(REPO_ROOT, opts.outDir || 'dist-npm-stubs');
    stageBootstrapStubs(baseMeta, outDir);
  } else {
    stageRelease(baseMeta, opts);
  }
}

try {
  main();
} catch (err) {
  console.error(`stage-npm error: ${err.message}`);
  process.exit(1);
}
