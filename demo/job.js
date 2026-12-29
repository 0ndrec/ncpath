// The work a page must not wait for: running ncpath.wasm, and reading output
// files. It runs in a worker (worker.js) and sends the document in pieces the
// page takes in one by one. No DOM here, so that test-job.mjs runs it in Node.
import { runWasi } from './wasi.js';

/** About how much NDJSON goes into one message: a few ms to parse. */
const PIECE = 1 << 20;

/** Record types and where they go in a document. */
const LISTS = { diagnostic: 'diagnostics', finding: 'findings', skipped: 'skipped', segment: 'segments' };

const text8 = () => new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
const BOM = [0xef, 0xbb, 0xbf];

/**
 * Takes NDJSON as bytes, in any cuts, and posts it as messages:
 * `{ type: 'header' | 'end', json }` and `{ type: 'list', list, json }`,
 * `json` an array of records without their `type`.
 */
export class RecordReader {
  constructor(post, piece = PIECE) {
    this.post = post;
    this.piece = piece;
    this.chunks = [];
    this.size = 0;
    this.started = false; // the header goes at once: it has the totals
  }

  push(bytes) {
    this.chunks.push(bytes);
    this.size += bytes.length;
    if (this.size >= this.piece || (!this.started && bytes.includes(10))) this.flush(false);
  }

  /** Posts what is left, also a last line without a line end. */
  finish() {
    this.flush(true);
  }

  flush(all) {
    const bytes = join(this.chunks, this.size);
    const end = all ? bytes.length : bytes.lastIndexOf(10) + 1;
    const rest = bytes.subarray(end);
    this.chunks = rest.length ? [rest] : [];
    this.size = rest.length;
    if (!end) return;
    this.started = true;
    let list = null;
    let records = [];
    const send = () => {
      if (records.length) this.post({ type: 'list', list, json: `[${records.join(',')}]` });
      records = [];
    };
    for (const line of text8().decode(bytes.subarray(0, end)).split('\n')) {
      if (!line.trim()) continue;
      const [type, json] = untyped(line);
      if (type === 'header' || type === 'end') {
        send();
        this.post({ type, json });
      } else if (LISTS[type]) {
        if (list !== LISTS[type]) send();
        list = LISTS[type];
        records.push(json);
      }
    }
    send();
  }
}

/** A record's type and its JSON without it; ncpath writes the type first. */
function untyped(line) {
  const m = /^\{"type":"(\w+)"(?:,|(?=\}))/.exec(line);
  if (m) return [m[1], `{${line.slice(m[0].length)}`];
  const { type, ...rest } = JSON.parse(line);
  return [type, JSON.stringify(rest)];
}

function join(chunks, size) {
  if (chunks.length === 1) return chunks[0];
  const all = new Uint8Array(size);
  let at = 0;
  for (const c of chunks) {
    all.set(c, at);
    at += c.length;
  }
  return all;
}

/** Puts the messages of a job together into a document, on the page's side. */
export class DocumentBuilder {
  constructor() {
    this.doc = { diagnostics: [], findings: [], skipped: [], segments: [] };
    this.end = null;
  }

  add({ type, list, json }) {
    if (type === 'header') Object.assign(this.doc, JSON.parse(json));
    else if (type === 'list') for (const r of JSON.parse(json)) this.doc[list].push(r);
    else if (type === 'end') this.end = JSON.parse(json);
  }

  /** How many segments are here, and how many there will be (null: not said). */
  progress() {
    return { done: this.doc.segments.length, total: this.doc.summary?.segments ?? null };
  }

  /** The document; throws if records are missing. */
  finish() {
    const { doc, end } = this;
    const counts = ['findings', 'skipped', 'segments'].concat(end && 'diagnostics' in end ? ['diagnostics'] : []);
    if (!end || counts.some((k) => end[k] !== doc[k].length)) throw new Error('the output is incomplete: records are missing, or the end record that counts them');
    if (!('diagnostics' in end)) delete doc.diagnostics; // format before 3
    return doc;
  }
}

/** Posts a whole document in pieces, as the reader does. */
function postDocument(doc, post) {
  const lists = Object.values(LISTS).filter((k) => Array.isArray(doc[k]));
  const head = Object.fromEntries(Object.entries(doc).filter(([k]) => !lists.includes(k)));
  post({ type: 'header', json: JSON.stringify(head) });
  const EACH = 2000;
  for (const list of lists) {
    for (let i = 0; i < doc[list].length; i += EACH) post({ type: 'list', list, json: JSON.stringify(doc[list].slice(i, i + EACH)) });
  }
  post({ type: 'end', json: JSON.stringify(Object.fromEntries(lists.map((k) => [k, doc[k].length]))) });
}

/**
 * Does one job and posts what comes of it, the last message being `done` or
 * `failed` (`message`):
 * - `{ kind: 'run', module, args, stdin, files }` runs ncpath with `--ndjson`:
 *   `started`, the document, `done` with `ms` and `bytes`;
 * - `{ kind: 'read', file, ndjson }` reads an output file: the document and
 *   `done` with `bom`, whether a byte order mark was removed; for JSON that
 *   is not ncpath's, `done` with its `text` and no document.
 */
export async function doJob(job, post) {
  try {
    if (job.kind === 'run') await run(job, post);
    else await read(job, post);
  } catch (e) {
    post({ type: 'failed', message: `${job.kind === 'run' ? 'error: ' : ''}${e?.message ?? e}` });
  }
}

async function run({ module, args, stdin, files }, post) {
  const reader = new RecordReader(post);
  let bytes = 0;
  post({ type: 'started' });
  const t0 = performance.now();
  const r = await runWasi(module, ['--ndjson', ...args], {
    stdin,
    files,
    onStdout(chunk) {
      bytes += chunk.length;
      reader.push(chunk);
    },
  });
  if (r.code !== 0) {
    post({ type: 'failed', message: `ncpath exited with ${r.code}:\n${r.stderr.trim()}` });
    return;
  }
  reader.finish();
  post({ type: 'done', ms: performance.now() - t0, bytes });
}

async function read({ file, ndjson }, post) {
  let bytes = new Uint8Array(await file.arrayBuffer());
  const bom = BOM.every((b, i) => bytes[i] === b);
  if (bom) bytes = bytes.subarray(BOM.length);
  let text;
  try {
    text = text8().decode(bytes);
  } catch {
    throw new Error('not UTF-8 text (ncpath reads UTF-8, as on the command line)');
  }
  if (ndjson) {
    const reader = new RecordReader(post);
    for (let i = 0; i < bytes.length; i += PIECE) reader.push(bytes.subarray(i, i + PIECE));
    reader.finish();
    post({ type: 'done', bom });
    return;
  }
  const value = JSON.parse(text);
  if (value?.format === 'ncpath') {
    postDocument(value, post);
    post({ type: 'done', bom });
  } else {
    post({ type: 'done', bom, text });
  }
}
