// Tool lists of CAM systems (CSV) and the shape of a tool from its entry.
// No three.js here, so that test-tools.mjs runs it in Node.
//
// CAM systems name and order their columns differently, so columns are found
// by name (COLUMNS), never by place. What a list does not say stays null and
// is named in the tool's `assumed`; nothing is guessed silently.

/** Column names by meaning, the most certain first; compared by `plain`. */
const COLUMNS = {
  number: ['toolnumber', 'toolno', 'toolnum', 'toolnr', 'tnumber', 'tno', 'number', 'tool', 'no', 'nr', 't'],
  diameter: ['tooldiameter', 'cuttingdiameter', 'cutterdiameter', 'cutdiameter', 'diameter', 'dia', 'diam'],
  type: ['tooltype', 'cuttertype', 'type', 'toolusertype'],
  name: ['tooldescription', 'description', 'toolcomment', 'comment', 'toolname', 'name'],
  corner: ['toolcornerradius', 'cornerradius', 'cornerrad', 'radius'],
  profile: ['toolprofileradius', 'profileradius'],
  tipAngle: ['tooltipangle', 'tipangle', 'pointangle', 'angle'],
  tipDiameter: ['tooltipdiameter', 'tipdiameter'],
  chamfer: ['chamferlength'],
  cutting: ['toolflutelength', 'flutelength', 'cuttinglength', 'cutlength', 'lengthofcut', 'loc'],
  shoulder: ['toolshoulderlength', 'shoulderlength', 'necklength'],
  shoulderDiameter: ['toolshoulderdiameter', 'shoulderdiameter', 'neckdiameter'],
  shoulderAngle: ['shoulderangle'],
  shank: ['toolshaftdiameter', 'shankdiameter', 'shaftdiameter', 'shankdia'],
  stickout: ['toolbodylength', 'lengthbelowholder', 'stickout', 'stickoutlength', 'protrusion', 'protrusionlength', 'overhang', 'outsideholderlength', 'ohl', 'bodylength', 'length'],
  total: ['tooloveralllength', 'overalllength', 'totallength', 'oal'],
  taper: ['tooltaperangle', 'taperangle'],
  holder: ['holderdescription', 'holdername', 'holder'],
  unit: ['toolunit', 'unitsdiameter', 'units', 'unit'],
  lengthUnit: ['unitslength'],
};
const LENGTHS = ['cutting', 'shoulder', 'stickout', 'total', 'chamfer'];
const DIAMETERS = ['diameter', 'corner', 'profile', 'tipDiameter', 'shoulderDiameter', 'shank'];
const ANGLES = ['tipAngle', 'shoulderAngle', 'taper'];
// The tool types whose cutter is drawn as it is, by the words lists name them
// with, and the words of forms that are not: those are named in `assumed`.
const DRAWN = /\b(end|face|flat|square|shell|ball|bull|corner|drill|ream(er|ing)?|tap(ping)?\b|bor(e|ing)|chamfer)/i;
const NOT_DRAWN = /barrel|lens|form|dove|slot|lolli|undercut|thread|cent(er|re)|step|counter|engrav/i;
const HEADER_WITHIN = 50; // rows searched for the header: a title may come first
const UNIT_MM = { mm: 1, in: 25.4 };

const plain = (s) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');

/** `mm` or `in` for the ways lists write a unit, or null. */
function unitOf(s) {
  const u = s.trim().toLowerCase().replace(/\.$/, '');
  if (/^(mm|millimet(er|re)s?|metric)$/.test(u)) return 'mm';
  if (/^(in|inch|inches|imperial|")$/.test(u)) return 'in';
  return null;
}

/**
 * Splits CSV text into rows of `{ line, cells }` (lines counted from 1).
 * Quotes count only around a whole field, so an inch mark inside one
 * (`1/2" MILL`) is text; a field may hold separators and line breaks.
 */
export function parseCsv(text, separator) {
  const rows = [];
  let cells = [];
  let line = 1;
  let start = 1;
  let i = 0;
  const endRow = () => {
    if (cells.some((c) => c !== '')) rows.push({ line: start, cells });
    cells = [];
  };
  while (i < text.length) {
    let j = i;
    while (text[j] === ' ') j++;
    let field;
    if (text[j] === '"') {
      const from = line;
      field = '';
      for (j++; ; j++) {
        if (j >= text.length) throw new Error(`line ${from}: a quote is not closed`);
        if (text[j] === '"') {
          if (text[j + 1] === '"') {
            field += '"';
            j++;
            continue;
          }
          let k = j + 1;
          while (text[k] === ' ') k++;
          if (k >= text.length || text[k] === separator || text[k] === '\n' || text[k] === '\r') {
            j = k;
            break;
          }
        }
        if (text[j] === '\n') line++;
        field += text[j];
      }
    } else {
      j = i;
      while (j < text.length && text[j] !== separator && text[j] !== '\n' && text[j] !== '\r') j++;
      field = text.slice(i, j);
    }
    cells.push(field.trim());
    if (text[j] === separator) {
      i = j + 1;
      if (i >= text.length) cells.push('');
      continue;
    }
    if (text[j] === '\r' && text[j + 1] === '\n') j++;
    i = j + 1;
    endRow();
    line++;
    start = line;
  }
  endRow();
  return rows;
}

/** A column's names (`Flute Length (tool_fluteLength)` has two) and its unit, if it says one. */
function columnNames(cell) {
  let unit = null;
  const names = [];
  const rest = cell.replace(/[([]([^)\]]*)[)\]]/g, (_, inner) => {
    const u = unitOf(inner);
    if (u) unit = u;
    else names.push(plain(inner));
    return ' ';
  });
  return { names: [...names, plain(rest)].filter(Boolean), unit };
}

/** Where each meaning's column is, `{ key: { index, unit } }`, for a header row. */
function mapColumns(cells) {
  const heads = cells.map(columnNames);
  const map = {};
  for (const [key, aliases] of Object.entries(COLUMNS)) {
    for (const alias of aliases) {
      const index = heads.findIndex((h) => h.names.includes(alias));
      if (index >= 0) {
        map[key] = { index, unit: heads[index].unit };
        break;
      }
    }
  }
  return map;
}

/** The number in a cell with the unit written after it, or null. `1,5` is 1.5. */
function numberIn(cell) {
  const m = /^([-+]?(?:\d+(?:[.,]\d*)?|[.,]\d+)(?:e[-+]?\d+)?)\s*(.*)$/i.exec(cell);
  if (!m) return null;
  const value = Number(m[1].replace(',', '.'));
  const unit = unitOf(m[2]);
  if (!Number.isFinite(value) || (m[2] && !unit && !/^(°|deg|degrees?)$/i.test(m[2]))) return null;
  return { value, unit };
}

function toolNumber(cell) {
  const m = /^[t#]?\s*0*(\d+)(?:\.0*)?$/i.exec(cell);
  return m ? Number(m[1]) : null;
}

/**
 * The outlines after the tools: a `Holders` section with, for each tool, its
 * number and the holder's name, then points `L: x = .., y = ..` and arcs
 * `C: x = .., y = .., Radius = .., Sa = .., Sweep = ..` (centre, start angle
 * and sweep in radians), x along the axis from the holder's face, y the
 * radius. Returns `[x, y]` points, or null where an outline does not hold
 * together.
 */
function outline(rows) {
  const points = [];
  for (const row of rows) {
    const at = {};
    for (const m of row.matchAll(/(\w+)\s*=\s*(-?\d+(?:\.\d+)?(?:e[-+]?\d+)?)/gi)) at[m[1].toLowerCase()] = Number(m[2]);
    if (!Number.isFinite(at.x) || !Number.isFinite(at.y)) return null;
    if (/^L/i.test(row)) {
      points.push([at.x, at.y]);
      continue;
    }
    if (![at.radius, at.sa, at.sweep].every(Number.isFinite)) return null;
    const on = (a) => [at.x + at.radius * Math.cos(a), at.y + at.radius * Math.sin(a)];
    const [x, y] = on(at.sa);
    const last = points.at(-1);
    if (!last || Math.hypot(last[0] - x, last[1] - y) > 0.01) return null;
    for (let k = 1; k <= 8; k++) points.push(on(at.sa + (at.sweep * k) / 8));
  }
  if (points.length < 2 || points.some(([, y]) => y < -1e-6)) return null;
  // `+ 0`: no negative zero.
  return points.map(([x, y]) => [x + 0, Math.max(0, y)]);
}

const isOutline = (cell) => /^[LC]\s*:\s*x\s*=/i.test(cell);

/**
 * Reads a tool list. Returns `{ tools, warnings }`: `tools` a Map from the
 * tool number to its entry, lengths in mm, `null` where the list does not
 * say; `warnings` what was left out or assumed. Throws if there is no table
 * with a tool number and a diameter.
 */
export function parseToolList(text) {
  let best = null;
  let failure = null;
  let seen = [];
  for (const separator of [',', ';', '\t', '|']) {
    let rows;
    try {
      rows = parseCsv(text, separator);
    } catch (e) {
      failure ??= e;
      continue;
    }
    if ((rows[0]?.cells.length ?? 0) > seen.length) seen = rows[0].cells;
    const head = rows.slice(0, HEADER_WITHIN).findIndex((r) => {
      const m = mapColumns(r.cells);
      return m.number && m.diameter && m.number.index !== m.diameter.index;
    });
    if (head < 0) continue;
    const columns = mapColumns(rows[head].cells);
    const found = Object.keys(columns).length;
    if (!best || found > best.found) best = { rows, head, columns, found };
  }
  if (!best) {
    if (failure) throw failure;
    throw new Error(`no tool table: it needs a column for the tool number and one for the diameter${seen.length > 1 ? ` (first row: ${seen.slice(0, 8).join(', ')}${seen.length > 8 ? ', ...' : ''})` : ''}`);
  }

  const { rows, head, columns } = best;
  const tools = new Map();
  const warnings = [];
  const holders = new Map();
  const shapes = new Set();
  let section = null;
  let unitAssumed = false;
  let open = null; // the holder whose outline is being read
  const closeOutline = () => {
    if (!open) return;
    const points = outline(open.rows);
    if (points) holders.set(open.number, { name: open.name, points });
    else warnings.push(`line ${open.line}: the holder outline of T${open.number} cannot be read`);
    open = null;
  };

  for (const { line, cells } of rows.slice(head + 1)) {
    const filled = cells.filter((c) => c !== '');
    if (filled.length === 1 && /^(shapes|holders)$/i.test(filled[0])) {
      closeOutline();
      section = filled[0].toLowerCase();
      continue;
    }
    if (section) {
      if (isOutline(cells[0])) {
        open?.rows.push(cells[0]);
        continue;
      }
      closeOutline();
      const number = toolNumber(cells[0]);
      if (number === null) continue; // the section's own header
      if (section === 'shapes') shapes.add(number);
      else open = { number, name: cells[1] ?? '', line, rows: [] };
      continue;
    }

    const cell = (key) => (columns[key] ? cells[columns[key].index] ?? '' : '');
    const number = toolNumber(cell('number'));
    if (number === null) {
      warnings.push(`line ${line}: no tool number in "${cell('number')}", left out`);
      continue;
    }
    const general = unitOf(cell('unit'));
    const size = (key) => {
      const n = numberIn(cell(key));
      if (!n || n.value < 0) return null;
      const row = LENGTHS.includes(key) ? unitOf(cell('lengthUnit')) ?? general : general;
      const unit = n.unit ?? columns[key].unit ?? row ?? columns.diameter.unit;
      if (!unit && n.value > 0) unitAssumed = true;
      return n.value * UNIT_MM[unit ?? 'mm'];
    };
    const t = { number, name: cell('name'), type: cell('type'), holder: cell('holder') };
    for (const key of [...DIAMETERS, ...LENGTHS]) t[key] = size(key);
    for (const key of ANGLES) t[key] = numberIn(cell(key))?.value ?? null;
    if (!(t.diameter > 0)) {
      warnings.push(`line ${line}: T${number} has no diameter ("${cell('diameter')}"), left out`);
      continue;
    }
    const before = tools.get(number);
    if (before) {
      // One tool may have a row for each of its cutting presets.
      const same = [...DIAMETERS, ...LENGTHS, ...ANGLES].every((k) => before[k] === t[k]);
      if (!same) warnings.push(`line ${line}: T${number} again with another shape, the first one is used`);
      continue;
    }
    tools.set(number, t);
  }
  closeOutline();
  for (const [number, h] of holders) {
    const t = tools.get(number);
    if (!t) continue;
    t.outline = h.points;
    t.holder ||= h.name;
  }
  const shaped = [...shapes].filter((n) => tools.has(n));
  if (shaped.length) warnings.push(`the form of ${shaped.map((n) => `T${n}`).join(', ')} (Shapes) is not read: drawn from the diameter and lengths`);
  if (unitAssumed) warnings.push('no unit given: read as mm');
  if (!tools.size) throw new Error(`no tool in the table${warnings.length ? `: ${warnings[0]}` : ''}`);
  return { tools, warnings };
}

/**
 * The end of a lens cutter: an arc of the profile radius about the tool's
 * axis, then the corner radius, tangent to it and to the side. Null where the
 * two radii do not fit the diameter.
 */
function lensEnd(R, profile, corner) {
  if (!(profile >= R && corner < R)) return null;
  // The corner's centre, on a circle inside the profile's.
  const x = R - corner;
  const y = profile - Math.sqrt((profile - corner) ** 2 - x * x);
  const meet = Math.asin(x / (profile - corner)); // where the arcs meet, from the axis
  const points = [[0, 0]];
  for (let k = 1; k <= 12; k++) {
    const a = (k * meet) / 12;
    points.push([profile * Math.sin(a), profile * (1 - Math.cos(a))]);
  }
  for (let k = 1; corner > 0 && k <= 12; k++) {
    const a = meet + (k * (Math.PI / 2 - meet)) / 12;
    points.push([x + corner * Math.sin(a), y - corner * Math.cos(a)]);
  }
  return points;
}

const isLens = (t) => /lens/i.test(t.type) && t.profile > 0;

/**
 * The outline of a tool in mm, `[radius, height above the tip]` from the
 * axis out and back: `cutter` (what cuts), `body` (neck and shank, null if
 * the cutter reaches the holder) and `holder`; `assumed` names what is drawn
 * plain: what the list does not say, a taper, and a form (barrel, dovetail,
 * thread mill ...) that is not drawn as it is.
 */
export function toolShape(t) {
  const assumed = [];
  const R = t.diameter / 2;
  const lens = isLens(t) ? lensEnd(R, t.profile, t.corner ?? 0) : null;
  const cutter = lens ?? [[0, 0]];
  if (!lens && (t.profile > 0 || !DRAWN.test(t.type) || NOT_DRAWN.test(t.type))) assumed.push('form');
  const corner = /ball/i.test(t.type) ? R : Math.min(t.corner ?? 0, R);
  const point = /drill/i.test(t.type) && t.tipAngle > 0 && t.tipAngle < 180;
  if (lens) {
    // Its end is complete.
  } else if (corner > 0) {
    if (corner < R) cutter.push([R - corner, 0]);
    for (let k = 1; k <= 12; k++) {
      const a = (k * Math.PI) / 24;
      cutter.push([R - corner + corner * Math.sin(a), corner * (1 - Math.cos(a))]);
    }
  } else if (point) {
    cutter.push([R, R / Math.tan((t.tipAngle * Math.PI) / 360)]);
  } else if (t.chamfer > 0 && t.tipDiameter != null && t.tipDiameter < t.diameter) {
    if (t.tipDiameter > 0) cutter.push([t.tipDiameter / 2, 0]);
    cutter.push([R, t.chamfer]);
  } else {
    cutter.push([R, 0]);
  }
  const tip = cutter.at(-1)[1];
  if (t.taper) assumed.push('taper');

  let stickout = t.stickout || t.total;
  if (!stickout) {
    stickout = Math.max(t.cutting ?? 0, t.shoulder ?? 0, 4 * t.diameter);
    assumed.push('length');
  }
  stickout = Math.max(stickout, tip);
  if (!t.cutting) assumed.push('cutting length');
  const cut = Math.min(Math.max(t.cutting || Math.min(3 * t.diameter, stickout), tip), stickout);
  if (cut > tip) cutter.push([R, cut]);
  cutter.push([0, cut]);

  const neck = t.shoulderDiameter > 0 ? t.shoulderDiameter / 2 : R;
  const shank = t.shank > 0 ? t.shank / 2 : R;
  let body = null;
  if (cut < stickout) {
    const shoulder = Math.max(cut, Math.min(t.shoulder ?? cut, stickout));
    body = [[0, cut], [neck, cut]];
    if (shoulder > cut) body.push([neck, shoulder]);
    if (shoulder < stickout) {
      let z = shoulder;
      if (shank > neck && t.shoulderAngle > 0 && t.shoulderAngle < 90) {
        const slope = Math.tan((t.shoulderAngle * Math.PI) / 180);
        z += (shank - neck) / slope;
        if (z >= stickout) body.push([neck + (stickout - shoulder) * slope, stickout]);
      }
      if (z < stickout) {
        if (shank !== neck) body.push([shank, z]);
        body.push([shank, stickout]);
      }
    }
    body.push([0, stickout]);
  }

  let holder;
  if (t.outline) {
    holder = t.outline.map(([x, y]) => [y, stickout + x]);
  } else {
    const r = Math.max(shank * 1.8, shank + 5);
    holder = [[0, stickout], [r, stickout], [r, stickout + 40], [0, stickout + 40]];
    assumed.push('holder');
  }
  return { cutter, body, holder, stickout, assumed };
}

/** `BALL 6 (ø6 R3)`: the entry's name and its size in mm; a lens has its profile radius too. */
export function toolLabel(t) {
  const n = (v) => String(Number(v.toFixed(3)));
  const corner = /ball/i.test(t.type) ? t.diameter / 2 : t.corner;
  const size = `ø${n(t.diameter)}${corner > 0 ? ` R${n(corner)}` : ''}${isLens(t) ? ` lens R${n(t.profile)}` : ''}`;
  return `${t.name || t.type || 'tool'} (${size})`;
}

/**
 * The text of a tool list file. CAM systems and spreadsheets do not always
 * write UTF-8: UTF-16 is read by its byte order mark, anything else that is
 * not UTF-8 as Windows-1252, with `exact` false (numbers are sure, names in
 * other alphabets are not).
 */
export function decodeToolList(buffer) {
  const b = new Uint8Array(buffer);
  if (b[0] === 0xff && b[1] === 0xfe) return { text: new TextDecoder('utf-16le').decode(b), exact: true };
  if (b[0] === 0xfe && b[1] === 0xff) return { text: new TextDecoder('utf-16be').decode(b), exact: true };
  try {
    return { text: new TextDecoder('utf-8', { fatal: true }).decode(b), exact: true };
  } catch {
    return { text: new TextDecoder('windows-1252').decode(b), exact: false };
  }
}
