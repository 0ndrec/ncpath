// ncpath demo: runs ncpath.wasm in the browser and shows the tool path with three.js.
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js';
import { WASI_DIR } from './wasi.js';
import { DocumentBuilder } from './job.js';
import { Excerpt } from './excerpt.js';
import { buildLathe, buildSpindle, buildTableMachine, dispose, latheExtent, turnAbout } from './models.js';
import { decodeToolList, parseToolList, toolLabel, toolShape } from './tools.js';

// Colours for a grey viewport (as in CAM systems: rapids red, cuts blue).
const COLORS = {
  kind: { Rapid: 0xd11a1a, Linear: 0x0b4fd0, Arc: 0x9c1aa8 },
  mode: { Plain: 0x3f4a56, Tilted: 0x087a3a, Tcp: 0xc2185b },
};
/** A shift `[x, y, z, tilt, rotary]` in words; `?` for an axis not known. */
function shiftText(shift, digits) {
  const axes = shift.map((v) => (v == null ? '?' : fmt(v, digits)));
  const [tilt, rotary] = shift.slice(3);
  let turn = '';
  if (tilt == null && rotary == null) turn = ', rotary unknown';
  else if (tilt !== 0 || rotary !== 0) turn = `, rotary ${axes.slice(3).join(' ')}°`;
  return axes.slice(0, 3).join(' ') + turn;
}

// What a segment is coloured by. `call`, `shift` and `wcs` take their colours
// from the values in the document, in the order they first appear.
const COLOR_BY = {
  kind: (s) => s.kind,
  mode: (s) => s.mode,
  // The innermost call: the blocks of one subprogram body share a colour.
  call: (s) => (s.calls ? `called at line ${s.calls[s.calls.length - 1] + 1}` : 'main program'),
  shift: (s) => (s.modal?.shift ? `shift ${shiftText(s.modal.shift, 1)}` : 'no shift'),
  // The work system, and its offset from G54: a program may change either.
  wcs: (s) => (s.modal ? `${s.modal.wcs}${s.modal.offset ? ` offset ${shiftText(s.modal.offset, 1)}` : ''}` : 'no work system'),
};
const HUES = [0x0b4fd0, 0x9c1aa8, 0x087a3a, 0xc85a00, 0x00777a, 0x5b3fb5, 0xa31515, 0x6b6200];
const NONE = { call: 'main program', shift: 'no shift', wcs: 'no work system' };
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
  part: $('part'), partText: $('part-text'), partBack: $('part-back'), partOn: $('part-on'),
  progress: $('progress'), progressText: $('progress-text'), progressBar: $('progress-bar'), stop: $('stop'),
  tools: $('tools'), toolsName: $('tools-name'), toolsNote: $('tools-note'),
  toolsOpen: $('tools-open'), toolsRemove: $('tools-remove'), toolsFile: $('tools-file'),
};

// ---------------------------------------------------------------- scene

// Transparent: the viewport's grey gradient is the page's (style.css).
const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
renderer.setClearColor(0x000000, 0);
renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2)); // more is not seen, only paid for
ui.view.prepend(renderer.domElement);
// A picture is drawn only when something in it changed.
let dirty = true;
const redraw = () => { dirty = true; };
renderer.domElement.addEventListener('webglcontextrestored', redraw);

const scene = new THREE.Scene();

const camera = new THREE.PerspectiveCamera(45, 1, 0.1, 100000);
camera.up.set(0, 0, 1); // machine convention: Z up
camera.position.set(120, -160, 140);

let controls = makeControls();

/** Orbit controls about `camera.up`, which they read only when made. */
function makeControls() {
  const c = new OrbitControls(camera, renderer.domElement);
  c.enableDamping = true;
  c.addEventListener('change', redraw);
  return c;
}

const hemisphere = new THREE.HemisphereLight(0xffffff, 0x7d8794, 1.6); // its sky is set with the camera's up
scene.add(hemisphere);
const sun = new THREE.DirectionalLight(0xffffff, 1.5);
sun.position.set(1, -1, 2);
scene.add(sun);

const world = new THREE.Group(); // everything built from a document
scene.add(world);

const grid = new THREE.GridHelper(400, 40, 0x5b636e, 0x9ea6ae);
grid.rotation.x = Math.PI / 2; // GridHelper lies in XZ; the machine table is XY
scene.add(grid);
const triad = new THREE.AxesHelper(20);
scene.add(triad);

const tool = new THREE.Group(); // its +Y is the tool axis, the origin the tip
scene.add(tool);
const plainTool = makePlainTool();
let nose = null; // the spindle over the tool, shown with a machine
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

/** A millimetre in the document's units. */
const perMm = (d = doc) => (d?.segments[0]?.modal?.units === 'Inch' ? 1 / 25.4 : 1);

/**
 * Puts the tool of a list entry into `tool`, at its real size in the
 * document's units, or the plain tool for null. On a machine the spindle's
 * nose is over it.
 */
function setTool(entry) {
  if (nose) nose.visible = !!model;
  if (entry) tool.scale.setScalar(perMm());
  else tool.scale.setScalar((scale * TOOL_FRACTION) / TOOL_LENGTH);
  if (entry === toolKey) return;
  toolKey = entry;
  for (const m of tool.children) {
    if (m !== plainTool) dispose(m);
  }
  tool.clear();
  if (!entry) {
    tool.add(plainTool);
    addNose(TOOL_LENGTH + 12, TOOL_RADIUS * 3);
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
  addNose(Math.max(...holder.map(([, z]) => z)), Math.max(...holder.map(([r]) => r)));
}

/** Puts the spindle's nose on a holder whose top is `at` over the tip. */
function addNose(at, radius) {
  nose = buildSpindle(at, radius);
  nose.visible = !!model;
  tool.add(nose);
}

// ---------------------------------------------------------------- lathe insert

const INSERT_REACH = 45; // how far a lathe's holder is drawn, mm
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
  dispose(insert);
  insert.clear();
  const mm = perMm();
  const td = new THREE.Vector2(toolDirection[2], toolDirection[0]).normalize();
  const d = tipOffset(entry?.tip ?? 0);
  const r = entry?.nose_radius ?? 0;
  // The corner points to the tip side, or away from the holder.
  const b = d.lengthSq() > 0 ? d.clone().normalize() : td.clone().negate();
  const centre = d.clone().multiplyScalar(-r);
  const L = 8 * mm; // edge length
  const shape = new THREE.Shape();
  const angle = entry ? entry.insert_angle : 80;
  if (angle == null) {
    shape.absarc(centre.x, centre.y, Math.max(r, 0.5 * mm), 0, 2 * Math.PI, false);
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
  const n = new THREE.Vector2(-td.y, td.x).multiplyScalar(5 * mm);
  const from = b.clone().multiplyScalar(-L * 0.9);
  const to = from.clone().addScaledVector(td, INSERT_REACH * mm);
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
  insert.add(flat(holder, 0x475569, -0.6 * mm, 0.45), flat(shape, entry ? 0xe5e7eb : 0xf59e0b, -0.3 * mm));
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
  redraw();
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
let drawn = { space: 'tip', color: 'kind' }; // the choices the picture was made with, and its palette
let scale = 100; // size of the path's bounding box
let focus = null; // on a lathe: the box of the feed moves, both sides of the axis
let model = null; // the machine drawn around the path (models.js), or null
let tableError = null; // largest gap between the table model and ncpath's machine coordinates

// ---------------------------------------------------------------- building

/** The lathe settings of the document, or null for another machine. */
const lathe = (d = doc) => (d?.settings?.machine?.type === 'Lathe' ? d.settings.machine : null);

function vec(arr, i) {
  return new THREE.Vector3(arr[i * 3], arr[i * 3 + 1], arr[i * 3 + 2]);
}

/** Which coordinate array is drawn: the table view draws the part path on the moving table. */
const coords = (space = drawn.space) => (space === 'machine' ? 'machine' : 'tip');
const lerp = (a, b, f) => a + (b - a) * f;

/** Largest distance between Tilt * Rotary * tip and ncpath's machine coordinates, over all poses. */
async function checkTable({ machine }, segments, turns) {
  const tilt = turnAbout(machine.tilt);
  const rotary = turnAbout(machine.rotary);
  const [t, r, p] = [new THREE.Matrix4(), new THREE.Matrix4(), new THREE.Vector3()];
  let worst = 0;
  await turns.each(segments, (s) => {
    for (let i = 0; i < s.tip.length / 3; i++) {
      tilt(s.rotary[i * 2], t);
      rotary(s.rotary[i * 2 + 1], r);
      p.fromArray(s.tip, i * 3).applyMatrix4(r).applyMatrix4(t);
      worst = Math.max(worst, Math.hypot(p.x - s.machine[i * 3], p.y - s.machine[i * 3 + 1], p.z - s.machine[i * 3 + 2]));
    }
  });
  return worst;
}

/** Whether the machine of a document can be drawn around the path. */
const hasModel = (d) => ['TableTable', 'Lathe'].includes(d.settings?.machine?.type);

/**
 * Builds the picture of document `d` as `look` says (`space`, `color`) and
 * returns it for `putPicture`. What is on the screen is not touched, and the
 * page is given a turn every few milliseconds (`turns`, see `Turns`).
 */
async function buildPicture(d, look, turns) {
  const { segments } = d;
  const space = coords(look.space);
  const key = COLOR_BY[look.color];
  // The colours by value, in the order the values first appear.
  let palette = COLORS[look.color];
  if (!palette) {
    palette = {};
    let hues = 0;
    await turns.each(segments, (s) => {
      const k = key(s);
      if (!(k in palette)) palette[k] = k === NONE[look.color] ? 0x5b636e : HUES[hues++ % HUES.length];
    });
  }

  // On a lathe the part is what the feed moves cut: rapids to the turret's
  // home point would make it small. Both sides of the axis are shown.
  const round = lathe(d);
  const box = new THREE.Box3();
  const cut = new THREE.Box3();
  const point = new THREE.Vector3();
  let count = 0;
  let lines = 0;
  await turns.each(segments, (s) => {
    const n = s[space].length / 3;
    count += n;
    lines += Math.max(0, n - 1);
    for (let i = 0; i < n; i++) box.expandByPoint(point.fromArray(s[space], i * 3));
    if (!round || s.kind === 'Rapid') return;
    for (let i = 0; i < s.tip.length / 3; i++) {
      cut.expandByPoint(point.fromArray(s.tip, i * 3));
      cut.expandByPoint(point.setX(-point.x));
    }
  });
  let focus = cut.isEmpty() ? null : cut;
  const sized = focus ?? box;
  const scale = sized.isEmpty() ? 100 : sized.getSize(new THREE.Vector3()).length() || 100;
  const axisLength = scale * AXIS_FRACTION;

  let model = null;
  let tableError = null;
  if (look.space === 'table') {
    model = round
      ? buildLathe(segments, round.tool_direction ?? [1, 0, 0], INSERT_REACH * perMm(d))
      : buildTableMachine(d.settings.machine, segments, scale);
    await turns.check();
  }
  if (model?.turn) tableError = await checkTable(d.settings, segments, turns);
  if (model?.focus) focus = model.focus;
  const root = new THREE.Group();
  if (model) root.add(model.root);
  const parent = model?.part ?? root;

  const poses = new Array(count);
  const pairsBefore = new Uint32Array(count + 1);
  const positions = new Float32Array(lines * 6);
  const colors = new Float32Array(lines * 6);
  const axisLines = [];
  const color = new THREE.Color();
  const p = new THREE.Vector3();
  const lastWhisker = new THREE.Vector3(Infinity, 0, 0); // whiskers at least `gap` apart
  const gap = scale * 0.025;
  let pose = 0;
  let pairs = 0;
  await turns.each(segments, (s, seg) => {
    const pts = s[space];
    const n = pts.length / 3;
    color.setHex(palette[key(s)] ?? 0xffffff);
    if (s.kind === 'Rapid') color.multiplyScalar(0.75);
    for (let i = 0; i < n; i++) {
      poses[pose] = { seg, i };
      pairsBefore[pose++] = pairs;
      if (i > 0) {
        for (let k = 0; k < 6; k++) positions[pairs * 6 + k] = pts[i * 3 - 3 + k];
        color.toArray(colors, pairs * 6);
        color.toArray(colors, pairs * 6 + 3);
        pairs++;
      }
      // Tool axis whiskers on feed moves where the axis is not plain vertical.
      // A lathe's tool never turns: no whiskers.
      if (!round && s.kind !== 'Rapid' && (s.mode !== 'Plain' || s.axis[i * 3 + 2] < 0.9999) && lastWhisker.distanceTo(p.fromArray(pts, i * 3)) >= gap) {
        axisLines.push(p.x, p.y, p.z);
        for (let k = 0; k < 3; k++) axisLines.push(pts[i * 3 + k] + s.axis[i * 3 + k] * axisLength);
        lastWhisker.copy(p);
      }
    }
  });
  pairsBefore[count] = pairs;

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(positions, 3));
  geometry.setAttribute('color', new THREE.BufferAttribute(colors, 3));
  const full = new THREE.LineSegments(
    geometry,
    new THREE.LineBasicMaterial({ vertexColors: true, transparent: true, opacity: 0.3 }),
  );
  // The same points, but with a draw range of its own.
  const past = new THREE.BufferGeometry();
  for (const name of ['position', 'color']) past.setAttribute(name, geometry.getAttribute(name));
  const played = new THREE.LineSegments(past, new THREE.LineBasicMaterial({ vertexColors: true }));
  parent.add(full, played);
  if (round) parent.add(latheParts(positions, segments, scale));

  if (axisLines.length) {
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', new THREE.Float32BufferAttribute(axisLines, 3));
    const whiskers = new THREE.LineSegments(g, new THREE.LineBasicMaterial({ color: 0x00777a, transparent: true, opacity: 0.6 }));
    whiskers.name = 'axes';
    parent.add(whiskers);
  }

  // Tilted planes (G68.2): one axes helper per distinct frame, part view only.
  const frames = new THREE.Group();
  frames.name = 'frames';
  const seen = new Set();
  const [tripods, planes] = [[], []];
  await turns.each(segments, (s) => {
    if (!s.frame) return;
    const key = JSON.stringify(s.frame);
    if (seen.has(key)) return;
    seen.add(key);
    const [o, r] = [s.frame.origin, s.frame.rot];
    const m = new THREE.Matrix4().set(
      r[0][0], r[0][1], r[0][2], o[0],
      r[1][0], r[1][1], r[1][2], o[1],
      r[2][0], r[2][1], r[2][2], o[2],
      0, 0, 0, 1,
    );
    const helper = new THREE.AxesHelper(scale * 0.12);
    helper.material.dispose();
    tripods.push(helper.geometry.applyMatrix4(m));
    planes.push(new THREE.PlaneGeometry(scale * 0.25, scale * 0.25).applyMatrix4(m));
  });
  if (planes.length) {
    frames.add(
      new THREE.LineSegments(mergeGeometries(tripods), new THREE.LineBasicMaterial({ vertexColors: true })),
      new THREE.Mesh(mergeGeometries(planes), new THREE.MeshBasicMaterial({ color: 0x087a3a, transparent: true, opacity: 0.12, depthWrite: false, side: THREE.DoubleSide })),
    );
  }
  parent.add(frames);

  return { root, poses, pairsBefore, paths: { full, played }, model, tableError, scale, focus, drawn: { ...look, palette } };
}

/** Puts a picture of `doc` made by `buildPicture` in place of the one shown. */
function putPicture(picture) {
  dispose(world);
  world.clear();
  world.add(picture.root);
  ({ poses, pairsBefore, paths, model, tableError, scale, focus, drawn } = picture);
  ui.space.querySelector('option[value=table]').disabled = !hasModel(doc);
  ui.space.value = drawn.space;
  ui.color.value = drawn.color;
  showParts();
  // The grid is the floor under a table, and lies behind a lathe's path, in
  // its XZ plane. A lathe with its machine has a bed instead.
  for (const o of [grid, triad]) o.scale.setScalar(perMm()); // squares of 10 mm
  grid.visible = !(model && lathe());
  grid.rotation.x = lathe() ? 0 : Math.PI / 2;
  grid.position.set(0, lathe() ? -scale * 0.01 : 0, model?.turn ? model.floor : 0);
  ui.scrub.max = Math.max(0, poses.length - 1);
  renderLegend();
  redraw();
}

/** Shows or hides the tool axes and the tilted planes, as their boxes say. */
function showParts() {
  const axes = world.getObjectByName('axes');
  if (axes) axes.visible = ui.axes.checked;
  const frames = world.getObjectByName('frames');
  if (frames) frames.visible = ui.frames.checked && coords() === 'tip';
  redraw();
}

/**
 * What a lathe path stands for: the spindle centreline, the path mirrored
 * across it (the part is round) and the stock the feed moves cut, as a
 * faint cylinder about Z.
 */
function latheParts(positions, segments, scale) {
  const g = new THREE.Group();
  const box = new THREE.Box3();
  const p = new THREE.Vector3();
  for (let i = 0; i < positions.length; i += 3) box.expandByPoint(p.fromArray(positions, i));
  const centre = new THREE.BufferGeometry().setFromPoints([
    new THREE.Vector3(0, 0, box.min.z - scale * 0.05),
    new THREE.Vector3(0, 0, box.max.z + scale * 0.05),
  ]);
  const line = new THREE.Line(centre, new THREE.LineDashedMaterial({ color: 0x2f3740, dashSize: scale * 0.02, gapSize: scale * 0.01 }));
  line.computeLineDistances();
  const mirrored = new THREE.BufferGeometry();
  mirrored.setAttribute('position', new THREE.BufferAttribute(positions.map((v, i) => (i % 3 === 0 ? -v : v)), 3));
  g.add(line, new THREE.LineSegments(mirrored, new THREE.LineBasicMaterial({ color: 0x2f3740, transparent: true, opacity: 0.35 })));
  const cut = latheExtent(segments);
  if (cut) {
    const { r: rMax, zMin, zMax } = cut;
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
  const box = focus ?? new THREE.Box3().setFromObject(model ? model.root : paths.full);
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
  const dir = model
    ? model.view.clone().normalize()
    : lathe() ? new THREE.Vector3(0.2, 1, 0.1) : new THREE.Vector3(0.6, -0.9, 0.7);
  // A frame narrower than tall (a phone) needs more distance to fit across.
  const across = Math.max(1, 1 / camera.aspect);
  camera.position.copy(centre).add(dir.multiplyScalar(size * (model ? 1.15 : lathe() ? 1.9 : 1) * across));
  camera.near = size / 1000;
  camera.far = size * 100;
  camera.updateProjectionMatrix();
  hemisphere.position.copy(up); // the sky is where up is
  redraw();
}

function renderLegend() {
  const entries = Object.entries(drawn.palette);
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
    // Older documents (before format 5) do not count the blocks left out.
    ['cutting time', `${fmt(s.cutting_time, 3)} min${s.untimed ? `, without ${s.untimed} blocks of unknown feed` : ''}`],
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
    // Documents of format 4 and older do not say.
    ['order of lines', doc.version >= 5 ? orderOfLines(doc.skipped) : '-'],
    ['diagnostics', s.diagnostics
      ? `${s.diagnostics.errors} errors, ${s.diagnostics.warnings} warnings, ${s.diagnostics.infos} infos`
      : '-'],
  ];
  ui.summary.innerHTML = rows.map(([k, v]) => `<dt>${k}</dt><dd>${esc(v)}</dd>`).join('');

  const diagnostics = doc.diagnostics ?? [];
  ui.diagnosticsCount.textContent = doc.diagnostics ? `(${diagnostics.length})` : '';
  fillList(ui.diagnostics, diagnostics, (d) => {
    const where = d.line === null
      ? '<li><span class="ln">-</span>'
      : `<li data-line="${d.line}"><span class="ln">${d.line + 1}</span>`;
    const block = d.block ? `<span class="block">${esc(d.block)}</span>` : '';
    return `${where}<span class="why sev-${esc(d.severity)}">${esc(d.code)}</span> ${esc(d.message)}${block}</li>`;
  }, doc.diagnostics ? 'none' : 'not in this document (format before 3)');

  ui.findingsCount.textContent = `(${doc.findings.length})`;
  fillList(ui.findings, doc.findings, (f) => `<li data-line="${f.line}"><span class="ln">${f.line + 1}</span><span class="why">${esc(f.kind)}</span> ${esc(f.text)}</li>`);

  ui.skippedCount.textContent = `(${doc.skipped.length})`;
  fillList(ui.skipped, doc.skipped, (k) => {
    const extra = Object.entries(k)
      .filter(([key]) => !['line', 'block', 'reason', 'calls'].includes(key))
      .map(([key, v]) => `${key}: ${JSON.stringify(v)}`)
      .concat(k.calls ? [inCalls(k.calls)] : [])
      .join(', ');
    return `<li data-line="${k.line}"><span class="ln">${k.line + 1}</span><span class="why">${esc(k.reason)}</span> ${esc(extra)}<span class="block">${esc(k.block)}</span></li>`;
  });
}

/** Whether the lines are drawn in the order the control runs them. */
function orderOfLines(skipped) {
  const flow = skipped.filter((k) => k.reason === 'ControlFlow');
  if (!flow.length) return 'as written';
  return `not followed after line ${flow[0].line + 1}: ${flow.length} jump${flow.length === 1 ? '' : 's'} or loop line${flow.length === 1 ? '' : 's'}, the lines are drawn as written`;
}

const LIST_PART = 500; // items of a long list shown at a time

/**
 * Fills a list with `html(item)` of each item, or `none`. A long list shows
 * its first items, and at the end says how many more there are and adds them
 * on a click.
 */
function fillList(ul, items, html, none = 'none') {
  ul.innerHTML = items.length ? '' : `<li>${none}</li>`;
  ul.scrollTop = 0;
  const add = (from) => {
    const to = Math.min(from + LIST_PART, items.length);
    ul.insertAdjacentHTML('beforeend', items.slice(from, to).map(html).join(''));
    if (to === items.length) return;
    const li = document.createElement('li');
    const button = document.createElement('button');
    button.textContent = `${items.length - to} more: show the next ${Math.min(LIST_PART, items.length - to)}`;
    button.addEventListener('click', () => {
      li.remove();
      add(to);
    });
    li.className = 'still';
    li.append(button);
    ul.append(li);
  };
  add(0);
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
  if (task) task.tools = undefined; // this choice is newer than the one of the task running
  toolList = list;
  renderTools();
  update();
}

/** What a tool list gives the program, for the status line. */
function toolNote() {
  if (!toolList || lathe()) return '';
  const used = [...usedTools().keys()];
  const missing = used.filter((n) => !toolList.tools.has(n));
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

/** A value that changes along a block: at both ends of the step shown. */
function along(name, values, i, next) {
  const [a, b] = [fmt(values[i], 0), fmt(values[next], 0)];
  return a === b ? `${name}${a}` : `${name}${a}..${b}`;
}

function update() {
  redraw();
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
  if (model?.turn) {
    // The table turns the part; the spindle only moves in X Y Z and stays vertical.
    model.turn(lerp(r[i * 2], r[next * 2], f), lerp(r[i * 2 + 1], r[next * 2 + 1], f));
    tip = vec(s.machine, i).lerp(vec(s.machine, next), f);
    axis = new THREE.Vector3(0, 0, 1);
  }
  const l = lathe();
  const offset = s.modal?.length_offset;
  const entry = l?.tools?.find((t) => t.offset === offset);
  if (l) {
    const key = JSON.stringify([entry ?? null, l.tool_direction, perMm()]);
    if (key !== insertKey) {
      insertKey = key;
      buildInsert(entry, l.tool_direction ?? [1, 0, 0]);
    }
    insert.position.copy(tip);
    model?.move(tip, s.modal?.tool);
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
    s.feeds ? along('F', s.feeds, i, next) : s.feed != null ? `F${fmt(s.feed, 0)}` : s.kind === 'Rapid' ? 'rapid' : 'F unknown',
    !l || s.kind === 'Rapid' ? '' : s.speeds ? `${along('', s.speeds, i, next)} rpm` : s.modal?.speed != null ? `${fmt(s.modal.speed, 0)} rpm` : 'rpm unknown',
    lathe() ? '' : `${letters[0]}${fmt(r[i * 2], 2)} ${letters[1]}${fmt(r[i * 2 + 1], 2)}`,
    lathe()
      ? `tip X${lathe().diameter === false ? '' : '⌀'}${fmt(tip.x * (lathe().diameter === false ? 1 : 2), 2)} Z${fmt(tip.z, 2)}`
      : `${model?.turn ? 'machine' : 'tip'} ${tip.toArray().map((v) => fmt(v, 2)).join(' ')}`,
    s.modal?.tool != null ? `T${s.modal.tool}${listed ? ` ${toolLabel(listed)}` : toolList && !l ? ' (not in the tool list)' : ''}` : '',
    l && offset != null
      ? `offset ${offset}${entry ? ` r${fmt(entry.nose_radius, 2)} tip ${entry.tip}` : offset ? ' (not in machine.tools)' : ''}`
      : '',
    s.modal?.wcs ?? '',
    s.modal?.offset ? `work offset ${shiftText(s.modal.offset, 2)}` : '',
    s.modal?.shift ? `shift ${shiftText(s.modal.shift, 2)}` : '',
  ].filter(Boolean).join('   ');
}

// ---------------------------------------------------------------- current block

// The program in the editor: all of it, and the part the field shows.
const program = new Excerpt();

/** Puts a program into the editor. */
function setProgram(text) {
  program.set(text);
  showPart();
}

/** Puts the part of the program to show into the field, and says which it is. */
function showPart() {
  ui.gcode.value = program.shown;
  ui.gcode.scrollTop = 0;
  sayPart();
  checkSource();
  marked = undefined; // the band moves with the lines
}

function sayPart() {
  ui.part.hidden = !program.partial();
  if (!program.partial()) return;
  ui.partText.textContent = `Lines ${program.from + 1} to ${program.to} of ${program.lines}. All of it runs.`;
  ui.partBack.disabled = program.from === 0;
  ui.partOn.disabled = program.to >= program.lines;
}

for (const [button, way] of [[ui.partBack, -1], [ui.partOn, 1]]) {
  button.addEventListener('click', () => {
    if (!program.move(way)) return;
    showPart();
    markBlock(wanted, false);
  });
}

// The program text the document was made from: lines are marked only while
// the editor still holds it (not after an edit, nor for opened output).
let docSource = null;
let holdsSource = false;
/** Works out whether the editor holds the program of the document. */
const checkSource = () => { holdsSource = docSource != null && program.text() === docSource; };
let marked = null; // the line with the band
let wanted = null; // the line of the pose, banded or not

/**
 * Marks `line` (counted from 0) in the G-code editor with a band behind it
 * and scrolls it into view, showing another part of a long program if need
 * be (not with `follow` false); null takes the band away.
 */
function markBlock(line, follow = true) {
  const g = ui.gcode;
  wanted = line;
  if (!holdsSource) line = null;
  if (line === marked) return;
  if (line != null && follow && program.reveal(line)) showPart();
  if (line != null && (line < program.from || line >= program.to)) line = null; // in another part
  marked = line;
  if (line == null) {
    g.style.backgroundSize = '';
    return;
  }
  const style = getComputedStyle(g);
  const lh = parseFloat(style.lineHeight);
  const y = parseFloat(style.paddingTop) + (line - program.from) * lh;
  g.style.backgroundSize = `100% ${lh}px`;
  g.style.backgroundPosition = `0 ${y}px`;
  // Into view with some lines of context above, unless it is already there.
  if (!follow) return;
  if (y < g.scrollTop || y + lh > g.scrollTop + g.clientHeight) g.scrollTop = Math.max(0, y - g.clientHeight / 3);
}

ui.gcode.addEventListener('input', () => {
  program.edit(ui.gcode.value);
  sayPart();
  checkSource();
  markBlock(wanted, false);
});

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
  controls.update(); // says when it moved the camera
  if (dirty) {
    dirty = false;
    renderer.render(scene, camera);
  }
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
let choices = 0; // how often the view or the colours were chosen by hand
for (const el of [ui.color, ui.space]) {
  el.addEventListener('change', () => {
    choices++;
    // A task running draws its document as chosen now.
    if (!task && doc) redrawPicture();
  });
}
ui.axes.addEventListener('change', showParts);
ui.frames.addEventListener('change', showParts);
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

// ---------------------------------------------------------------- tasks
//
// Running a program, opening files and drawing the result take seconds for a
// long program. They are tasks: the calculation runs in a worker (worker.js),
// the rest here in short turns, and the page shows how far it is and stays
// usable. There is one task at a time; starting another ends it. What is on
// the screen changes only when a task has its result complete.

const TURN = 10; // ms of work before the page gets a turn
const PATIENCE = 150; // ms before a task is shown: a short one would only flicker

let task = null;

class Task {
  constructor(what) {
    this.started = performance.now();
    this.choices = choices;
    this.ended = null; // 'done', 'failed', 'stopped' (by hand) or 'replaced' (by another task)
    this.onEnd = null; // stops what the task waits for
    this.tools = undefined; // the tool list to use from now on, if the task brings one
    this.note = ''; // to add to the status line, however the task ends
    this.say(what);
    this.timer = setInterval(() => this.show(), 100);
  }

  /** What the task does now; with a `total`, how much of it is done. */
  say(what, done = 0, total = null) {
    Object.assign(this, { what, done, total });
  }

  show() {
    const ms = performance.now() - this.started;
    if (this.ended || ms < PATIENCE) return;
    ui.progress.hidden = false;
    const share = this.total ? Math.min(1, this.done / this.total) : null;
    ui.progressText.textContent = `${this.what}${share == null ? '' : `: ${Math.floor(share * 100)} %`} (${(ms / 1000).toFixed(1)} s)`;
    if (share == null) ui.progressBar.removeAttribute('value');
    else ui.progressBar.value = share;
  }

  end(how) {
    if (this.ended) return;
    this.ended = how;
    clearInterval(this.timer);
    this.onEnd?.();
    if (task === this) task = null;
    ui.progress.hidden = true;
  }

  /** Throws if the task was ended while it waited. */
  goOn() {
    if (this.ended) throw new Error(`task ${this.ended}`);
  }
}

/**
 * Does `work(task)` as the task of the page and returns how it ended. An
 * error is shown in the status line.
 */
async function perform(what, work) {
  task?.end('replaced');
  const t = new Task(what);
  task = t;
  try {
    await work(t);
    t.end('done');
  } catch (e) {
    if (!t.ended) {
      setStatus(e.message + t.note, true);
      t.end('failed');
    }
  }
  if (t.ended === 'stopped') {
    setStatus(`Stopped after ${((performance.now() - t.started) / 1000).toFixed(1)} s.${doc ? ' The view still shows the result before.' : ''}${t.note}`);
  }
  if (t.ended === 'stopped' || t.ended === 'failed') {
    if (t.tools !== undefined) setToolList(t.tools);
    if (t.choices !== choices && doc) await redrawPicture();
    else [ui.space.value, ui.color.value] = [drawn.space, drawn.color];
  }
  return t.ended;
}

ui.stop.addEventListener('click', () => task?.end('stopped'));

/** Lets the page handle events and draw. Not a timer: those are slowed down in a hidden tab. */
const pageTurn = () => new Promise((resolve) => {
  const { port1, port2 } = new MessageChannel();
  port1.onmessage = () => {
    port1.close();
    resolve();
  };
  port2.postMessage(null);
});

/** Work of a task done in turns with the page, with its progress. */
class Turns {
  constructor(t, what, passes, items) {
    Object.assign(this, { t, what, total: passes * items, before: 0, since: performance.now() });
    t.say(what, 0, this.total);
  }

  /** Gives the page a turn if it is due; throws if the task was ended. */
  async check(done = 0) {
    if (performance.now() - this.since < TURN) return;
    this.t.say(this.what, this.before + done, this.total);
    await pageTurn();
    this.t.goOn();
    this.since = performance.now();
  }

  /** Calls `f(item, index)` for each item. */
  async each(items, f) {
    for (let i = 0; i < items.length; i++) {
      f(items[i], i);
      if (i % 64 === 63) await this.check(i);
    }
    this.before += items.length;
  }
}

/**
 * Gives a job to the worker (see job.js) and returns its last message, with
 * the document as `doc` if there is one. `onPart(message, progress)` hears of
 * each message.
 */
function inWorker(t, job, onPart) {
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL('./worker.js', import.meta.url), { type: 'module' });
    const builder = new DocumentBuilder();
    const finish = (settle, value) => {
      worker.terminate();
      t.onEnd = null;
      settle(value);
    };
    t.onEnd = () => finish(reject, new Error('ended'));
    worker.onerror = (e) => finish(reject, new Error(`error: the background thread failed: ${e.message || 'worker.js did not load'}`));
    worker.onmessageerror = () => finish(reject, new Error('error: a message of the background thread could not be read'));
    worker.onmessage = ({ data }) => {
      if (t.ended) return;
      try {
        if (data.type === 'failed') throw new Error(data.message);
        if (data.type === 'done') finish(resolve, { ...data, doc: data.text === undefined ? builder.finish() : null });
        else {
          builder.add(data);
          onPart(data, builder.progress());
        }
      } catch (e) {
        finish(reject, e);
      }
    };
    worker.postMessage(job);
  });
}

/** `n` with its noun. */
const count = (n, what) => `${n} ${what}${n === 1 ? '' : 's'}`;

/** Says how much of a document has come from the worker. */
const sayRead = (t) => (message, { done, total }) => {
  if (total) t.say(`Reading the result, ${count(total, 'segment')}`, done, total);
};

/** Draws the document again as chosen now. */
function redrawPicture() {
  return perform('Drawing', async (t) => {
    const before = drawn.space;
    putPicture(await pictureOf(t, doc, {}));
    if (drawn.space !== before) {
      fitCamera();
      showStatus();
    }
    update();
  });
}

/**
 * The picture of `d` with the view and colours chosen on the page, or those
 * in `look` unless the user has chosen since the task began.
 */
async function pictureOf(t, d, look) {
  for (;;) {
    const by = choices;
    const wanted = { space: ui.space.value, color: ui.color.value, ...(by === t.choices ? look : {}) };
    if (wanted.space === 'table' && !hasModel(d)) wanted.space = 'tip';
    const passes = 3 + !COLORS[wanted.color] + (wanted.space === 'table' && !lathe(d));
    const picture = await buildPicture(d, wanted, new Turns(t, `Drawing ${count(d.segments.length, 'segment')}`, passes, d.segments.length));
    if (by === choices) return picture;
  }
}

/**
 * Shows a document as part of task `t`; `source` is the program text it was
 * made from, if known.
 */
async function show(t, document, note, { source = null, look = {} } = {}) {
  if (document.format !== 'ncpath') throw new Error('not an ncpath document (format field)');
  const names = await stillNames(t, document, source);
  const picture = await pictureOf(t, document, look);
  t.goOn();
  // Everything is ready: from here to the end in one go.
  if (t.tools !== undefined) toolList = t.tools;
  doc = document;
  docSource = source;
  checkSource();
  marked = undefined; // draw the band again: the text may have changed
  namesStill = names;
  setPlaying(false);
  putPicture(picture);
  cursor = Math.max(0, poses.length - 1); // start with the whole path drawn
  fitCamera();
  renderPanels();
  renderTools();
  update();
  shownNote = note + t.note;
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

let namesStill = []; // see `stillNames`

/**
 * The rotary axes that the program `source` of a document names (comments
 * left out) although it never turns the table.
 */
async function stillNames(t, d, source) {
  const used = d.summary?.tilt_used;
  if (source == null || d.settings?.machine?.type !== 'TableTable' || !used || used[0] !== used[1] || d.summary.rotary_travel > 0) return [];
  const { tilt, rotary } = d.settings.machine;
  const left = new Map([tilt.letter, rotary.letter].map((l) => [l, new RegExp(`(^|[^A-Z])${l}\\s*[-+.0-9#[]`, 'i')]));
  const found = new Set();
  const lines = source.split('\n');
  await new Turns(t, 'Looking for rotary axes', 1, lines.length).each(lines, (line) => {
    if (found.size === left.size) return;
    const words = line.replace(/\([^)]*\)?|;.*/g, '');
    for (const [letter, word] of left) if (word.test(words)) found.add(letter);
  });
  return [...left.keys()].filter((l) => found.has(l));
}

/**
 * A note when a program that names a rotary axis never turns the table:
 * the angle may come from a work offset whose value ncpath does not know.
 */
function stillNote() {
  if (!model?.turn || !namesStill.length) return '';
  return `\nThe program names ${namesStill.join(' and ')} but never turns the table, so it stays still. An angle set in a work offset is applied only where ncpath knows its value (from initial.work_offsets, G10, or #-variables it can work out).`;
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
  await run(m.machine ? { space: 'table' } : {});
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

async function loadWasm() {
  try {
    const res = await fetch('ncpath.wasm');
    if (!res.ok) throw new Error(res.statusText);
    wasm = await WebAssembly.compileStreaming(res).catch(async () => WebAssembly.compile(await (await fetch('ncpath.wasm')).arrayBuffer()));
  } catch {
    wasm = null;
  }
}

/** Runs the program in the editor; `look` is the view and colours to show it with. */
const run = (look) => perform('Starting', (t) => calculate(t, look));

async function calculate(t, look) {
  if (!wasm) {
    throw new Error('ncpath.wasm is not here, so programs cannot be run in the browser; the view still shows the last output.\nBuild it: demo/build.sh or demo/build.ps1.');
  }
  if (program.shorten()) showPart(); // a long program was pasted
  const settings = ui.settings.value.trim();
  const args = settings ? ['-s', `${WASI_DIR}/settings.json`, '-'] : ['-'];
  const source = program.text();
  const from = [ui.gcodeName.textContent, ui.settingsName.textContent].filter(Boolean).join(' with ');
  // ncpath works out the whole path before it writes anything: until then
  // only the time is known, not how far it is.
  const read = sayRead(t);
  const r = await inWorker(t, { kind: 'run', module: wasm, args, stdin: source, files: { 'settings.json': settings } }, (message, progress) => {
    if (message.type === 'started') t.say(`Calculating the path, ${count(program.lines, 'line')}`);
    else read(message, progress);
  });
  await show(t, r.doc, `${from ? `${from}: ` : ''}ncpath.wasm: ${r.ms.toFixed(0)} ms, ${(r.bytes / 1024).toFixed(0)} KiB of output`, { source, look });
}

async function loadExample(name) {
  // An example may have settings of its own (a lathe does), and asks for the
  // view and the colours that show it best.
  const { view, color, ...data } = ui.program.selectedOptions[0]?.dataset ?? {};
  const own = 'settings' in data;
  await perform('Loading the example', async (t) => {
    const get = async (url) => {
      const r = await fetch(url);
      if (!r.ok) throw new Error(`${url}: ${r.status} ${r.statusText}`);
      return r;
    };
    const [gcode, settings] = await Promise.all([
      get(`programs/${name}.nc`).then((r) => r.text()),
      get(own ? `programs/${name}.settings.json` : 'settings.json').then((r) => r.text()),
    ]);
    // The milling examples share a tool list; a lathe's tools are in its settings.
    let tools = null;
    if (!(own && JSON.parse(settings).machine?.type === 'Lathe')) {
      const file = 'tools.csv';
      // The page works without it.
      tools = await get(file).then((r) => r.text()).then((text) => ({ name: file, ...parseToolList(text) })).catch(() => null);
    }
    t.goOn();
    setProgram(gcode);
    ui.settings.value = settings;
    ui.program.querySelector('option[data-file]')?.remove();
    ui.gcodeName.textContent = ui.settingsName.textContent = '';
    t.tools = tools;
    const look = { color: color ?? 'kind', ...(view && { space: view }) };
    if (wasm) {
      await calculate(t, look);
    } else {
      const d = await get(`data/${name}.json`).then((r) => r.json());
      await show(t, d, 'Pre-built JSON (ncpath.wasm not found: build it to run edited programs in the browser).', { source: program.text(), look });
    }
  });
}

ui.run.addEventListener('click', () => run());
ui.program.addEventListener('change', () => loadExample(ui.program.value));

// Opening files, with the Open button or by dropping them on the page.
// A program runs; a JSON file with "format": "ncpath" or an NDJSON file is
// output shown as is; any other JSON file is settings, and the program runs
// again with them. JSON is read in the worker: output can be very long.
// A CSV file is a tool list, which only changes how tools are drawn (tools.js
// reads it, in other encodings too). Other text must be UTF-8, as the command
// line reads it: a file it would refuse is refused here too, not shown with
// its bytes replaced.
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
  if (!files.length) {
    // A tool list alone: no task, so that it does not end one.
    try {
      setToolList(await readToolList(lists[0]));
      showStatus();
    } catch (err) {
      setStatus(`${lists[0].name}: ${err.message}`, true);
    }
    return;
  }
  await perform(`Reading ${files.map((f) => f.name).join(', ')}`, async (t) => {
    // Read everything first: one bad file changes nothing.
    const reading = async (file, what) => {
      try {
        const value = await what(file);
        t.goOn();
        return value;
      } catch (err) {
        throw new Error(`${file.name}: ${err.message}`);
      }
    };
    const read = [];
    for (const file of files) {
      const job = (f) => inWorker(t, { kind: 'read', file: f, ndjson: /\.ndjson$/i.test(f.name) }, sayRead(t));
      read.push({ file, ...(await reading(file, programs.includes(file) ? readText : job)) });
    }
    const list = lists.length ? await reading(lists[0], readToolList) : undefined;
    const outputs = read.filter((r) => r.doc);
    const settings = read.filter((r) => !r.doc && !programs.includes(r.file));
    const names = (rs) => rs.map((r) => r.file.name).join(', ');
    if (outputs.length > 1 || (outputs.length && read.length > 1)) throw new Error(`Open ncpath output by itself, without other output, programs or settings (got ${names(read)}).`);
    if (settings.length > 1) throw new Error(`Open one settings file at a time (got ${names(settings)}).`);

    t.tools = list;
    const boms = read.filter((r) => r.bom);
    if (boms.length) t.note = `\n${names(boms)}: UTF-8 byte order mark at the start removed.`;
    if (outputs.length) {
      const [{ file, doc: output }] = outputs;
      await reading(file, () => show(t, output, `${file.name}${/\.ndjson$/i.test(file.name) ? ' (NDJSON)' : ''}`));
      nameProgram(file.name);
      return;
    }
    if (settings.length) {
      ui.settings.value = settings[0].text;
      ui.settingsName.textContent = settings[0].file.name;
      syncMachine();
    }
    if (programs.length) {
      const [{ file, text }] = read.filter((r) => programs.includes(r.file));
      setProgram(text);
      ui.gcodeName.textContent = file.name;
      nameProgram(file.name);
    }
    await calculate(t);
  });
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
  // The task running (what, done, total), or null.
  task: () => (task ? { what: task.what, done: task.done, total: task.total } : null),
  cursor: () => cursor,
  // What the last picture cost, and what the graphics card holds.
  cost: () => ({ frames: renderer.info.render.frame, calls: renderer.info.render.calls, triangles: renderer.info.render.triangles, ...renderer.info.memory }),
  // Where a point of the scene is on the screen, in -1..1 (x right, y up).
  project: (p) => new THREE.Vector3(...p).project(camera).toArray(),
};
