#!/usr/bin/env node

const { spawnSync } = require('node:child_process');
const { join } = require('node:path');

const platform = `${process.platform}-${process.arch}`;
const executable = process.platform === 'win32' ? 'pngmori.exe' : 'pngmori';
const binary = join(__dirname, '..', 'native', platform, executable);
const result = spawnSync(binary, process.argv.slice(2), { stdio: 'inherit' });

if (result.error) {
  console.error(`pngmori: could not start the ${platform} binary (${result.error.code})`);
}
process.exitCode = result.status ?? 1;
