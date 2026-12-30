// Stock and its removal: a grid of distances to the surface of the material, in
// the part's coordinates, from which each cutter takes what it sweeps, at any
// tilt. No DOM and no three.js here, so that test-carve.mjs runs it in Node;
// in the page it runs in a worker (carve-worker.js).
//
// It is a picture, not a check: the surface is as fine as the grid (`Carving.h`).
// On the way it notes the rapid moves that go through material (`crossed`), as a
// warning: what the grid cannot tell for sure is not named.

/** The other two axes of each axis, in order: X -> Y Z, Y -> Z X, Z -> X Y. */
const CROSS = [[1, 2], [2, 0], [0, 1]];

// ---------------------------------------------------------------- bodies
//
// The stock is a list of bodies, in the part's coordinates and the program's
// units:
//   { type: 'box', min: [x, y, z], max: [x, y, z] }
//   { type: 'round', axis: 0 | 1 | 2, centre: [a, b], diameter, from, to }
//   { type: 'turned', axis, centre, profile: [[radius, along], ...] }
// `centre` is where the axis runs, in the other two coordinates (CROSS).

/** What is wrong with a list of bodies, or null. */
export function wrongStock(bodies) {
  if (!Array.isArray(bodies) || !bodies.length) return 'the stock has no body';
  const number = (v) => typeof v === 'number' && Number.isFinite(v);
  const numbers = (a, n) => Array.isArray(a) && a.length === n && a.every(number);
  for (const [i, b] of bodies.entries()) {
    const which = bodies.length > 1 ? `body ${i + 1}: ` : '';
    if (b?.type === 'box') {
      if (!numbers(b.min, 3) || !numbers(b.max, 3)) return `${which}a number is missing`;
      const k = [0, 1, 2].find((k) => b.min[k] >= b.max[k]);
      if (k !== undefined) return `${which}${'XYZ'[k]} must go from the smaller to the larger number`;
    } else if (b?.type === 'round' || b?.type === 'turned') {
      if (![0, 1, 2].includes(b.axis) || !numbers(b.centre, 2)) return `${which}a number is missing`;
      if (b.type === 'round') {
        if (![b.diameter, b.from, b.to].every(number)) return `${which}a number is missing`;
        if (b.diameter <= 0) return `${which}the diameter must be more than 0`;
        if (b.from >= b.to) return `${which}${'XYZ'[b.axis]} must go from the smaller to the larger number`;
      } else {
        if (!Array.isArray(b.profile) || b.profile.length < 3 || !b.profile.every((p) => numbers(p, 2))) return `${which}the profile needs three points or more, each a radius and a height`;
        if (b.profile.some(([r]) => r < 0)) return `${which}a radius is less than 0`;
      }
    } else return `${which}not a box, a round or a turned body`;
  }
  return null;
}

/** The outline of a round or turned body: `[radius, along]` from the axis out and back. */
export function profileOf(b) {
  if (b.type === 'turned') return b.profile;
  const r = b.diameter / 2;
  return [[0, b.from], [r, b.from], [r, b.to], [0, b.to]];
}

/** The box around bodies: `{ min, max }`. */
export function boundsOf(bodies) {
  const min = [Infinity, Infinity, Infinity];
  const max = [-Infinity, -Infinity, -Infinity];
  const take = (k, v) => {
    min[k] = Math.min(min[k], v);
    max[k] = Math.max(max[k], v);
  };
  for (const b of bodies) {
    if (b.type === 'box') for (let k = 0; k < 3; k++) [b.min[k], b.max[k]].forEach((v) => take(k, v));
    else {
      for (const [r, t] of profileOf(b)) {
        take(b.axis, t);
        CROSS[b.axis].forEach((k, i) => [-r, r].forEach((d) => take(k, b.centre[i] + d)));
      }
    }
  }
  return { min, max };
}

/** Points on the outline of a body, enough to say how far it reaches: `[x, y, z]` each. */
export function outlineOf(b) {
  const points = [];
  if (b.type === 'box') {
    for (const x of [b.min[0], b.max[0]]) for (const y of [b.min[1], b.max[1]]) for (const z of [b.min[2], b.max[2]]) points.push([x, y, z]);
    return points;
  }
  const [u, v] = CROSS[b.axis];
  for (const [r, t] of profileOf(b)) {
    for (let k = 0; k < 24; k++) {
      const p = [0, 0, 0];
      p[b.axis] = t;
      p[u] = b.centre[0] + r * Math.cos((k * Math.PI) / 12);
      p[v] = b.centre[1] + r * Math.sin((k * Math.PI) / 12);
      points.push(p);
    }
  }
  return points;
}

/**
 * The distance from `(r, t)` to a body of revolution, negative inside.
 * `profile` runs from the axis out and back; the axis itself is no edge.
 */
export function turnedDistance(profile, r, t) {
  let best = Infinity; // squared
  let inside = false;
  let [ar, at] = profile[profile.length - 1];
  for (let i = 0; i < profile.length; i++) {
    const br = profile[i][0];
    const bt = profile[i][1];
    if (at > t !== bt > t && r < ar + ((t - at) / (bt - at)) * (br - ar)) inside = !inside;
    if (ar !== 0 || br !== 0) {
      const [dr, dt] = [br - ar, bt - at];
      const l = dr * dr + dt * dt;
      const f = l ? Math.min(1, Math.max(0, ((r - ar) * dr + (t - at) * dt) / l)) : 0;
      const [er, et] = [r - ar - f * dr, t - at - f * dt];
      best = Math.min(best, er * er + et * et);
    }
    ar = br;
    at = bt;
  }
  return inside ? -Math.sqrt(best) : Math.sqrt(best);
}

/** The distance `(x, y, z)` to the nearest surface of the bodies, negative inside. */
export function distanceTo(bodies) {
  const each = bodies.map((b) => {
    if (b.type === 'box') {
      const [[x0, y0, z0], [x1, y1, z1]] = [b.min, b.max];
      return (x, y, z) => {
        const a = Math.max(x0 - x, x - x1);
        const c = Math.max(y0 - y, y - y1);
        const d = Math.max(z0 - z, z - z1);
        if (a <= 0 && c <= 0 && d <= 0) return Math.max(a, c, d);
        return Math.sqrt((a > 0 ? a * a : 0) + (c > 0 ? c * c : 0) + (d > 0 ? d * d : 0));
      };
    }
    const profile = profileOf(b);
    const [cu, cv] = b.centre;
    const from = (u, v, t) => turnedDistance(profile, Math.sqrt((u - cu) ** 2 + (v - cv) ** 2), t);
    return [(x, y, z) => from(y, z, x), (x, y, z) => from(z, x, y), (x, y, z) => from(x, y, z)][b.axis];
  });
  if (each.length === 1) return each[0];
  return (x, y, z) => {
    let best = Infinity;
    for (const f of each) best = Math.min(best, f(x, y, z));
    return best;
  };
}

/**
 * A stock guessed from the feed moves, for a program that does not come with
 * one: what they take up where the tool moves sideways, from the lowest feed
 * move or Z0 up. `round`: `{ axis, centre }` of a bar the part is cut from all
 * around, if it is one.
 */
export function guessStock(segments, round = null) {
  const make = () => ({ min: [Infinity, Infinity, Infinity], max: [-Infinity, -Infinity, -Infinity] });
  const [all, side] = [make(), make()];
  const take = (b, a, i) => {
    for (let k = 0; k < 3; k++) {
      if (a[i + k] < b.min[k]) b.min[k] = a[i + k];
      if (a[i + k] > b.max[k]) b.max[k] = a[i + k];
    }
  };
  /** Calls `f(tip, i)` for both ends of each step of a feed move across the tool's axis. */
  const across = (f) => {
    for (const { kind, tip, axis } of segments) {
      if (kind === 'Rapid') continue;
      for (let i = 0; i + 3 < tip.length; i += 3) {
        const [dx, dy, dz] = [tip[i + 3] - tip[i], tip[i + 4] - tip[i + 1], tip[i + 5] - tip[i + 2]];
        const l = Math.hypot(dx, dy, dz);
        const along = Math.abs(dx * axis[i] + dy * axis[i + 1] + dz * axis[i + 2]);
        if (l > 1e-9 && along < 0.999 * l) {
          f(tip, i);
          f(tip, i + 3);
        }
      }
    }
  };
  for (const { kind, tip } of segments) if (kind !== 'Rapid') for (let i = 0; i < tip.length; i += 3) take(all, tip, i);
  if (all.min[0] > all.max[0]) return null;
  across((tip, i) => take(side, tip, i));
  const wide = side.min[0] <= side.max[0] ? side : all;
  const { min, max } = { min: [...wide.min], max: [...wide.max] };
  const size = Math.max(...[0, 1, 2].map((k) => max[k] - min[k])) || 1;
  // Never a sheet: a row of holes has no width.
  const thicken = (k) => {
    const lack = size * 0.05 - (max[k] - min[k]);
    if (lack > 0) [min[k], max[k]] = [min[k] - lack / 2, max[k] + lack / 2];
  };
  if (round) {
    const [u, v] = CROSS[round.axis];
    let reach = 0;
    const far = (tip, i) => { reach = Math.max(reach, Math.hypot(tip[i + u] - round.centre[0], tip[i + v] - round.centre[1])); };
    across(far);
    if (!reach) for (const { kind, tip } of segments) if (kind !== 'Rapid') for (let i = 0; i < tip.length; i += 3) far(tip, i);
    if (!reach) return null;
    thicken(round.axis);
    return [{ type: 'round', axis: round.axis, centre: [...round.centre], diameter: 2 * reach, from: min[round.axis], to: max[round.axis] }];
  }
  min[2] = Math.min(0, all.min[2]);
  max[2] = Math.max(0, max[2]);
  for (const k of [0, 1, 2]) thicken(k);
  // As round as it is wide: a round blank on the table.
  const c = [(min[0] + max[0]) / 2, (min[1] + max[1]) / 2];
  const [hx, hy] = [(max[0] - min[0]) / 2, (max[1] - min[1]) / 2];
  let reach = 0;
  if (wide === side) across((tip, i) => { reach = Math.max(reach, Math.hypot(tip[i] - c[0], tip[i + 1] - c[1])); });
  if (reach > 0 && reach < Math.max(hx, hy) * 1.12 && Math.abs(hx - hy) < 0.12 * Math.max(hx, hy)) {
    return [{ type: 'round', axis: 2, centre: c, diameter: 2 * reach, from: min[2], to: max[2] }];
  }
  return [{ type: 'box', min, max }];
}

// ---------------------------------------------------------------- path

/**
 * The path of a document as `Carving` takes it: `tip` and `axis` of every
 * pose, and `by`, which of `tools` cuts from each pose to the next, -1 for
 * none. `rapid` says the same of the rapid moves, which cut nothing but are
 * looked at (`Carving.crossed`). `cutterOf(number)` gives the cutter's outline in the document's units,
 * or null where its size is not known. `left` says what cuts nothing: `tools`
 * without a size (null: the program names none); `compensated` counts the
 * blocks with G41 or G42, which cut only if the path is the tool's centre all
 * the same (`wear`: the offset is what the cutter has worn). `unlooked` says
 * the same of the rapid moves that cannot be looked at. `numbers` are the tools'
 * in the program. `pause()` is waited for now and then.
 */
export async function cutsOf(segments, cutterOf, { wear = false, pause = async () => {} } = {}) {
  let size = 0;
  for (const s of segments) size += s.tip.length;
  const [tip, axis] = [new Float32Array(size), new Float32Array(size)];
  const [by, rapid] = [new Int16Array(size / 3).fill(-1), new Int16Array(size / 3).fill(-1)];
  const tools = [];
  const numbers = [];
  const index = new Map();
  const left = { tools: new Set(), compensated: 0 };
  const unlooked = { tools: new Set(), compensated: 0 };
  let at = 0;
  for (const [n, s] of segments.entries()) {
    tip.set(s.tip, at);
    axis.set(s.axis, at);
    const poses = s.tip.length / 3;
    if (poses > 1) {
      const number = s.modal?.tool ?? null;
      if (!index.has(number)) {
        const outline = number == null ? null : cutterOf(number);
        index.set(number, outline ? tools.push(outline) - 1 : -1);
        if (outline) numbers.push(number);
      }
      const compensated = ['Left', 'Right'].includes(s.modal?.cutter_comp);
      const cuts = s.kind !== 'Rapid';
      const without = cuts ? left : unlooked;
      if (index.get(number) < 0) without.tools.add(number);
      else if (compensated) without.compensated++;
      if (index.get(number) >= 0 && (wear || !compensated)) (cuts ? by : rapid).fill(index.get(number), at / 3, at / 3 + poses - 1);
    }
    at += s.tip.length;
    if (n % 256 === 255) await pause();
  }
  const listed = ({ tools, compensated }) => ({ tools: [...tools], compensated });
  return { tip, axis, by, rapid, tools, numbers, left: listed(left), unlooked: listed(unlooked) };
}

// ---------------------------------------------------------------- carving

/** Grid nodes: what a phone holds, and fine enough for a part on a screen. */
const NODES = 2.5e6;
/** Cells along a side of a chunk, which is meshed by itself. */
const CHUNK = 32;
/** How often the state is kept on the way, for going back. */
const KEPT = 20;
/** Distances are kept up to this many cells from the surface, in 127 steps. */
const BAND = 2;
/**
 * How thick, in cells, the material in a cutter must be to count for a rapid
 * move: less is within what the grid can be off.
 */
const THICK = 1;
/** A cutter thinner than this many cells can slip between the nodes. */
const THIN = 1.5;
/** Steps of a cutter's table in a cell. */
const FINE = 8;

/**
 * How far apart a cutter may be put along its way: the ridges left between, on
 * a wall and under the tip, are to be no higher than a tenth of a cell `h`.
 */
export function placesApart(outline, radius, low, h) {
  const ridge = h / 10;
  let apart = h / 2; // a sharp tip leaves some
  for (let s = h; s <= 3 * h; s += h / 2) {
    // Halfway between two places the cutter is as high as at the radius s/2.
    if (s / 2 >= radius || (s * s) / (8 * radius) > ridge) break;
    let height = Infinity;
    for (let i = 1; i < outline.length; i++) {
      const [[ar, at], [br, bt]] = [outline[i - 1], outline[i]];
      if ((ar - s / 2) * (br - s / 2) > 0 || ar === br) continue;
      height = Math.min(height, at + ((s / 2 - ar) / (br - ar)) * (bt - at));
    }
    if (height - low > ridge) break;
    apart = s;
  }
  return apart;
}

export class Carving {
  /** `path` as `cutsOf` makes it; the stock starts whole, at pose 0. */
  constructor(bodies, path, nodes = NODES) {
    this.whole = distanceTo(bodies);
    Object.assign(this, { tip: path.tip, axis: path.axis, by: path.by, rapid: path.rapid });
    const { min, max } = boundsOf(bodies);
    const size = min.map((v, k) => max[k] - v);
    // Two nodes outside at each end, so that the surface closes.
    let h = Math.cbrt((size[0] * size[1] * size[2]) / nodes);
    const along = (h) => size.map((s) => Math.ceil(s / h) + 4);
    while (along(h).reduce((a, n) => a * n) > nodes) h *= 1.02;
    this.h = h;
    this.n = along(h);
    this.origin = min.map((v) => v - 1.5 * h);
    const [nx, ny, nz] = this.n;
    this.grid = new Int8Array(nx * ny * nz);
    this.chunks = this.n.map((n) => Math.ceil((n - 1) / CHUNK));
    this.dirty = new Uint8Array(this.chunks[0] * this.chunks[1] * this.chunks[2]).fill(1);
    this.fill();
    this.tables = path.tools.map((outline) => this.table(outline));
    // How many places of the cutter each step takes.
    this.steps = new Uint32Array(this.by.length);
    this.total = 0;
    for (let k = 0; k < this.by.length; k++) this.total += this.steps[k] = this.places(k);
    this.at = 0; // steps done
    this.part = 0; // places done of step `at`
    this.done = 0; // places done in all
    this.kept = [{ at: 0, done: 0, grid: this.grid.slice() }];
    // The rapid moves that go through material, in the order they run: the pose
    // (a fraction: between two) where the cutter is first in it.
    this.crossed = [];
    this.looked = 0; // steps looked at: each once, whatever the way
    this.place = 0; // places looked at of step `looked`
    this.noted = false; // whether the block of step `looked` is in `crossed`
    // The tools whose rapid moves are not looked at: too thin for the grid.
    this.thin = path.tools.map((outline, i) => i).filter((i) => 2 * this.tables[i].radius < THIN * h && path.rapid.includes(i));
  }

  /** The whole stock into the grid. */
  fill() {
    const { whole, grid, h, origin: [ox, oy, oz], n: [nx, ny, nz] } = this;
    const unit = 127 / (BAND * h);
    let i = 0;
    for (let z = 0; z < nz; z++) for (let y = 0; y < ny; y++) for (let x = 0; x < nx; x++) {
      const d = whole(ox + x * h, oy + y * h, oz + z * h) * unit;
      grid[i++] = d > 127 ? 127 : d < -127 ? -127 : Math.round(d);
    }
  }

  /** Depth inside a cutter by radius and height, in the grid's steps: made once, read for every node. */
  table(outline) {
    const { h } = this;
    const pad = BAND * h;
    let [radius, low, high] = [0, Infinity, -Infinity];
    for (const [r, t] of outline) {
      radius = Math.max(radius, r);
      low = Math.min(low, t);
      high = Math.max(high, t);
    }
    // A cutter that is large beside a cell needs no finer steps.
    const step = Math.max(h / FINE, Math.sqrt(((radius + 2 * pad) * (high - low + 3 * pad)) / 1e6));
    const nr = Math.ceil((radius + pad) / step) + 2;
    const nt = Math.ceil((high - low + 2 * pad) / step) + 2;
    const depth = new Int8Array(nr * nt);
    for (let r = 0; r < nr; r++) for (let t = 0; t < nt; t++) {
      const d = (-turnedDistance(outline, r * step, low - pad + t * step) * 127) / pad;
      depth[r * nt + t] = d > 127 ? 127 : d < -127 ? -127 : Math.round(d);
    }
    return { depth, nt, step, radius, low: low - pad, high: high + pad, reach: radius + pad, apart: placesApart(outline, radius, low, h) };
  }

  /** How many places the cutter takes from pose `k` to the next. */
  places(k) {
    if (this.by[k] < 0) return 0;
    const { apart, high } = this.tables[this.by[k]];
    return Math.max(1, Math.ceil(this.way(k, high) / apart)) + 1; // both ends
  }

  /** How far the tip, or the point `high` above it if that goes further, moves from pose `k` to the next. */
  way(k, high) {
    const { tip, axis } = this;
    const i = k * 3;
    let [a, b] = [0, 0];
    for (let c = 0; c < 3; c++) {
      const d = tip[i + 3 + c] - tip[i + c];
      a += d * d;
      b += (d + (axis[i + 3 + c] - axis[i + c]) * high) ** 2;
    }
    return Math.sqrt(Math.max(a, b));
  }

  /**
   * Cuts on, or goes back, to `pose` (between two poses: a fraction), for
   * about `ms`; says whether it is there. The result does not depend on the
   * way there.
   */
  go(pose, ms = Infinity) {
    const to = Math.min(Math.max(0, pose), this.by.length - 1);
    const last = Math.floor(to);
    const places = this.steps[last];
    // A place is done when the tool has come to it.
    const part = places ? Math.min(places, Math.floor((to - last) * (places - 1) + 1e-6) + 1) : 0;
    if (last < this.at || (last === this.at && part < this.part)) this.back(last);
    const since = performance.now();
    while (this.at < last || this.part < part) {
      if (this.at < last && this.at >= this.looked && !this.look(since + ms)) return false;
      const n = this.at < last ? this.steps[this.at] : part;
      while (this.part < n) {
        this.meet(this.at, this.by[this.at], this.part++ / (this.steps[this.at] - 1));
        this.done++;
        if (this.done % 16 === 0 && performance.now() - since > ms) return false;
      }
      if (this.at === last) break;
      this.at++;
      this.part = 0;
      const kept = this.kept.at(-1);
      if (this.at > kept.at && this.done - kept.done >= this.total / KEPT) this.kept.push({ at: this.at, done: this.done, grid: this.grid.slice() });
    }
    return true;
  }

  /**
   * Looks whether step `at` is a rapid move through the material there is now,
   * and notes the first place of each such block; false if `until` came first.
   */
  look(until) {
    const k = this.at;
    const tool = this.rapid[k];
    // The steps of a block follow each other; between two blocks there is one of none.
    if (tool < 0) this.noted = false;
    else if (!this.noted && !this.thin.includes(tool)) {
      const last = Math.max(1, Math.ceil(this.way(k, this.tables[tool].high) / this.h));
      while (this.place <= last) {
        if (this.meet(k, tool, this.place / last, true)) {
          this.crossed.push(k + this.place / last);
          this.noted = true;
          break;
        }
        this.place++;
        if (performance.now() > until) return false;
      }
    }
    this.place = 0;
    this.looked = k + 1;
    return true;
  }

  /** Puts back the last state kept at pose `k` or before. */
  back(k) {
    const state = this.kept.findLast((s) => s.at <= k);
    const { grid, n: [nx, ny, nz] } = this;
    for (let z = 0; z < nz; z++) for (let y = 0; y < ny; y++) {
      const row = nx * (y + ny * z);
      for (let x = 0; x < nx; x += CHUNK) {
        const end = Math.min(x + CHUNK, nx);
        let i = x;
        while (i < end && grid[row + i] === state.grid[row + i]) i++;
        if (i < end) this.touch(i, y, z, end - 1, y, z);
      }
    }
    grid.set(state.grid);
    [this.at, this.part, this.done] = [state.at, 0, state.done];
  }

  /** Marks the chunks whose surface may depend on these nodes. */
  touch(x0, y0, z0, x1, y1, z1) {
    const [cx, cy, cz] = this.chunks;
    const from = (v) => Math.max(0, Math.ceil(v / CHUNK) - 1);
    const to = (v, n) => Math.min(n - 1, Math.floor((v + 1) / CHUNK));
    for (let z = from(z0); z <= to(z1, cz); z++) for (let y = from(y0); y <= to(y1, cy); y++) for (let x = from(x0); x <= to(x1, cx); x++) this.dirty[x + cx * (y + cy * z)] = 1;
  }

  /**
   * Takes away what cutter `tool` is in, the part `f` of the way from pose `k`
   * to the next; or, to `look`, only says whether it is in material.
   */
  meet(k, tool, f, look = false) {
    const { tip, axis, grid, h, origin: [ox, oy, oz], n: [nx, ny, nz] } = this;
    const { depth, nt, step, low, high, reach } = this.tables[tool];
    const i = k * 3;
    const px = tip[i] + (tip[i + 3] - tip[i]) * f;
    const py = tip[i + 1] + (tip[i + 4] - tip[i + 1]) * f;
    const pz = tip[i + 2] + (tip[i + 5] - tip[i + 2]) * f;
    let ax = axis[i] + (axis[i + 3] - axis[i]) * f;
    let ay = axis[i + 1] + (axis[i + 4] - axis[i + 1]) * f;
    let az = axis[i + 2] + (axis[i + 5] - axis[i + 2]) * f;
    const l = Math.hypot(ax, ay, az) || 1;
    [ax, ay, az] = [ax / l, ay / l, az / l];
    // The nodes the cutter can reach: the box around it.
    const first = (p, a, o) => Math.max(0, Math.ceil((p + Math.min(low * a, high * a) - reach * Math.sqrt(Math.max(0, 1 - a * a)) - o) / h));
    const last = (p, a, o, n) => Math.min(n - 1, Math.floor((p + Math.max(low * a, high * a) + reach * Math.sqrt(Math.max(0, 1 - a * a)) - o) / h));
    const [x0, y0, z0] = [first(px, ax, ox), first(py, ay, oy), first(pz, az, oz)];
    const [x1, y1, z1] = [last(px, ax, ox, nx), last(py, ay, oy, ny), last(pz, az, oz, nz)];
    if (x0 > x1 || y0 > y1 || z0 > z1) return false;
    const reach2 = reach * reach;
    const a = 1 - ax * ax;
    const fine = 1 / step;
    let [mx0, my0, mz0, mx1, my1, mz1] = [nx, ny, nz, -1, -1, -1];
    for (let z = z0; z <= z1; z++) {
      const dz = oz + z * h - pz;
      for (let y = y0; y <= y1; y++) {
        const dy = oy + y * h - py;
        const row = nx * (y + ny * z);
        const side = dy * dy + dz * dz;
        const up = dy * ay + dz * az;
        // Where the row is in the cutter's reach: r2(dx) = a dx^2 - 2 b dx + c.
        const b = up * ax;
        const c = side - up * up - reach2;
        let [from, to] = [x0, x1];
        if (a > 1e-9) {
          const root = b * b - a * c;
          if (root <= 0) continue;
          const half = Math.sqrt(root);
          from = Math.max(from, Math.ceil(((b - half) / a + px - ox) / h));
          to = Math.min(to, Math.floor(((b + half) / a + px - ox) / h));
        } else if (c >= 0) continue;
        for (let x = from; x <= to; x++) {
          const dx = ox + x * h - px;
          const t = up + dx * ax;
          if (t < low || t > high) continue;
          const r2 = side + dx * dx - t * t;
          const d = depth[((r2 > 0 ? Math.sqrt(r2) * fine + 0.5 : 0) | 0) * nt + (((t - low) * fine + 0.5) | 0)];
          if (d > grid[row + x]) {
            if (look) {
              // Inside both: together as deep as the material in the cutter is thick.
              if (d > 0 && grid[row + x] < 0 && d - grid[row + x] > (THICK * 127) / BAND) return true;
              continue;
            }
            grid[row + x] = d;
            if (x < mx0) mx0 = x;
            if (x > mx1) mx1 = x;
            if (y < my0) my0 = y;
            if (y > my1) my1 = y;
            if (z < mz0) mz0 = z;
            if (z > mz1) mz1 = z;
          }
        }
      }
    }
    if (mx1 >= 0) this.touch(mx0, my0, mz0, mx1, my1, mz1);
    return false;
  }

  /** The surface of each chunk that changed since the last call: `{ id, position, normal, cut, index }`. */
  meshes() {
    const out = [];
    for (let id = 0; id < this.dirty.length; id++) {
      if (!this.dirty[id]) continue;
      this.dirty[id] = 0;
      out.push({ id, ...this.mesh(id) });
    }
    return out;
  }

  /**
   * The surface in chunk `id` (surface nets: a point in each cell the surface
   * goes through, a face across each edge it cuts), its normals outwards;
   * `cut` is 1 where a tool made it, 0 where it is the stock's own.
   */
  mesh(id) {
    const { grid, h, origin, n, chunks: [cx, cy] } = this;
    const c = [id % cx, Math.floor(id / cx) % cy, Math.floor(id / (cx * cy))];
    const lo = c.map((v) => v * CHUNK);
    const hi = lo.map((v, k) => Math.min(v + CHUNK, n[k] - 1));
    const [, sy, sz] = [1, n[0], n[0] * n[1]];
    const w = CHUNK + 1;
    const point = new Int32Array(w * w * w).fill(-1); // of each cell, one more on the lower side
    const cell = (x, y, z) => x - lo[0] + 1 + w * (y - lo[1] + 1 + w * (z - lo[2] + 1));
    const [position, normal, cut, index] = [[], [], [], []];
    const v = new Float64Array(8);
    for (let z = Math.max(0, lo[2] - 1); z < hi[2]; z++) for (let y = Math.max(0, lo[1] - 1); y < hi[1]; y++) for (let x = Math.max(0, lo[0] - 1); x < hi[0]; x++) {
      const i = x + sy * y + sz * z;
      let inside = 0;
      for (let q = 0; q < 8; q++) {
        v[q] = grid[i + (q & 1) + (q & 2 ? sy : 0) + (q & 4 ? sz : 0)];
        if (v[q] < 0) inside++;
      }
      if (inside === 0 || inside === 8) continue;
      const p = [0, 0, 0];
      let count = 0;
      for (let q = 0; q < 8; q++) for (let k = 0; k < 3; k++) {
        const o = q | (1 << k);
        if (o === q || v[q] < 0 === v[o] < 0) continue;
        const f = v[q] / (v[q] - v[o]);
        for (let e = 0; e < 3; e++) p[e] += e === k ? f : (q >> e) & 1;
        count++;
      }
      const g = [0, 0, 0];
      for (let q = 0; q < 8; q++) for (let k = 0; k < 3; k++) g[k] += (q >> k) & 1 ? v[q] : -v[q];
      const l = Math.hypot(...g) || 1;
      const at = [x, y, z].map((o, k) => origin[k] + (o + p[k] / count) * h);
      point[cell(x, y, z)] = position.length / 3;
      position.push(...at);
      normal.push(g[0] / l, g[1] / l, g[2] / l);
      cut.push(Math.abs(this.whole(at[0], at[1], at[2])) > 0.4 * h ? 1 : 0);
    }
    if (position.length) {
      const face = (a, b, c, d, out) => {
        const q = [point[a], point[b], point[c], point[d]];
        if (out) index.push(q[0], q[1], q[2], q[0], q[2], q[3]);
        else index.push(q[0], q[2], q[1], q[0], q[3], q[2]);
      };
      for (let z = lo[2]; z < hi[2]; z++) for (let y = lo[1]; y < hi[1]; y++) for (let x = lo[0]; x < hi[0]; x++) {
        const i = x + sy * y + sz * z;
        const a = grid[i] < 0;
        const e = cell(x, y, z);
        if (y && z && grid[i + 1] < 0 !== a) face(e - w - w * w, e - w * w, e, e - w, a);
        if (x && z && grid[i + sy] < 0 !== a) face(e - w * w - 1, e - 1, e, e - w * w, a);
        if (x && y && grid[i + sz] < 0 !== a) face(e - 1 - w, e - w, e, e - 1, a);
      }
    }
    return { position: Float32Array.from(position), normal: Float32Array.from(normal), cut: Uint8Array.from(cut), index: Uint32Array.from(index) };
  }

  /** The material left, by the nodes inside it. */
  volume() {
    let n = 0;
    for (const v of this.grid) if (v < 0) n++;
    return n * this.h ** 3;
  }
}
