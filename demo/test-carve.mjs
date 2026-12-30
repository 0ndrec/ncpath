// Checks the stock and its removal (carve.js), and which part of the path is
// drawn (trace.js):
//   node --test demo/test-carve.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { Carving, boundsOf, cutsOf, distanceTo, guessStock, outlineOf, placesApart, turnedDistance, wrongStock } from './carve.js';
import { lowerBound, traced } from './trace.js';
import { parseToolList, toolShape } from './tools.js';

const near = (a, b, tolerance, what) => assert.ok(Math.abs(a - b) <= tolerance, `${what ?? 'value'}: ${a}, expected ${b} +- ${tolerance}`);
const BOX = [{ type: 'box', min: [0, 0, -10], max: [40, 30, 0] }];
const FLAT = [[0, 0], [5, 0], [5, 30], [0, 30]]; // an end mill D10
/** A feed move along `points`, `[x, y, z]` or with a tool axis `[x, y, z, i, j, k]`. */
const move = (points, { kind = 'Linear', tool = 1, comp = 'Off' } = {}) => ({
  kind, tip: points.flatMap((p) => p.slice(0, 3)), axis: points.flatMap((p) => (p.length > 3 ? p.slice(3) : [0, 0, 1])), modal: { tool, cutter_comp: comp },
});
const carve = async (bodies, segments, outline = FLAT, nodes = 3e5) => new Carving(bodies, await cutsOf(segments, () => outline), nodes);
/** The material on the line through `(x, y)` along Z, at the nodes nearest to it. */
const column = (c, x, y) => {
  const [i, j] = [x, y].map((v, k) => Math.round((v - c.origin[k]) / c.h));
  let n = 0;
  for (let k = 0; k < c.n[2]; k++) if (c.grid[i + c.n[0] * (j + c.n[1] * k)] < 0) n++;
  return n * c.h;
};

test('the distance to a body of revolution and to the stock', () => {
  const rod = [[0, 0], [5, 0], [5, 10], [0, 10]];
  near(turnedDistance(rod, 0, 5), -5, 1e-12);
  near(turnedDistance(rod, 4, 5), -1, 1e-12);
  near(turnedDistance(rod, 0, 9), -1, 1e-12, 'the axis is no edge');
  near(turnedDistance(rod, 8, 14), 5, 1e-12);
  near(distanceTo(BOX)(20, 15, -2), -2, 1e-12);
  near(distanceTo(BOX)(43, 34, -5), 5, 1e-12);
  // Along X, about a line off the origin: `centre` is Y Z.
  const bar = [{ type: 'round', axis: 0, centre: [10, 20], diameter: 8, from: 0, to: 50 }];
  near(distanceTo(bar)(25, 10, 23), -1, 1e-12);
  // Along Y, `centre` is Z X.
  const across = [{ type: 'round', axis: 1, centre: [1, 2], diameter: 8, from: 0, to: 50 }];
  near(distanceTo(across)(2, 25, 4), -1, 1e-12);
  assert.deepEqual(boundsOf(across), { min: [-2, 0, -3], max: [6, 50, 5] });
  assert.deepEqual(boundsOf([...BOX, ...bar]), { min: [0, 0, -10], max: [50, 30, 24] });
  for (const p of outlineOf(bar[0])) near(distanceTo(bar)(...p), 0, 1e-9);
});

test('a slot takes its volume, and nothing else', async () => {
  const c = await carve(BOX, [move([[-10, 15, -4], [50, 15, -4]])]);
  const whole = c.volume();
  near(whole, 12000, 400, 'the stock'); // by the nodes inside: to about half a cell at each face
  assert.ok(c.go(Infinity));
  near(whole - c.volume(), 40 * 10 * 4, 160, 'the slot');
  near(column(c, 20, 15), 6, c.h, 'under the slot');
  near(column(c, 20, 25), 10, c.h, 'beside it');
});

test('a blunt cutter is put down less often than a pointed one, and no ridge shows', async () => {
  const cone = [[0, 0], [5, 5], [5, 30], [0, 30]];
  const ball = [[0, 0], ...Array.from({ length: 12 }, (_, k) => [5 * Math.sin(((k + 1) * Math.PI) / 24), 5 - 5 * Math.cos(((k + 1) * Math.PI) / 24)]), [5, 30], [0, 30]];
  assert.ok(placesApart(FLAT, 5, 0, 0.5) >= 1);
  assert.equal(placesApart(cone, 5, 0, 0.5), 0.25);
  for (const outline of [FLAT, ball, cone]) {
    const segments = [move([[-10, 15, -4], [50, 15, -4]]), move([[20, -10, -3], [20, 40, -5]])];
    const c = await carve(BOX, segments, outline);
    c.go(Infinity);
    const closer = await carve(BOX, segments, outline);
    for (const t of closer.tables) t.apart /= 8;
    closer.total = closer.steps.reduce((n, _, k) => n + (closer.steps[k] = closer.places(k)), 0);
    closer.go(Infinity);
    // In steps of 2/127 of a cell.
    let most = 0;
    c.grid.forEach((v, i) => { most = Math.max(most, closer.grid[i] - v); });
    assert.ok((most * 2) / 127 < 0.3, `${(most * 2) / 127} of a cell`);
  }
});

test('a tilted tool cuts along its own axis', async () => {
  // Along X from the side, with the axis along Y: a slot in the side face.
  const c = await carve(BOX, [move([[-10, 26, -5, 0, 1, 0], [50, 26, -5, 0, 1, 0]])], [[0, 0], [2, 0], [2, 30], [0, 30]]);
  const whole = c.volume();
  c.go(Infinity);
  near(whole - c.volume(), 40 * 4 * 4, 60);
  near(column(c, 20, 28), 6, 1.5 * c.h, 'through the slot');
  near(column(c, 20, 20), 10, c.h, 'behind it');
});

test('a turn of the tool about its tip sweeps the angle between', async () => {
  const s = Math.SQRT1_2;
  const c = await carve(BOX, [move([[20, 15, -9, 0, 0, 1], [20, 15, -9, s, 0, s]])], [[0, 0], [1, 0], [1, 30], [0, 30]]);
  c.go(Infinity);
  // At 5 above the tip the tool was between x 20 and 25.
  for (const x of [21, 22.5, 24]) near(distanceTo(BOX)(x, 15, -4), -4, 1e-9);
  const at = (x, z) => c.grid[Math.round((x - c.origin[0]) / c.h) + c.n[0] * (Math.round((15 - c.origin[1]) / c.h) + c.n[1] * Math.round((z - c.origin[2]) / c.h))];
  for (const x of [20.5, 22, 24]) assert.ok(at(x, -4) > 0, `x ${x} is cut`);
  assert.ok(at(17, -4) < 0 && at(29, -4) < 0);
});

test('rapids, tools without a size and G41 cut nothing, and it is said', async () => {
  const slot = [[-10, 15, -4], [50, 15, -4]];
  const path = await cutsOf(
    [move(slot, { kind: 'Rapid' }), move(slot, { tool: 7 }), move(slot, { tool: null }), move(slot, { comp: 'Left' }), move(slot, { comp: 'Right' })],
    (n) => (n === 1 ? FLAT : null),
  );
  assert.deepEqual(path.left, { tools: [7, null], compensated: 2 });
  const c = new Carving(BOX, path, 3e5);
  const whole = c.volume();
  c.go(Infinity);
  assert.equal(c.volume(), whole);
  assert.equal(c.total, 0);
  // With wear compensation the path is the centre's.
  const worn = await cutsOf([move(slot, { comp: 'Left' })], () => FLAT, { wear: true });
  assert.equal(worn.left.compensated, 1);
  const w = new Carving(BOX, worn, 3e5);
  w.go(Infinity);
  near(whole - w.volume(), 40 * 10 * 4, 160);
});

test('the result does not depend on the way: in pieces, back and forth', async () => {
  const segments = [];
  for (let y = 0; y <= 30; y += 5) segments.push(move([[-10, y, -1 - y / 5], [20, y, -2 - y / 5], [50, y, -1 - y / 5]]), move([[50, y, 9], [-10, y, 9]], { kind: 'Rapid' }));
  const at = async (...way) => {
    const c = await carve(BOX, segments);
    for (const pose of way) while (!c.go(pose, 0));
    return c;
  };
  const end = 34;
  const straight = await at(end);
  assert.ok(straight.kept.length > 5, 'states are kept on the way');
  assert.deepEqual((await at(3.3, 7.9, 8, 20.5, end)).grid, straight.grid);
  assert.deepEqual((await at(end, 0, end)).grid, straight.grid);
  const middle = await at(11.4);
  assert.deepEqual((await at(end, 11.4)).grid, middle.grid);
  assert.deepEqual((await at(11.6, 11.4)).grid, middle.grid);
  assert.equal((await at(end, 11.4)).done, middle.done);
  assert.deepEqual((await at(end, 0)).grid, (await at(0)).grid);
});

test('a rapid move through material is named, where it comes to it', async () => {
  const at = (z) => [[-20, 15, z], [60, 15, z]];
  const rapid = (points, o) => move(points, { kind: 'Rapid', ...o });
  const crossed = async (segments, outline, nodes) => {
    const c = await carve(BOX, segments, outline, nodes);
    const whole = c.volume();
    c.go(Infinity);
    return { c, whole, crossed: c.crossed };
  };
  // Through the whole block at Z-4: the edge of the D10 cutter is at X0 when its axis is at X-5.
  const through = await crossed([rapid(at(-4))]);
  assert.equal(through.crossed.length, 1, 'once for the block');
  near(through.crossed[0] * 80 - 20, -5, 3 * through.c.h, 'the place');
  assert.equal(through.c.volume(), through.whole, 'it cuts nothing');
  // Of several steps, and once for each block.
  assert.deepEqual((await crossed([rapid([[-20, 15, 5], [20, 15, 5], [20, 15, -5], [60, 15, -5]]), rapid(at(-4))])).crossed.map(Math.floor), [1, 4]);

  // Not above it, on it, beside it, or where a cut was made before: also up out of a hole, and at a tilt.
  const s = Math.SQRT1_2;
  const hole = [[20, 15, 5, s, 0, s], [14, 15, -1, s, 0, s]];
  for (const free of [
    [rapid(at(2))], [rapid(at(0))], [rapid([[-20, -5, -4], [60, -5, -4]])],
    [move(at(-4)), rapid(at(-4)), rapid(at(-3))],
    [move([[20, 15, 5], [20, 15, -9]]), rapid([[20, 15, -9], [20, 15, 50]]), rapid([[20, 15, 50], [20, 15, -8.9]])],
    [move(hole), rapid([...hole].reverse())],
  ]) assert.deepEqual((await crossed(free)).crossed, []);
  // But before the cut, and deeper than it.
  assert.deepEqual((await crossed([rapid(at(-4)), move(at(-4))])).crossed.map(Math.floor), [0]);
  assert.deepEqual((await crossed([move(at(-4)), rapid(at(-7))])).crossed.map(Math.floor), [2]);
  // From the side, at a tilt.
  assert.equal((await crossed([rapid([[20, 60, -5, 0, 1, 0], [20, 20, -5, 0, 1, 0]])])).crossed.length, 1);

  // What the grid cannot tell is not named: less than a cell deep, or a tool that slips between its nodes.
  const { h } = through.c;
  assert.deepEqual((await crossed([rapid(at(-0.9 * h))])).crossed, []);
  assert.equal((await crossed([rapid(at(-2.1 * h))])).crossed.length, 1);
  const wire = (d) => [[0, 0], [d / 2, 0], [d / 2, 30], [0, 30]];
  assert.deepEqual((await crossed([rapid(at(-4))], wire(1.4 * h))).c.thin, [0], 'and that is said');
  assert.equal((await crossed([rapid(at(-4))], wire(1.6 * h))).crossed.length, 1);

  // Where the tool or its place is not known there is nothing to look at.
  const path = await cutsOf([rapid(at(-4), { tool: 7 }), rapid(at(-4), { comp: 'Left' }), rapid(at(-4), { tool: 2 })], (n) => (n === 7 ? null : FLAT));
  assert.deepEqual([...path.rapid], [-1, -1, -1, -1, 1, -1]);
  assert.deepEqual([path.numbers, path.left, path.unlooked], [[1, 2], { tools: [], compensated: 0 }, { tools: [7], compensated: 1 }]);
});

test('the rapid moves named do not depend on the way there', async () => {
  const segments = [];
  for (let y = 0; y <= 30; y += 5) segments.push(move([[-10, y, -4], [50, y, -4]]), move([[50, y, -4], [-10, y + 5, -4]], { kind: 'Rapid' }));
  const straight = await carve(BOX, segments);
  straight.go(Infinity);
  assert.equal(straight.crossed.length, 5); // back across what is left, until the cutter has been near enough
  for (const way of [[0], [3.3, 7.9, 8, 20.5], [27, 0], [9.5, 2, 9.4, 15, 4]]) {
    const c = await carve(BOX, segments);
    for (const pose of [...way, 27]) while (!c.go(pose, 0));
    assert.deepEqual(c.crossed, straight.crossed);
    assert.equal(c.looked, 27);
  }
});

test('the surface is closed, its normals point outwards, and cuts are told from the stock', async () => {
  const c = await carve(BOX, [move([[-10, 15, -4], [20, 15, -4]])]);
  const all = new Map(c.meshes().map((m) => [m.id, m]));
  assert.equal(all.size, c.dirty.length);
  assert.deepEqual(c.meshes(), [], 'nothing changed since');
  c.go(Infinity);
  const changed = c.meshes();
  assert.ok(changed.length > 0 && changed.length < c.dirty.length, 'only what the slot goes through');
  for (const m of changed) all.set(m.id, m);

  // Every edge of a face is that of another, the other way round.
  const edges = new Map();
  let volume = 0;
  let floor = 0;
  for (const { position, normal, cut, index } of all.values()) {
    const p = (i) => [0, 1, 2].map((k) => position[i * 3 + k]);
    const name = (i) => p(i).map((v) => Math.round(v * 1e3)).join(' ');
    for (let t = 0; t < index.length; t += 3) {
      const [a, b, d] = [index[t], index[t + 1], index[t + 2]];
      for (const [q, r] of [[a, b], [b, d], [d, a]]) {
        const [one, other] = [`${name(q)}/${name(r)}`, `${name(r)}/${name(q)}`];
        if (edges.get(other)) edges.set(other, edges.get(other) - 1);
        else edges.set(one, (edges.get(one) ?? 0) + 1);
      }
      const [u, v, w] = [p(a), p(b), p(d)];
      volume += (u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0]) + u[2] * (v[0] * w[1] - v[1] * w[0])) / 6;
    }
    for (let i = 0; i < cut.length; i++) {
      const [x, y, z] = p(i);
      if (x > 3 && x < 15 && Math.abs(y - 15) < 3 && z > -6) {
        near(z, -4, 0.1 * c.h, 'the floor of the slot');
        assert.ok(cut[i] === 1 && normal[i * 3 + 2] > 0.99);
        floor++;
      }
      if (z < -9.9 && x > 2 && x < 38 && y > 2 && y < 28) assert.ok(cut[i] === 0 && normal[i * 3 + 2] < -0.99);
    }
  }
  assert.ok(floor > 20);
  assert.deepEqual([...edges.values()].filter((n) => n !== 0), []);
  near(volume, c.volume(), 0.03 * volume, 'the volume inside the surface');
});

test('a stock is guessed from the feed moves across the tool', () => {
  const rapid = move([[-500, 0, 80], [0, 0, 80]], { kind: 'Rapid' });
  const plunge = move([[0, 0, 20], [0, 0, -5]]);
  const around = move([[0, 0, -5], [100, 0, -5], [100, 60, -5], [0, 60, -5]]);
  assert.deepEqual(guessStock([rapid, plunge, around]), [{ type: 'box', min: [0, 0, -5], max: [100, 60, 0] }]);
  assert.equal(guessStock([rapid]), null);
  // A row of holes has no width: it gets some.
  const [row] = guessStock([move([[0, 0, 2], [0, 0, -20]]), move([[100, 0, 2], [100, 0, -20]])]);
  assert.ok(row.max[1] - row.min[1] >= 4.9);
  assert.equal(wrongStock([row]), null);
  const circle = move(Array.from({ length: 49 }, (_, k) => [10 + 20 * Math.cos((k * Math.PI) / 24), 20 * Math.sin((k * Math.PI) / 24), -3]));
  const [disc] = guessStock([circle]);
  assert.equal(disc.type, 'round');
  near(disc.diameter, 40, 1e-9);
  near(disc.centre[0], 10, 1e-9);
  const [bar] = guessStock([move([[0, 0, 10], [50, 0, 10]]), move([[0, -10, 0], [50, -10, 0]])], { axis: 0, centre: [0, 0] });
  assert.deepEqual(bar, { type: 'round', axis: 0, centre: [0, 0], diameter: 20, from: 0, to: 50 });
});

test('a wrong stock is named', () => {
  assert.equal(wrongStock(BOX), null);
  assert.match(wrongStock([]), /no body/);
  assert.match(wrongStock([{ type: 'box', min: [0, 0, 0], max: [1, 0, 1] }]), /^Y must go/);
  assert.match(wrongStock([...BOX, { type: 'box', min: [0, 0, null], max: [1, 1, 1] }]), /^body 2: a number/);
  const round = { type: 'round', axis: 0, centre: [0, 0], diameter: 5, from: 0, to: 9 };
  assert.equal(wrongStock([round]), null);
  assert.match(wrongStock([{ ...round, diameter: 0 }]), /diameter/);
  assert.match(wrongStock([{ ...round, from: 9 }]), /^X must go/);
  assert.match(wrongStock([{ type: 'turned', axis: 2, centre: [0, 0], profile: [[0, 0], [1, 1]] }]), /three points/);
  assert.match(wrongStock([{ type: 'ball' }]), /not a box/);
});

test('which part of the path is drawn', () => {
  const at = { count: 100, trail: 30, operation: [20, 60] };
  assert.deepEqual(traced('all', 40, at), { solid: [0, 40], faint: [0, 99], live: 'from' });
  assert.deepEqual(traced('behind', 40, at), { solid: [0, 40], faint: null, live: 'from' });
  assert.deepEqual(traced('trail', 40, at), { solid: [30, 40], faint: null, live: 'from' });
  assert.deepEqual(traced('ahead', 40, at), { solid: [41, 99], faint: null, live: 'to' });
  assert.equal(traced('ahead', 99, at).solid, null);
  assert.deepEqual(traced('operation', 40, at), { solid: [20, 40], faint: [20, 60], live: 'from' });
  assert.deepEqual(traced('none', 40, at), { solid: null, faint: null, live: null });
  assert.deepEqual([0, 1, 2, 3, 9].map((v) => lowerBound([1, 3, 3, 5], v)), [0, 0, 1, 1, 4]);
});

// The stocks of the examples are in the page (index.html), beside their names.
const page = readFileSync(new URL('./index.html', import.meta.url), 'utf8');
const list = parseToolList(readFileSync(new URL('./tools.csv', import.meta.url), 'utf8'));
const examples = [...page.matchAll(/<option value="(\w+)"[^>]*data-stock='([^']+)'/g)];
test('the milling examples come with a stock', () => assert.equal(examples.length, 5));
for (const [, name, json] of examples) {
  test(`${name}: every tool cuts its stock`, async () => {
    const bodies = JSON.parse(json);
    assert.equal(wrongStock(bodies), null);
    const { segments } = JSON.parse(readFileSync(new URL(`./data/${name}.json`, import.meta.url), 'utf8'));
    const path = await cutsOf(segments, (n) => (list.tools.has(n) ? toolShape(list.tools.get(n)).cutter : null));
    assert.deepEqual(path.left.tools, []);
    const c = new Carving(bodies, path, 4e5);
    let before = c.volume();
    // What each run of blocks with one tool takes away.
    let from = 0;
    while (from < path.by.length) {
      if (path.by[from] < 0) { from++; continue; }
      let to = from;
      while (to < path.by.length && (path.by[to] < 0 || path.by[to] === path.by[from])) to++;
      c.go(to);
      const after = c.volume();
      assert.ok(after < before, `tool ${path.by[from]} from pose ${from} cuts something`);
      [before, from] = [after, to];
    }
    c.go(Infinity);
    assert.deepEqual(c.crossed, [], 'no rapid move goes through material');
    assert.ok(before > 0.2 * new Carving(bodies, path, 4e5).volume(), 'a part is left');
  });
}
