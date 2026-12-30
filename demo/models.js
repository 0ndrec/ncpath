// The machines of the demo: a trunnion table, a fourth axis (a headstock on a
// machine table) and a lathe, each built from the `machine`
// settings and sized to the program. The shapes are illustrative; where the
// axes lie and how they turn are the settings' own, exactly.
//
// The parts of a machine that move together are one mesh for each material,
// so a machine costs a dozen draw calls, however many shapes it has.
import * as THREE from 'three';
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js';
import { guessStock, outlineOf, profileOf } from './carve.js';

const paint = (color, extra = {}) => {
  const m = new THREE.MeshStandardMaterial({ color, metalness: 0.15, roughness: 0.6, ...extra });
  m.userData.shared = true; // kept when a scene is thrown away
  return m;
};
const seeThrough = (color, opacity) => paint(color, { transparent: true, opacity, depthWrite: false, side: THREE.DoubleSide });
const MAT = {
  casting: paint(0xe4e7eb), // what stands still
  moving: paint(0x7f93ab), // what an axis carries
  steel: paint(0x98a2ae, { metalness: 0.3, roughness: 0.55 }),
  dark: paint(0x333c47),
  mark: paint(0xf59e0b),
  stock: seeThrough(0xf1f3f5, 0.24),
  spindle: paint(0x7f8b99, { transparent: true, opacity: 0.45 }), // the path shows through
};

/** Shapes in a frame of their own, gathered by material. */
class Parts {
  constructor() {
    this.byMaterial = new Map();
  }
  add(material, geometry) {
    const g = geometry.index ? geometry.toNonIndexed() : geometry;
    if (g !== geometry) geometry.dispose();
    g.deleteAttribute('uv');
    if (!this.byMaterial.has(material)) this.byMaterial.set(material, []);
    this.byMaterial.get(material).push(g);
    return this;
  }
  /** A box between two corners. */
  box(material, [x0, y0, z0], [x1, y1, z1]) {
    return this.add(material, new THREE.BoxGeometry(x1 - x0, y1 - y0, z1 - z0).translate((x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2));
  }
  /**
   * A body of revolution about the line through `at` along `axis` ('x' or
   * 'z'): `profile` is `[distance along the axis, radius]` pairs.
   */
  turned(material, axis, profile, at = [0, 0], sides = 48) {
    // Each step of the profile by itself: round about the axis, its edges sharp.
    for (let k = 1; k < profile.length; k++) {
      const step = [profile[k - 1], profile[k]].map(([t, r]) => new THREE.Vector2(Math.max(r, 0), t));
      const g = new THREE.LatheGeometry(step, sides);
      if (axis === 'x') g.rotateZ(-Math.PI / 2).translate(0, at[0], at[1]);
      else g.rotateX(Math.PI / 2).translate(at[0], at[1], 0);
      this.add(material, g);
    }
    return this;
  }
  /** A plain cylinder from `t0` to `t1` with its edges broken by `c`. */
  rod(material, axis, r, t0, t1, at = [0, 0], c = 0) {
    return this.turned(material, axis, c ? [[t0, 0], [t0, r - c], [t0 + c, r], [t1 - c, r], [t1, r - c], [t1, 0]] : [[t0, 0], [t0, r], [t1, r], [t1, 0]], at);
  }
  /** The convex outline around `points` (y, z), from `x0` to `x1`. */
  plate(material, points, x0, x1) {
    const g = new THREE.ExtrudeGeometry(new THREE.Shape(hull(points)), { depth: x1 - x0, bevelEnabled: false });
    // Drawn in (y, z) and pulled along x.
    g.applyMatrix4(new THREE.Matrix4().makeBasis(new THREE.Vector3(0, 1, 0), new THREE.Vector3(0, 0, 1), new THREE.Vector3(1, 0, 0)).setPosition(x0, 0, 0));
    return this.add(material, g);
  }
  /** Adds the shapes to `group`, one mesh for each material, placed by `frame`. */
  into(group, frame) {
    for (const [material, list] of this.byMaterial) {
      const merged = list.length > 1 ? mergeGeometries(list) : list[0];
      if (merged !== list[0]) for (const g of list) g.dispose();
      const mesh = new THREE.Mesh(merged.applyMatrix4(frame), material);
      if (material.transparent) mesh.renderOrder = 1;
      group.add(mesh);
    }
  }
}

/** The convex outline of points, anticlockwise. */
function hull(points) {
  const p = [...points].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const half = (list) => {
    const out = [];
    for (const q of list) {
      while (out.length > 1) {
        const [a, b] = out.slice(-2);
        if ((b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]) > 0) break;
        out.pop();
      }
      out.push(q);
    }
    return out.slice(0, -1);
  };
  return [...half(p), ...half(p.reverse())].map(([y, z]) => new THREE.Vector2(y, z));
}

const circle = (y, z, r, n = 40) => Array.from({ length: n }, (_, k) => [y + r * Math.cos((2 * Math.PI * k) / n), z + r * Math.sin((2 * Math.PI * k) / n)]);
const v3 = (a) => new THREE.Vector3(a[0], a[1], a[2]);
const mean = (a, b) => (a + b) / 2;

/** A group whose matrix the page sets for each pose. */
function moving() {
  const g = new THREE.Group();
  g.matrixAutoUpdate = false;
  return g;
}

/**
 * Writes the rotation about a machine axis `{dir, centre}` by `deg` into
 * `target`, right-hand rule, as ncpath does it. Made once for an axis and
 * called for every pose.
 */
export function turnAbout(axis) {
  const c = v3(axis.centre);
  const dir = v3(axis.dir).normalize();
  const moved = new THREE.Vector3();
  return (deg, target) => {
    target.makeRotationAxis(dir, THREE.MathUtils.degToRad(deg));
    // About the centre: p -> R (p - c) + c.
    moved.copy(c).applyMatrix4(target);
    return target.setPosition(c.x - moved.x, c.y - moved.y, c.z - moved.z);
  };
}

/** The frame of a table: x along the tilt axis, z up, its origin at `centre`. */
function frameOf(tilt, centre) {
  const u = v3(tilt.dir).normalize();
  const v = new THREE.Vector3(0, 0, 1).cross(u).normalize();
  const n = u.clone().cross(v);
  const o = v3(centre);
  return { u, v, n, o, matrix: new THREE.Matrix4().makeBasis(u, v, n).setPosition(o), local: (p) => [p.dot(u), p.dot(v), p.dot(n)] };
}

/** What the feed moves take up in `frame`: a box, and the reach about its z and x axes. */
function measure(segments, frame) {
  const shift = frame.local(frame.o);
  const min = [Infinity, Infinity, Infinity];
  const max = [-Infinity, -Infinity, -Infinity];
  let aboutZ = 0;
  let aboutX = 0;
  let size = 0;
  for (const s of segments) if (s.kind !== 'Rapid') size += s.tip.length;
  // x, y, z of every point: long programs have hundreds of thousands.
  const points = new Float64Array(size);
  const axes = [frame.u, frame.v, frame.n];
  const q = [0, 0, 0];
  let n = 0;
  for (const s of segments) {
    if (s.kind === 'Rapid') continue;
    const { tip } = s;
    for (let i = 0; i < tip.length; i += 3) {
      for (let k = 0; k < 3; k++) {
        const a = axes[k];
        q[k] = tip[i] * a.x + tip[i + 1] * a.y + tip[i + 2] * a.z - shift[k];
        if (q[k] < min[k]) min[k] = q[k];
        if (q[k] > max[k]) max[k] = q[k];
        points[n++] = q[k];
      }
      aboutZ = Math.max(aboutZ, q[0] * q[0] + q[1] * q[1]);
      aboutX = Math.max(aboutX, q[1] * q[1] + q[2] * q[2]);
    }
  }
  if (!points.length) return null;
  return { min, max, aboutZ: Math.sqrt(aboutZ), aboutX: Math.sqrt(aboutX), points };
}

/** Whether the points lie all around the x axis: no half-plane through it holds them. */
function surroundsX(points) {
  const all = new Float64Array(points.length / 3);
  let n = 0;
  for (let i = 0; i < points.length; i += 3) {
    if (Math.hypot(points[i + 1], points[i + 2]) > 1e-6) all[n++] = Math.atan2(points[i + 2], points[i + 1]);
  }
  const angles = all.subarray(0, n).sort();
  if (!angles.length) return false;
  let gap = angles[0] + 2 * Math.PI - angles[angles.length - 1];
  for (let k = 1; k < angles.length; k++) gap = Math.max(gap, angles[k] - angles[k - 1]);
  return gap < Math.PI;
}

/** Takes the stock into what the feed moves take up. */
function withStock(m, stock, frame) {
  const shift = frame.local(frame.o);
  const q = new THREE.Vector3();
  for (const body of stock) {
    for (const p of outlineOf(body)) {
      const [x, y, z] = frame.local(q.fromArray(p)).map((v, k) => v - shift[k]);
      [x, y, z].forEach((v, k) => {
        m.min[k] = Math.min(m.min[k], v);
        m.max[k] = Math.max(m.max[k], v);
      });
      m.aboutZ = Math.max(m.aboutZ, Math.hypot(x, y));
      m.aboutX = Math.max(m.aboutX, Math.hypot(y, z));
    }
  }
  return m;
}

/** The box around a body of the stock in `frame`. */
function boxIn(frame, body) {
  const shift = v3(frame.local(frame.o));
  return new THREE.Box3().setFromPoints(outlineOf(body).map((p) => v3(frame.local(v3(p))).sub(shift)));
}

/** The stock as it comes, see-through, in the part's coordinates. */
function wholeStock(stock) {
  const parts = new Parts();
  for (const body of stock) {
    if (body.type === 'box') {
      parts.box(MAT.stock, body.min, body.max);
      continue;
    }
    // Turned about Z, then Z laid along its axis and X, Y along the other two.
    const g = new THREE.LatheGeometry(profileOf(body).map(([r, t]) => new THREE.Vector2(r, t)), 64).rotateX(Math.PI / 2);
    const [w, u, v] = [body.axis, (body.axis + 1) % 3, (body.axis + 2) % 3].map((k) => new THREE.Vector3().setComponent(k, 1));
    const at = u.clone().multiplyScalar(body.centre[0]).addScaledVector(v, body.centre[1]);
    parts.add(MAT.stock, g.applyMatrix4(new THREE.Matrix4().makeBasis(u, v, w).setPosition(at)));
  }
  const group = new THREE.Group();
  parts.into(group, new THREE.Matrix4());
  return group;
}

/** The axis of the part a direction lies along, or null. */
const partAxis = (dir) => {
  const k = v3(dir).normalize().toArray().findIndex((v) => Math.abs(v) > 1 - 1e-9);
  return k < 0 ? null : k;
};

/**
 * The table-table machine of the settings: a fourth axis when its tilt axis
 * can turn all the way round and the program does not turn the rotary one,
 * or when the part is cut all around the tilt axis; else a trunnion table.
 * (ncpath takes a tilt axis square to Z and a rotary axis along it.)
 * `stock` is a list of bodies (carve.js), or null for a guess.
 */
export function buildTableMachine(machine, segments, size, stock = null) {
  let [low, high] = [Infinity, -Infinity];
  let turnsRotary = false;
  let sum = 0;
  let count = 0;
  for (const s of segments) {
    for (let i = 0; i < s.rotary.length; i += 2) {
      low = Math.min(low, s.rotary[i]);
      high = Math.max(high, s.rotary[i]);
      turnsRotary ||= Math.abs(s.rotary[i + 1]) > 1e-9;
      if (s.kind !== 'Rapid') {
        sum += Math.sin(THREE.MathUtils.degToRad(s.rotary[i]));
        count++;
      }
    }
  }
  const lean = count ? sum / count : 0;
  const frame = frameOf(machine.tilt, machine.tilt.centre);
  const m = measure(segments, frame);
  const around = !!m && high - low >= 180 && surroundsX(m.points);
  const allRound = machine.tilt_range[1] - machine.tilt_range[0] >= 360;
  const axis = around ? partAxis(machine.tilt.dir) : null;
  const centre = axis == null ? null : [1, 2].map((k) => machine.tilt.centre[(axis + k) % 3]);
  const bodies = stock ?? guessStock(segments, centre && { axis, centre }) ?? [];
  const fourth = m && !turnsRotary && (around || allRound);
  const model = fourth
    ? fourthAxis(machine, frame, withStock(m, bodies, frame), around, bodies)
    : trunnion(machine, segments, size, lean, bodies);
  // The stock as it comes, and what it is; the page hides it to cut it.
  model.whole = wholeStock(bodies);
  model.stock = bodies;
  model.part.add(model.whole);
  // If the program never turns the table, what carries the part, to look at closer.
  const still = !turnsRotary && !(Math.max(Math.abs(low), Math.abs(high)) > 1e-9);
  model.still = still ? (fourth ? model.tilt : model.part) : null;
  return model;
}

/** A machine of the settings, as its groups: the part's path goes into `part`. */
function tableMachine(machine, floor, view) {
  const base = new THREE.Group();
  const tilt = moving();
  const part = moving();
  tilt.add(part);
  const root = new THREE.Group();
  root.add(base, tilt);
  const turnTilt = turnAbout(machine.tilt);
  const turnRotary = turnAbout(machine.rotary);
  return {
    root, base, tilt, part, floor, view,
    /** Turns the axes: machine = Tilt(t) * Rotary(r) * part, as in ncpath. */
    turn(t, r) {
      turnTilt(t, tilt.matrix);
      turnRotary(r, part.matrix);
      tilt.matrixWorldNeedsUpdate = true;
    },
  };
}

/**
 * A trunnion: the round table on its drive, in a cradle hung between two
 * towers. The towers are as high as the cradle needs to swing through the
 * tilt range of the settings.
 */
function trunnion(machine, segments, size, lean, bodies) {
  const frame = frameOf(machine.tilt, machine.rotary.centre);
  const m = withStock(measure(segments, frame) ?? { min: [0, 0, 0], max: [0, 0, 0], aboutZ: 0, aboutX: 0 }, bodies, frame);
  const boxes = bodies.map((b) => boxIn(frame, b));
  // The part stands on its fixture where the stock ends, not where a drill does.
  if (boxes.length) m.min[2] = Math.min(...boxes.map((b) => b.min.z));
  const [, across, high] = frame.local(v3(machine.tilt.centre).sub(frame.o));
  const R = Math.max(m.aboutZ * 1.12, size * 0.15);
  const { top, disc, deck, under } = heights(m, R);

  // The cradle's outline across the tilt axis, turned through its range.
  const eye = R * 0.27;
  const outline = [[R, top], [-R, top], [R, top - disc], [-R, top - disc], [across + R * 0.62, under], [across - R * 0.62, under], [0.72 * R, under - R * 0.1], [-0.72 * R, under - R * 0.1]];
  const [from, to] = machine.tilt_range[1] - machine.tilt_range[0] >= 360 ? [0, 360] : machine.tilt_range;
  let lowest = high - eye;
  for (let k = 0; k <= 60; k++) {
    const a = THREE.MathUtils.degToRad(from + ((to - from) * k) / 60);
    for (const [y, z] of outline) lowest = Math.min(lowest, high + (y - across) * Math.sin(a) + (z - high) * Math.cos(a));
  }
  const floor = lowest - R * 0.1;

  const side = lean > 0.02 ? -1 : 1; // the table leans towards the viewer
  const view = frame.v.clone().multiplyScalar(0.95 * side).addScaledVector(frame.u, 0.42).addScaledVector(frame.n, 0.62);
  const model = tableMachine(machine, frame.o.z + floor - R * 0.24, view);

  // Standing still: the bed, two towers with the bearings, the tilt drive.
  const base = new Parts();
  const [inner, outer] = [R * 1.36, R * 1.66];
  const footY = Math.max(R * 0.62, eye * 1.6);
  for (const s of [-1, 1]) {
    const [x0, x1] = s < 0 ? [-outer, -inner] : [inner, outer];
    base.plate(MAT.casting, [...circle(across, high, eye * 1.35), [across - footY, floor], [across + footY, floor]], x0, x1);
    base.rod(MAT.steel, 'x', eye * 1.05, s < 0 ? -inner : inner - R * 0.03, s < 0 ? -inner + R * 0.03 : inner, [across, high]);
    // The zero mark, over the one on the cradle.
    const t = R * 0.02;
    base.box(MAT.mark, [mean(x0, x1) - (x1 - x0) * 0.5, across - t, high + eye * 1.33], [mean(x0, x1) + (x1 - x0) * 0.5, across + t, high + eye * 1.33 + t * 1.5]);
  }
  base.rod(MAT.dark, 'x', eye * 1.12, outer, outer + R * 0.34, [across, high], R * 0.04);
  base.rod(MAT.casting, 'x', eye * 0.9, -outer - R * 0.05, -outer, [across, high], R * 0.02);
  const bedY = Math.max(R * 0.95, footY * 1.25);
  base.box(MAT.casting, [-outer - R * 0.14, across - bedY, floor - R * 0.14], [outer + R * 0.14, across + bedY, floor]);
  base.box(MAT.dark, [-outer - R * 0.22, across - bedY - R * 0.08, floor - R * 0.24], [outer + R * 0.22, across + bedY + R * 0.08, floor - R * 0.14]);
  base.into(model.base, frame.matrix);

  // On the tilt axis: arms, deck and the rotary drive under the table.
  const cradle = new Parts();
  const armIn = R * 1.1;
  const armOut = R * 1.28;
  for (const s of [-1, 1]) {
    const [x0, x1] = s < 0 ? [-armOut, -armIn] : [armIn, armOut];
    cradle.plate(MAT.moving, [...circle(across, high, eye), [across - R * 0.62, under], [across + R * 0.62, under], [across - R * 0.62, deck], [across + R * 0.62, deck]], x0, x1);
    cradle.rod(MAT.steel, 'x', eye * 0.7, s < 0 ? -inner : armOut, s < 0 ? -armOut : inner, [across, high]);
    const t = R * 0.02;
    const up = Math.max(high + eye, deck);
    cradle.box(MAT.mark, [x0, across - t, up - t * 0.5], [x1, across + t, up + t]);
  }
  cradle.box(MAT.moving, [-armIn, across - R * 0.62, under], [armIn, across + R * 0.62, deck]);
  cradle.turned(MAT.dark, 'z', [[under - R * 0.1, 0], [under - R * 0.1, R * 0.62], [under - R * 0.02, R * 0.72], [deck, R * 0.72], [top - disc, R * 0.72]]);
  cradle.into(model.tilt, frame.matrix);

  tableTop(model.part, frame, m, R, boxes);
  return model;
}

/** What turns on the rotary axis: the table with its slots, and a fixture under each body of the stock. */
function tableTop(group, frame, m, R, boxes) {
  const { top, disc } = heights(m, R);
  const turning = new Parts();
  const c = R * 0.025;
  turning.rod(MAT.steel, 'z', R, top - disc, top, [0, 0], c);
  const proud = R * 0.004;
  for (let k = 0; k < 4; k++) {
    const g = new THREE.BoxGeometry(R * 1.9, R * 0.045, proud).rotateZ((k * Math.PI) / 4).translate(0, 0, top + proud / 2);
    turning.add(MAT.dark, g);
  }
  turning.rod(MAT.dark, 'z', R * 0.14, top, top + proud * 2);
  turning.box(MAT.mark, [R * 0.9, -R * 0.03, top - disc * 0.8], [R * 1.012, R * 0.03, top + proud * 2]);
  for (const { min, max } of boxes) {
    const [x, y] = [mean(min.x, max.x), mean(min.y, max.y)];
    const [hx, hy] = [(max.x - min.x) * 0.35, (max.y - min.y) * 0.35];
    turning.box(MAT.dark, [x - hx, y - hy, top], [x + hx, y + hy, min.z]);
  }
  turning.into(group, frame.matrix);
}

/**
 * The heights along the rotary axis: the part's bottom, the table's face and
 * thickness, and the drive under it.
 */
function heights(m, R) {
  const bottom = m.min[2];
  const top = bottom - R * 0.2; // a fixture lifts the part off the table
  const disc = R * 0.12;
  const deck = top - disc - R * 0.03;
  return { bottom, top, disc, deck, under: deck - R * 0.3 };
}

/**
 * A fourth axis on a machine table: a headstock with a chuck. A part cut all
 * around is a bar in it; another is on a plate that turns with the axis.
 */
function fourthAxis(machine, frame, m, bar, bodies) {
  const boxes = bodies.map((b) => boxIn(frame, b));
  const R = Math.max(m.aboutX * (bar ? 1 : 0.62), (m.max[0] - m.min[0]) * 0.08);
  const long = m.max[0] - m.min[0];
  const pad = Math.max(R * 0.3, long * 0.03);
  const [x0, x1] = [m.min[0] - pad, m.max[0] + pad];
  const thick = R * 0.22;
  const plateTop = boxes.length ? Math.min(...boxes.map((b) => b.min.z)) : Math.min(m.min[2], 0);
  // The lowest the turning parts come, all the way round.
  const swing = bar ? R * 1.45 : Math.max(R * 1.2, Math.hypot(Math.max(-m.min[1], m.max[1]) * 1.08, plateTop - thick));
  const floor = -Math.max(swing + R * 0.25, R * 1.9);

  const view = frame.v.clone().multiplyScalar(0.95).addScaledVector(frame.u, 0.4).addScaledVector(frame.n, 0.5);
  const model = tableMachine(machine, frame.o.z + floor - R * 0.28, view);

  const chuck = R * (bar ? 1.32 : 1.05);
  const face = x0 - R * 0.42; // of the chuck body: the jaws reach out from it
  const back = face - R * 0.42;
  const headBack = back - R * 1.15;
  const base = new Parts();
  // Headstock: a round housing on its foot, the drive behind.
  const foot = chuck * 1.15;
  base.plate(MAT.casting, [...circle(0, 0, chuck * 1.12), [-foot, floor], [foot, floor]], headBack, back - R * 0.06);
  base.rod(MAT.steel, 'x', chuck * 1.02, back - R * 0.06, back, [0, 0]);
  base.rod(MAT.dark, 'x', chuck * 0.72, headBack - R * 0.5, headBack, [0, 0], R * 0.05);
  // The zero mark, over the one on the chuck.
  base.box(MAT.mark, [back - R * 0.4, -R * 0.03, chuck * 1.11], [back - R * 0.06, R * 0.03, chuck * 1.15]);
  // The machine table under it and the part, with its slots.
  const [bed0, bed1] = [headBack - R * 0.7, x1 + R * 0.9];
  const wide = Math.max(foot * 1.25, swing * 0.9);
  base.box(MAT.casting, [bed0, -wide, floor - R * 0.28], [bed1, wide, floor]);
  for (const y of [-0.66, 0, 0.66]) base.box(MAT.dark, [bed0 - R * 0.002, y * wide - R * 0.05, floor - R * 0.09], [bed1 + R * 0.002, y * wide + R * 0.05, floor + R * 0.006]);
  base.into(model.base, frame.matrix);

  const turning = new Parts();
  turning.rod(MAT.moving, 'x', chuck, back, face, [0, 0], R * 0.05);
  turning.box(MAT.mark, [back + R * 0.06, -R * 0.03, chuck * 0.98], [face - R * 0.06, R * 0.03, chuck * 1.012]);
  if (bar) {
    // Three stepped jaws on the bar; the first is marked.
    for (let k = 0; k < 3; k++) {
      const jaw = [
        new THREE.BoxGeometry(R * 0.16, R * 0.34, chuck * 0.98 - R * 0.45).translate(face + R * 0.08, 0, mean(chuck * 0.98, R * 0.45)),
        new THREE.BoxGeometry(R * 0.34, R * 0.3, R * 0.2).translate(face + R * 0.17, 0, R * 1.1),
      ];
      for (const g of jaw) turning.add(k ? MAT.steel : MAT.mark, g.rotateX((k * 2 * Math.PI) / 3));
    }
    // The end of the bar in the jaws; the rest is the stock.
    const held = Math.min(x1, ...boxes.map((b) => b.min.x));
    const r = Math.min(R, ...boxes.map((b) => Math.min(b.max.y, b.max.z)));
    if (held > face && r > 0) turning.rod(MAT.steel, 'x', r, face, held);
  } else {
    // A plate on a disc, the part on it.
    const w = Math.max(-m.min[1], m.max[1], R * 0.5) * 1.05;
    const disc = Math.max(R * 0.6, Math.min(R, Math.abs(plateTop - thick)));
    turning.box(MAT.steel, [x0 - R * 0.12, -w, plateTop - thick], [x1 + R * 0.02, w, plateTop]);
    turning.rod(MAT.moving, 'x', Math.max(disc, chuck * 0.7), face, x0 - R * 0.12, [0, 0], R * 0.03);
  }
  turning.into(model.tilt, frame.matrix);
  return model;
}

/** What the lathe's feed moves take up: Z from and to, and the largest radius. */
export function latheExtent(segments) {
  const e = { zMin: Infinity, zMax: -Infinity, r: 0 };
  for (const s of segments) {
    if (s.kind === 'Rapid') continue;
    for (let i = 0; i < s.tip.length; i += 3) {
      e.r = Math.max(e.r, Math.abs(s.tip[i]));
      e.zMin = Math.min(e.zMin, s.tip[i + 2]);
      e.zMax = Math.max(e.zMax, s.tip[i + 2]);
    }
  }
  return e.r > 0 && e.zMax > e.zMin ? e : null;
}

const STATIONS = 12;

/**
 * A lathe with a chuck and a turret, which carries the tool in X and Z. `reach` is how far the tool sticks out
 * of the turret, along `toolDirection`.
 */
export function buildLathe(segments, toolDirection, reach) {
  const e = latheExtent(segments);
  if (!e) return null;
  const { r, zMin, zMax } = e;
  // x along the spindle (Z), y the machine's X, z towards the viewer (Y).
  const frame = new THREE.Matrix4().makeBasis(new THREE.Vector3(0, 0, 1), new THREE.Vector3(1, 0, 0), new THREE.Vector3(0, 1, 0));
  const long = zMax - zMin;
  const chuck = r * 1.9;
  const jaws = zMin - Math.max(r * 0.12, long * 0.02); // clear of the cut
  const face = jaws - r * 0.7;
  const back = face - r * 1.1;

  const root = new THREE.Group();
  const base = new THREE.Group();
  const turret = new THREE.Group();
  const part = new THREE.Group();
  root.add(base, turret, part);

  const still = new Parts();
  // Headstock: the housing with the spindle nose, on the bed.
  const headBack = back - r * 1.5;
  still.box(MAT.casting, [headBack, -chuck * 1.25, -chuck * 1.15], [back - r * 0.16, chuck * 1.2, chuck * 1.05]);
  still.rod(MAT.steel, 'x', chuck * 0.8, back - r * 0.16, back - r * 0.02, [0, 0]);
  const bedTop = -chuck * 1.35;
  const bedEnd = zMax + Math.max(long * 0.35, r * 1.5);
  still.box(MAT.casting, [headBack, bedTop - r * 0.7, -chuck * 1.15], [bedEnd, bedTop, chuck * 0.85]);
  for (const z of [-chuck * 0.75, chuck * 0.45]) still.box(MAT.steel, [back + r * 0.1, bedTop, z - r * 0.13], [bedEnd - r * 0.1, bedTop + r * 0.12, z + r * 0.13]);

  // The chuck, and the bar in its jaws; the first jaw is marked.
  still.rod(MAT.moving, 'x', chuck, back, face, [0, 0], r * 0.08);
  still.rod(MAT.dark, 'x', r * 1.05, face, face + r * 0.01);
  for (let k = 0; k < 3; k++) {
    const jaw = [
      new THREE.BoxGeometry(r * 0.3, r * 0.5, chuck * 0.97 - r).translate(face + r * 0.15, 0, mean(chuck * 0.97, r)),
      new THREE.BoxGeometry(jaws - face, r * 0.44, r * 0.4).translate(mean(face, jaws), 0, r * 1.2),
    ];
    for (const g of jaw) still.add(k ? MAT.steel : MAT.mark, g.rotateX((k * 2 * Math.PI) / 3));
  }
  still.rod(MAT.steel, 'x', r, face, zMin); // the bar in the jaws
  still.into(base, frame);

  // The turret, seen from the tool's tip: a disc about an axis along Z.
  const td = v3(toolDirection).normalize();
  const R = Math.max(r * 1.7, reach * 1.1);
  const flat = R * Math.cos(Math.PI / STATIONS);
  const half = Math.max(r * 0.42, reach * 0.24);
  const disc = new Parts();
  const wheel = Array.from({ length: STATIONS }, (_, k) => {
    const a = ((k + 0.5) * 2 * Math.PI) / STATIONS;
    return [R * Math.cos(a), R * Math.sin(a)];
  });
  disc.plate(MAT.moving, wheel, -half, half);
  disc.rod(MAT.dark, 'x', R * 0.42, half, half * 1.25, [0, 0], half * 0.08);
  for (let k = 0; k < STATIONS; k++) {
    // A tool block at each station; the one in use is under the tool.
    const g = new THREE.BoxGeometry(half * 1.5, R * 0.16, R * 0.3).translate(0, flat + R * 0.06, 0);
    disc.add(k ? MAT.steel : MAT.mark, g.rotateX((k * 2 * Math.PI) / STATIONS));
  }
  const wheelGroup = new THREE.Group();
  disc.into(wheelGroup, frame);
  // Behind it the slide that carries it.
  const slide = new Parts();
  slide.rod(MAT.casting, 'x', R * 0.6, half, half + R * 0.7, [0, 0], R * 0.04);
  slide.into(turret, frame);
  const centre = td.clone().multiplyScalar(reach + flat);
  for (const g of turret.children) g.position.copy(centre);
  wheelGroup.position.copy(centre);
  // Station k at the angle where the tool is, from the disc towards the tip.
  const towards = Math.atan2(-td.y, -td.x);
  turret.add(wheelGroup);

  const focus = new THREE.Box3(new THREE.Vector3(-chuck * 1.1, -chuck, back), new THREE.Vector3(r + reach + R * 0.7, chuck, zMax + long * 0.08));
  return {
    root, part, focus,
    view: new THREE.Vector3(0.3, 1, 0.32),
    /** Puts the turret at the tool's tip, the station of tool `n` in use. */
    move(tip, n) {
      turret.position.copy(tip);
      wheelGroup.rotation.z = towards - ((n ?? 0) % STATIONS) * ((2 * Math.PI) / STATIONS);
    },
  };
}

/**
 * The spindle nose over a tool holder: `at` is the height of the holder's
 * top above the tip, `r` its radius. Its +Y is the tool axis.
 */
export function buildSpindle(at, r) {
  const g = new Parts();
  g.turned(MAT.spindle, 'z', [[at, 0], [at, r * 1.05], [at + r * 0.3, r * 1.15], [at + r * 0.3, r * 1.4], [at + r * 0.5, r * 1.5], [at + r * 2, r * 1.5], [at + r * 2, 0]]);
  const group = new THREE.Group();
  g.into(group, new THREE.Matrix4().makeRotationX(-Math.PI / 2));
  return group;
}

/** Frees what a scene holds on the graphics card, but not the shared paints. */
export function dispose(root) {
  root.traverse((o) => {
    o.geometry?.dispose();
    for (const m of [o.material ?? []].flat()) if (!m.userData.shared) m.dispose();
  });
}
