// Checks gcode.js, the text work of the editor, and what a program goes
// through in it (excerpt.js): node --test demo/test-gcode.mjs
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { test } from 'node:test';
import { Excerpt } from './excerpt.js';
import { findAll, lineAt, lineEnds, lineStart, linesOf, operations, pieces, replaceAt } from './gcode.js';

const here = (path) => new URL(path, import.meta.url);
const programs = readdirSync(here('programs')).filter((f) => f.endsWith('.nc'))
  .map((f) => [f, readFileSync(here(`programs/${f}`), 'utf8')]);
const example = (name) => JSON.parse(readFileSync(here(`data/${name}.json`), 'utf8'));

test('line ends: the most frequent, and whether others are there too', () => {
  assert.deepEqual(lineEnds('G0\r\nG1\r\n'), { end: '\r\n', mixed: false });
  assert.deepEqual(lineEnds('G0\nG1\n'), { end: '\n', mixed: false });
  assert.deepEqual(lineEnds('G0\rG1'), { end: '\r', mixed: false });
  assert.deepEqual(lineEnds('G0'), { end: '\n', mixed: false });
  assert.deepEqual(lineEnds('G0\r\nG1\r\nG2\nG3'), { end: '\r\n', mixed: true });
});

test('a program opened and saved is the same, byte for byte', () => {
  for (const [name, text] of programs) {
    for (const end of ['\n', '\r\n', '\r']) {
      const file = text.replace(/\r\n?|\n/g, end);
      const saved = new Excerpt(50, 20);
      saved.set(file);
      saved.reveal(30);
      assert.equal(saved.text().replaceAll('\n', lineEnds(file).end), file, name);
    }
  }
});

test('lines and offsets', () => {
  const text = 'G0\n\nG1 X5\nM30';
  assert.deepEqual([0, 2, 3, 4, 9, 10, 13].map((i) => lineAt(text, i)), [0, 0, 1, 2, 2, 3, 3]);
  assert.deepEqual([0, 1, 2, 3, 4, 9].map((l) => lineStart(text, l)), [0, 3, 4, 10, 13, 13]);
});

test('finding: any case, signs as they are, whole words', () => {
  const found = (text, query, word) => findAll(text, query, word).length;
  assert.deepEqual(findAll('G1 g1 G10', 'g1'), [0, 3, 6]);
  assert.equal(found('X1.5 X115', 'X1.5'), 1, 'a point is a point');
  assert.equal(found('#1=[#2+1]', '[#2+1]'), 1);
  assert.equal(found('AAAA', 'AA'), 2, 'not overlapping');
  assert.equal(found('G0', ''), 0);
  assert.deepEqual(findAll('N10G1X5 G10 G17 G1.5 G1', 'G1', true), [3, 21]);
  assert.equal(found('X5 X5.2 X55 X-5', 'X5', true), 1);
  assert.equal(found('T1 M6 T12 T01', 't1', true), 1);
  assert.equal(found('X15 X5 Z5', '5', true), 2, 'a value of its own');
  assert.equal(found('TOOL TOOLING', 'tool', true), 1);
});

test('replacing: every place, and the text as it is, with no patterns', () => {
  const replace = (text, query, by, word) => replaceAt(text, findAll(text, query, word), query.length, by);
  assert.equal(replace('F100 F1000 f100', 'F100', 'F$1$&', true), 'F$1$& F1000 F$1$&');
  assert.equal(replace('T1\nT2\nT1', 'T1', '', true), '\nT2\n');
  assert.equal(replace('G0', 'M', 'X'), 'G0');
});

test('the text of a long program changed as a whole keeps the part shown', () => {
  const text = Array.from({ length: 500 }, (_, i) => `N${i} G1 X${i}`).join('\n');
  const e = new Excerpt(100, 50);
  e.set(text);
  e.reveal(300);
  const { from } = e;
  e.change(text.replaceAll('G1', 'G01'));
  assert.equal(e.from, from);
  assert.equal(e.text(), text.replaceAll('G1', 'G01'));
  e.change('G0\nM30');
  assert.deepEqual([e.shown, e.from, e.lines], ['G0\nM30', 0, 2]);
});

test('the pieces of a line are the line', () => {
  for (const [name, text] of programs) {
    for (const line of text.split('\n')) assert.equal(pieces(line).map((p) => p[1]).join(''), line, name);
  }
  for (const line of ['', ' ', '(', '(A', ')', ';', 'G', 'G 1X-.5', '#', '##1=[SIN[#2]*3.]', '#<a b>=1', 'é€😀 G1', 'X'.repeat(9), '\tG1\t']) {
    assert.equal(pieces(line).map((p) => p[1]).join(''), line);
  }
  const long = 'X1 '.repeat(5000);
  assert.deepEqual(pieces(long), [['', long]]);
});

test('the kinds of the pieces', () => {
  const kinds = (line) => pieces(line).filter(([, t]) => t.trim()).map(([k, t]) => `${k}:${t.trim()}`);
  assert.deepEqual(kinds('N10 G1X5. F100 M8 (T1 G0)'), ['n:N10', 'g:G1', ':X5.', 'f:F100', 'm:M8', 'c:(T1 G0)']);
  assert.deepEqual(kinds('IF [#1 EQ 2] GOTO 10 ; END'), ['v:IF', ':[', 'v:#1', 'v:EQ', ':2]', 'v:GOTO', ':10', 'c:; END']);
});

test('what a document says of its lines', () => {
  const lines = linesOf({
    segments: [{ line: 3 }, { line: 7, calls: [2, 9] }, { line: 3 }],
    diagnostics: [
      { line: 3, severity: 'Info', code: 'a', message: 'b' },
      { line: null, severity: 'Error', code: 'whole', message: 'program' },
      { line: 3, severity: 'Error', code: 'c', message: 'd' },
    ],
    findings: [{ line: 7, kind: 'Speed', text: 'fast' }],
    skipped: [{ line: 9, reason: 'Threading' }, { line: 9, reason: 'Threading' }],
  });
  assert.deepEqual(lines.get(3), { segments: [0, 2], called: 0, notes: [{ rank: 'Error', text: 'c: d' }, { rank: 'Info', text: 'a: b' }] });
  assert.equal(lines.get(7).notes[0].rank, 'Finding');
  assert.deepEqual(lines.get(9), { segments: [], called: 1, notes: [{ rank: 'Skipped', text: 'skipped: Threading' }] });
  assert.equal(lines.size, 4);
});

test('the operations hold every segment once and add up to the summary', () => {
  for (const [name] of programs) {
    const doc = example(name.replace('.nc', ''));
    const ops = operations(doc.segments);
    assert.equal(ops[0].first, 0);
    ops.forEach((o, i) => assert.equal(o.last + 1, ops[i + 1]?.first ?? doc.segments.length));
    const sum = (key) => ops.reduce((n, o) => n + o[key], 0);
    // Each block's time is rounded to 4 digits.
    const off = doc.segments.length * 5e-5 + 1e-9;
    assert.ok(Math.abs(sum('time') - doc.summary.cutting_time) <= off, name);
    assert.ok(Math.abs(sum('length') - doc.summary.cutting_length) <= off, name);
    assert.equal(sum('untimed'), doc.summary.untimed, name);
  }
});

test('an operation begins at the main program line, and may have no tool', () => {
  const cut = { kind: 'Linear', length: 2 };
  const ops = operations([
    { ...cut, line: 40, calls: [4, 20], time: 1, modal: { tool: 1 } },
    { ...cut, line: 5, kind: 'Rapid', time: null, modal: { tool: 1 } },
    { ...cut, line: 6, time: null, modal: { tool: null } },
    { ...cut, line: 7, time: 3, modal: { tool: 1 } },
  ]);
  assert.deepEqual(ops, [
    { tool: 1, first: 0, last: 1, line: 4, cuts: 1, time: 1, untimed: 0, length: 2 },
    { tool: null, first: 2, last: 2, line: 6, cuts: 1, time: 0, untimed: 1, length: 2 },
    { tool: 1, first: 3, last: 3, line: 7, cuts: 1, time: 3, untimed: 0, length: 2 },
  ]);
});
