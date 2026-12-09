#!/usr/bin/env node
'use strict';

const { spawn } = require('node:child_process');
const { existsSync } = require('node:fs');
const { constants } = require('node:os');
const { join } = require('node:path');

const windows = process.platform === 'win32';
const target = `${process.platform}-${process.arch}`;
const binary = join(__dirname, '..', 'native', target, windows ? 'pz.exe' : 'pz');
const args = process.argv.slice(2);

if (!existsSync(binary)) {
  console.error(`pz: no executable for ${target} in this package`);
  process.exitCode = 1;
} else if (!windows && typeof process.execve === 'function') {
  try {
    process.execve(binary, [binary, ...args], process.env);
  } catch (error) {
    console.error(`pz: ${error.message}`);
    process.exitCode = 1;
  }
} else {
  const child = spawn(binary, args, { stdio: 'inherit' });
  // On Windows, the console delivers Ctrl+C to pz.exe as well as this launcher.
  const interrupt = () => { if (!windows) child.kill('SIGINT'); };
  process.on('SIGINT', interrupt);
  child.once('error', (error) => {
    console.error(`pz: ${error.message}`);
    process.exitCode = 1;
  });
  child.once('close', (code, signal) => {
    process.off('SIGINT', interrupt);
    process.exitCode = code !== null && code >= 0 ? code : (signal in constants.signals ? 128 + constants.signals[signal] : 1);
  });
}
