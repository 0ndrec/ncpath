// Checks demo/job.js (the worker's jobs) and demo/excerpt.js (the part of a
// long program in the editor). With ncpath.wasm as the variable NCPATH_WASM,
// also that each example comes out of a job as in data/.
// node --test demo/test-job.mjs
import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { test } from 'node:test';
import { Excerpt } from './excerpt.js';
import { doJob, DocumentBuilder, RecordReader } from './job.js';

const here = (path) => new URL(path, import.meta.url);
const enc = new TextEncoder();

/** Does a job and puts its messages together, as the page does. */
async function take(job) {
  const builder = new DocumentBuilder();
  const messages = [];
  await doJob(job, (m) => {
    messages.push(m);
    if (m.json) builder.add(m);
  });
  return { messages, builder, last: messages.at(-1) };
}

const file = (text) => new Blob([text]);
const doc = {
  format: 'ncpath', version: 5, summary: { segments: 3 },
  diagnostics: [], findings: [{ line: 1, text: 'a "type": {ø}' }], skipped: [{ line: 2, reason: 'x' }],
  segments: [{ line: 0, block: 'G0 (é)' }, { line: 1, block: '{"type":"end"}' }, { line: 3, block: '\\n' }],
};
const ndjson = [
  { type: 'header', format: 'ncpath', version: 5, summary: doc.summary },
  ...doc.findings.map((r) => ({ type: 'finding', ...r })),
  ...doc.skipped.map((r) => ({ type: 'skipped', ...r })),
  ...doc.segments.map((r) => ({ type: 'segment', ...r })),
  { type: 'end', diagnostics: 0, findings: 1, skipped: 1, segments: 3 },
].map((r) => JSON.stringify(r) + '\n').join('');

test('NDJSON cut anywhere, also inside a letter, gives the same document', () => {
  const bytes = enc.encode(ndjson);
  for (const piece of [1, 50, 1 << 20]) {
    for (const cut of [1, 7, 64, bytes.length]) {
      const builder = new DocumentBuilder();
      const reader = new RecordReader((m) => builder.add(m), piece);
      for (let i = 0; i < bytes.length; i += cut) reader.push(bytes.subarray(i, i + cut));
      reader.finish();
      assert.deepEqual(builder.finish(), doc);
    }
  }
});

test('the header comes first and says how many segments there will be', async () => {
  const { messages } = await take({ kind: 'read', ndjson: true, file: file(ndjson) });
  assert.equal(messages[0].type, 'header');
  const builder = new DocumentBuilder();
  builder.add(messages[0]);
  assert.deepEqual(builder.progress(), { done: 0, total: 3 });
});

test('output files: NDJSON, NDJSON in another style, JSON, with a byte order mark', async () => {
  const spaced = ndjson.trimEnd().split('\n').map((l) => {
    const { type, ...rest } = JSON.parse(l);
    return JSON.stringify({ ...rest, type }).replace('{', '{ ');
  }).join('\r\n');
  for (const [text, nd] of [[ndjson, true], [spaced, true], [JSON.stringify(doc, null, 2), false]]) {
    for (const bom of [false, true]) {
      const { builder, last } = await take({ kind: 'read', ndjson: nd, file: file((bom ? '\uFEFF' : '') + text) });
      assert.deepEqual([last.type, last.bom], ['done', bom]);
      assert.deepEqual(builder.finish(), doc);
    }
  }
});

test('a document before format 3 has no diagnostics', async () => {
  const { diagnostics, ...old } = doc;
  const { builder } = await take({ kind: 'read', ndjson: false, file: file(JSON.stringify(old)) });
  assert.deepEqual(builder.finish(), old);
});

test('JSON that is not output comes back as text: settings', async () => {
  const { last, messages } = await take({ kind: 'read', ndjson: false, file: file('{"a": 1}') });
  assert.equal(messages.length, 1);
  assert.equal(last.text, '{"a": 1}');
});

test('output cut off is refused, never shown as whole', async () => {
  const lines = ndjson.trimEnd().split('\n');
  for (const some of [lines.slice(0, -1), lines.filter((_, i) => i !== 4), []]) {
    const { builder } = await take({ kind: 'read', ndjson: true, file: file(some.join('\n')) });
    assert.throws(() => builder.finish(), /incomplete/);
  }
  const half = await take({ kind: 'read', ndjson: false, file: file(JSON.stringify(doc).slice(0, -5)) });
  assert.equal(half.last.type, 'failed');
  const latin = await take({ kind: 'read', ndjson: true, file: new Blob([new Uint8Array([0x7b, 0xe9, 0x7d])]) });
  assert.match(latin.last.message, /not UTF-8/);
});

const wasm = process.env.NCPATH_WASM;
test('ncpath run as a job gives the document of every example', { skip: !wasm && 'NCPATH_WASM is not set' }, async () => {
  const module = await WebAssembly.compile(readFileSync(wasm));
  const names = readdirSync(here('programs')).filter((f) => f.endsWith('.nc')).map((f) => f.slice(0, -3));
  assert.ok(names.length > 0);
  for (const name of names) {
    const own = here(`programs/${name}.settings.json`);
    const { builder, messages, last } = await take({
      kind: 'run', module, args: ['-s', '/w/settings.json', '-'],
      stdin: readFileSync(here(`programs/${name}.nc`), 'utf8'),
      files: { 'settings.json': readFileSync(existsSync(own) ? own : here('settings.json'), 'utf8') },
    });
    assert.deepEqual([messages[0].type, last.type], ['started', 'done']);
    assert.deepEqual(builder.finish(), JSON.parse(readFileSync(here(`data/${name}.json`), 'utf8')), name);
  }
  const bad = await take({ kind: 'run', module, args: ['-s', '/w/settings.json', '-'], stdin: '', files: { 'settings.json': '{' } });
  assert.match(bad.last.message, /^ncpath exited with \d+:\n./);
  assert.equal(bad.last.type, 'failed');
});

const text = (n) => Array.from({ length: n }, (_, i) => `N${i}`).join('\n');

test('a short program is shown whole', () => {
  const e = new Excerpt(10, 4);
  e.set('a\r\nb\rc');
  assert.deepEqual([e.shown, e.partial(), e.lines, e.text()], ['a\nb\nc', false, 3, 'a\nb\nc']);
});

test('a long program: every part, and the text stays the same', () => {
  for (const end of ['', '\n', '\n\n']) {
    const all = text(23) + end;
    const e = new Excerpt(10, 4);
    e.set(all);
    const lines = all.split('\n');
    assert.equal(e.lines, lines.length);
    for (let line = 0; line < lines.length; line++) {
      e.reveal(line);
      assert.ok(line >= e.from && line < e.to);
      assert.deepEqual(e.shown.split('\n'), lines.slice(e.from, e.to));
      assert.equal(e.text(), all);
    }
    assert.equal(e.reveal(lines.length), false);
    while (e.move(-1)) assert.equal(e.text(), all);
    assert.equal(e.from, 0);
    let last = 0;
    while (e.move(1)) {
      assert.ok(e.from > last);
      last = e.from;
      assert.equal(e.text(), all);
    }
    assert.equal(e.to, lines.length);
  }
});

test('changes to a part stay in the program', () => {
  const e = new Excerpt(10, 4);
  e.set(text(23));
  e.reveal(12);
  const { from } = e;
  const lines = text(23).split('\n');
  e.edit(`${e.shown}\nNEW\nNEW2`);
  lines.splice(from + 4, 0, 'NEW', 'NEW2');
  assert.deepEqual([e.text(), e.lines, e.to], [lines.join('\n'), 25, from + 6]);
  e.move(1);
  e.move(-1);
  assert.equal(e.text(), lines.join('\n'));
});

test('a long text put into the field is shortened, not lost', () => {
  const e = new Excerpt(10, 4);
  e.set('G0');
  e.edit(text(50));
  assert.equal(e.shorten(), true);
  assert.deepEqual([e.shown, e.lines, e.text()], [text(4), 50, text(50)]);
  assert.equal(e.shorten(), false);
});
