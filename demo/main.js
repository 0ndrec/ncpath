// ncpath demo: runs ncpath.wasm in the browser and shows the tool path with three.js.
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { runWasi, WASI_DIR } from './wasi.js';
import { decodeToolList, parseToolList, toolLabel, toolShape } from './tools.js';

// Colours for a grey viewport (as in CAM systems: rapids red, cuts blue).
const COLORS = {
  kind: { Rapid: 0xd11a1a, Linear: 0x0b4fd0, Arc: 0x9c1aa8 },
  mode: { Plain: 0x3f4a56, Tilted: 0x087a3a, Tcp: 0xc2185b },
};
// What a segment is coloured by. `call` and `shift` take their colours from
// the values in the document, in the order they first appear.
const COLOR_BY = {
  kind: (s) => s.kind,
  mode: (s) => s.mode,
  // The innermost call: the blocks of one subprogram body share a colour.
  call: (s) => (s.calls ? `called at line ${s.calls[s.calls.length - 1] + 1}` : 'main program'),
  shift: (s) => (s.modal?.shift ? `shift ${s.modal.shift.slice(0, 3).map((v) => (v == null ? '?' : fmt(v, 1))).join(' ')}${s.modal.shift.slice(3).some((v) => v !== 0) ? ' (rotary too)' : ''}` : 'no shift'),
};
const HUES = [0x0b4fd0, 0x9c1aa8, 0x087a3a, 0xc85a00, 0x00777a, 0x5b3fb5, 0xa31515, 0x6b6200];
const NONE = { call: 'main program', shift: 'no shift' };
const LEGEND_MAX = 8;
// Tool and axis whisker sizes are fractions of the path size.
const AXIS_FRACTION = 0.06;
const TOOL_FRACTION = 0.18;
const TOOL_LENGTH = 30;
const TOOL_RADIUS = 1.5;

const $ = (id) => document.getElementById(id);
const ui = {
  program: $('program'), run: $('run'), status: $('status'), open: $('open'), file: $('file'),
  gcode: $('gcode'), settings: $('settings'), gcodeName: $('gcode-name'), settingsName: $('settings-name'),
  summary: $('summary'), findings: $('findings'), skipped: $('skipped'),
  findingsCount: $('findings-count'), skippedCount: $('skipped-count'),
  diagnostics: $('diagnostics'), diagnosticsCount: $('diagnostics-count'),
  hudLine: $('hud-line'), hudState: $('hud-state'), legend: $('legend'),
  play: $('play'), scrub: $('scrub'), speed: $('speed'),
  color: $('color'), space: $('space'), axes: $('axes'), frames: $('frames'),
  view: $('view'), controls: $('controls'),
  hint: $('hint'), hintText: $('hint-text'), hintUse: $('hint-use'),
  machine: $('machine'), loop: $('loop'),
  tools: $('tools'), toolsName: $('tools-name'), toolsNote: $('tools-note'),
  toolsOpen: $('tools-open'), toolsRemove: $('tools-remove'), toolsFile: $('tools-file'),
};

// ---------------------------------------------------------------- scene

// Transparent: the viewport's grey gradient is the page's (style.css).
const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
renderer.setClearColor(0x000000, 0);
renderer.setPixelRatio(window.devicePixelRatio);
ui.view.prepend(renderer.domElement);

const scene = new THREE.Scene();

const camera = new THREE.PerspectiveCamera(45, 1, 0.1, 100000);
camera.up.set(0, 0, 1); // machine convention: Z up
camera.position.set(120, -160, 140);

let controls = makeControls();

/** Orbit controls about `camera.up`, which they read only when made. */
function makeControls() {
  const c = new OrbitControls(camera, renderer.domElement);
  c.enableDamping = true;
  return c;
}

scene.add(new THREE.AmbientLight(0xffffff, 0.6));
const sun = new THREE.DirectionalLight(0xffffff, 1.2);
sun.position.set(1, -1, 2);
scene.add(sun);

const world = new THREE.Group(); // everything built from a document
scene.add(world);

const grid = new THREE.GridHelper(400, 40, 0x5b636e, 0x9ea6ae);
grid.rotation.x = Math.PI / 2; // GridHelper lies in XZ; the machine table is XY
scene.add(grid);
scene.add(new THREE.AxesHelper(20));

const tool = new THREE.Group(); // its +Y is the tool axis, the origin the tip
scene.add(tool);
const plainTool = makePlainTool();
let toolKey; // what `tool` holds: an entry of the tool list, or null for the plain tool

/** The tool drawn when no list says what it is: sized to the path, not real. */
function makePlainTool() {
  const g = new THREE.Group();
  const mat = new THREE.MeshStandardMaterial({ color: 0xe5e7eb, metalness: 0.6, roughness: 0.35 });
  const body = new THREE.Mesh(new THREE.CylinderGeometry(TOOL_RADIUS, TOOL_RADIUS, TOOL_LENGTH, 24), mat);
  body.position.y = TOOL_LENGTH / 2;
  const holder = new THREE.Mesh(
    new THREE.CylinderGeometry(TOOL_RADIUS * 3, TOOL_RADIUS * 3, 12, 24),
    new THREE.MeshStandardMaterial({ color: 0x475569, metalness: 0.4, roughness: 0.5 }),
  );
  holder.position.y = TOOL_LENGTH + 6;
  g.add(body, holder);
  return g;
}

/**
 * Puts the tool of a list entry into `tool`, at its real size in the
 * document's units, or the plain tool for null.
 */
function setTool(entry) {
  const mm = doc?.segments[0]?.modal?.units === 'Inch' ? 1 / 25.4 : 1;
  if (entry) tool.scale.setScalar(mm);
  else tool.scale.setScalar((scale * TOOL_FRACTION) / TOOL_LENGTH);
  if (entry === toolKey) return;
  toolKey = entry;
  for (const m of tool.children) {
    if (m === plainTool) continue;
    m.geometry.dispose();
    m.material.dispose();
  }
  tool.clear();
  if (!entry) {
    tool.add(plainTool);
    return;
  }
  const { cutter, body, holder } = toolShape(entry);
  const turn = (points, color, opacity = 1) => new THREE.Mesh(
    new THREE.LatheGeometry(points.map(([r, z]) => new THREE.Vector2(r, z)), 48),
    // Flat: an outline has sharp corners, which smooth shading would blur.
    new THREE.MeshStandardMaterial({ color, metalness: 0.4, roughness: 0.45, flatShading: true, side: THREE.DoubleSide, transparent: opacity < 1, opacity }),
  );
  tool.add(turn(cutter, 0xf0b429));
  if (body) tool.add(turn(body, 0xe5e7eb));
  // See-through, so that a real holder does not hide the path under it.
  tool.add(turn(holder, 0x475569, 0.4));
}

// ---------------------------------------------------------------- lathe insert

const insert = new THREE.Group(); // a lathe's tool, drawn at the programmed point
scene.add(insert);
let insertKey = null;

/**
 * Draws the insert of `entry` (one of `machine.tools`) in the XZ plane with
 * the programmed point at the origin: the nose circle lies on the side
 * `tip` says (FANUC imaginary tip numbers, X up and Z to the right), the
 * corner points that way, the holder runs along the tool direction. Without
 * an entry, a plain corner in amber: the table does not say what the tool is.
 * Shapes are drawn in (u, v) = (Z, X) and turned into place.
 */
function buildInsert(entry, toolDirection) {
  insert.clear();
  const td = new THREE.Vector2(toolDirection[2], toolDirection[0]).normalize();
  const d = tipOffset(entry?.tip ?? 0);
  const r = entry?.nose_radius ?? 0;
  // The corner points to the tip side, or away from the holder.
  const b = d.lengthSq() > 0 ? d.clone().normalize() : td.clone().negate();
  const centre = d.clone().multiplyScalar(-r);
  const L = 8; // edge length, mm
  const shape = new THREE.Shape();
  const angle = entry ? entry.insert_angle : 80;
  if (angle == null) {
    shape.absarc(centre.x, centre.y, Math.max(r, 0.5), 0, 2 * Math.PI, false);
  } else {
    const half = THREE.MathUtils.degToRad(Math.min(angle, 179) / 2);
    const sharp = centre.clone().addScaledVector(b, r / Math.sin(half));
    const back = b.clone().negate();
    const e1 = back.clone().rotateAround(new THREE.Vector2(), half);
    const e2 = back.clone().rotateAround(new THREE.Vector2(), -half);
    const t = r / Math.tan(half);
    const t1 = sharp.clone().addScaledVector(e1, t);
    const t2 = sharp.clone().addScaledVector(e2, t);
    shape.moveTo(t1.x, t1.y);
    shape.lineTo(sharp.x + e1.x * L, sharp.y + e1.y * L);
    if (Math.abs(angle - 60) > 1e-6) {
      shape.lineTo(sharp.x + (e1.x + e2.x) * L, sharp.y + (e1.y + e2.y) * L);
    }
    shape.lineTo(sharp.x + e2.x * L, sharp.y + e2.y * L);
    shape.lineTo(t2.x, t2.y);
    if (r > 0) {
      const a2 = Math.atan2(t2.y - centre.y, t2.x - centre.x);
      const a1 = Math.atan2(t1.y - centre.y, t1.x - centre.x);
      // The short way round the nose, through the corner.
      let sweep = a1 - a2;
      while (sweep <= -Math.PI) sweep += 2 * Math.PI;
      while (sweep > Math.PI) sweep -= 2 * Math.PI;
      shape.absarc(centre.x, centre.y, r, a2, a1, sweep < 0);
    }
    shape.closePath();
  }
  const holder = new THREE.Shape();
  const n = new THREE.Vector2(-td.y, td.x).multiplyScalar(5);
  const from = b.clone().multiplyScalar(-L * 0.9);
  const to = from.clone().addScaledVector(td, 45);
  holder.moveTo(from.x + n.x, from.y + n.y);
  holder.lineTo(to.x + n.x, to.y + n.y);
  holder.lineTo(to.x - n.x, to.y - n.y);
  holder.lineTo(from.x - n.x, from.y - n.y);
  holder.closePath();
  // (u, v, w) = (Z, X, Y): drawn just behind the path, seen from +Y.
  const basis = new THREE.Matrix4().makeBasis(
    new THREE.Vector3(0, 0, 1), new THREE.Vector3(1, 0, 0), new THREE.Vector3(0, 1, 0));
  const flat = (s, color, y, opacity = 1) => {
    const g = new THREE.ShapeGeometry(s, 24).applyMatrix4(basis);
    const material = new THREE.MeshBasicMaterial({ color, side: THREE.DoubleSide, transparent: opacity < 1, opacity });
    const m = new THREE.Mesh(g, material);
    m.position.y = y;
    return m;
  };
  insert.add(flat(holder, 0x475569, -0.6, 0.45), flat(shape, entry ? 0xe5e7eb : 0xf59e0b, -0.3));
}

/**
 * Where the programmed point of tip `n` lies from the nose centre, (Z, X) in
 * nose radii: for 1 to 4 the corner of the square around the nose.
 */
function tipOffset(n) {
  return new THREE.Vector2(...({
    1: [1, 1], 2: [-1, 1], 3: [-1, -1], 4: [1, -1],
    5: [1, 0], 6: [0, 1], 7: [-1, 0], 8: [0, -1],
  }[n] ?? [0, 0]));
}

function resize() {
  // On a narrow screen the controls sit under the picture, not on it.
  const below = getComputedStyle(ui.controls).position === 'static' ? ui.controls.offsetHeight : 0;
  const { clientWidth: w } = ui.view;
  const h = Math.max(1, ui.view.clientHeight - below);
  renderer.setSize(w, h);
  camera.aspect = w / h;
  camera.updateProjectionMatrix();
}
window.addEventListener('resize', resize);
// The panel can change size without the window (mobile address bar, layout).
const resized = new ResizeObserver(resize);
resized.observe(ui.view);
resized.observe(ui.controls);
resize();

// On a narrow screen the viewport's choices have short names, to fit.
const narrow = window.matchMedia('(max-width: 800px), (max-height: 500px)'); // as in style.css
function nameOptions() {
  for (const o of document.querySelectorAll('option[data-short]')) {
    o.dataset.long ??= o.textContent;
    o.textContent = narrow.matches ? o.dataset.short : o.dataset.long;
  }
}
narrow.addEventListener('change', nameOptions);
nameOptions();

// ---------------------------------------------------------------- state

let doc = null; // the ncpath document being shown
let poses = []; // flat list: { seg, i } for every pose of every segment
let pairsBefore = []; // line pairs drawn before pose k
let paths = null; // { full, played } line objects
let playing = false;
let cursor = 0; // pose index, fractional while playing
let wasm = null; // compiled ncpath.wasm, or null when not available
let scale = 100; // size of the path's bounding box
let focus = null; // on a lathe: the box of the feed moves, both sides of the axis
let table = null; // { machine, tilt, rotary } groups while the table moves
let tableError = null; // largest gap between the table model and ncpath's machine coordinates

// ---------------------------------------------------------------- building

/** The lathe settings of the document, or null for another machine. */
const lathe = () => (doc?.settings?.machine?.type === 'Lathe' ? doc.settings.machine : null);

function vec(arr, i) {
  return new THREE.Vector3(arr[i * 3], arr[i * 3 + 1], arr[i * 3 + 2]);
}

/** Which coordinate array is drawn: the table view draws the part path on the moving table. */
const coords = () => (ui.space.value === 'machine' ? 'machine' : 'tip');
const tableView = () => ui.space.value === 'table';
const v3 = (a) => new THREE.Vector3(a[0], a[1], a[2]);
const lerp = (a, b, f) => a + (b - a) * f;

/** Rotation by `deg` about a table axis `{dir, centre}`, right-hand rule, as ncpath does it. */
function aboutAxis(axis, deg) {
  const c = v3(axis.centre);
  return new THREE.Matrix4()
    .makeTranslation(c.x, c.y, c.z)
    .multiply(new THREE.Matrix4().makeRotationAxis(v3(axis.dir).normalize(), THREE.MathUtils.degToRad(deg)))
    .multiply(new THREE.Matrix4().makeTranslation(-c.x, -c.y, -c.z));
}

const steel = (color, extra = {}) => new THREE.MeshStandardMaterial({ color, metalness: 0.5, roughness: 0.45, ...extra });

/** A box spanning `size` along the basis (u, v, w), centred at `centre`. */
function basisBox(size, centre, [u, v, w], material) {
  const mesh = new THREE.Mesh(new THREE.BoxGeometry(size[0], size[1], size[2]), material);
  mesh.applyMatrix4(new THREE.Matrix4().makeBasis(u, v, w).setPosition(centre));
  return mesh;
}

/** A cylinder of `radius` from point `a` to point `b`. */
function rod(a, b, radius, material) {
  const mesh = new THREE.Mesh(new THREE.CylinderGeometry(radius, radius, a.distanceTo(b), 32), material);
  mesh.quaternion.setFromUnitVectors(new THREE.Vector3(0, 1, 0), b.clone().sub(a).normalize());
  mesh.position.copy(a).add(b).multiplyScalar(0.5);
  return mesh;
}

/**
 * Builds a table-table machine from the document's settings: a static base
 * with the tilt bearings, a cradle that turns about the tilt axis, and on it
 * the rotary table that turns about the rotary axis. The part path is drawn on
 * the rotary table, so machine = Tilt(t) * Rotary(r) * part, exactly the
 * transform ncpath uses. Returns the group the part content goes into.
 */
function buildTable(machine) {
  const tiltC = v3(machine.tilt.centre);
  const rotDir = v3(machine.rotary.dir).normalize();
  const rotC = v3(machine.rotary.centre);

  // Table radius from the feed moves around the rotary axis; stock below Z0.
  let reach = 0;
  let zMin = 0;
  const stockBox = new THREE.Box3();
  for (const s of doc.segments) {
    for (let i = 0; i < s.tip.length / 3; i++) {
      const p = vec(s.tip, i);
      if (s.kind === 'Rapid') continue;
      const d = p.clone().sub(rotC);
      reach = Math.max(reach, d.sub(rotDir.clone().multiplyScalar(d.dot(rotDir))).length());
      zMin = Math.min(zMin, p.z);
      stockBox.expandByPoint(p);
    }
  }
  const R = Math.max(reach * 1.15, scale * 0.15, 20);
  const stockHeight = R * 0.25;
  const tableTop = zMin - stockHeight;
  const disc = R * 0.08;

  const u = v3(machine.tilt.dir).normalize();
  const w = new THREE.Vector3(0, 0, 1);
  const v = w.clone().cross(u);
  const basis = [u, v, w];
  // Where the tilt axis crosses the table centre line, and how high it is.
  const across = tiltC.clone().sub(rotC).dot(v);
  const at = (du, dv, z) => rotC.clone().setZ(0).addScaledVector(u, du).addScaledVector(v, dv).setZ(z);

  const base = new THREE.Group();
  const tilt = new THREE.Group();
  const rotary = new THREE.Group();
  tilt.matrixAutoUpdate = false;
  rotary.matrixAutoUpdate = false;

  // Cradle: a slab under the table and two cheeks reaching the tilt axis.
  const slabTop = tableTop - disc;
  const slabBottom = slabTop - R * 0.16;
  const cheekTop = Math.max(tableTop, tiltC.z) + R * 0.3;
  const half = R * 1.25;
  // Translucent, so the part and the tool stay visible through it.
  const cradleMat = steel(0x3b4a5e, { transparent: true, opacity: 0.45, depthWrite: false });
  tilt.add(basisBox([half * 2 + R * 0.24, R * 1.5, slabTop - slabBottom], at(0, across, (slabTop + slabBottom) / 2), basis, cradleMat));
  for (const sign of [-1, 1]) {
    const du = sign * (half + R * 0.06);
    tilt.add(basisBox([R * 0.12, R * 1.5, cheekTop - slabBottom], at(du, across, (cheekTop + slabBottom) / 2), basis, cradleMat));
  }
  // Trunnion shafts along the tilt axis, and the static bearings around them.
  const axisPoint = (du) => tiltC.clone().addScaledVector(u, du - tiltC.clone().sub(rotC).dot(u));
  const bearingMat = steel(0x1f2937);
  const swing = Math.hypot(half + R * 0.12, R * 0.75, tiltC.z - slabBottom);
  const floor = tiltC.z - swing - R * 0.1;
  for (const sign of [-1, 1]) {
    const inner = axisPoint(sign * (half + R * 0.12));
    const outer = axisPoint(sign * (half + R * 0.42));
    tilt.add(rod(inner, outer, R * 0.09, steel(0x94a3b8)));
    base.add(rod(axisPoint(sign * (half + R * 0.22)), outer, R * 0.2, bearingMat));
    const foot = outer.clone().add(axisPoint(sign * (half + R * 0.22))).multiplyScalar(0.5);
    base.add(basisBox([R * 0.2, R * 0.4, foot.z - floor], foot.clone().setZ((foot.z + floor) / 2), basis, bearingMat));
  }
  base.add(basisBox([half * 2 + R * 1.2, R * 1.8, R * 0.08], at(0, across, floor - R * 0.04), basis, steel(0x1e293b)));

  // Rotary table: a disc with slots and a rim marker, so the rotation shows.
  const tableMat = steel(0x64748b);
  const discMesh = new THREE.Mesh(new THREE.CylinderGeometry(R, R, disc, 64), tableMat);
  discMesh.rotation.x = Math.PI / 2;
  discMesh.position.copy(rotC).setZ(tableTop - disc / 2);
  rotary.add(discMesh);
  const slotMat = new THREE.MeshStandardMaterial({ color: 0x1e293b });
  for (let k = 0; k < 3; k++) {
    const slot = new THREE.Mesh(new THREE.BoxGeometry(R * 1.9, R * 0.04, disc * 0.2), slotMat);
    slot.rotation.z = (k * Math.PI) / 3;
    slot.position.copy(rotC).setZ(tableTop + disc * 0.05);
    rotary.add(slot);
  }
  const marker = new THREE.Mesh(new THREE.BoxGeometry(R * 0.12, R * 0.06, disc * 1.05), steel(0xf59e0b));
  marker.position.copy(rotC).setX(rotC.x + R * 0.94).setZ(tableTop - disc / 2);
  rotary.add(marker);

  // Stock: a translucent block under the cut.
  if (!stockBox.isEmpty()) {
    const size = stockBox.getSize(new THREE.Vector3());
    const pad = Math.max(size.x, size.y) * 0.08 + 2;
    const top = Math.max(0, stockBox.max.z);
    const geom = new THREE.BoxGeometry(size.x + pad * 2, size.y + pad * 2, top - tableTop);
    const stock = new THREE.Mesh(geom, new THREE.MeshStandardMaterial({ color: 0xf1f3f5, transparent: true, opacity: 0.22, depthWrite: false }));
    stock.position.set((stockBox.min.x + stockBox.max.x) / 2, (stockBox.min.y + stockBox.max.y) / 2, (top + tableTop) / 2);
    const edges = new THREE.LineSegments(new THREE.EdgesGeometry(geom), new THREE.LineBasicMaterial({ color: 0x3d4550, transparent: true, opacity: 0.35 }));
    edges.position.copy(stock.position);
    rotary.add(stock, edges);
  }

  tilt.add(rotary);
  world.add(base, tilt);
  table = { machine, tilt, rotary, floor, view: v.clone().multiplyScalar(0.9).addScaledVector(u, 0.35).setZ(0.55) };
  return rotary;
}

/**
 * The feed moves around the tilt axis, as distances along it and from it,
 * and whether they surround it: no half-plane through the axis holds them
 * all, as on a bar turned by a fourth axis.
 */
function aroundTilt(machine) {
  const c = v3(machine.tilt.centre);
  const u = v3(machine.tilt.dir).normalize();
  const e1 = Math.abs(u.z) < 0.9 ? new THREE.Vector3(0, 0, 1).cross(u).normalize() : new THREE.Vector3(1, 0, 0).cross(u).normalize();
  const e2 = u.clone().cross(e1);
  let along = [Infinity, -Infinity];
  let reach = 0;
  const angles = [];
  for (const s of doc.segments) {
    if (s.kind === 'Rapid') continue;
    for (let i = 0; i < s.tip.length / 3; i++) {
      const d = vec(s.tip, i).sub(c);
      const t = d.dot(u);
      along = [Math.min(along[0], t), Math.max(along[1], t)];
      const x = d.dot(e1);
      const y = d.dot(e2);
      reach = Math.max(reach, Math.hypot(x, y));
      if (Math.hypot(x, y) > 1e-6) angles.push(Math.atan2(y, x));
    }
  }
  angles.sort((a, b) => a - b);
  let gap = angles.length ? angles[0] + 2 * Math.PI - angles[angles.length - 1] : 2 * Math.PI;
  for (let i = 1; i < angles.length; i++) gap = Math.max(gap, angles[i] - angles[i - 1]);
  return { c, u, along, reach, surrounds: angles.length > 0 && gap < Math.PI };
}

/**
 * Builds a fourth axis for a part cut all around the tilt axis: a headstock
 * with a chuck, the bar, and a tailstock, the chuck and the bar turning about
 * the tilt axis. The transform is the same as for the table: machine =
 * Tilt(t) * Rotary(r) * part.
 */
function buildIndexer(machine, { c, u, along, reach }) {
  const R = Math.max(reach * 1.05, 5);
  const pad = Math.max(R * 0.3, 3);
  const [t0, t1] = [along[0] - pad, along[1] + pad];
  const p = (t) => c.clone().addScaledVector(u, t);
  const w = new THREE.Vector3(0, 0, 1);
  const v = Math.abs(u.z) < 0.9 ? w.clone().cross(u).normalize() : new THREE.Vector3(0, 1, 0);
  const basis = [u, v, u.clone().cross(v)];

  const base = new THREE.Group();
  const tilt = new THREE.Group();
  const rotary = new THREE.Group();
  tilt.matrixAutoUpdate = false;
  rotary.matrixAutoUpdate = false;

  const bodyMat = steel(0x3b4a5e);
  const floor = c.z - R * 2.2;
  // Headstock and its chuck: three jaws on a disc, so the turn shows.
  const chuckT = t0 - R * 0.35;
  const headT = chuckT - R * 0.9;
  const headH = c.z - floor + R * 1.1;
  base.add(basisBox([R * 1.2, R * 2.6, headH], p(headT).setZ(floor + headH / 2), basis, bodyMat));
  tilt.add(rod(p(headT + R * 0.6), p(chuckT), R * 1.4, steel(0x64748b)));
  for (let k = 0; k < 3; k++) {
    const a = (k * 2 * Math.PI) / 3;
    const dir = v.clone().multiplyScalar(Math.cos(a)).addScaledVector(basis[2], Math.sin(a));
    const jaw = basisBox([R * 0.5, R * 0.28, R * 0.28], p(chuckT + R * 0.25).addScaledVector(dir, R * 1.05), basis, steel(k === 0 ? 0xf59e0b : 0x94a3b8));
    tilt.add(jaw);
  }
  // Tailstock with its centre on the axis.
  const tailT = t1 + R * 1.2;
  const tailH = c.z - floor + R * 0.7;
  base.add(basisBox([R * 0.9, R * 1.8, tailH], p(tailT).setZ(floor + tailH / 2), basis, bodyMat));
  base.add(rod(p(tailT - R * 0.45), p(t1 + R * 0.05), R * 0.25, steel(0x94a3b8)));
  base.add(basisBox([tailT - headT + R * 2.4, R * 3, R * 0.08], p((headT + tailT) / 2).setZ(floor - R * 0.04), basis, steel(0x1e293b)));

  // The bar: translucent, with a stripe along it so the turn shows.
  const bar = rod(p(chuckT), p(t1), R, new THREE.MeshStandardMaterial({ color: 0xcbd5e1, transparent: true, opacity: 0.35, depthWrite: false }));
  const stripe = basisBox([t1 - chuckT, R * 0.06, R * 0.06], p((chuckT + t1) / 2).addScaledVector(v, R * 1.0), basis, steel(0xf59e0b));
  rotary.add(bar, stripe);

  tilt.add(rotary);
  world.add(base, tilt);
  table = { machine, tilt, rotary, floor, view: v.clone().multiplyScalar(0.9).addScaledVector(u, 0.2).setZ(0.45) };
  return rotary;
}

/** The table, or a fourth axis for a part cut all around the tilt axis. */
function buildMachine(machine) {
  const around = aroundTilt(machine);
  return around.surrounds ? buildIndexer(machine, around) : buildTable(machine);
}

/** Largest distance between Tilt * Rotary * tip and ncpath's machine coordinates, over all poses. */
function checkTable() {
  const { machine } = table;
  let worst = 0;
  for (const s of doc.segments) {
    for (let i = 0; i < s.tip.length / 3; i++) {
      const m = aboutAxis(machine.tilt, s.rotary[i * 2]).multiply(aboutAxis(machine.rotary, s.rotary[i * 2 + 1]));
      worst = Math.max(worst, vec(s.tip, i).applyMatrix4(m).distanceTo(vec(s.machine, i)));
    }
  }
  return worst;
}

function buildScene() {
  world.clear();
  poses = [];
  pairsBefore = [];
  table = null;
  tableError = null;
  grid.position.z = 0;
  if (!doc) return;
  const space = coords();
  const palette = currentPalette();
  const key = COLOR_BY[ui.color.value];

  const box = new THREE.Box3();
  for (const s of doc.segments) {
    for (let i = 0; i < s[space].length / 3; i++) box.expandByPoint(vec(s[space], i));
  }
  // On a lathe the part is what the feed moves cut: rapids to the turret's
  // home point would make it small. Both sides of the axis are shown.
  focus = null;
  if (lathe()) {
    const cut = new THREE.Box3();
    for (const s of doc.segments) {
      if (s.kind === 'Rapid') continue;
      for (let i = 0; i < s.tip.length / 3; i++) {
        const p = vec(s.tip, i);
        cut.expandByPoint(p).expandByPoint(p.clone().setX(-p.x));
      }
    }
    if (!cut.isEmpty()) focus = cut;
  }
  const sized = focus ?? box;
  scale = sized.isEmpty() ? 100 : sized.getSize(new THREE.Vector3()).length() || 100;
  const axisLength = scale * AXIS_FRACTION;

  const parent = tableView() ? buildMachine(doc.settings.machine) : world;
  if (table) {
    grid.position.z = table.floor;
    tableError = checkTable();
  }
  // A lathe's path lies in the XZ plane: the grid lies there too, behind it.
  grid.rotation.x = lathe() ? 0 : Math.PI / 2;
  grid.position.y = lathe() ? -scale * 0.01 : 0;

  const positions = [];
  const colors = [];
  const axisLines = [];
  const color = new THREE.Color();
  let pairs = 0;
  let lastWhisker = null; // whiskers at least `gap` apart
  const gap = scale * 0.025;

  doc.segments.forEach((s, seg) => {
    const pts = s[space];
    const n = pts.length / 3;
    color.setHex(palette[key(s)] ?? 0xffffff);
    const dim = s.kind === 'Rapid' ? 0.75 : 1;
    for (let i = 0; i < n; i++) {
      poses.push({ seg, i });
      pairsBefore.push(pairs);
      if (i > 0) {
        positions.push(pts[i * 3 - 3], pts[i * 3 - 2], pts[i * 3 - 1], pts[i * 3], pts[i * 3 + 1], pts[i * 3 + 2]);
        for (let k = 0; k < 2; k++) colors.push(color.r * dim, color.g * dim, color.b * dim);
        pairs++;
      }
      // Tool axis whiskers on feed moves where the axis is not plain vertical.
      const a = vec(s.axis, i);
      const p = vec(pts, i);
      // A lathe's tool never turns: no whiskers.
      if (!lathe() && s.kind !== 'Rapid' && (s.mode !== 'Plain' || a.z < 0.9999) && !(lastWhisker && lastWhisker.distanceTo(p) < gap)) {
        const q = p.clone().addScaledVector(a, axisLength);
        axisLines.push(p.x, p.y, p.z, q.x, q.y, q.z);
        lastWhisker = p;
      }
    }
  });
  pairsBefore.push(pairs);

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.Float32BufferAttribute(positions, 3));
  geometry.setAttribute('color', new THREE.Float32BufferAttribute(colors, 3));
  const full = new THREE.LineSegments(
    geometry,
    new THREE.LineBasicMaterial({ vertexColors: true, transparent: true, opacity: 0.3 }),
  );
  const played = new THREE.LineSegments(geometry, new THREE.LineBasicMaterial({ vertexColors: true }));
  parent.add(full, played);
  paths = { full, played };
  if (lathe()) parent.add(latheParts(positions));

  if (axisLines.length) {
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', new THREE.Float32BufferAttribute(axisLines, 3));
    const whiskers = new THREE.LineSegments(g, new THREE.LineBasicMaterial({ color: 0x00777a, transparent: true, opacity: 0.6 }));
    whiskers.name = 'axes';
    whiskers.visible = ui.axes.checked;
    parent.add(whiskers);
  }

  // Tilted planes (G68.2): one axes helper per distinct frame, part view only.
  const frames = new THREE.Group();
  frames.name = 'frames';
  frames.visible = ui.frames.checked && space === 'tip';
  const seen = new Set();
  for (const s of doc.segments) {
    if (!s.frame) continue;
    const key = JSON.stringify(s.frame);
    if (seen.has(key)) continue;
    seen.add(key);
    const [o, r] = [s.frame.origin, s.frame.rot];
    const m = new THREE.Matrix4().set(
      r[0][0], r[0][1], r[0][2], o[0],
      r[1][0], r[1][1], r[1][2], o[1],
      r[2][0], r[2][1], r[2][2], o[2],
      0, 0, 0, 1,
    );
    const helper = new THREE.AxesHelper(scale * 0.12);
    helper.applyMatrix4(m);
    const plane = new THREE.Mesh(
      new THREE.PlaneGeometry(scale * 0.25, scale * 0.25),
      new THREE.MeshBasicMaterial({ color: 0x087a3a, transparent: true, opacity: 0.12, side: THREE.DoubleSide }),
    );
    plane.applyMatrix4(m);
    frames.add(helper, plane);
  }
  parent.add(frames);

  ui.scrub.max = Math.max(0, poses.length - 1);
  renderLegend();
}

/**
 * What a lathe path stands for: the spindle centreline, the path mirrored
 * across it (the part is round) and the stock the feed moves cut, as a
 * faint cylinder about Z.
 */
function latheParts(positions) {
  const g = new THREE.Group();
  let zMin = Infinity;
  let zMax = -Infinity;
  let rMax = 0;
  for (const s of doc.segments) {
    if (s.kind === 'Rapid') continue;
    for (let i = 0; i < s.tip.length; i += 3) {
      rMax = Math.max(rMax, Math.abs(s.tip[i]));
      zMin = Math.min(zMin, s.tip[i + 2]);
      zMax = Math.max(zMax, s.tip[i + 2]);
    }
  }
  const box = new THREE.Box3();
  for (let i = 0; i < positions.length; i += 3) box.expandByPoint(new THREE.Vector3(positions[i], positions[i + 1], positions[i + 2]));
  const centre = new THREE.BufferGeometry().setFromPoints([
    new THREE.Vector3(0, 0, box.min.z - scale * 0.05),
    new THREE.Vector3(0, 0, box.max.z + scale * 0.05),
  ]);
  const line = new THREE.Line(centre, new THREE.LineDashedMaterial({ color: 0x2f3740, dashSize: scale * 0.02, gapSize: scale * 0.01 }));
  line.computeLineDistances();
  const mirrored = new THREE.BufferGeometry();
  mirrored.setAttribute('position', new THREE.Float32BufferAttribute(positions.map((v, i) => (i % 3 === 0 ? -v : v)), 3));
  g.add(line, new THREE.LineSegments(mirrored, new THREE.LineBasicMaterial({ color: 0x2f3740, transparent: true, opacity: 0.35 })));
  if (rMax > 0 && zMax > zMin) {
    const stock = new THREE.Mesh(
      new THREE.CylinderGeometry(rMax, rMax, zMax - zMin, 48, 1, true),
      new THREE.MeshStandardMaterial({ color: 0xf1f3f5, transparent: true, opacity: 0.1, depthWrite: false, side: THREE.DoubleSide }),
    );
    stock.rotation.x = Math.PI / 2; // the cylinder's axis is Y; the spindle's is Z
    stock.position.z = (zMin + zMax) / 2;
    g.add(stock);
  }
  return g;
}

function fitCamera() {
  if (!paths) return;
  world.updateMatrixWorld(true);
  const box = focus ?? new THREE.Box3().setFromObject(table ? world : paths.full);
  if (box.isEmpty()) return;
  const centre = box.getCenter(new THREE.Vector3());
  const size = box.getSize(new THREE.Vector3()).length() || 100;
  // The table view looks across the tilt axis, so the tilt is seen side-on.
  // A lathe is seen as drawn: Z to the right, X up, from slightly in front.
  const up = new THREE.Vector3(...(lathe() ? [1, 0, 0] : [0, 0, 1]));
  if (!up.equals(camera.up)) {
    camera.up.copy(up);
    controls.dispose();
    controls = makeControls();
  }
  controls.target.copy(centre);
  const dir = table
    ? table.view.clone().normalize()
    : lathe() ? new THREE.Vector3(0.2, 1, 0.1) : new THREE.Vector3(0.6, -0.9, 0.7);
  // A frame narrower than tall (a phone) needs more distance to fit across.
  const across = Math.max(1, 1 / camera.aspect);
  camera.position.copy(centre).add(dir.multiplyScalar(size * (table ? 1.1 : lathe() ? 1.9 : 1) * across));
  camera.near = size / 1000;
  camera.far = size * 100;
  camera.updateProjectionMatrix();
}

/** Colours by value of the current `colour` choice. */
function currentPalette() {
  const by = ui.color.value;
  if (COLORS[by]) return COLORS[by];
  const palette = {};
  let n = 0;
  for (const s of doc?.segments ?? []) {
    const k = COLOR_BY[by](s);
    if (!(k in palette)) palette[k] = k === NONE[by] ? 0x5b636e : HUES[n++ % HUES.length];
  }
  return palette;
}

function renderLegend() {
  const entries = Object.entries(currentPalette());
  const more = entries.length - LEGEND_MAX;
  ui.legend.innerHTML = entries
    .slice(0, LEGEND_MAX)
    .map(([k, c]) => `<span><i style="background:#${c.toString(16).padStart(6, '0')}"></i>${esc(k)}</span>`)
    .join('') + (more > 0 ? `<span>and ${more} more (colours repeat)</span>` : '');
}

// ---------------------------------------------------------------- panels

const fmt = (v, d = 2) => (v == null ? '-' : Number(v).toFixed(d));
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

function renderPanels() {
  const s = doc.summary;
  const letters = doc.settings?.machine ? [doc.settings.machine.tilt?.letter ?? 'tilt', doc.settings.machine.rotary?.letter ?? 'rotary'] : ['tilt', 'rotary'];
  const rows = [
    ['lines', s.lines],
    ['segments', s.segments],
    ['skipped', s.skipped],
    ['poses', s.poses],
    ['cutting length', fmt(s.cutting_length)],
    ['rapid length', fmt(s.rapid_length)],
    ['cutting time', `${fmt(s.cutting_time, 3)} min`],
    ...(lathe()
      ? [['machine', `lathe, X as ${lathe().diameter === false ? 'a radius' : 'a diameter'}`]]
      : [
          [`${letters[0]} used`, s.tilt_used ? `${fmt(s.tilt_used[0], 1)} .. ${fmt(s.tilt_used[1], 1)} deg` : '-'],
          [`${letters[1]} travel`, `${fmt(s.rotary_travel, 1)} deg`],
        ]),
    ['bounds', s.bounds ? `${s.bounds.min.map((v) => fmt(v, 1)).join(', ')} / ${s.bounds.max.map((v) => fmt(v, 1)).join(', ')}` : '-'],
    // Older documents (format 1) have no program_end.
    ['program end', s.program_end
      ? `${s.program_end.code}, line ${s.program_end.line + 1}${s.program_end.blocks_after ? `; ${s.program_end.blocks_after} blocks after it not read` : ''}`
      : (s.program_end === null ? 'none: every line read' : '-')],
    // Older documents (format 1 and 2) have no diagnostics or subprograms.
    ['subprograms', s.subprograms
      ? (s.subprograms.calls ? `${s.subprograms.calls} calls expanded, ${s.subprograms.lines} lines read` : 'no call expanded')
      : '-'],
    ['diagnostics', s.diagnostics
      ? `${s.diagnostics.errors} errors, ${s.diagnostics.warnings} warnings, ${s.diagnostics.infos} infos`
      : '-'],
  ];
  ui.summary.innerHTML = rows.map(([k, v]) => `<dt>${k}</dt><dd>${esc(v)}</dd>`).join('');

  const diagnostics = doc.diagnostics ?? [];
  ui.diagnosticsCount.textContent = doc.diagnostics ? `(${diagnostics.length})` : '';
  ui.diagnostics.innerHTML = diagnostics
    .map((d) => {
      const where = d.line === null
        ? '<li><span class="ln">-</span>'
        : `<li data-line="${d.line}"><span class="ln">${d.line + 1}</span>`;
      const block = d.block ? `<span class="block">${esc(d.block)}</span>` : '';
      return `${where}<span class="why sev-${esc(d.severity)}">${esc(d.code)}</span> ${esc(d.message)}${block}</li>`;
    })
    .join('') || `<li>${doc.diagnostics ? 'none' : 'not in this document (format before 3)'}</li>`;

  ui.findingsCount.textContent = `(${doc.findings.length})`;
  ui.findings.innerHTML = doc.findings
    .map((f) => `<li data-line="${f.line}"><span class="ln">${f.line + 1}</span><span class="why">${esc(f.kind)}</span> ${esc(f.text)}</li>`)
    .join('') || '<li>none</li>';

  ui.skippedCount.textContent = `(${doc.skipped.length})`;
  ui.skipped.innerHTML = doc.skipped
    .map((k) => {
      const extra = Object.entries(k)
        .filter(([key]) => !['line', 'block', 'reason', 'calls'].includes(key))
        .map(([key, v]) => `${key}: ${JSON.stringify(v)}`)
        .concat(k.calls ? [inCalls(k.calls)] : [])
        .join(', ');
      return `<li data-line="${k.line}"><span class="ln">${k.line + 1}</span><span class="why">${esc(k.reason)}</span> ${esc(extra)}<span class="block">${esc(k.block)}</span></li>`;
    })
    .join('') || '<li>none</li>';
}

// Where a block of a called body ran from: the lines of the calls, outermost
// first, counted from 1 like the other line numbers.
function inCalls(calls) {
  return `called from line ${calls.map((l) => l + 1).join(' > ')}`;
}

for (const list of [ui.diagnostics, ui.findings, ui.skipped, ui.tools]) {
  list.addEventListener('click', (e) => {
    const li = e.target.closest('li[data-line]');
    if (!li) return;
    const line = Number(li.dataset.line);
    // Segments run in call order, not line order: the block itself first,
    // then the next block of the main program, then any later line.
    const at = (test) => poses.findIndex((p) => test(doc.segments[p.seg]));
    const k = [at((s) => s.line === line), at((s) => !s.calls && s.line >= line), at((s) => s.line >= line)]
      .find((i) => i >= 0);
    if (k !== undefined) seek(k);
  });
}

// ---------------------------------------------------------------- tool list

// The tool list opened: { name, tools, warnings }, or null. It only says how
// tools look: ncpath is not given it, and the path does not depend on it.
let toolList = null;

/** The tools of the program in the order of use, each with its first line. */
function usedTools() {
  const used = new Map();
  for (const s of doc?.segments ?? []) {
    const n = s.modal?.tool;
    if (n != null && !used.has(n)) used.set(n, s.line);
  }
  return used;
}

function renderTools() {
  const used = usedTools();
  const isLathe = !!lathe();
  ui.toolsName.textContent = toolList ? `${toolList.name} (${toolList.tools.size})` : '';
  ui.toolsRemove.hidden = !toolList;
  ui.tools.innerHTML = [...used]
    .map(([n, line]) => {
      const t = toolList?.tools.get(n);
      const { stickout, assumed } = t ? toolShape(t) : {};
      const text = t
        ? `${esc(toolLabel(t))}<span class="block">${esc([t.type, `${fmt(stickout, 1)} mm out of ${t.holder || 'the holder'}`].filter(Boolean).join(', '))}${assumed.length ? `; drawn plain: ${esc(assumed.join(', '))}` : ''}</span>`
        : toolList && !isLathe ? '<span class="why">not in the tool list, drawn plain</span>' : '';
      return `<li data-line="${line}" data-tool="${n}" title="First used in line ${line + 1}"><span class="ln">T${n}</span>${text}</li>`;
    })
    .join('') || '<li class="still">the program loads no tool</li>';
  const notes = [];
  if (isLathe) notes.push('On a lathe the inserts are drawn from machine.tools in the settings, not from a tool list.');
  else if (!toolList) notes.push('No tool list: tools are drawn plain, not to size.');
  else {
    const rest = [...toolList.tools.keys()].filter((n) => !used.has(n));
    if (rest.length) notes.push(`Not used by the program: ${rest.map((n) => `T${n}`).join(', ')}`);
  }
  if (toolList) {
    notes.push(...toolList.warnings.slice(0, 10));
    if (toolList.warnings.length > 10) notes.push(`and ${toolList.warnings.length - 10} more`);
  }
  ui.toolsNote.textContent = notes.join('\n');
}

/** Marks the tool of the pose in the list of tools and scrolls the list to it. */
function markTool(n) {
  const li = [...ui.tools.children].find((e) => n != null && e.dataset.tool === String(n));
  const before = ui.tools.querySelector('.now');
  if ((li ?? null) === before) return;
  before?.classList.remove('now');
  if (!li) return;
  li.classList.add('now');
  // The list only, not the page.
  const list = ui.tools.getBoundingClientRect();
  const at = li.getBoundingClientRect();
  if (at.top < list.top) ui.tools.scrollTop -= list.top - at.top;
  else if (at.bottom > list.bottom) ui.tools.scrollTop += at.bottom - list.bottom;
}

/** Uses a tool list (null: none) and draws it. */
function setToolList(list) {
  toolList = list;
  renderTools();
  update();
}

/** What a tool list gives the program, for the status line. */
function toolNote() {
  if (!toolList || lathe()) return '';
  const used = [...usedTools().keys()];
  const missing = used.filter((n) => !toolList.tools.has(n));
  const count = (n, what) => `${n} ${what}${n === 1 ? '' : 's'}`;
  const parts = [count(toolList.tools.size, 'tool')];
  if (missing.length) parts.push(`the program also uses ${missing.map((n) => `T${n}`).join(', ')}, not in the list`);
  if (toolList.warnings.length) parts.push(`${count(toolList.warnings.length, 'note')} under Tools`);
  return `\n${toolList.name}: ${parts.join('; ')}.`;
}

/** Reads a tool list file; throws if it is not one. */
async function readToolList(file) {
  const { text, exact } = decodeToolList(await file.arrayBuffer());
  const list = { name: file.name, ...parseToolList(text) };
  if (!exact) list.warnings.push('the file is not UTF-8: names with letters other than a-z may be shown wrong');
  return list;
}

ui.toolsOpen.addEventListener('click', () => ui.toolsFile.click());
ui.toolsFile.addEventListener('change', async () => {
  const [file] = ui.toolsFile.files;
  if (file) {
    try {
      setToolList(await readToolList(file));
      showStatus();
    } catch (e) {
      setStatus(`${file.name}: ${e.message}`, true);
    }
  }
  ui.toolsFile.value = '';
});
ui.toolsRemove.addEventListener('click', () => {
  setToolList(null);
  showStatus();
});

// ---------------------------------------------------------------- playback

function seek(k) {
  cursor = Math.min(Math.max(0, k), Math.max(0, poses.length - 1));
  update();
}

function update() {
  if (!doc || !poses.length) {
    tool.visible = false;
    insert.visible = false;
    ui.hudLine.textContent = doc ? 'no segments' : '';
    ui.hudState.textContent = '';
    markBlock(null);
    markTool(null);
    return;
  }
  const k = Math.floor(cursor);
  const f = cursor - k;
  const { seg, i } = poses[k];
  const s = doc.segments[seg];
  const pts = s[coords()];
  const next = i + 1 < pts.length / 3 ? i + 1 : i;
  const r = s.rotary;
  let tip = vec(pts, i).lerp(vec(pts, next), f);
  let axis = vec(s.axis, i).lerp(vec(s.axis, next), f).normalize();
  if (table) {
    // The table turns the part; the spindle only moves in X Y Z and stays vertical.
    table.tilt.matrix.copy(aboutAxis(table.machine.tilt, lerp(r[i * 2], r[next * 2], f)));
    table.rotary.matrix.copy(aboutAxis(table.machine.rotary, lerp(r[i * 2 + 1], r[next * 2 + 1], f)));
    tip = vec(s.machine, i).lerp(vec(s.machine, next), f);
    axis = new THREE.Vector3(0, 0, 1);
  }
  const l = lathe();
  const offset = s.modal?.length_offset;
  const entry = l?.tools?.find((t) => t.offset === offset);
  if (l) {
    const key = JSON.stringify([entry ?? null, l.tool_direction]);
    if (key !== insertKey) {
      insertKey = key;
      buildInsert(entry, l.tool_direction ?? [1, 0, 0]);
    }
    insert.position.copy(tip);
  }
  insert.visible = !!l;
  tool.visible = !l;
  const listed = l ? null : toolList?.tools.get(s.modal?.tool) ?? null;
  setTool(listed);
  tool.position.copy(tip);
  tool.quaternion.setFromUnitVectors(new THREE.Vector3(0, 1, 0), axis);

  paths.played.geometry.setDrawRange(0, 2 * pairsBefore[k]);
  ui.scrub.value = k;

  const letters = doc.settings?.machine ? [doc.settings.machine.tilt?.letter, doc.settings.machine.rotary?.letter] : ['tilt', 'rotary'];
  markBlock(s.line);
  markTool(s.modal?.tool ?? null);
  ui.hudLine.textContent = `N${s.line + 1}  ${s.block}${s.calls ? `   (${inCalls(s.calls)})` : ''}`;
  ui.hudState.textContent = [
    `${s.kind} / ${s.mode}`,
    s.feed != null ? `F${fmt(s.feed, 0)}` : s.kind === 'Rapid' ? 'rapid' : 'F unknown',
    lathe() ? '' : `${letters[0]}${fmt(r[i * 2], 2)} ${letters[1]}${fmt(r[i * 2 + 1], 2)}`,
    lathe()
      ? `tip X${lathe().diameter === false ? '' : '⌀'}${fmt(tip.x * (lathe().diameter === false ? 1 : 2), 2)} Z${fmt(tip.z, 2)}`
      : `${table ? 'machine' : 'tip'} ${tip.toArray().map((v) => fmt(v, 2)).join(' ')}`,
    s.modal?.tool != null ? `T${s.modal.tool}${listed ? ` ${toolLabel(listed)}` : toolList && !l ? ' (not in the tool list)' : ''}` : '',
    l && offset != null
      ? `offset ${offset}${entry ? ` r${fmt(entry.nose_radius, 2)} tip ${entry.tip}` : offset ? ' (not in machine.tools)' : ''}`
      : '',
    s.modal?.wcs ?? '',
    s.modal?.shift ? `shift ${s.modal.shift.map((v) => (v == null ? '?' : fmt(v, 2))).join(' ')}` : '',
  ].filter(Boolean).join('   ');
}

// ---------------------------------------------------------------- current block

// The program text the document was made from: lines are marked only while
// the editor still holds it (not after an edit, nor for opened output).
let docSource = null;
let marked = null; // the line with the band
let wanted = null; // the line of the pose, banded or not

/**
 * Marks `line` (counted from 0) in the G-code editor with a band behind it
 * and scrolls it into view; null takes the band away.
 */
function markBlock(line) {
  const g = ui.gcode;
  wanted = line;
  if (docSource == null || g.value !== docSource) line = null;
  if (line === marked) return;
  marked = line;
  if (line == null) {
    g.style.backgroundSize = '';
    return;
  }
  const style = getComputedStyle(g);
  const lh = parseFloat(style.lineHeight);
  const y = parseFloat(style.paddingTop) + line * lh;
  g.style.backgroundSize = `100% ${lh}px`;
  g.style.backgroundPosition = `0 ${y}px`;
  // Into view with some lines of context above, unless it is already there.
  if (y < g.scrollTop || y + lh > g.scrollTop + g.clientHeight) g.scrollTop = Math.max(0, y - g.clientHeight / 3);
}

ui.gcode.addEventListener('input', () => markBlock(wanted));

let last = performance.now();
function frame(now) {
  const dt = (now - last) / 1000;
  last = now;
  if (playing && poses.length) {
    cursor += dt * Number(ui.speed.value);
    if (cursor >= poses.length - 1) {
      if (ui.loop.checked) cursor = 0;
      else {
        cursor = poses.length - 1;
        setPlaying(false);
      }
    }
    update();
  }
  controls.update();
  renderer.render(scene, camera);
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);

function setPlaying(on) {
  playing = on;
  if (on && cursor >= poses.length - 1) cursor = 0;
  ui.play.innerHTML = on ? '&#10074;&#10074;' : '&#9654;';
}

ui.play.addEventListener('click', () => setPlaying(!playing));
ui.scrub.addEventListener('input', () => {
  setPlaying(false);
  seek(Number(ui.scrub.value));
});
for (const el of [ui.color, ui.space]) {
  el.addEventListener('change', () => {
    buildScene();
    if (el === ui.space) {
      fitCamera();
      showStatus();
    }
    update();
  });
}
ui.axes.addEventListener('change', () => {
  const o = world.getObjectByName('axes');
  if (o) o.visible = ui.axes.checked;
});
ui.frames.addEventListener('change', () => {
  const o = world.getObjectByName('frames');
  if (o) o.visible = ui.frames.checked && coords() === 'tip';
});
window.addEventListener('keydown', (e) => {
  if (e.key === 'o' && (e.ctrlKey || e.metaKey)) {
    e.preventDefault();
    ui.file.click();
    return;
  }
  if (e.target.tagName === 'TEXTAREA') {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) run();
    return;
  }
  if (e.code === 'Space') {
    e.preventDefault();
    setPlaying(!playing);
  }
});

// ---------------------------------------------------------------- loading

function setStatus(text, error = false) {
  ui.status.textContent = text;
  ui.status.classList.toggle('error', error);
}

let shownNote = ''; // where the document shown comes from

/** The status line of the document shown, with its notes. */
function showStatus() {
  setStatus(shownNote + tableNote() + stillNote() + toolNote());
}

/** Shows a document; `source` is the program text it was made from, if known. */
function show(document, note, source = null) {
  if (document.format !== 'ncpath') throw new Error('not an ncpath document (format field)');
  doc = document;
  docSource = source;
  marked = undefined; // draw the band again: the text may have changed
  const tableOption = ui.space.querySelector('option[value=table]');
  tableOption.disabled = doc.settings?.machine?.type !== 'TableTable';
  if (tableOption.disabled && tableView()) ui.space.value = 'tip';
  setPlaying(false);
  buildScene();
  cursor = Math.max(0, poses.length - 1); // start with the whole path drawn
  fitCamera();
  renderPanels();
  renderTools();
  update();
  shownNote = note;
  showStatus();
  showHint();
  syncMachine();
}

/**
 * The axes a program moves that the machine in the settings does not have
 * (skipped as `ForeignAxis`).
 */
function foreignAxes() {
  const letters = new Set();
  for (const k of doc?.skipped ?? []) if (k.reason === 'ForeignAxis') for (const a of k.axes ?? []) letters.add(a);
  return [...letters];
}

/**
 * A program that moves A on a machine without it (the default settings are
 * a B/C table) gets an offer to run it on the A table of the camshaft
 * example, so that the table motion shows.
 */
function showHint() {
  const machine = doc?.settings?.machine;
  const a = foreignAxes().includes('A') && machine?.type !== 'Lathe' && machine?.tilt?.letter !== 'A' && machine?.rotary?.letter !== 'A';
  ui.hint.hidden = !a;
  if (a) {
    const n = doc.skipped.filter((k) => k.reason === 'ForeignAxis' && k.axes?.includes('A')).length;
    ui.hintText.textContent = `The program turns A, which the machine in the settings does not have: ${n} block${n === 1 ? '' : 's'} skipped (ForeignAxis).`;
  }
}

/** Whether the program in the editor has a word with `letter` (comments left out). */
function mentions(letter) {
  const words = new RegExp(`(^|[^A-Z])${letter}\\s*[-+.0-9#[]`, 'i');
  return ui.gcode.value.split('\n').some((line) => words.test(line.replace(/\([^)]*\)?|;.*/g, '')));
}

/**
 * A note when a program that names a rotary axis never turns the table:
 * the angle may come from a work offset, which ncpath does not apply.
 */
function stillNote() {
  const used = doc?.summary?.tilt_used;
  if (!table || !used || used[0] !== used[1] || doc.summary.rotary_travel > 0) return '';
  const { tilt, rotary } = doc.settings.machine;
  const named = [tilt.letter, rotary.letter].filter(mentions);
  if (!named.length) return '';
  return `\nThe program names ${named.join(' and ')} but never turns the table, so it stays still. An angle set in a work offset is applied only where ncpath knows its value (from initial.work_offsets, G10, or #-variables it can work out).`;
}

// ---------------------------------------------------------------- machines

// The machines offered (machines.json): each puts its `machine` (and a
// `dialect`, for a lathe) into the settings; one without `machine` is
// ncpath's default.
let machines = [];

async function loadMachines() {
  try {
    machines = await fetch('machines.json').then((r) => r.json());
  } catch {
    machines = [];
  }
  for (const m of machines) {
    const o = document.createElement('option');
    o.value = m.id;
    o.textContent = `Machine: ${m.label}`;
    ui.machine.append(o);
  }
}

/** The settings in the editor as an object, or null if they are not JSON. */
function settingsObject() {
  const text = ui.settings.value.trim();
  if (!text) return {};
  try {
    const v = JSON.parse(text);
    return v && typeof v === 'object' && !Array.isArray(v) ? v : null;
  } catch {
    return null;
  }
}

/** Shows in the selector which offered machine the settings name, or "from the settings". */
function syncMachine() {
  const settings = settingsObject();
  const same = (a, b) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
  const m = settings && machines.find((m) => same(settings.machine, m.machine));
  ui.machine.value = m ? m.id : 'custom';
  ui.machine.querySelector('option[value=custom]').hidden = !!m;
}

/** Puts the machine `id` into the settings and runs the program again on it. */
async function chooseMachine(id) {
  const m = machines.find((m) => m.id === id);
  const settings = settingsObject();
  if (!m) return;
  if (!settings) {
    setStatus('The settings are not valid JSON: fix them to choose a machine.', true);
    syncMachine();
    return;
  }
  if (m.machine) settings.machine = m.machine;
  else delete settings.machine;
  // A lathe reads a turning dialect; any other machine the default one.
  if (m.dialect) settings.dialect = m.dialect;
  else if (settings.dialect?.builtin === 'fanuc-turn') delete settings.dialect;
  ui.settings.value = JSON.stringify(settings, null, 2);
  ui.settingsName.textContent = `(machine: ${m.short})`;
  if (m.machine?.type === 'TableTable') ui.space.value = 'table';
  await run();
  syncMachine();
}

ui.machine.addEventListener('change', () => chooseMachine(ui.machine.value));
ui.settings.addEventListener('input', syncMachine);

const useATable = () => chooseMachine('a-table');
ui.hintUse.addEventListener('click', useATable);

/** A warning when the drawn table does not reproduce ncpath's machine coordinates. */
function tableNote() {
  if (tableError == null) return '';
  const limit = 1e-3 * scale + 1e-3;
  return tableError > limit
    ? `\nWarning: the table model is off ncpath's machine coordinates by ${tableError.toFixed(4)}.`
    : `\nTable motion: matches ncpath's machine coordinates (max gap ${tableError.toFixed(4)}).`;
}

/** Turns NDJSON records into the same shape as a document. */
function fromNdjson(text) {
  const d = { diagnostics: [], findings: [], skipped: [], segments: [] };
  let end = null;
  for (const line of text.split('\n')) {
    if (!line.trim()) continue;
    const r = JSON.parse(line);
    const { type, ...rest } = r;
    if (type === 'header') Object.assign(d, rest);
    else if (type === 'diagnostic') d.diagnostics.push(rest);
    else if (type === 'finding') d.findings.push(rest);
    else if (type === 'skipped') d.skipped.push(rest);
    else if (type === 'segment') d.segments.push(rest);
    else if (type === 'end') end = rest;
  }
  const counts = ['findings', 'skipped', 'segments'].concat(end && 'diagnostics' in end ? ['diagnostics'] : []);
  if (!end || counts.some((k) => end[k] !== d[k].length)) throw new Error('NDJSON is incomplete: no matching end record');
  if (!('diagnostics' in end)) delete d.diagnostics; // format before 3
  return d;
}

async function loadWasm() {
  try {
    const res = await fetch('ncpath.wasm');
    if (!res.ok) throw new Error(res.statusText);
    wasm = await WebAssembly.compileStreaming(res).catch(async () => WebAssembly.compile(await (await fetch('ncpath.wasm')).arrayBuffer()));
  } catch {
    wasm = null;
  }
}

async function run() {
  if (!wasm) {
    setStatus('ncpath.wasm is not here, so programs cannot be run in the browser; the view still shows the last output.\nBuild it: demo/build.sh or demo/build.ps1.', true);
    return;
  }
  const settings = ui.settings.value.trim();
  const args = settings ? ['-s', `${WASI_DIR}/settings.json`, '-'] : ['-'];
  const t0 = performance.now();
  try {
    const source = ui.gcode.value;
    const r = await runWasi(wasm, args, { stdin: source, files: { 'settings.json': settings } });
    const ms = (performance.now() - t0).toFixed(0);
    if (r.code !== 0) {
      setStatus(`ncpath exited with ${r.code}:\n${r.stderr.trim()}`, true);
      return;
    }
    const from = [ui.gcodeName.textContent, ui.settingsName.textContent].filter(Boolean).join(' with ');
    show(JSON.parse(r.stdout), `${from ? `${from}: ` : ''}ncpath.wasm: ${ms} ms, ${(r.stdout.length / 1024).toFixed(0)} KiB of JSON`, source);
  } catch (e) {
    setStatus(`error: ${e.message}`, true);
  }
}

async function loadExample(name) {
  // An example may have settings of its own (a lathe does).
  const own = 'settings' in (ui.program.selectedOptions[0]?.dataset ?? {});
  const [gcode, settings] = await Promise.all([
    fetch(`programs/${name}.nc`).then((r) => r.text()),
    fetch(own ? `programs/${name}.settings.json` : 'settings.json').then((r) => r.text()),
  ]);
  ui.gcode.value = gcode;
  ui.settings.value = settings;
  ui.program.querySelector('option[data-file]')?.remove();
  ui.gcodeName.textContent = ui.settingsName.textContent = '';
  // The milling examples share a tool list; a lathe's tools are in its settings.
  try {
    const name = 'tools.csv';
    toolList = own && JSON.parse(settings).machine?.type === 'Lathe' ? null : { name, ...parseToolList(await fetch(name).then((r) => r.text())) };
  } catch {
    toolList = null; // the page works without it
  }
  // An example asks for the view and the colours that show it best.
  const { view, color } = ui.program.selectedOptions[0]?.dataset ?? {};
  if (view) ui.space.value = view;
  ui.color.value = color ?? 'kind';
  if (wasm) {
    await run();
  } else {
    const d = await fetch(`data/${name}.json`).then((r) => r.json());
    show(d, 'Pre-built JSON (ncpath.wasm not found: build it to run edited programs in the browser).', gcode);
  }
}

ui.run.addEventListener('click', run);
ui.program.addEventListener('change', () => loadExample(ui.program.value));

// Opening files, with the Open button or by dropping them on the page.
// A program runs; a JSON file with "format": "ncpath" or an NDJSON file is
// output shown as is; any other JSON file is settings, and the program runs
// again with them. A CSV file is a tool list, which only changes how tools
// are drawn (tools.js reads it, in other encodings too). Other text must be UTF-8, as the command line reads it: a file
// it would refuse is refused here too, not shown with its bytes replaced.
// A UTF-8 byte order mark at the start (Notepad writes one) is removed, as
// the command line removes it, and the status line says so.
const utf8 = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }); // we strip the BOM ourselves, to say so
const BOM = '\uFEFF';

/** The text of a file and whether a leading BOM was removed from it. */
async function readText(file) {
  let text;
  try {
    text = utf8.decode(await file.arrayBuffer());
  } catch {
    throw new Error('not UTF-8 text (ncpath reads UTF-8, as on the command line)');
  }
  const bom = text.startsWith(BOM);
  return { text: bom ? text.slice(BOM.length) : text, bom };
}

/** Shows the name of an opened program in the example list. */
function nameProgram(name) {
  let o = ui.program.querySelector('option[data-file]');
  if (!o) {
    o = document.createElement('option');
    o.dataset.file = '';
    o.value = '';
    ui.program.prepend(o);
  }
  o.textContent = `File: ${name}`;
  ui.program.value = '';
}

async function openFiles(list) {
  const all = [...list];
  if (!all.length) return;
  const lists = all.filter((f) => /\.csv$/i.test(f.name));
  const files = all.filter((f) => !lists.includes(f));
  if (lists.length > 1) {
    setStatus(`Open one tool list at a time (got ${lists.map((f) => f.name).join(', ')}).`, true);
    return;
  }
  const programs = files.filter((f) => !/\.(nd)?json$/i.test(f.name));
  if (programs.length > 1) {
    setStatus(`Open one program at a time (got ${programs.map((f) => f.name).join(', ')}).`, true);
    return;
  }
  // Read everything first: one bad file changes nothing.
  const read = [];
  for (const file of files) {
    try {
      read.push({ file, ...(await readText(file)) });
    } catch (err) {
      setStatus(`${file.name}: ${err.message}`, true);
      return;
    }
  }
  if (lists.length) {
    try {
      setToolList(await readToolList(lists[0]));
    } catch (err) {
      setStatus(`${lists[0].name}: ${err.message}`, true);
      return;
    }
    if (!files.length) {
      showStatus();
      return;
    }
  }
  let program = null;
  let settings = null;
  for (const { file, text } of read) {
    try {
      if (/\.ndjson$/i.test(file.name)) {
        show(fromNdjson(text), `${file.name} (NDJSON)`);
        nameProgram(file.name);
      } else if (/\.json$/i.test(file.name)) {
        const value = JSON.parse(text);
        if (value?.format === 'ncpath') {
          show(value, file.name);
          nameProgram(file.name);
        } else settings = { file, text };
      } else program = { file, text };
    } catch (err) {
      setStatus(`${file.name}: ${err.message}`, true);
      return;
    }
  }
  if (settings) {
    ui.settings.value = settings.text;
    ui.settingsName.textContent = settings.file.name;
    syncMachine();
  }
  if (program) {
    ui.gcode.value = program.text;
    ui.gcodeName.textContent = program.file.name;
    nameProgram(program.file.name);
  }
  if (program || settings) await run();
  const boms = read.filter((r) => r.bom).map((r) => r.file.name);
  if (boms.length) ui.status.textContent += `\n${boms.join(', ')}: UTF-8 byte order mark at the start removed.`;
}

ui.open.addEventListener('click', () => ui.file.click());
ui.file.addEventListener('change', async () => {
  await openFiles(ui.file.files);
  ui.file.value = ''; // the same file can be opened again
});

let depth = 0;
window.addEventListener('dragenter', (e) => {
  e.preventDefault();
  depth++;
  document.body.classList.add('dragging');
});
window.addEventListener('dragleave', () => {
  if (--depth === 0) document.body.classList.remove('dragging');
});
window.addEventListener('dragover', (e) => e.preventDefault());
window.addEventListener('drop', (e) => {
  e.preventDefault();
  depth = 0;
  document.body.classList.remove('dragging');
  openFiles(e.dataTransfer.files);
});

await Promise.all([loadWasm(), loadMachines()]);
await loadExample(ui.program.value);

// For checks from the console or tests.
window.ncpathDemo = {
  tableError: () => tableError,
  seek,
  doc: () => doc,
  // The tool drawn: its scale and the box of its parts, in its own units.
  tool: () => ({
    scale: tool.scale.x,
    parts: tool.children.map((m) => new THREE.Box3().setFromObject(m.clone(), true)).map((b) => [b.min.toArray(), b.max.toArray()]),
  }),
  setPlaying,
  playing: () => playing,
  cursor: () => cursor,
  // Where a point of the scene is on the screen, in -1..1 (x right, y up).
  project: (p) => new THREE.Vector3(...p).project(camera).toArray(),
};
