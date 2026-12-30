// Work on the text of a program for the editor: searching, colours, line
// ends, and what the document says of its lines. Nothing here decides what a
// block means: that is ncpath's. No DOM here, so that test-gcode.mjs runs it
// in Node.

/**
 * How the lines of a text end: `end` is the most frequent line end (`\n` if
 * there is none), `mixed` whether there are others too.
 */
export function lineEnds(text) {
  const crlf = (text.match(/\r\n/g) ?? []).length;
  const lf = (text.match(/\n/g) ?? []).length - crlf;
  const cr = (text.match(/\r/g) ?? []).length - crlf;
  const by = [['\n', lf], ['\r\n', crlf], ['\r', cr]].sort((a, b) => b[1] - a[1]);
  return { end: by[0][0], mixed: by[1][1] > 0 };
}

/** The line (from 0) that the character at `offset` is in. */
export function lineAt(text, offset) {
  let n = 0;
  for (let i = text.indexOf('\n'); i >= 0 && i < offset; i = text.indexOf('\n', i + 1)) n++;
  return n;
}

/** Where line `line` (from 0) begins; the length of the text if it has fewer. */
export function lineStart(text, line) {
  let at = 0;
  for (let k = 0; k < line; k++) {
    at = text.indexOf('\n', at) + 1;
    if (!at) return text.length;
  }
  return at;
}

/**
 * Where `query` is in the text, upper and lower case alike: the offsets, in
 * order, not overlapping. With `word` only whole G-code words count: `G1` is
 * found in `N10G1X5`, not in `G10`, `G17` or `G1.5`, and `X5` not in `X5.2`.
 * `G1` and `G01` are different texts here.
 */
export function findAll(text, query, word = false) {
  if (!query) return [];
  let pattern = query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  if (word) {
    const digit = /[\d.]/;
    const letter = /[a-z_]/i;
    const edge = (c) => (digit.test(c) ? '[\\d.]' : letter.test(c) ? '[a-z_]' : null);
    const [before, after] = [edge(query[0]), edge(query[query.length - 1])];
    if (before) pattern = `(?<!${before})${pattern}`;
    if (after) pattern += `(?!${after})`;
  }
  return Array.from(text.matchAll(new RegExp(pattern, 'gi')), (m) => m.index);
}

/** The text with `by` in place of the `length` characters at each offset. */
export function replaceAt(text, offsets, length, by) {
  const parts = [];
  let from = 0;
  for (const at of offsets) {
    parts.push(text.slice(from, at), by);
    from = at + length;
  }
  parts.push(text.slice(from));
  return parts.join('');
}

const KINDS = { G: 'g', M: 'm', T: 't', N: 'n', O: 'n', F: 'f', S: 'f' };
const TOKEN = /\([^)]*\)?|;.*|#<[^>]*>?|#+\d*|[A-Za-z_]{2,}|[A-Za-z]\s*[-+]?\s*[\d.]*/g;
const LONG = 2000; // characters of a line that is not coloured any more

/**
 * The pieces of a line for colouring, each `[kind, text]`, that together are
 * the line. The kinds: `c` comment, `g`, `m`, `t`, `n` (numbers of blocks and
 * programs), `f` (feed and speed), `v` (macro variables and words such as
 * `IF`), and `` for the rest.
 */
export function pieces(line) {
  if (line.length > LONG) return [['', line]];
  const out = [];
  const add = (kind, text) => {
    if (!text) return;
    const last = out[out.length - 1];
    if (last && last[0] === kind) last[1] += text;
    else out.push([kind, text]);
  };
  let from = 0;
  for (const m of line.matchAll(TOKEN)) {
    add('', line.slice(from, m.index));
    const [t] = m;
    const kind = t[0] === '(' || t[0] === ';' ? 'c' : t[0] === '#' || /^[A-Za-z_]{2}/.test(t) ? 'v' : (KINDS[t[0].toUpperCase()] ?? '');
    add(kind, t);
    from = m.index + t.length;
  }
  add('', line.slice(from));
  return out;
}

const RANK = ['Error', 'Skipped', 'Finding', 'Warning', 'Info'];
/** Sorts notes, `{ rank, text }`, the most serious first. */
export const byRank = (a, b) => RANK.indexOf(a.rank) - RANK.indexOf(b.rank);

/**
 * What a document says of each line of the program: a map from the line to
 * `{ segments, called, notes }`: the indices of its segments in the order they
 * run, how many segments run inside a call in this line, and `{ rank, text }` of its diagnostics, findings and skipped blocks, the
 * most serious first (see `RANK`).
 */
export function linesOf(doc) {
  const lines = new Map();
  const at = (line) => {
    let l = lines.get(line);
    if (!l) lines.set(line, (l = { segments: [], called: 0, notes: [] }));
    return l;
  };
  doc.segments.forEach((s, i) => {
    at(s.line).segments.push(i);
    for (const line of s.calls ?? []) at(line).called++;
  });
  const note = (line, rank, text) => {
    const { notes } = at(line);
    // A block of a subprogram is skipped each time it is called.
    if (!notes.some((n) => n.text === text)) notes.push({ rank, text });
  };
  for (const d of doc.diagnostics ?? []) if (d.line != null) note(d.line, d.severity, `${d.code}: ${d.message}`);
  for (const f of doc.findings) note(f.line, 'Finding', `${f.kind}: ${f.text}`);
  for (const k of doc.skipped) note(k.line, 'Skipped', `skipped: ${k.reason}`);
  for (const l of lines.values()) if (l.notes.length > 1) l.notes.sort(byRank);
  return lines;
}

/**
 * The operations of a document: the runs of segments with the same tool, each
 * `{ tool, first, last, line, cuts, time, untimed, length }` with the indices of
 * its segments, the line of the main program where it begins, how many of them
 * cut, their minutes, how many have no known time, and their length.
 */
export function operations(segments) {
  const out = [];
  segments.forEach((s, i) => {
    const tool = s.modal?.tool ?? null;
    let o = out[out.length - 1];
    if (!o || o.tool !== tool) {
      o = { tool, first: i, last: i, line: s.calls?.[0] ?? s.line, cuts: 0, time: 0, untimed: 0, length: 0 };
      out.push(o);
    }
    o.last = i;
    if (s.kind === 'Rapid') return;
    o.cuts++;
    o.length += s.length;
    if (s.time == null) o.untimed++;
    else o.time += s.time;
  });
  return out;
}
