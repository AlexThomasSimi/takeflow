import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');

function cargoExecutable() {
  if (process.env.CARGO) return process.env.CARGO;
  const local = resolve(process.env.USERPROFILE ?? process.env.HOME ?? '', '.cargo', 'bin', 'cargo.exe');
  if (process.platform === 'win32' && existsSync(local)) return local;
  return 'cargo';
}

const child = spawn(cargoExecutable(), ['test', '--workspace', '--all-targets'], {
  cwd: root,
  stdio: ['ignore', 'pipe', 'pipe'],
  env: process.env,
});

let output = '';
child.stdout.on('data', (chunk) => {
  output += chunk.toString('utf8');
  process.stdout.write(chunk);
});
child.stderr.on('data', (chunk) => process.stderr.write(chunk));

child.on('error', (error) => {
  console.error(`Could not start cargo: ${error.message}`);
  console.error('Install the Rust toolchain from https://rustup.rs and run npm test again.');
  process.exit(1);
});

child.on('close', (code) => {
  let passed = 0;
  let failed = 0;
  let suites = 0;
  // Cargo prints one "test result:" line per binary; summing them counts every executed test.
  for (const match of output.matchAll(/^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed/gm)) {
    suites++;
    passed += Number(match[1]);
    failed += Number(match[2]);
  }

  if (passed === 0 && failed === 0) {
    console.error('Test runner failed: zero tests actually executed.');
    process.exit(1);
  }
  if (failed > 0 || code !== 0) {
    process.exit(code === 0 ? 1 : code);
  }
  console.log(`\n${passed} passed of ${passed} tests across ${suites} suites (cargo test).`);
  process.exit(0);
});
