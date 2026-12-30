// ncpath demo: runs ncpath.wasm in the browser and shows the tool path with three.js.
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js';
import { boundsOf, cutsOf, profileOf, wrongStock } from './carve.js';
import { WASI_DIR } from './wasi.js';
import { DocumentBuilder } from './job.js';
import { Excerpt } from './excerpt.js';
import { byRank, findAll, lineAt, lineEnds, lineStart, linesOf, operations, pieces, replaceAt } from './gcode.js';
import { buildLathe, buildSpindle, buildTableMachine, dispose, latheExtent, turnAbout } from './models.js';
import { decodeToolList, parseToolList, toolLabel, toolShape } from './tools.js';
import { TRAIL, lowerBound, traced } from './trace.js';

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
  color: $('color'), trace: $('trace'), rapids: $('rapids'), axes: $('axes'), frames: $('frames'),
  material: $('material'), hudMaterial: $('hud-material'),
  crossed: $('crossed'), crossedCount: $('crossed-count'), crossedNote: $('crossed-note'),
  stockKeep: $('stock-keep'),
  stock: $('stock'), stockName: $('stock-name'), stockNote: $('stock-note'), stockAdd: $('stock-add'), stockGuess: $('stock-guess'), wear: $('wear'),
  view: $('view'), controls: $('controls'),
  hint: $('hint'), hintText: $('hint-text'), hintUse: $('hint-use'),
  machine: $('machine'), loop: $('loop'),
  editor: $('editor'), gutter: $('gutter'), paint: $('paint'), lineInfo: $('line-info'),
  save: $('save'), undo: $('undo'), gotoOpen: $('goto-open'), gotoBar: $('goto-bar'), goto: $('goto'), gotoClose: $('goto-close'),
  findOpen: $('find-open'), findBar: $('find-bar'), find: $('find'), findWord: $('find-word'), findBack: $('find-back'), findOn: $('find-on'),
  findClose: $('find-close'), findCount: $('find-count'), replace: $('replace'), replaceOne: $('replace-one'), replaceAll: $('replace-all'),
  operations: $('operations'), operationsCount: $('operations-count'), operationsNote: $('operations-note'), stepBack: $('step-back'), stepOn: $('step-on'),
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
let paths = null; // the lines of the path, see `buildPicture`
let playing = false;
let cursor = 0; // pose index, fractional while playing
let wasm = null; // compiled ncpath.wasm, or null when not available
let drawn = { color: 'kind' }; // the choice the picture was made with, and its palette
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

/** The colour of a segment under `palette`, into `target`: rapids darker. */
function colorOf(s, { color, palette }, target) {
  target.setHex(palette[COLOR_BY[color](s)] ?? 0xffffff);
  return s.kind === 'Rapid' ? target.multiplyScalar(0.75) : target;
}

/**
 * Builds the picture of document `d`, the path on the part in the moving
 * machine, as `look` says (`color`, and the `stock` or null for a guess) and
 * returns it for `putPicture`. What is on the screen is not touched, and the
 * page is given a turn every few milliseconds (`turns`, see `Turns`).
 */
async function buildPicture(d, look, turns) {
  const { segments } = d;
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
  const size = { feed: 0, rapid: 0 };
  const kindOf = (s) => (s.kind === 'Rapid' ? 'rapid' : 'feed');
  await turns.each(segments, (s) => {
    const n = s.tip.length / 3;
    count += n;
    size[kindOf(s)] += Math.max(0, n - 1);
    for (let i = 0; i < n; i++) box.expandByPoint(point.fromArray(s.tip, i * 3));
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
  if (round) model = buildLathe(segments, round.tool_direction ?? [1, 0, 0], INSERT_REACH * perMm(d));
  else if (d.settings?.machine?.type === 'TableTable') model = buildTableMachine(d.settings.machine, segments, scale, look.stock);
  await turns.check();
  if (model?.turn) tableError = await checkTable(d.settings, segments, turns);
  if (model?.focus) focus = model.focus;
  // A table that stays still is looked at closer: what stands on it, before the path comes.
  else if (model?.still) focus = new THREE.Box3().setFromObject(model.still);
  const root = new THREE.Group();
  if (model) root.add(model.root);
  const parent = model?.part ?? root;

  // The cuts and the rapids by themselves: `end[p]` lines run up to pose `p`.
  // `far` is how long the path is up to each pose, for the trail.
  const poses = new Array(count);
  const far = new Float32Array(count);
  const make = (lines) => ({ positions: new Float32Array(lines * 6), colors: new Float32Array(lines * 6), end: new Uint32Array(count), lines: 0 });
  const sets = { feed: make(size.feed), rapid: make(size.rapid) };
  const axisLines = [];
  const axisPoses = [];
  const color = new THREE.Color();
  const p = new THREE.Vector3();
  const lastWhisker = new THREE.Vector3(Infinity, 0, 0); // whiskers at least `gap` apart
  const gap = scale * 0.025;
  let pose = 0;
  let length = 0;
  await turns.each(segments, (s, seg) => {
    const pts = s.tip;
    const n = pts.length / 3;
    const set = sets[kindOf(s)];
    colorOf(s, { ...look, palette }, color);
    for (let i = 0; i < n; i++) {
      if (i > 0) {
        const at = set.lines++ * 6;
        for (let k = 0; k < 6; k++) set.positions[at + k] = pts[i * 3 - 3 + k];
        color.toArray(set.colors, at);
        color.toArray(set.colors, at + 3);
        length += Math.hypot(pts[i * 3] - pts[i * 3 - 3], pts[i * 3 + 1] - pts[i * 3 - 2], pts[i * 3 + 2] - pts[i * 3 - 1]);
      }
      // Tool axis whiskers on feed moves where the axis is not plain vertical.
      // A lathe's tool never turns: no whiskers.
      if (!round && s.kind !== 'Rapid' && (s.mode !== 'Plain' || s.axis[i * 3 + 2] < 0.9999) && lastWhisker.distanceTo(p.fromArray(pts, i * 3)) >= gap) {
        axisLines.push(p.x, p.y, p.z);
        for (let k = 0; k < 3; k++) axisLines.push(pts[i * 3 + k] + s.axis[i * 3 + k] * axisLength);
        axisPoses.push(pose);
        lastWhisker.copy(p);
      }
      sets.feed.end[pose] = sets.feed.lines;
      sets.rapid.end[pose] = sets.rapid.lines;
      far[pose] = length;
      poses[pose++] = { seg, i };
    }
  });

  // A lathe's part is round: its path is drawn across the axis too.
  const mirror = new THREE.LineBasicMaterial({ color: 0x2f3740, transparent: true, opacity: 0.35 });
  const add = (group, line) => {
    group.add(line);
    if (!round) return line;
    const other = new THREE.LineSegments(line.geometry, mirror);
    other.scale.x = -1;
    other.frustumCulled = line.frustumCulled;
    group.add(other);
    return line;
  };
  const paths = { far };
  for (const [name, { positions, colors, end }] of Object.entries(sets)) {
    const group = new THREE.Group();
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute('position', new THREE.BufferAttribute(positions, 3));
    geometry.setAttribute('color', new THREE.BufferAttribute(colors, 3));
    // The same points, but with a draw range of its own.
    const past = new THREE.BufferGeometry();
    for (const a of ['position', 'color']) past.setAttribute(a, geometry.getAttribute(a));
    paths[name] = {
      group, end,
      faint: add(group, new THREE.LineSegments(geometry, new THREE.LineBasicMaterial({ vertexColors: true, transparent: true, opacity: 0.3 }))),
      solid: add(group, new THREE.LineSegments(past, new THREE.LineBasicMaterial({ vertexColors: true }))),
    };
    parent.add(group);
  }
  // From the last pose to the tool, or from the tool to the next.
  const step = new THREE.BufferGeometry();
  step.setAttribute('position', new THREE.BufferAttribute(new Float32Array(6), 3));
  const line = new THREE.LineSegments(step, new THREE.LineBasicMaterial());
  line.frustumCulled = false; // it moves
  paths.live = { group: new THREE.Group(), line };
  add(paths.live.group, line);
  parent.add(paths.live.group);
  if (round) parent.add(latheParts(box, segments, scale));

  if (axisLines.length) {
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', new THREE.Float32BufferAttribute(axisLines, 3));
    const whiskers = new THREE.LineSegments(g, new THREE.LineBasicMaterial({ color: 0x00777a, transparent: true, opacity: 0.6 }));
    whiskers.name = 'axes';
    parent.add(whiskers);
    paths.axes = { line: whiskers, poses: Uint32Array.from(axisPoses) };
  }

  // Tilted planes (G68.2): one axes helper per distinct frame.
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

  return { root, poses, paths, model, tableError, scale, focus, drawn: { color: look.color, palette } };
}

/** Puts a picture of `doc` made by `buildPicture` in place of the one shown. */
function putPicture(picture) {
  carver?.group.removeFromParent(); // it may go on in the new picture (`syncCarving`)
  dispose(world);
  world.clear();
  world.add(picture.root);
  ({ poses, paths, model, tableError, scale, focus, drawn } = picture);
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

/** Shows or hides the rapids, the tool axes and the tilted planes, as their boxes say. */
function showParts() {
  const axes = world.getObjectByName('axes');
  if (axes) axes.visible = ui.axes.checked;
  const frames = world.getObjectByName('frames');
  if (frames) frames.visible = ui.frames.checked;
  if (paths) paths.rapid.group.visible = ui.rapids.checked;
  redraw();
}

/** Draws the part of the path chosen (`trace.js`), for the tool at `tip` of the part after pose `k`. */
function drawTrace(k, seg, tip) {
  const s = doc.segments[seg];
  const { far } = paths;
  const mode = ui.trace.value;
  const o = mode === 'operation' ? operationAt(seg) : null;
  const { solid, faint, live } = traced(mode, k, {
    count: poses.length,
    trail: mode === 'trail' ? lowerBound(far, far[k] - scale * TRAIL, k) : 0,
    ...(o && { operation: [poseOf(o.first), poseOf(o.last + 1) - 1] }),
  });
  for (const { end, ...lines } of [paths.feed, paths.rapid]) {
    for (const [name, range] of Object.entries({ solid, faint })) {
      const [from, to] = range ? [end[range[0]], end[range[1]]] : [0, 0];
      lines[name].geometry.setDrawRange(2 * from, 2 * Math.max(0, to - from));
    }
  }
  if (paths.axes) {
    const range = faint ?? solid;
    const [from, to] = range ? [lowerBound(paths.axes.poses, range[0]), lowerBound(paths.axes.poses, range[1] + 1)] : [0, 0];
    paths.axes.line.geometry.setDrawRange(2 * from, 2 * Math.max(0, to - from));
  }
  // The step the tool is in, up to the tool.
  const { group, line } = paths.live;
  const next = poses[k + 1]?.seg === seg;
  group.visible = !!live && next && (s.kind !== 'Rapid' || ui.rapids.checked);
  if (group.visible) {
    const { i } = poses[k];
    const a = line.geometry.getAttribute('position');
    a.setXYZ(0, tip.x, tip.y, tip.z);
    a.setXYZ(1, ...vec(s.tip, live === 'from' ? i : i + 1));
    a.needsUpdate = true;
    colorOf(s, drawn, line.material.color);
  }
}

/**
 * What a lathe path stands for: the spindle centreline over `box`, which the
 * path takes up, and the stock the feed moves cut, as a faint cylinder about
 * Z.
 */
function latheParts(box, segments, scale) {
  const g = new THREE.Group();
  const centre = new THREE.BufferGeometry().setFromPoints([
    new THREE.Vector3(0, 0, box.min.z - scale * 0.05),
    new THREE.Vector3(0, 0, box.max.z + scale * 0.05),
  ]);
  const line = new THREE.Line(centre, new THREE.LineDashedMaterial({ color: 0x2f3740, dashSize: scale * 0.02, gapSize: scale * 0.01 }));
  line.computeLineDistances();
  g.add(line);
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

/** What the camera looks at. */
function viewBox() {
  world.updateMatrixWorld(true);
  return focus ?? new THREE.Box3().setFromObject(model ? model.root : world);
}

let fitted = null; // what the camera was last fitted to

/** Fits the camera again if what it looks at is another size or elsewhere, as with another stock. */
function refitCamera() {
  const box = viewBox();
  if (!fitted || box.isEmpty()) return;
  const [a, b] = [fitted, box].map((q) => q.getSize(new THREE.Vector3()).length());
  const moved = fitted.getCenter(new THREE.Vector3()).distanceTo(box.getCenter(new THREE.Vector3()));
  if (Math.max(a / b, b / a) > 1.25 || moved > 0.2 * a) fitCamera();
}

function fitCamera() {
  if (!paths) return;
  const box = viewBox();
  if (box.isEmpty()) return;
  fitted = box.clone();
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
  markItem(ui.tools, [...ui.tools.children].find((e) => n != null && e.dataset.tool === String(n)));
}

/** Marks one item of a list (none if there is no such) and scrolls the list to it. */
function markItem(ul, li) {
  const before = ul.querySelector('.now');
  if ((li ?? null) === before) return;
  before?.classList.remove('now');
  if (!li) return;
  li.classList.add('now');
  // The list only, not the page.
  const list = ul.getBoundingClientRect();
  const at = li.getBoundingClientRect();
  if (at.top < list.top) ul.scrollTop -= list.top - at.top;
  else if (at.bottom > list.bottom) ul.scrollTop += at.bottom - list.bottom;
}

// ---------------------------------------------------------------- operations

let ops = []; // the operations of the document (gcode.js)

/** Lists the operations: the blocks from one tool to the next, with their cutting time. */
function renderOperations() {
  ui.operationsCount.textContent = `(${ops.length})`;
  // Shares only where every time is known.
  const total = ops.some((o) => o.untimed) ? 0 : ops.reduce((sum, o) => sum + o.time, 0);
  fillList(ui.operations, ops, (o) => {
    const t = toolList?.tools.get(o.tool);
    const cuts = !o.cuts ? 'no cut drawn' : [
      `${fmt(o.time, 3)} min${total ? `, ${Math.round((100 * o.time) / total)} %` : ''}`,
      o.untimed ? `without ${count(o.untimed, 'block')} of unknown feed` : '',
      `${fmt(o.length, 1)} cut`,
    ].filter(Boolean).join(', ');
    return `<li data-seg="${o.first}" title="Begins in line ${o.line + 1}"><span class="ln">${o.line + 1}</span>${o.tool == null ? 'tool not known' : `T${o.tool}`}${t ? ` ${esc(toolLabel(t))}` : ''}<span class="block">${cuts}</span></li>`;
  });
  ui.operationsNote.textContent = doc.skipped.length ? `Cutting time only, without the ${count(doc.skipped.length, 'block')} under Skipped blocks.` : 'Cutting time only.';
}

ui.operations.addEventListener('click', (e) => {
  const li = e.target.closest('li[data-seg]');
  if (!li) return;
  setPlaying(false);
  seek(poseOf(Number(li.dataset.seg)));
});

/** The operation that segment `seg` is in, if any. */
const operationAt = (seg) => ops.find((o) => seg <= o.last && seg >= o.first);

/** Marks the operation that segment `seg` is in. */
function markOperation(seg) {
  const i = ops.findIndex((o) => seg <= o.last);
  const li = i < 0 ? null : ui.operations.children[i];
  markItem(ui.operations, li?.dataset.seg ? li : null); // not listed yet in a long list
}

/** The first pose of segment `seg`; for the one after the last, the end of the path. */
function poseOf(seg) {
  let [lo, hi] = [0, poses.length];
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (poses[mid].seg < seg) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** Goes to the end of segment `seg`: the block is done, and drawn. */
function finish(seg) {
  setPlaying(false);
  seek(poseOf(seg + 1) - 1);
}

/** One block on (1) or back (-1), to its end, as in single block mode. */
function step(way) {
  if (!poses.length) return;
  const at = Math.floor(cursor);
  const { seg } = poses[at];
  if (way > 0) finish(at < poseOf(seg + 1) - 1 ? seg : Math.min(seg + 1, doc.segments.length - 1));
  else if (seg > 0) finish(seg - 1);
  else {
    setPlaying(false);
    seek(0);
  }
}

ui.stepBack.addEventListener('click', () => step(-1));
ui.stepOn.addEventListener('click', () => step(1));

/** Uses a tool list (null: none) and draws it. */
function setToolList(list) {
  if (task) task.tools = undefined; // this choice is newer than the one of the task running
  toolList = list;
  renderTools();
  if (doc) {
    renderOperations(); // it names the tools
    syncCarving(); // and says what they cut
  }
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

// ---------------------------------------------------------------- stock
//
// What the part is cut from: bodies in the part's coordinates (carve.js).
// Neither a program nor ncpath says it. The examples bring theirs; for
// another program it is guessed from the feed moves until it is set here.

let stock = null; // the bodies chosen, or null for the guess the machine was drawn with
let byHand = false; // whether they were set in the panel
let fields = null; // the bodies the panel's fields show, as JSON

const AXES = 'XYZ';
const num = (v) => String(Number(v.toFixed(3)));

/** Draws the fields of the stock, unless they show it already. */
function renderStock() {
  const bodies = lathe() ? null : model?.stock;
  const shown = JSON.stringify(bodies ?? null);
  ui.stockName.textContent = !bodies ? '' : !stock ? '(guessed)' : byHand ? '(set here)' : '(of the example)';
  ui.stockAdd.hidden = ui.stockGuess.hidden = !bodies;
  ui.stockGuess.disabled = !stock;
  ui.stockKeep.hidden = !bodies || !!stock;
  sayStock();
  if (shown === fields) return;
  fields = shown;
  const input = (label, value) => `<label>${label}<input type="number" step="any" value="${num(value)}"></label>`;
  ui.stock.innerHTML = (bodies ?? []).map((b, n) => {
    const kinds = [['box', 'Box'], ...['round', 'turned'].flatMap((t) => [...AXES].map((a, k) => [`${t} ${k}`, t === 'round' ? `Round along ${a}` : `Turned profile about ${a}`]))];
    const kind = b.type === 'box' ? 'box' : `${b.type} ${b.axis}`;
    const [u, v] = [(b.axis + 1) % 3, (b.axis + 2) % 3];
    const row = {
      box: () => [0, 1, 2].map((k) => input(`${AXES[k]} from`, b.min[k]) + input('to', b.max[k])).join(''),
      round: () => input('Diameter', b.diameter) + '<span></span>' + input(`Axis at ${AXES[u]}`, b.centre[0]) + input(AXES[v], b.centre[1]) + input(`${AXES[b.axis]} from`, b.from) + input('to', b.to),
      turned: () => input(`Axis at ${AXES[u]}`, b.centre[0]) + input(AXES[v], b.centre[1])
        + `<label class="all" title="From the axis out and back to it: radius and ${AXES[b.axis]} of each corner">Radius ${AXES[b.axis]}; ...<input type="text" spellcheck="false" value="${b.profile.map((p) => p.map(num).join(' ')).join('; ')}"></label>`,
    }[b.type]();
    return `<fieldset data-body="${n}"><div class="row bar"><select aria-label="Shape of body ${n + 1}">${kinds.map(([id, name]) => `<option value="${id}"${id === kind ? ' selected' : ''}>${name}</option>`).join('')}</select>`
      + `${bodies.length > 1 ? '<button class="remove" title="Remove this body">Remove</button>' : ''}</div><div class="fields">${row}</div></fieldset>`;
  }).join('');
}

/** The bodies as the fields say; a number that is missing is NaN. */
function stockOfFields() {
  return [...ui.stock.children].map((set) => {
    const [type, axis] = set.querySelector('select').value.split(' ');
    const v = [...set.querySelectorAll('input[type=number]')].map((i) => i.valueAsNumber);
    if (type === 'box') return { type, min: [v[0], v[2], v[4]], max: [v[1], v[3], v[5]] };
    if (type === 'round') return { type, axis: Number(axis), centre: [v[1], v[2]], diameter: v[0], from: v[3], to: v[4] };
    const profile = set.querySelector('input[type=text]').value.split(';').filter((p) => p.trim()).map((p) => p.trim().split(/\s+/).map(Number));
    return { type, axis: Number(axis), centre: [v[0], v[1]], profile };
  });
}

/** Uses these bodies as the stock (null: guess it), and draws again. */
function setStock(bodies) {
  choices++;
  byHand = !!bodies;
  if (task) {
    task.stock = bodies; // it draws with it
    return;
  }
  stock = bodies;
  if (doc) redrawPicture();
}

/** A body of another kind, as large as `b`. */
function reshape(b, [type, axis]) {
  const { min, max } = boundsOf([b]);
  if (type === 'box') return { type, min, max };
  const k = Number(axis);
  const [u, v] = [(k + 1) % 3, (k + 2) % 3];
  const round = { type: 'round', axis: k, centre: [(min[u] + max[u]) / 2, (min[v] + max[v]) / 2], diameter: Math.max(max[u] - min[u], max[v] - min[v]), from: min[k], to: max[k] };
  if (type === 'round') return round;
  return { type, axis: k, centre: round.centre, profile: b.type !== 'box' && b.axis === k ? profileOf(b) : profileOf(round) };
}

ui.stock.addEventListener('change', (e) => {
  const n = Number(e.target.closest('fieldset').dataset.body);
  if (e.target.tagName === 'SELECT') {
    const bodies = structuredClone(model.stock);
    bodies[n] = reshape(bodies[n], e.target.value.split(' '));
    setStock(bodies);
    return;
  }
  const bodies = stockOfFields();
  const wrong = wrongStock(bodies);
  sayStock(wrong && `Not used: ${wrong}.`);
  if (wrong) return;
  fields = JSON.stringify(bodies); // as they are: the focus stays
  setStock(bodies);
});
ui.stock.addEventListener('click', (e) => {
  if (!e.target.matches('.remove')) return;
  const n = Number(e.target.closest('fieldset').dataset.body);
  setStock(model.stock.filter((_, k) => k !== n));
});
ui.stockAdd.addEventListener('click', () => {
  // Beside what is there, as large as the last one.
  const { min, max } = boundsOf(model.stock);
  const last = boundsOf(model.stock.slice(-1));
  const wide = last.max[0] - last.min[0];
  const from = max[0] + (max[0] - min[0]) * 0.1;
  setStock([...model.stock, { type: 'box', min: [from, last.min[1], last.min[2]], max: [from + wide, last.max[1], last.max[2]] }]);
});
ui.stockGuess.addEventListener('click', () => setStock(null));
ui.stockKeep.addEventListener('click', () => setStock(model.stock));

/** Says what the stock is not, and what does not cut it. */
function sayStock(wrong = null) {
  sayCrossed();
  ui.stockNote.classList.toggle('error', !!wrong);
  if (wrong) {
    ui.stockNote.textContent = wrong;
    return;
  }
  if (!doc) return;
  ui.wear.parentElement.hidden = !carver?.left?.compensated;
  if (lathe()) {
    ui.stockNote.textContent = 'Material is not removed on a lathe: machine.tools does not say how wide an insert is.';
    return;
  }
  const said = [];
  if (!stock && model?.stock?.length) said.push('Guessed from the feed moves: neither the program nor ncpath says what the part is cut from. Set the real one.');
  if (carver?.failed) said.push(`Material is not removed: ${carver.failed}`);
  const { tools = [], compensated = 0 } = carver?.left ?? {};
  if (tools.length) {
    said.push(`Not cut by ${toolNames(tools)}: size not known${tools.some((n) => n != null) ? ', open a tool list' : ''}.`);
  }
  if (compensated) {
    said.push(ui.wear.checked
      ? `${count(compensated, 'block')} with G41 or G42 cut as wear compensation: along the path as programmed.`
      : `Not cut in ${count(compensated, 'block')} with G41 or G42: if the path is the contour, it is not where the tool is. If the offset is only the wear, tick the box.`);
  }
  if (carver?.cell) said.push(`Drawn in cells of ${fmt(carver.cell, 2)}: finer detail is not shown.`);
  ui.stockNote.textContent = said.join('\n');
}

// ---------------------------------------------------------------- rapids through material

// The rapid moves that go through material (carve.js looks while it cuts), by
// the line they are in: what the editor says of them.
let crossedLines = new Map();
let crossedShown = null; // what the list was made from

/** The names of tools by number; null: none named yet. */
const toolNames = (tools) => tools.map((n) => (n == null ? 'blocks before the first tool' : `T${n}`)).join(', ');

/** Why rapid moves are not looked at, or null. */
function notLooked() {
  if (lathe()) return 'material is not removed on a lathe';
  if (!ui.material.checked) return 'material is switched off';
  if (!model?.stock?.length) return 'there is no stock';
  if (!stock) return 'the stock is guessed. Set the real one under Stock';
  if (carver?.failed) return 'material is not removed, see Stock';
  if (carver?.left && !carver.worker) return 'no tool of known size cuts, see Stock';
  return null;
}

/** Lists the rapid moves that go through material, and says how far the program was looked at. */
function sayCrossed() {
  if (!doc) return;
  const why = notLooked();
  const crossed = why ? [] : (carver?.crossed ?? []);
  const whole = !why && !!carver && carver.looked >= poses.length - 1;
  ui.crossedCount.textContent = why || (!whole && !crossed.length) ? '' : `(${crossed.length})`;

  const said = [];
  if (why) said.push(`Not checked: ${why}.`);
  else if (!whole) {
    const at = poses[carver?.looked ?? 0];
    said.push(carver?.looked ? `Checked only up to line ${doc.segments[at.seg].line + 1}, as far as the tool has been shown.` : 'Not checked yet.');
  }
  if (!why) {
    const nothing = { tools: [], compensated: 0 };
    const [left, unlooked] = [carver?.left ?? nothing, carver?.unlooked ?? nothing];
    if (unlooked.tools.length) said.push(`Not checked for ${toolNames(unlooked.tools)}: size not known.`);
    if (carver?.thin.length) said.push(`Not checked for ${toolNames(carver.thin)}: thinner than the grid can tell.`);
    if (unlooked.compensated && !ui.wear.checked) said.push(`Not checked: ${count(unlooked.compensated, 'rapid move')} under G41 or G42.`);
    if (left.tools.length || (left.compensated && !ui.wear.checked)) said.push('Some blocks cut nothing here (see Stock): a warning may be of material they would have taken.');
    said.push('Only the cutter against the stock: not the shank, the holder or the fixture.');
  }
  ui.crossedNote.textContent = said.join('\n');

  const of = why ? null : carver;
  if (crossedShown?.of === of && crossedShown.count === crossed.length && crossedShown.whole === whole && crossedShown.doc === doc) return;
  crossedShown = { of, count: crossed.length, whole, doc };
  crossedLines = new Map();
  for (const at of crossed) {
    const { line } = doc.segments[poses[Math.floor(at)].seg];
    crossedLines.set(line, (crossedLines.get(line) ?? 0) + 1);
  }
  fillList(ui.crossed, crossed, (at) => {
    const s = doc.segments[poses[Math.floor(at)].seg];
    return `<li data-pose="${at}"><span class="ln">${s.line + 1}</span><span class="why">T${s.modal.tool}</span> rapid move through material${s.calls ? `, ${inCalls(s.calls)}` : ''}<span class="block">${esc(s.block)}</span></li>`;
  }, why || !whole ? '-' : 'none');
  carver?.say();
  paintLines();
  sayLine();
}

ui.crossed.addEventListener('click', (e) => {
  const li = e.target.closest('li[data-pose]');
  if (!li) return;
  setPlaying(false);
  seek(Number(li.dataset.pose));
});

/** What there is to say of a line of the program, the most serious first. */
function notesOf(line) {
  const notes = facts.get(line)?.notes ?? [];
  const times = crossedLines.get(line);
  if (!times) return notes;
  return [...notes, { rank: 'Finding', text: `a rapid move goes through material${times > 1 ? `, ${times} times` : ''}` }].sort(byRank);
}

// ---------------------------------------------------------------- material
//
// Taking the material away (carve.js) runs in a worker of its own, which
// follows the tool as it plays, steps or jumps, and sends the surface that
// changed. A new document, tool list or stock starts it again; other colours
// do not.

const cutPaint = new THREE.MeshStandardMaterial({ vertexColors: true, metalness: 0.15, roughness: 0.6, polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 1 });
cutPaint.userData.shared = true; // kept when a picture is thrown away
const SURFACE = [new THREE.Color(0x98a3af), new THREE.Color(0xcfdbe8)]; // the stock's own, and cut

let carver = null;

class Carver {
  constructor(key) {
    Object.assign(this, { key, group: new THREE.Group(), meshes: new Map(), worker: null, ended: false });
    Object.assign(this, { done: 0, total: 0, there: false, left: null, cell: null, failed: null });
    Object.assign(this, { crossed: [], looked: 0, thin: [], unlooked: null }); // the rapid moves through material: `Carving`
    this.asked = null; // the pose the worker was last sent to
    this.since = performance.now();
    this.start().catch((e) => this.fail(e.message));
  }

  async start() {
    const [document, list] = this.key;
    const mm = perMm(document);
    const cutterOf = (n) => (list?.tools.has(n) ? toolShape(list.tools.get(n)).cutter.map(([r, z]) => [r * mm, z * mm]) : null);
    let since = performance.now();
    const pause = async () => {
      if (this.ended || performance.now() - since < TURN) return;
      await pageTurn();
      since = performance.now();
    };
    const path = await cutsOf(document.segments, cutterOf, { wear: this.key[3], pause });
    if (this.ended) return;
    Object.assign(this, { left: path.left, unlooked: path.unlooked });
    if (path.tools.length && path.by.some((t) => t >= 0)) {
      this.worker = new Worker(new URL('./carve-worker.js', import.meta.url), { type: 'module' });
      this.worker.onerror = (e) => this.fail(e.message || 'carve-worker.js did not load');
      this.worker.onmessage = ({ data }) => this.take(data);
      this.worker.postMessage({ type: 'start', bodies: this.key[2], path }, [path.tip.buffer, path.axis.buffer, path.by.buffer]);
      this.to(cursor);
    }
    this.say();
    sayStock();
  }

  /** Sends the worker to pose `pose`. */
  to(pose) {
    if (!this.worker || pose === this.asked) return;
    if (this.there) this.since = performance.now();
    this.asked = pose;
    this.there = false;
    this.worker.postMessage({ type: 'to', pose });
  }

  take(m) {
    if (this.ended) return;
    if (m.type === 'failed') return this.fail(m.message);
    if (m.type === 'ready') {
      Object.assign(this, { cell: m.cell, thin: m.thin });
      return sayStock();
    }
    Object.assign(this, { done: m.done, total: m.total, there: m.there });
    const more = m.looked !== this.looked;
    this.looked = m.looked;
    this.crossed.push(...m.crossed);
    if (more) sayCrossed();
    for (const { id, position, normal, cut, index } of m.chunks) {
      const old = this.meshes.get(id);
      old?.geometry.dispose();
      old?.removeFromParent();
      this.meshes.delete(id);
      if (!index.length) continue;
      const g = new THREE.BufferGeometry();
      const color = new Float32Array(cut.length * 3);
      cut.forEach((c, i) => SURFACE[c].toArray(color, i * 3));
      g.setAttribute('position', new THREE.BufferAttribute(position, 3));
      g.setAttribute('normal', new THREE.BufferAttribute(normal, 3));
      g.setAttribute('color', new THREE.BufferAttribute(color, 3));
      g.setIndex(new THREE.BufferAttribute(index, 1));
      const mesh = new THREE.Mesh(g, cutPaint);
      this.meshes.set(id, mesh);
      this.group.add(mesh);
    }
    if (m.chunks.length) this.attach();
    this.say();
  }

  /** Puts the surface on the part, in place of the whole stock. */
  attach() {
    if (!model?.part || !this.meshes.size) return;
    model.part.add(this.group);
    model.whole.visible = false;
    redraw();
  }

  /** Over the picture: how far a long way is, that nothing cuts, or that a rapid move goes through material. */
  say() {
    let text = '';
    if (this.failed) text = 'Material is not removed, see Stock.';
    else if (this.left && !this.worker) text = 'Material is not removed: no tool of known size cuts, see Stock.';
    else if (!this.there && this.total && performance.now() - this.since > PATIENCE) text = `Removing material: ${Math.floor((100 * this.done) / this.total)} % of the program`;
    const crossed = !text && !notLooked() ? this.crossed.length : 0;
    if (crossed) text = `${count(crossed, 'rapid move')} go${crossed === 1 ? 'es' : ''} through material: see the list.`;
    ui.hudMaterial.classList.toggle('error', !!crossed);
    ui.hudMaterial.textContent = text;
  }

  fail(message) {
    if (this.ended) return;
    this.failed = message;
    this.worker?.terminate();
    this.worker = null;
    this.say();
    sayStock();
  }

  end() {
    this.ended = true;
    this.worker?.terminate();
    this.group.removeFromParent();
    dispose(this.group);
    ui.hudMaterial.textContent = '';
    if (model?.whole) model.whole.visible = true;
    redraw();
  }
}

/** Starts, keeps or ends the removal of material for what is shown now. */
function syncCarving() {
  ui.material.disabled = !!lathe();
  const on = ui.material.checked && !lathe() && !!model?.stock?.length;
  const key = on ? [doc, toolList, model.stock, ui.wear.checked] : null;
  if (carver && on && key.every((v, i) => v === carver.key[i] || (i === 2 && JSON.stringify(v) === JSON.stringify(carver.key[2])))) {
    carver.attach();
  } else {
    carver?.end();
    carver = on ? new Carver(key) : null;
  }
  sayStock();
}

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
    markItem(ui.operations, null);
    return;
  }
  const k = Math.floor(cursor);
  const f = cursor - k;
  const { seg, i } = poses[k];
  const s = doc.segments[seg];
  const pts = s.tip;
  const next = i + 1 < pts.length / 3 ? i + 1 : i;
  const r = s.rotary;
  let tip = vec(pts, i).lerp(vec(pts, next), f);
  drawTrace(k, seg, tip);
  carver?.to(cursor);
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

  ui.scrub.value = k;

  const letters = doc.settings?.machine ? [doc.settings.machine.tilt?.letter, doc.settings.machine.rotary?.letter] : ['tilt', 'rotary'];
  markBlock(s.line);
  markTool(s.modal?.tool ?? null);
  markOperation(seg);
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

let origin = {}; // where the program is from: `{ example }` or `{ file }`
let lineEnd = { end: '\n', mixed: false }; // how the lines of its file end
let kept = null; // the program as it was opened or last saved
let version = 0; // counts the changes of the text

/** Puts a program into the editor. */
function setProgram(text, from) {
  origin = from;
  lineEnd = lineEnds(text);
  program.set(text);
  kept = program.text();
  textChanged();
  showPart();
}

/** Whether the program has changes that were not saved. */
const edited = () => kept != null && program.text() !== kept;

function textChanged() {
  version++;
  ui.save.classList.toggle('due', edited());
}

/** Puts the part of the program to show into the field, and says which it is. */
function showPart() {
  ui.gcode.value = program.shown;
  ui.gcode.scrollTop = 0;
  sayPart();
  checkSource();
  marked = undefined; // the band moves with the lines
  shownLines = null;
  paintLines();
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
  if (follow) intoView(line);
}

/** Scrolls a line of the part shown into view, with some lines above it, unless it is there. */
function intoView(line) {
  const g = ui.gcode;
  const style = getComputedStyle(g);
  const lh = parseFloat(style.lineHeight);
  const y = parseFloat(style.paddingTop) + (line - program.from) * lh;
  if (y >= g.scrollTop && y + lh <= g.scrollTop + g.clientHeight) return;
  g.scrollTop = Math.max(0, y - g.clientHeight / 3);
  paintLines();
}

ui.gcode.addEventListener('input', () => {
  program.edit(ui.gcode.value);
  textChanged();
  sayPart();
  checkSource();
  markBlock(wanted, false);
  shownLines = null;
  hit = null;
  here = caretLine();
  sayLine();
  paintLines();
});

// ---------------------------------------------------------------- editor: numbers and colours

// The field is a plain text field: typing, undo and the clipboard are the
// browser's. The line numbers beside it and the coloured text over it are
// drawn for the lines in sight only, so that they cost the same for a program
// of any length.

let shownLines = null; // the lines of the part shown, split when needed
let facts = new Map(); // what the document says of each line (gcode.js)
let hit = null; // the place found: { at, length }, offsets in the whole program

// iPhones and iPads set the text of a field a little to the side: there the
// field shows its own text, without colours.
const paints = !CSS.supports('-webkit-touch-callout', 'none');
ui.editor.classList.toggle('painted', paints);

function paintLines() {
  const g = ui.gcode;
  if (!g.clientHeight) return; // folded
  shownLines ??= program.shown.split('\n');
  const style = getComputedStyle(g);
  const lh = parseFloat(style.lineHeight);
  const top = parseFloat(style.paddingTop);
  const from = Math.min(Math.max(0, Math.floor((g.scrollTop - top) / lh)), shownLines.length - 1);
  const to = Math.min(shownLines.length, from + Math.ceil(g.clientHeight / lh) + 1);
  const y = (k) => top + k * lh - g.scrollTop;

  // As wide as the longest number, whatever is in sight.
  let numbers = `<i>${program.lines}</i>`;
  for (let k = from; k < to; k++) {
    const line = program.from + k;
    const notes = holdsSource ? notesOf(line) : null;
    const mark = notes?.length ? ` data-rank="${esc(notes[0].rank)}" title="${esc(notes.slice(0, 5).map((n) => n.text).join('\n'))}"` : '';
    numbers += `<div data-line="${line}" style="top:${y(k)}px"${mark}>${line + 1}</div>`;
  }
  ui.gutter.innerHTML = numbers;
  if (!paints) return;

  const box = ui.paint;
  Object.assign(box.style, {
    left: `${g.offsetLeft + g.clientLeft}px`, top: `${g.offsetTop + g.clientTop}px`, width: `${g.clientWidth}px`, height: `${g.clientHeight}px`,
  });
  const found = hit && hit.at >= program.before.length ? hit.at - program.before.length : -1;
  let at = found < 0 ? 0 : lineStart(program.shown, from);
  const text = box.firstElementChild;
  text.innerHTML = shownLines.slice(from, to).map((line) => {
    const html = painted(line, found - at, hit?.length ?? 0, found >= at && found <= at + line.length);
    at += line.length + 1;
    return html;
  }).join('\n');
  Object.assign(text.style, { left: `${parseFloat(style.paddingLeft) - g.scrollLeft}px`, top: `${y(from)}px` });
}

/** A line in colours, with the characters `from` to `from + length` marked if `found`. */
function painted(line, from, length, found) {
  let at = 0;
  return pieces(line).map(([kind, text]) => {
    const cuts = found ? [0, from - at, from + length - at, text.length].map((c) => Math.min(Math.max(c, 0), text.length)) : [0, text.length];
    at += text.length;
    return cuts.slice(1).map((end, i) => {
      const part = text.slice(cuts[i], end);
      const names = [kind, found && i === 1 ? 'hit' : ''].filter(Boolean).join(' ');
      return part && (names ? `<span class="${names}">${esc(part)}</span>` : esc(part));
    }).join('');
  }).join('');
}

ui.gcode.addEventListener('scroll', paintLines);
new ResizeObserver(paintLines).observe(ui.gcode);

// ---------------------------------------------------------------- editor: lines and the path

let here = null; // the line of the caret, counted from 0
let move = 0; // which of its moves is shown

/** The line the caret is in. */
const caretLine = () => program.from + lineAt(program.shown, ui.gcode.selectionStart);

/**
 * Says what the document has of the line of the caret, and shows where the
 * tool is when it is done. A line may move the tool several times (a cycle, a
 * subprogram): with `again` the next of its moves.
 */
function lookAt(line, again = false) {
  const moves = (holdsSource && facts.get(line)?.segments) || [];
  move = again && line === here && moves.length ? (move + 1) % moves.length : 0;
  here = line;
  if (moves.length) finish(moves[move]);
  sayLine();
}

function sayLine() {
  if (here == null) {
    ui.lineInfo.textContent = '';
    return;
  }
  const say = [];
  if (docSource == null) say.push(doc ? 'the view shows output that was opened, not this program' : 'not run yet');
  else if (!holdsSource) say.push('the program was changed since the last run: Run (Ctrl+Enter) to see it');
  else {
    const { segments = [], called = 0 } = facts.get(here) ?? {};
    const notes = notesOf(here);
    if (segments.length) {
      const s = doc.segments[segments[move]];
      say.push([
        segments.length > 1 ? `move ${move + 1} of ${segments.length} (click again for the next): ${s.kind}` : s.kind,
        `${fmt(s.length)} long`,
        s.feed != null ? `F${fmt(s.feed, 1)}` : '',
        s.time != null ? `${fmt(s.time, 4)} min` : s.kind === 'Rapid' ? '' : 'time unknown',
      ].filter(Boolean).join(', '));
    } else if (called) say.push(`calls a subprogram, ${count(called, 'move')} in it`);
    else if (doc.summary?.program_end && here > doc.summary.program_end.line && !notes.length) say.push('after the end of the program, not run');
    else say.push('no move drawn');
    say.push(...notes.map((n) => n.text));
  }
  ui.lineInfo.textContent = `Line ${here + 1}: ${say.join('\n')}`;
}

ui.gcode.addEventListener('click', () => {
  if (ui.gcode.selectionStart === ui.gcode.selectionEnd) lookAt(caretLine(), true);
});
ui.gcode.addEventListener('keyup', (e) => {
  if (!/^(Arrow(Up|Down)|Page(Up|Down)|Home|End)$/.test(e.key) || ui.gcode.selectionStart !== ui.gcode.selectionEnd) return;
  const line = caretLine();
  if (line !== here) lookAt(line);
});
ui.gutter.addEventListener('click', (e) => {
  const at = e.target.closest('[data-line]');
  if (at) goToLine(Number(at.dataset.line), true);
});

/** Puts the caret at the beginning of a line, wherever in the program it is. */
function goToLine(line, again = false) {
  if (program.reveal(line)) showPart();
  const at = lineStart(program.shown, line - program.from);
  ui.gcode.focus({ preventScroll: true });
  ui.gcode.setSelectionRange(at, at);
  lookAt(line, again);
  intoView(line);
}

function openGoto() {
  ui.gotoBar.hidden = false;
  ui.goto.max = program.lines;
  ui.goto.value = '';
  ui.goto.focus();
}

ui.gotoOpen.addEventListener('click', openGoto);
ui.gotoClose.addEventListener('click', () => { ui.gotoBar.hidden = true; });
ui.gotoBar.noValidate = true; // said in the status line instead
ui.gotoBar.addEventListener('submit', (e) => {
  e.preventDefault();
  const n = Number(ui.goto.value);
  if (!Number.isInteger(n) || n < 1 || n > program.lines) {
    ui.lineInfo.textContent = `The program has lines 1 to ${program.lines}.`;
    return;
  }
  goToLine(n - 1);
});

// ---------------------------------------------------------------- editor: find and replace

let search = { of: null, at: [] }; // the places found, and what they were searched with

/** Where the text in the find field is in the whole program. */
function places() {
  const of = JSON.stringify([version, ui.find.value, ui.findWord.checked]);
  if (search.of !== of) search = { of, at: findAll(program.text(), ui.find.value, ui.findWord.checked) };
  return search.at;
}

function sayFound(before = '') {
  const at = places();
  const n = hit ? at.indexOf(hit.at) : -1;
  ui.findCount.textContent = before + (!ui.find.value ? '' : !at.length ? 'not found' : n < 0 ? `${at.length} found` : `${n + 1} of ${at.length}`);
  ui.replaceOne.disabled = ui.replaceAll.disabled = ui.findBack.disabled = ui.findOn.disabled = !at.length;
}

/** Shows the place found next to `from`, on (1) or back (-1), round the ends of the program. */
function showPlace(way, from) {
  const at = places();
  if (!at.length) {
    hit = null;
  } else {
    const next = way > 0 ? at.find((a) => a >= from) ?? at[0] : at.findLast((a) => a < from) ?? at[at.length - 1];
    hit = { at: next, length: ui.find.value.length };
    const line = lineAt(program.text(), next);
    if (program.reveal(line)) showPart();
    const start = next - program.before.length;
    ui.gcode.setSelectionRange(start, start + hit.length);
    intoView(line);
  }
  paintLines();
  const mark = ui.paint.querySelector('.hit');
  if (mark) {
    // Sideways too, in a long line.
    const [m, b] = [mark.getBoundingClientRect(), ui.paint.getBoundingClientRect()];
    if (m.left < b.left || m.right > b.right) {
      ui.gcode.scrollLeft += m.left - b.left - b.width / 3;
      paintLines();
    }
  }
  sayFound();
}

const caret = () => program.before.length + ui.gcode.selectionStart;
const findOn = () => showPlace(1, hit ? hit.at + 1 : caret());
const findBack = () => showPlace(-1, hit ? hit.at : caret());

function openFind() {
  ui.findBar.hidden = false;
  const g = ui.gcode;
  const picked = document.activeElement === g ? g.value.slice(g.selectionStart, g.selectionEnd) : '';
  if (picked && !picked.includes('\n')) ui.find.value = picked;
  ui.find.focus();
  ui.find.select();
  sayFound();
}

function closeFind() {
  ui.findBar.hidden = true;
  hit = null;
  paintLines();
  ui.gcode.focus({ preventScroll: true });
}

ui.findOpen.addEventListener('click', () => (ui.findBar.hidden ? openFind() : closeFind()));
ui.findClose.addEventListener('click', closeFind);
ui.findOn.addEventListener('click', findOn);
ui.findBack.addEventListener('click', findBack);
for (const el of [ui.find, ui.findWord]) el.addEventListener('input', () => showPlace(1, hit ? hit.at : caret()));
ui.find.addEventListener('keydown', (e) => {
  if (e.key !== 'Enter' || e.ctrlKey || e.metaKey) return;
  e.preventDefault();
  if (e.shiftKey) findBack();
  else findOn();
});

ui.replaceOne.addEventListener('click', () => {
  if (!hit || !places().includes(hit.at)) {
    findOn(); // show it first
    return;
  }
  const { at, length } = hit;
  const by = ui.replace.value;
  if (program.reveal(lineAt(program.text(), at))) showPart(); // it was moved out of sight
  const start = at - program.before.length;
  // As if typed, so that Ctrl+Z in the field takes it back.
  ui.gcode.focus({ preventScroll: true });
  ui.gcode.setSelectionRange(start, start + length);
  document.execCommand(by ? 'insertText' : 'delete', false, by);
  ui.replaceOne.focus({ preventScroll: true });
  showPlace(1, at + by.length);
});

ui.replaceAll.addEventListener('click', () => {
  const at = places();
  if (!at.length) return;
  const { scrollTop, scrollLeft } = ui.gcode;
  aside = { ...programNow(), what: `Undo ${count(at.length, 'replacement')}`, textOnly: true };
  program.change(replaceAt(program.text(), at, ui.find.value.length, ui.replace.value));
  hit = null;
  textChanged();
  showPart();
  Object.assign(ui.gcode, { scrollTop, scrollLeft });
  markBlock(wanted, false);
  sayLine();
  sayAside();
  sayFound(`${at.length} replaced; now `);
});

// ---------------------------------------------------------------- editor: keeping changes

// The program put aside: before everything was replaced, or with changes that
// were not saved when another was opened. One button swaps it with the one in
// the editor, so nothing is lost by pressing it either.
let aside = null;

/** The program in the editor with all that belongs to it. */
const programNow = () => ({
  text: program.text(), kept, origin, lineEnd, name: ui.gcodeName.textContent, settings: ui.settings.value, settingsName: ui.settingsName.textContent, tools: toolList,
});

const programName = (from) => from.file ?? (from.example ? `${from.example}.nc` : 'program.nc');

function sayAside() {
  ui.undo.hidden = !aside;
  if (!aside) return;
  ui.undo.textContent = aside.what;
  ui.undo.title = aside.textOnly ? 'The program as it was; again to come back' : 'The program with the changes that were not saved, and its settings; again to come back';
}

/** Before another program is opened: puts one with unsaved changes aside. */
function putAside() {
  aside = edited() ? { ...programNow(), what: `Back to ${programName(origin)}, edited` } : null;
  sayAside();
}

ui.undo.addEventListener('click', async () => {
  const back = aside;
  const { textOnly } = back;
  aside = { ...programNow(), textOnly, what: textOnly ? 'Redo the replacement' : `Back to ${programName(origin)}` };
  if (textOnly && back.what.startsWith('Redo')) aside.what = 'Undo the replacement';
  ({ kept, origin, lineEnd } = back);
  if (textOnly) program.change(back.text);
  else program.set(back.text);
  hit = null;
  textChanged();
  if (!textOnly) {
    ui.gcodeName.textContent = back.name;
    ui.settings.value = back.settings;
    ui.settingsName.textContent = back.settingsName;
    if (origin.file) nameProgram(origin.file);
    else {
      ui.program.querySelector('option[data-file]')?.remove();
      ui.program.value = origin.example;
    }
    syncMachine();
  }
  showPart();
  markBlock(wanted, false);
  here = null;
  sayLine();
  sayAside();
  if (!ui.findBar.hidden) sayFound();
  if (!textOnly) {
    await perform('Starting', async (t) => {
      t.tools = back.tools;
      await calculate(t);
    });
  }
});

function saveProgram() {
  const text = program.text();
  const names = { '\n': 'LF', '\r\n': 'CR LF', '\r': 'CR' };
  const url = URL.createObjectURL(new Blob([text.replaceAll('\n', lineEnd.end)], { type: 'text/plain;charset=utf-8' }));
  const a = document.createElement('a');
  [a.href, a.download] = [url, programName(origin)];
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
  kept = text;
  textChanged();
  setStatus(`${a.download} given to the browser to save: ${count(program.lines, 'line')}, ends of lines ${names[lineEnd.end]}${lineEnd.mixed ? ' (the file opened had mixed ones)' : ''}.`);
}

ui.save.addEventListener('click', saveProgram);
window.addEventListener('beforeunload', (e) => {
  if (edited()) e.preventDefault(); // the browser asks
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
let choices = 0; // how often the colours or the stock were chosen by hand
ui.color.addEventListener('change', () => {
  choices++;
  // A task running draws its document as chosen now.
  if (!task && doc) redrawPicture();
});
ui.trace.addEventListener('change', update);
ui.rapids.addEventListener('change', () => {
  showParts();
  update();
});
for (const el of [ui.material, ui.wear]) {
  el.addEventListener('change', () => {
    syncCarving();
    update();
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
  if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey) {
    // In the settings the browser's own.
    const work = { s: saveProgram, ...(e.target !== ui.settings && { f: openFind, g: openGoto }) }[e.key.toLowerCase()];
    if (work) {
      e.preventDefault();
      $('gcode-panel').open = true;
      work();
      return;
    }
  }
  if (e.key === 'F3' && !ui.findBar.hidden) {
    e.preventDefault();
    if (e.shiftKey) findBack();
    else findOn();
    return;
  }
  if (e.key === 'Escape') {
    if (ui.findBar.contains(e.target)) closeFind();
    else if (ui.gotoBar.contains(e.target)) ui.gotoBar.hidden = true;
  }
  if (e.target.tagName === 'TEXTAREA' || /^(text|number)$/.test(e.target.type)) {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      run();
    }
    return;
  }
  if ((e.key === 'ArrowLeft' || e.key === 'ArrowRight') && !e.ctrlKey && !e.metaKey && !e.altKey && !['INPUT', 'SELECT'].includes(e.target.tagName)) {
    e.preventDefault();
    step(e.key === 'ArrowLeft' ? -1 : 1);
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
    this.stock = undefined; // the same for the stock: null for a guess
    this.wear = undefined; // and whether G41 and G42 are for wear only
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
    if (t.stock !== undefined) stock = t.stock;
    if (t.tools !== undefined) setToolList(t.tools);
    if (t.choices !== choices && doc) await redrawPicture();
    else ui.color.value = drawn.color;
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
    putPicture(await pictureOf(t, doc, {}));
    if (t.stock !== undefined) stock = t.stock;
    refitCamera();
    renderStock();
    syncCarving();
    update();
  });
}

/**
 * The picture of `d` with the colours and the stock chosen on the page, or
 * those the task brings (`look`, `t.stock`) unless the user has chosen since
 * it began.
 */
async function pictureOf(t, d, look) {
  for (;;) {
    const by = choices;
    const wanted = { color: ui.color.value, ...(by === t.choices ? look : {}), stock: t.stock !== undefined ? t.stock : stock };
    const passes = 3 + !COLORS[wanted.color] + (d.settings?.machine?.type === 'TableTable');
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
  await pageTurn();
  const told = source == null ? new Map() : linesOf(document);
  await pageTurn();
  const parts = operations(document.segments);
  await pageTurn();
  t.goOn();
  // Everything is ready: from here to the end in one go.
  if (t.tools !== undefined) toolList = t.tools;
  if (t.stock !== undefined) stock = t.stock;
  if (t.wear !== undefined) ui.wear.checked = t.wear;
  doc = document;
  docSource = source;
  [facts, ops] = [told, parts];
  checkSource();
  marked = undefined; // draw the band again: the text may have changed
  namesStill = names;
  setPlaying(false);
  putPicture(picture);
  cursor = Math.max(0, poses.length - 1); // start with the whole path drawn
  fitCamera();
  renderPanels();
  renderTools();
  renderOperations();
  renderStock();
  syncCarving();
  update();
  here = null; // its line may be another now
  sayLine();
  paintLines();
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
  // An example may have settings of its own (a lathe does), says what stock
  // it is cut from and asks for the colours that show it best.
  const { color, stock: from, ...data } = ui.program.selectedOptions[0]?.dataset ?? {};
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
    putAside();
    setProgram(gcode, { example: name });
    ui.settings.value = settings;
    ui.program.querySelector('option[data-file]')?.remove();
    ui.gcodeName.textContent = ui.settingsName.textContent = '';
    t.tools = tools;
    t.stock = from ? JSON.parse(from) : null;
    t.wear = 'wear' in data;
    byHand = false;
    const look = { color: color ?? 'kind' };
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
      t.stock = null;
      t.wear = false;
      await reading(file, () => show(t, output, `${file.name}${/\.ndjson$/i.test(file.name) ? ' (NDJSON)' : ''}`));
      nameProgram(file.name);
      return;
    }
    if (programs.length) {
      putAside();
      t.stock = null; // another part
      t.wear = false;
    }
    if (settings.length) {
      ui.settings.value = settings[0].text;
      ui.settingsName.textContent = settings[0].file.name;
      syncMachine();
    }
    if (programs.length) {
      const [{ file, text }] = read.filter((r) => programs.includes(r.file));
      setProgram(text, { file: file.name });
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
  // The path drawn: lines of each kind, strong and faint.
  trace: () => Object.fromEntries(['feed', 'rapid'].map((n) => [n, ['solid', 'faint'].map((l) => paths[n][l].geometry.drawRange.count / 2)])),
  // The removal of material: how far it is, what it does not cut, its surface.
  material: () => carver && {
    there: carver.there, done: carver.done, total: carver.total, cell: carver.cell, left: carver.left, failed: carver.failed,
    looked: carver.looked, crossed: carver.crossed, thin: carver.thin,
    triangles: [...carver.meshes.values()].reduce((n, m) => n + m.geometry.index.count / 3, 0),
  },
  // The task running (what, done, total), or null.
  task: () => (task ? { what: task.what, done: task.done, total: task.total } : null),
  cursor: () => cursor,
  // What the last picture cost, and what the graphics card holds.
  cost: () => ({ frames: renderer.info.render.frame, calls: renderer.info.render.calls, triangles: renderer.info.render.triangles, ...renderer.info.memory }),
  // Where a point of the scene is on the screen, in -1..1 (x right, y up).
  project: (p) => new THREE.Vector3(...p).project(camera).toArray(),
};
