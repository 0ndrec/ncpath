// Writes the example programs of the demo (demo/programs/*.nc).
//   node demo/make-programs.mjs
//
// The parts are made up for the demo: no customer's part, no CAM system's
// output. They are written the way a shop's programs are: the next tool is
// selected right after each change, holes are drilled with cycles, repeated
// work is in subprograms. All use the tools of tools.csv.
import { writeFileSync } from 'node:fs';

const rad = (d) => (d * Math.PI) / 180;
const deg = (r) => (r * 180) / Math.PI;
const sin = (d) => Math.sin(rad(d));
const cos = (d) => Math.cos(rad(d));

/** A number as posts write it: three decimals at most, a point always. */
function num(v, digits = 3) {
  const s = v.toFixed(digits).replace(/0+$/, '');
  return Number(s) === 0 ? '0.' : s;
}

/** A program: blocks as written, moves without the words that do not change. */
class Program {
  constructor() {
    this.lines = ['%'];
    this.last = {};
    this.motion = null;
  }
  raw(...lines) {
    this.lines.push(...lines);
    return this;
  }
  /** Writes `code` with `words`; axis words equal to the last ones are left out. */
  move(code, words, tail = '') {
    const out = [];
    for (const [a, v] of Object.entries(words)) {
      const s = num(v);
      if ('XYZABC'.includes(a)) {
        if (this.last[a] === s) continue;
        this.last[a] = s;
      }
      out.push(a + s);
    }
    if (!out.length && !tail) return this;
    // Arcs are written with their code every time, lines when it changes.
    const g = code !== this.motion || code === 'G2' || code === 'G3' ? [code] : [];
    this.motion = code;
    return this.raw([...g, ...out, tail].filter(Boolean).join(' '));
  }
  rapid(words, tail) {
    return this.move('G0', words, tail);
  }
  line(words, f) {
    return this.move('G1', words, f ? `F${num(f)}` : '');
  }
  /** An arc to `words` around the centre `[i, j]` from its start. */
  arc(code, words, [i, j], f) {
    const s = Object.entries(words).map(([a, v]) => {
      this.last[a] = num(v);
      return a + num(v);
    });
    this.motion = code;
    return this.raw(`${code} ${s.join(' ')} I${num(i)} J${num(j)}${f ? ` F${num(f)}` : ''}`);
  }
  /** Positions and the motion code are written in full after this. */
  forget() {
    this.last = {};
    this.motion = null;
    return this;
  }
  save(name) {
    this.raw('%');
    writeFileSync(new URL(`programs/${name}.nc`, import.meta.url), `${this.lines.join('\n')}\n`);
    console.log(`${name}.nc: ${this.lines.length} lines`);
  }
}

const TOOLS = {
  1: 'FACE MILL D50',
  2: 'END MILL D16',
  3: 'END MILL D10',
  4: 'END MILL D6',
  5: 'BALL NOSE D6',
  6: 'SPOT DRILL D10 90 DEG',
  7: 'DRILL D6.8',
  8: 'TAP M8',
  9: 'DRILL D9',
  10: 'BALL NOSE D8',
};

/** Changes to tool `t` and selects `next`. */
function change(p, n, what, t, next, s) {
  p.raw('', `N${n} (${what})`, `T${t} M6 (${TOOLS[t]})`);
  if (next) p.raw(`T${next}`);
  return p.raw(`S${s} M3`).forget();
}
const away = (p) => p.raw('M9', 'M5');

/** One turn clockwise around a rounded rectangle, in and out on an arc. */
function outline(p, hx, hy, r, { z, lead = 10, feed, plunge, comp }) {
  const x0 = -hx - lead;
  p.rapid({ X: x0 - (comp ? 6 : 0), Y: -lead }).rapid({ Z: z + 5 }).line({ Z: z }, plunge);
  if (comp) p.raw(`G41 D${comp} X${num(x0)} F${num(feed)}`).last.X = num(x0);
  p.arc('G3', { X: -hx, Y: 0 }, [0, lead], feed);
  p.line({ Y: hy - r }).arc('G2', { X: -hx + r, Y: hy }, [r, 0]);
  p.line({ X: hx - r }).arc('G2', { X: hx, Y: hy - r }, [0, -r]);
  p.line({ Y: -hy + r }).arc('G2', { X: hx - r, Y: -hy }, [-r, 0]);
  p.line({ X: -hx + r }).arc('G2', { X: -hx, Y: -hy + r }, [0, r]);
  p.line({ Y: 0 }).arc('G3', { X: x0, Y: lead }, [-lead, 0]);
  if (comp) p.raw(`G1 G40 X${num(x0 - 6)}`).last.X = num(x0 - 6);
  p.motion = null;
}

/** Turns around (cx, cy) at radius r from z0 down to z1, then one flat turn. */
function helix(p, cx, cy, r, z0, z1, pitch, feed) {
  p.line({ X: cx + r, Y: cy }, feed).line({ Z: z0 });
  const n = Math.ceil((z0 - z1) / pitch - 1e-9);
  for (let k = 1; k <= n; k++) p.arc('G3', { X: cx + r, Y: cy, Z: z0 + ((z1 - z0) * k) / n }, [-r, 0]);
  p.arc('G3', { X: cx + r, Y: cy }, [-r, 0]);
}

/* ------------------------------------------------------------------ */
/* Bearing housing: three axes                                         */
/* ------------------------------------------------------------------ */
function housing() {
  const p = new Program();
  const corners = [[-48, -28], [48, -28], [48, 28], [-48, 28]];
  const bolts = [45, 135, 225, 315].map((a) => [32 * cos(a), 32 * sin(a)]);
  p.raw(
    'O2001 (BEARING HOUSING, 120X80X25, ALUMINIUM)',
    '(ZERO: CENTRE OF THE PART, TOP OF THE FINISHED FACE. STOCK 126X86X27)',
    '(BEARING SEAT D47 H7 DEPTH 12, THROUGH BORE D32, 4X M8, 4X D9 WITH COUNTERBORE D15)',
    'G21 G17 G90 G94 G40 G49 G80',
    'G54',
  );

  change(p, 10, 'FACE', 1, 2, 6000);
  p.rapid({ X: -92, Y: -32 }).raw('G43 H1 Z50. M8').rapid({ Z: 3 });
  for (const z of [0.3, 0]) {
    [-32, 0, 32].forEach((y, k) => {
      const s = k % 2 ? 1 : -1;
      if (k === 0) p.rapid({ X: -92, Y: y }).line({ Z: z }, 2000);
      else p.line({ Y: y });
      p.line({ X: -92 * s }, k ? 0 : 2400);
    });
    p.rapid({ Z: 3 });
  }
  p.rapid({ Z: 100 });
  away(p);

  change(p, 20, 'ROUGH OUTSIDE AND BORES', 2, 3, 8000);
  p.rapid({ X: -90, Y: -10 }).raw('G43 H2 Z50. M8').forget();
  for (const z of [-5, -10, -15, -20]) outline(p, 68.3, 48.3, 20.3, { z, feed: 2200, plunge: 1000 });
  p.rapid({ Z: 50 }).rapid({ X: 7.7, Y: 0 }).rapid({ Z: 3 });
  p.line({ Z: 1 }, 800);
  helix(p, 0, 0, 7.7, 1, -25.5, 2.5, 1400);
  p.line({ X: 0 }).rapid({ Z: 2 });
  for (const z of [-4, -8, -11.9]) {
    p.line({ Z: z }, 1000).line({ X: 7.2, Y: -8 }, 1800);
    p.arc('G3', { X: 15.2, Y: 0 }, [0, 8]).arc('G3', { X: 15.2, Y: 0 }, [-15.2, 0]).arc('G3', { X: 7.2, Y: 8 }, [-8, 0]);
    p.line({ X: 0, Y: 0 });
  }
  p.rapid({ Z: 100 });
  away(p);

  change(p, 30, 'COUNTERBORES, THEN FINISH WITH WEAR COMPENSATION', 3, 6, 12000);
  p.rapid({ X: corners[0][0], Y: corners[0][1] }).raw('G43 H3 Z50. M8').forget();
  for (const [x, y] of corners) {
    p.rapid({ X: x, Y: y }).rapid({ Z: 2 });
    p.line({ Z: 0.5 }, 1000);
    helix(p, x, y, 2.5, 0.5, -8.6, 1.5, 900);
    p.line({ X: x }).rapid({ Z: 5 });
  }
  const bore = (r, z, feed) => {
    p.rapid({ X: 0, Y: 0 }).rapid({ Z: z + 14 }).line({ Z: z }, 1500);
    p.raw(`G41 D3 X${num(r - 6)} Y-6. F${num(feed)}`).forget();
    p.arc('G3', { X: r, Y: 0 }, [0, 6]).arc('G3', { X: r, Y: 0 }, [-r, 0]).arc('G3', { X: r - 6, Y: 6 }, [-6, 0]);
    p.raw('G1 G40 X0. Y0.').forget();
    p.rapid({ Z: 5 });
  };
  p.raw('(SEAT D47 H7, BORE D32)');
  bore(18.5, -12, 900);
  bore(11, -25.5, 900);
  p.raw('(OUTSIDE)');
  outline(p, 65, 45, 17, { z: -20, feed: 1500, plunge: 1500, comp: 3 });
  p.rapid({ Z: 100 });
  away(p);

  change(p, 40, 'SPOT ALL HOLES, BREAK THE EDGES', 6, 7, 6000);
  p.rapid({ X: bolts[0][0], Y: bolts[0][1] }).raw('G43 H6 Z50. M8');
  p.raw('G99 G81 Z-4.2 R3. F600');
  for (const [x, y] of bolts.slice(1)) p.raw(`X${num(x)} Y${num(y)}`);
  p.raw('(THROUGH HOLES, IN THE COUNTERBORES)', `G98 G81 X${num(corners[0][0])} Y${num(corners[0][1])} Z-12.8 R-6. F600`);
  for (const [x, y] of corners.slice(1)) p.raw(`X${num(x)} Y${num(y)}`);
  p.raw('G80').forget();
  outline(p, 62, 42, 14, { z: -2.5, feed: 1200, plunge: 1200 });
  p.rapid({ Z: 5 }).rapid({ X: 0, Y: 0 }).line({ Z: -2.5 }, 1200).line({ X: 21.5 });
  p.arc('G3', { X: 21.5, Y: 0 }, [-21.5, 0]).line({ X: 0 }).rapid({ Z: 100 });
  away(p);

  change(p, 50, 'DRILL FOR M8', 7, 9, 4200);
  p.rapid({ X: bolts[0][0], Y: bolts[0][1] }).raw('G43 H7 Z50. M8');
  p.raw('G98 G83 Z-20. R3. Q5. F630');
  for (const [x, y] of bolts.slice(1)) p.raw(`X${num(x)} Y${num(y)}`);
  p.raw('G80', 'G0 Z100.');
  away(p);

  change(p, 60, 'DRILL D9 THROUGH, HIGH-SPEED PECKS', 9, 8, 3500);
  p.rapid({ X: corners[0][0], Y: corners[0][1] }).raw('G43 H9 Z50. M8');
  p.raw('G98 G73 Z-28.5 R-6. Q4. F700');
  for (const [x, y] of corners.slice(1)) p.raw(`X${num(x)} Y${num(y)}`);
  p.raw('G80', 'G0 Z100.');
  away(p);

  change(p, 70, 'TAP M8', 8, 1, 640);
  p.rapid({ X: bolts[0][0], Y: bolts[0][1] }).raw('G43 H8 Z50. M8');
  p.raw('G98 G84 Z-15. R5. F800');
  for (const [x, y] of bolts.slice(1)) p.raw(`X${num(x)} Y${num(y)}`);
  p.raw('G80', 'G0 Z100.');
  away(p).raw('G91 G28 Z0.', 'G28 X0. Y0.', 'G90', 'M30');
  p.save('housing');
}

/* ------------------------------------------------------------------ */
/* Hydraulic block: 3+2, tilted planes                                 */
/* ------------------------------------------------------------------ */
function manifold() {
  const p = new Program();
  const sides = [0, 90, 180, 270];
  p.raw(
    'O3001 (HYDRAULIC BLOCK, 80X80X60, STEEL)',
    '(ZERO: CENTRE OF THE TOP FACE, ON THE C AXIS)',
    '(FOUR 45 DEG FACES AND FOUR SIDES, EACH WITH A PORT DRILLED INTO THE GALLERY)',
    '(G68.2 SETS THE PLANE, G53.1 TURNS B AND C TO IT. THE PORTS ARE SUBPROGRAMS)',
    'G21 G17 G90 G94 G40 G49 G80',
    'G54',
  );
  /** The plane of a side: 45 degrees on the edge, or upright at Z-40. */
  const plane = (a, tilt) => {
    const [r, z] = tilt === 45 ? [33, -7] : [40, -40];
    p.raw(`(${tilt === 45 ? '45 DEG FACE' : 'SIDE'} AT C${a})`);
    p.raw(`G68.2 X${num(r * cos(a))} Y${num(r * sin(a))} Z${num(z)} I${num((a + 90) % 360)} J${num(tilt)} K0.`, 'G53.1').forget();
  };
  const each = (t, tilts, work) => {
    for (const tilt of tilts) {
      for (const a of sides) {
        plane(a, tilt);
        work(tilt);
        p.raw('G0 Z150.', 'G49', 'G69').forget();
      }
    }
  };
  const port = (t, o) => (tilt) => p.raw(`G0 G43 H${t} X0. Y0. Z50. M8`, `M98 P${tilt === 45 ? o : o + 1}`);

  change(p, 10, 'FACE THE TOP', 1, 2, 1000);
  p.rapid({ X: -70, Y: -20, B: 0, C: 0 }).raw('G43 H1 Z50. M8');
  p.rapid({ Z: 3 }).line({ Z: 0 }, 600).line({ X: 70 }, 500).line({ Y: 20 }).line({ X: -70 }).rapid({ Z: 150 });
  p.raw('G49');
  away(p);

  change(p, 20, 'GALLERY COVER POCKET D36, THEN THE 45 DEG FACES', 2, 3, 2800);
  p.rapid({ X: 0, Y: 0 }).raw('G43 H2 Z50. M8').rapid({ Z: 3 });
  p.line({ Z: 1 }, 500);
  helix(p, 0, 0, 6, 1, -10, 1.5, 600);
  p.line({ X: 10 }).arc('G3', { X: 10, Y: 0 }, [-10, 0]).line({ X: 0 }).rapid({ Z: 150 }).raw('G49');
  each(2, [45], () => {
    p.raw('G0 G43 H2 X-52. Y-5. Z50. M8').rapid({ Z: 9 });
    for (const z of [6, 3, 0]) {
      p.line({ Z: z }, 1000).line({ X: 52 }, 700).line({ Y: 5 }).line({ X: -52 });
      if (z) p.rapid({ Z: z + 2 }).rapid({ Y: -5 });
    }
  });
  away(p);

  change(p, 30, 'SPOT FACES OF THE PORTS', 3, 9, 3800);
  each(3, [45, 90], port(3, 3010));
  away(p);

  change(p, 40, 'GALLERY FROM THE TOP, D9', 9, 7, 2100);
  p.raw('G0 X0. Y0. B0. C0.', 'G43 H9 Z50. M8', 'G98 G83 Z-52. R-7. Q6. F250', 'G80', 'G0 Z150.', 'G49');
  away(p);

  change(p, 50, 'DRILL THE PORTS INTO THE GALLERY, D6.8', 7, 1, 2800);
  each(7, [45, 90], port(7, 3020));
  away(p).raw('G91 G28 Z0.', 'G28 B0. C0.', 'G90', 'M30');

  const sub = (o, what, ...lines) => p.raw('', `O${o} (${what})`, ...lines, 'M99');
  const spotface = (r, z) => ['G0 Z2.', `G1 Z${num(z)} F200`, `X${num(r)} F450`, `G3 X${num(r)} Y0. I${num(-r)} J0.`, 'G1 X0.', 'G0 Z50.'];
  sub(3010, 'SPOT FACE D18 ON THE 45 DEG FACE', ...spotface(4, -1));
  sub(3011, 'SPOT FACE D25 ON THE SIDE', ...spotface(4, -1.5).slice(0, 4), 'G1 X7.5', 'G3 X7.5 Y0. I-7.5 J0.', 'G1 X0.', 'G0 Z50.');
  sub(3020, 'DRILL TO THE GALLERY, 45 DEG', 'G98 G83 X0. Y0. Z-46.7 R2. Q5. F280', 'G80');
  sub(3021, 'DRILL TO THE GALLERY, SIDE', 'G98 G83 X0. Y0. Z-40. R2. Q5. F280', 'G80');
  p.save('manifold');
}

/* ------------------------------------------------------------------ */
/* Impeller: five axes with the tool centre point held (G43.4)         */
/* ------------------------------------------------------------------ */
const IMPELLER = {
  blades: 7,
  r0: 14, // hub radius at the inlet, Z0
  R: 30, // of the hub's quarter circle, around r 44, Z0
  thickness: 2,
  wrap: 48, // degrees a blade turns from inlet to outlet
};
/** Where a blade is at `u`, 0 at the inlet and 90 at the outlet: degrees. */
const bladeAngle = (u) => IMPELLER.wrap * (Math.max(u, 0) / 90) ** 1.6;

function impeller() {
  const { blades, r0, R, thickness } = IMPELLER;
  const pitch = 360 / blades;
  const p = new Program();
  p.raw(
    'O4001 (IMPELLER, 7 BLADES, D88, ALUMINIUM, TURNED BLANK)',
    '(ZERO: CENTRE OF THE INLET FACE, ON THE C AXIS)',
    '(FIVE AXES TOGETHER, G43.4: X Y Z IS THE TIP ON THE PART, B AND C THE TOOL AXIS)',
    'G21 G17 G90 G94 G40 G49 G80',
    'G54',
  );
  /**
   * The tilt of the tool from the C axis along a channel. The blades are
   * ruled surfaces with their lines at this tilt, from the hub at `u`
   * outwards, so the side of the tool lies along them.
   */
  const tilt = (u) => 62 - (44 * Math.min(Math.max(u, 0), 90)) / 90;
  /**
   * The tip of a ball tool of radius `rt` on the line from the hub at `u`
   * and the angle `c`, its ball touching the hub or `gap` further out; past
   * the ends the path runs on straight.
   */
  const point = (u, c, rt, gap) => {
    const k = Math.min(Math.max(u, 0), 90);
    const b = tilt(u);
    // The ball's centre is `rt` inside the hub's quarter circle.
    const s = R * sin(k + b);
    const up = s - Math.sqrt(s * s - R * R + (R - rt) ** 2) - rt + gap;
    const r = r0 + R - R * cos(k) + up * sin(b) + Math.max(u - 90, 0);
    const z = -R * sin(k) + up * cos(b) + Math.max(-u, 0);
    return { X: r * cos(c), Y: r * sin(c), Z: z, B: b, C: c };
  };
  /** Degrees from a blade's middle to a ball of radius `rt` `stock` off it. */
  const margin = (u, rt, stock) => {
    const k = Math.min(Math.max(u, 2), 90);
    const r = r0 + R - R * cos(k);
    const slope = (rad(bladeAngle(k + 0.5) - bladeAngle(k - 0.5)) * r) / (rad(1) * R * sin(k + tilt(k)));
    // The blade leans over a little more away from the hub: up to 0.45 mm.
    const lean = (0.45 * k) / 90;
    return deg(((thickness / 2 + rt + stock + lean) * Math.hypot(1, slope)) / r);
  };
  const clear = (q, d) => ({ ...q, X: q.X + d * sin(q.B) * cos(q.C), Y: q.Y + d * sin(q.B) * sin(q.C), Z: q.Z + d * cos(q.B) });

  /** Passes down and up a channel; `across` runs 0 to 1 from blade to blade. */
  const channel = (k, passes, rt, stock, steps, feed) => {
    let first = true;
    passes.forEach(({ across, gap }, n) => {
      const us = [-5, ...Array.from({ length: steps + 1 }, (_, i) => (90 * i) / steps), 94];
      if (n % 2) us.reverse();
      us.forEach((u, i) => {
        const m = margin(u, rt, stock);
        const c = k * pitch + bladeAngle(Math.min(u, 90)) + m + across * (pitch - 2 * m);
        const q = point(u, c, rt, gap);
        if (first) {
          const far = clear(q, 45);
          p.rapid(far).rapid(q);
          first = false;
          return;
        }
        p.line(q, i === 0 ? feed / 2 : i === 1 ? feed : 0);
      });
    });
    const [X, Y, Z, B, C] = ['X', 'Y', 'Z', 'B', 'C'].map((a) => Number(p.last[a]));
    p.rapid(clear({ X, Y, Z, B, C }, 45));
  };
  const start = (h) => {
    p.raw('G0 X0. Y0. Z120. B0. C0.', `G43.4 H${h} M8`).forget();
  };
  const end = () => {
    p.rapid({ X: 0, Y: 0, Z: 120, B: 0 }).raw('G49', 'G0 C0.');
    away(p);
  };

  change(p, 10, 'ROUGH THE CHANNELS IN THREE LAYERS', 10, 5, 12000);
  start(10);
  for (let k = 0; k < blades; k++) {
    p.raw(`(CHANNEL ${k + 1})`);
    const passes = [9, 4.5, 0.4].flatMap((gap, n) => (n % 2 ? [1, 0.5, 0] : [0, 0.5, 1]).map((across) => ({ across, gap })));
    channel(k, passes, 4, 0.3, 8, 1800);
  }
  end();

  change(p, 20, 'FINISH THE HUB BETWEEN THE BLADES', 5, 10, 16000);
  start(5);
  for (let k = 0; k < blades; k++) {
    p.raw(`(CHANNEL ${k + 1})`);
    channel(k, [0, 1, 2, 3, 4, 5, 6, 7, 8].map((n) => ({ across: n / 8, gap: 0 })), 3, 0.05, 12, 2200);
  }
  end();
  p.raw('G91 G28 Z0.', 'G28 B0. C0.', 'G90', 'M30');
  p.save('impeller');
}

/* ------------------------------------------------------------------ */
/* Links: four vises, work offsets, subprograms, macro variables       */
/* ------------------------------------------------------------------ */
function fixture() {
  const p = new Program();
  const vises = ['G54', 'G55', 'G56', 'G57'];
  p.raw(
    'O5001 (LINK PLATE 100X50X12, FOUR VISES, ONE CYCLE)',
    '(EVERY TOOL VISITS G54 TO G57, THEN CHANGES. ZERO: CENTRE OF THE PLATE, TOP)',
    'G21 G17 G90 G94 G40 G49 G80',
    '(THE OPERATOR SETS G54. THE OTHER VISES STAND 150 AND 120 FROM IT)',
    '#5241=#5221+150. (G55 X)',
    '#5242=#5222',
    '#5243=#5223',
    '#5261=#5221 (G56 X)',
    '#5262=#5222+120.',
    '#5263=#5223',
    '#5281=#5221+150. (G57 X)',
    '#5282=#5222+120.',
    '#5283=#5223',
    '(CUTTING DATA)',
    '#101=2000. (FEED, OUTSIDE)',
    '#102=1100. (FEED, SLOTS)',
    '#103=4. (DEPTH OF A PASS)',
    '#104=13. (THROUGH, WITH THE BREAK-OUT)',
  );
  const visit = (h, o) => {
    vises.forEach((g, k) => {
      p.raw(`${g} G0 X0. Y0.${k ? '' : `\nG43 H${h} Z50. M8`}`, `M98 P${o}`);
    });
    p.raw('G0 Z100.');
    away(p);
  };
  change(p, 10, 'OUTSIDE', 2, 3, 7000);
  visit(2, 5010);
  change(p, 20, 'SLOTS AND THE POCKET', 3, 6, 9500);
  visit(3, 5020);
  change(p, 30, 'SPOT', 6, 9, 5000);
  visit(6, 5030);
  change(p, 40, 'DRILL D9', 9, 2, 3400);
  visit(9, 5040);
  p.raw('G54', 'G91 G28 Z0.', 'G28 X0. Y0.', 'G90', 'M30');

  p.raw('', 'O5010 (OUTSIDE, THREE PASSES DOWN)', 'G0 X-68. Y-10.', 'Z2.', 'G1 Z0. F1000', 'M98 P5011 L3', 'G0 Z50.', 'M99');
  p.raw('', 'O5011 (ONE PASS, #103 DEEPER THAN THE LAST)', 'G91 G1 Z-#103 F500', 'G90').forget();
  p.raw('G3 X-58. Y0. I0. J10. F#101');
  p.line({ Y: 18 }).arc('G2', { X: -43, Y: 33 }, [15, 0]);
  p.line({ X: 43 }).arc('G2', { X: 58, Y: 18 }, [0, -15]);
  p.line({ Y: -18 }).arc('G2', { X: 43, Y: -33 }, [-15, 0]);
  p.line({ X: -43 }).arc('G2', { X: -58, Y: -18 }, [0, 15]);
  p.line({ Y: 0 }).arc('G3', { X: -68, Y: 10 }, [-10, 0]).raw('G0 Y-10.', 'M99');

  p.raw('', 'O5020 (TWO SLOTS PLACED BY G52, THEN THE POCKET)');
  p.raw('G52 X-32.', 'M98 P5021', 'G52 X32.', 'M98 P5021', 'G52 X0.', '(POCKET D30)', 'G0 X0. Y0.', 'Z2.', 'G1 Z0.5 F800').forget().last.Z = '0.5';
  helix(p, 0, 0, 4, 0.5, -6, 1.7, 1100);
  p.line({ X: 9.8 }).arc('G3', { X: 9.8, Y: 0 }, [-9.8, 0]).line({ X: 0 }).raw('G0 Z50.', 'M99');

  p.raw('', 'O5021 (A SLOT 12X30, THROUGH, IN RAMPS)', 'G0 X0. Y-9.', 'Z2.', 'G1 Z0. F800', 'M98 P5022 L4', 'G1 Z-#104 F300');
  p.raw('(ONE TURN TO SIZE)', 'G1 X1. F#102', 'Y9.', 'G3 X-1. Y9. I-1. J0.', 'G1 Y-9.', 'G3 X1. Y-9. I1. J0.', 'G1 X0.', 'G0 Z5.', 'M99');
  p.raw('', 'O5022 (DOWN THE SLOT AND BACK)', 'G91 G1 Y18. Z-1.5 F#102', 'Y-18. Z-1.5', 'G90', 'M99');

  const holes = ['X40. Y15.', 'X-40.', 'Y-15.', 'X40.'];
  p.raw('', 'O5030 (SPOT)', `G98 G81 ${holes[0]} Z-4.8 R2. F500`, ...holes.slice(1), 'G80', 'M99');
  p.raw('', 'O5040 (DRILL THROUGH)', `G98 G83 ${holes[0]} Z-15.5 R2. Q5. F600`, ...holes.slice(1), 'G80', 'M99');
  p.save('fixture');
}

/* ------------------------------------------------------------------ */
/* Camshaft: a fourth axis, indexed and turning while it cuts          */
/* ------------------------------------------------------------------ */
function camshaft() {
  const p = new Program();
  p.raw(
    'O6001 (CAMSHAFT FROM A BAR D50, FOURTH AXIS A ALONG X)',
    '(ZERO: END OF THE BAR, Z0 ON THE A AXIS)',
    '(HEXAGON 40 A/F, TWO PLATE CAMS, A BARREL CAM GROOVE, FOUR CROSS HOLES)',
    'G21 G17 G90 G94 G40 G49 G80',
    'G54',
  );
  const STEP = 6;

  change(p, 10, 'HEXAGON 40 A/F, SIX SIDES INDEXED', 2, 3, 4500);
  p.raw('G0 X-12. Y0. A0.', 'G43 H2 Z60. M8');
  for (let k = 0; k < 6; k++) p.raw(`G0 A${num(60 * k)}`, 'M98 P6010');
  p.forget();

  // A flat end mill on the centreline follows the cam as a flat follower
  // does: the tip is at the support height h(A) = base + lift, which shapes a
  // convex cam as long as h + h'' > 0; it touches at Y = h'(A), at most 7 mm
  // from the middle of the tool.
  const lift = (a) => (a <= 90 || a >= 270 ? 0 : 3.5 * (1 - cos(2 * (a - 90))));
  p.raw('', 'N20 (TWO PLATE CAMS: BASE CIRCLE D34, LIFT 7, 90 DEG APART)', '(Z FOLLOWS THE CAM WHILE A TURNS)');
  // One pass with A up, the next, deeper, back down: A stays within a turn.
  const turn = (back) => Array.from({ length: 360 / STEP }, (_, i) => (back ? 360 - STEP * (i + 1) : STEP * (i + 1)));
  for (const [x, phase, name] of [[40, 0, 'FIRST CAM'], [68, 90, 'SECOND CAM']]) {
    p.raw(`(${name})`).forget();
    p.rapid({ X: x, Y: 0, A: 0 }).rapid({ Z: 28 });
    for (const more of [4, 0]) {
      const z = (a) => Math.min(17 + more + lift((((a + phase) % 360) + 360) % 360), 25);
      p.line({ Z: z(0) }, 400);
      turn(!more).forEach((a, i) => p.line({ Z: z(a), A: a }, i ? 0 : 3000));
    }
    p.rapid({ Z: 60 });
  }
  away(p);

  change(p, 30, 'BARREL CAM GROOVE D10, X FOLLOWS THE CAM WHILE A TURNS', 3, 6, 7000);
  // Out in 150 degrees, a dwell of 60, back in 150: cosine ramps.
  const throwAt = (a) => {
    const t = a % 360;
    if (t < 150) return 12 * (1 - cos((180 * t) / 150));
    if (t < 210) return 24;
    return 12 * (1 + cos((180 * (t - 210)) / 150));
  };
  p.raw('G0 X96. Y0. A0.', 'G43 H3 Z60. M8').rapid({ Z: 27 });
  for (const z of [22, 19]) {
    p.line({ Z: z }, 300);
    turn(z === 19).forEach((a, i) => p.line({ X: 96 + throwAt(a), A: a }, i ? 0 : 2600));
  }
  p.rapid({ Z: 60 });
  away(p);

  change(p, 40, 'SPOT THE CROSS HOLES', 6, 7, 5000);
  p.raw('G0 X138. Y0. A0.', 'G43 H6 Z60. M8');
  for (let k = 0; k < 4; k++) p.raw(`G0 A${num(90 * k)}`, 'G98 G81 X138. Y0. Z21.2 R28. F400', 'G80');
  p.raw('G0 Z60.');
  away(p);

  change(p, 50, 'DRILL THE CROSS HOLES D6.8', 7, 2, 4000);
  p.raw('G43 H7 Z60. M8');
  for (let k = 3; k >= 0; k--) p.raw(`G0 A${num(90 * k)}`, 'G98 G83 X138. Y0. Z-1. R28. Q6. F480', 'G80');
  p.raw('G0 Z100.');
  away(p).raw('G91 G28 Z0.', 'G28 X0. Y0.', 'G90', 'M30');

  p.raw('', 'O6010 (ONE FLAT, 23.1 WIDE, FROM X0 TO X20)', 'G0 X-12. Y-6.', 'Z27.', 'G1 Z22.5 F800', 'M98 P6011', 'G1 Z20. F800', 'M98 P6011', 'G0 Z60.', 'M99');
  p.raw('', 'O6011 (ALONG AND BACK)', 'G1 X12. F900', 'Y6.', 'X-12.', 'G0 Y-6.', 'M99');
  p.save('camshaft');
}

/* ------------------------------------------------------------------ */
/* Spindle: a two-axis lathe                                           */
/* ------------------------------------------------------------------ */
function shaft() {
  const p = new Program();
  // The finished contour: X as a diameter, and arcs by their radius.
  const contour = [
    { X: 16.85, Z: 0 },
    { X: 19.85, Z: -1.5 },
    { X: 19.85, Z: -25 },
    { X: 23, Z: -25 },
    { X: 25, Z: -26 },
    { X: 25, Z: -48 },
    { X: 29, Z: -50, R: 2, g: 'G2' },
    { X: 36, Z: -50 },
    { X: 40, Z: -52, R: 2, g: 'G3' },
    { X: 40, Z: -64 },
    { X: 52, Z: -76 },
    { X: 52, Z: -82 },
    { X: 54, Z: -82 },
    { X: 56, Z: -83 },
    { X: 56, Z: -98 },
  ];
  /** How far a pass at the diameter `x` may go: the contour's Z there. */
  const reach = (x) => {
    for (let k = 1; k < contour.length; k++) {
      const [a, b] = [contour[k - 1], contour[k]];
      if (x > b.X - 1e-9) continue; // on a cylinder as far as its end
      if (x <= a.X) return a.Z;
      if (!b.R) return a.Z + ((b.Z - a.Z) * (x - a.X)) / (b.X - a.X);
      // The quarter arcs here: a fillet that ends, a round that begins, flat.
      const d = (x - a.X) / 2;
      return b.g === 'G2' ? a.Z - Math.sqrt(b.R ** 2 - (b.R - d) ** 2) : a.Z - b.R + Math.sqrt(b.R ** 2 - d ** 2);
    }
    return contour.at(-1).Z;
  };
  const home = () => p.raw('M9', 'G0 X150. Z50.').forget();
  const tool = (n, what, t, ...spindle) => p.raw('', `N${n} (${what})`, `T${t}`, ...spindle).forget();

  p.raw(
    'O7001 (SPINDLE D56X95, STEEL, BAR D60)',
    '(ZERO: FINISHED FACE. X IS A DIAMETER, U AND W ARE INCREMENTS)',
    'G21 G18 G40 G99 G97',
    'G50 S3000',
  );
  tool(10, 'FACE AND ROUGH, 0.2 LEFT ON THE CONTOUR', '0101', 'G96 S220 M3');
  p.rapid({ X: 64, Z: 0.1 }, 'M8').line({ X: -1.6 }, 0.2).rapid({ Z: 2 }).rapid({ X: 60 });
  for (const x of [56.4, 52.4, 48.4, 44.4, 40.4, 36.4, 32.4, 28.4, 25.4, 22.8, 20.25]) {
    p.rapid({ X: x }).line({ Z: reach(x - 0.4) + 0.1 }, 0.3);
    p.raw('U1. W0.5', 'G0 Z2.').forget();
  }
  p.raw('(ALONG THE CONTOUR, 0.2 ABOVE IT)');
  const along = (dx, dz, f) => {
    contour.forEach((q, k) => {
      const to = `X${num(q.X + dx)} Z${num(q.Z + dz)}`;
      if (k === 0) p.raw(`G0 X${num(q.X + dx)}`, `G1 Z${num(q.Z + dz)} F${num(f)}`);
      else p.raw(q.R ? `${q.g} ${to} R${num(q.R)}` : `G1 ${to}`);
    });
    p.raw('G1 U6.');
  };
  along(0.4, 0.1, 0.25);
  home();

  tool(20, 'FINISH WITH NOSE RADIUS COMPENSATION', '0303', 'G96 S280 M4');
  p.raw('G0 X14. Z3. M8', 'G42 Z2.');
  along(0, 0, 0.12);
  p.raw('G40 G0 U4.');
  home();

  tool(30, 'THREAD RELIEF AND TWO SEAL GROOVES, INSERT 3 WIDE', '0505', 'G97 S1200 M4');
  p.raw('G0 X27. Z-25. M8', 'G1 X17.5 F0.06', 'G4 U0.3 (A DWELL, NOT A MOVE)', 'G0 X42.');
  p.raw('Z-57.', 'G1 X35. F0.06', 'G4 U0.3', 'G0 X42.', 'W-5.', 'G1 U-7. F0.06', 'G4 U0.3', 'G0 U7.');
  home();

  tool(40, 'THREAD M20X1.5', '0707', 'G97 S1000 M3');
  p.raw('G0 X24. Z5. M8', 'G92 X19.3 Z-23.5 F1.5', 'X18.9', 'X18.6', 'X18.35', 'X18.2', 'X18.16', 'G0 X30. Z5.');
  home();

  tool(50, 'PART OFF AT 95', '0505', 'G96 S120 M4');
  p.raw('G0 X62. Z-98. M8', 'G1 X40. F0.08', 'G0 X44.', 'G1 X20.', 'G0 X24.', 'G1 X-0.6 F0.05', 'G0 X64.');
  home();
  p.raw('M5', 'M30');
  p.save('shaft');
}

housing();
manifold();
impeller();
fixture();
camshaft();
shaft();
