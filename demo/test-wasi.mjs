// Runs ncpath.wasm through demo/wasi.js in Node and compares the output with
// the native binary's file given as the last argument.
// node demo/test-wasi.mjs <ncpath.wasm> <program.nc> <settings.json> <expected.json>
import { readFileSync } from 'node:fs';
import { runWasi } from './wasi.js';

const [wasm, program, settings, expected] = process.argv.slice(2);
const module = await WebAssembly.compile(readFileSync(wasm));
const r = await runWasi(module, ['-s', '/w/settings.json', '-'], {
  stdin: readFileSync(program, 'utf8'),
  files: { 'settings.json': readFileSync(settings, 'utf8') },
});
if (r.code !== 0) {
  console.error(r.stderr);
  process.exit(1);
}
if (r.stdout !== readFileSync(expected, 'utf8')) {
  console.error('output differs from the native binary');
  process.exit(1);
}
const bad = await runWasi(module, ['/w/missing.nc'], {});
if (bad.code !== 1 || !bad.stderr.includes('missing.nc')) {
  console.error('missing file was not reported:', bad);
  process.exit(1);
}
console.log('wasi.js: output identical to native, errors reported');
