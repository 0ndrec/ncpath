// Checks demo/tools.js: reading tool lists and the shape of a tool.
// node --test demo/test-tools.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { decodeToolList, parseCsv, parseToolList, toolLabel, toolShape } from './tools.js';

const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-4, `${a} is not ${b}`);
const only = (text) => {
  const { tools, warnings } = parseToolList(text);
  assert.equal(tools.size, 1);
  return { t: [...tools.values()][0], warnings };
};

test('the list of the examples: every tool, and holders from their outlines', () => {
  const { tools, warnings } = parseToolList(readFileSync(new URL('tools.csv', import.meta.url), 'utf8'));
  assert.deepEqual([...tools.keys()], [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
  assert.deepEqual(warnings, []);
  assert.equal(toolLabel(tools.get(1)), 'FACE MILL 50 (ø50 R0.8)');
  assert.equal(toolLabel(tools.get(5)), 'BALL 6 (ø6 R3)');
  const { holder, stickout, assumed } = toolShape(tools.get(4));
  assert.equal(stickout, 30);
  assert.deepEqual(assumed, []);
  // The arc ends where the next line starts, and x counts from the holder's face.
  near(holder[0][1], 30);
  near(Math.max(...holder.map(([r]) => r)), 21);
  near(Math.max(...holder.map(([, z]) => z)), 64);
  for (const t of tools.values()) assert.deepEqual(toolShape(t).assumed, []);
});

test('columns are found by name, in any order, with other names and separators', () => {
  const fusion = only('Tool Index (tool_index),Flute Length (tool_fluteLength),Diameter (tool_diameter),Unit (tool_unit),Number (tool_number),Type (tool_type),Body Length (tool_bodyLength)\n1,0.75,0.5,inches,12,flat end mill,1.5\n');
  assert.equal(fusion.t.number, 12);
  near(fusion.t.diameter, 12.7);
  near(fusion.t.cutting, 19.05);
  near(fusion.t.stickout, 38.1);
  const excel = only('My tools;;\n;;\nDiameter [mm];Tool No.;Corner Radius\n6,5;T07;0,5\n');
  assert.deepEqual([excel.t.number, excel.t.diameter, excel.t.corner], [7, 6.5, 0.5]);
  assert.deepEqual(excel.warnings, []);
  assert.equal(only('T\tDIA\n3\t10mm\n').t.diameter, 10);
});

test('what cannot be read is said, not guessed', () => {
  const { tools, warnings } = parseToolList('Tool,Diameter\n1,6\nx,8\n2,abc\n3,0\n1,6\n1,7\n');
  assert.deepEqual([...tools.keys()], [1]);
  assert.equal(tools.get(1).diameter, 6);
  assert.equal(warnings.length, 5); // x, abc, 0, T1 with another diameter, no unit
  assert.throws(() => parseToolList('G0 X0 Y0\nG1 X10.\n'), /no tool table/);
  assert.throws(() => parseToolList('Name,Colour\na,b\n'), /first row: Name, Colour/);
  assert.throws(() => parseToolList('Tool,Diameter\n'), /no tool in the table/);
  assert.throws(() => parseToolList('Tool,Diameter\n"1,6\n'), /not closed/);
  assert.throws(() => parseToolList(''), /no tool table/);
});

test('an outline that does not hold together leaves the holder plain', () => {
  const list = (c) => `Tool,Diameter,Units,Length\n1,6,mm,20\nHolders\nTool,Name\n1,"H"\n"L: x = 0, y = 5"\n"${c}"\n`;
  const { t, warnings } = only(list('C: x = 9, y = 9, Radius = 1, Sa = 0, Sweep = 1'));
  assert.equal(t.outline, undefined);
  assert.match(warnings[0], /line 5: the holder outline of T1/);
  assert.ok(only(list('L: x = 10, y = 5')).t.outline);
});

test('quotes: separators, doubled quotes, inch marks and line breaks in a field', () => {
  assert.deepEqual(parseCsv('"a,b","c ""d""",1/2" MILL\r\n"x\ny",2\nz', ',').map((r) => [r.line, ...r.cells]),
    [[1, 'a,b', 'c "d"', '1/2" MILL'], [2, 'x\ny', '2'], [4, 'z']]);
});

test('tips: flat, ball, corner radius, drill point, chamfer', () => {
  const tip = (cells) => toolShape(only(`Tool,Units,Diameter,Length,CuttingLength,ToolType,Radius,Angle,ChamferLength,TipDiameter\n1,mm,${cells}\n`).t).cutter;
  assert.deepEqual(tip('10,40,20,END MILL,0,0,0,0'), [[0, 0], [5, 0], [5, 20], [0, 20]]);
  const ball = tip('10,40,20,BALL NOSE MILL,5,0,0,0');
  for (const [r, z] of ball.slice(0, -2)) near(Math.hypot(r, z - 5), 5);
  const bull = tip('10,40,20,BULL NOSE,1,0,0,0');
  assert.deepEqual(bull[1], [4, 0]);
  near(bull.at(-3)[1], 1);
  near(tip('10,40,20,DRILL,0,90,0,0')[1][1], 5);
  assert.deepEqual(tip('10,40,20,REAMER,0,0,2,4').slice(0, 3), [[0, 0], [2, 0], [5, 2]]);
});

test('a lens: the profile arc about the axis, then the corner, tangent to both', () => {
  const lens = (cells) => only(`Tool,Units,Diameter,Length,CuttingLength,ToolType,Radius,ProfileRadius\n1,mm,${cells}\n`).t;
  // Diameter 12, corner 2, profile 30. The corner's centre is at 4 from the
  // axis and 28 from the profile's centre (0, 30): sqrt(28^2 - 4^2) under it.
  const t = lens('12,40,10,LENS MILL,2,30');
  const { cutter, assumed } = toolShape(t);
  const y = 30 - Math.sqrt(768);
  const end = cutter.slice(0, -2);
  const meet = 30 * (4 / 28); // the radius where the arcs meet
  for (const [r, z] of end) {
    if (r <= meet + 1e-9) near(Math.hypot(r, z - 30), 30);
    if (r >= meet - 1e-9) near(Math.hypot(r - 4, z - y), 2);
  }
  assert.equal(end.length, 25);
  assert.deepEqual(end[0], [0, 0]);
  near(end.at(-1)[0], 6);
  near(end.at(-1)[1], y);
  assert.deepEqual(cutter.slice(-2), [[6, 10], [0, 10]]);
  assert.deepEqual(assumed, ['holder']);
  assert.equal(toolLabel({ ...t, name: 'L' }), 'L (ø12 R2 lens R30)');
  // Without a corner radius the arc runs to the side.
  near(toolShape(lens('12,40,10,LENS MILL,0,30')).cutter[12][0], 6);
  // Radii that do not fit, or none given: plain, and said.
  for (const bad of ['12,40,10,LENS MILL,2,5', '12,40,10,LENS MILL,6,30', '12,40,10,LENS MILL,2,0']) {
    assert.deepEqual(toolShape(lens(bad)).assumed, ['form', 'holder']);
  }
  // In inches, all of it.
  near(only('Tool,Units,Diameter,ToolType,Radius,ProfileRadius\n1,inch,0.5,LENS,0.1,1\n').t.profile, 25.4);
});

test('a form that is not drawn as it is, is named', () => {
  const assumed = (type, profile = 0) => toolShape(only(`Tool,Units,Diameter,Length,CuttingLength,ToolType,ProfileRadius\n1,mm,10,40,20,${type},${profile}\n`).t).assumed;
  for (const type of ['END MILL', 'flat end mill', 'BALL NOSE MILL', 'FACE MILL', 'DRILL', 'SPOT DRILL', 'TAP', 'REAMER', 'BORE']) {
    assert.deepEqual(assumed(type), ['holder'], type);
  }
  for (const type of ['BARREL', 'DOVETAIL MILL', 'SLOT MILL', 'LOLLIPOP MILL', 'THREAD MILL', 'CENTER DRILL', 'TAPER MILL', '17', '']) {
    assert.deepEqual(assumed(type), ['form', 'holder'], type);
  }
  assert.deepEqual(assumed('END MILL', 50), ['form', 'holder']);
});

test('neck and shank: a cone by its angle, a step, and never past the holder', () => {
  const body = (cells) => toolShape(only(`Tool,Units,Diameter,ShankDiameter,ShoulderDiameter,CuttingLength,ShoulderLength,ShoulderAngle,Length\n1,mm,${cells}\n`).t).body;
  assert.deepEqual(body('2,6,2,4,20,90,30'), [[0, 4], [1, 4], [1, 20], [3, 20], [3, 30], [0, 30]]);
  near(body('2,6,2,4,20,45,30')[3][1], 22);
  const cut = body('2,6,2,4,29,45,30');
  assert.deepEqual(cut.at(-1), [0, 30]);
  near(cut.at(-2)[0], 2);
  assert.equal(body('2,6,2,30,20,45,30'), null);
  assert.ok(toolShape(only('Tool,Units,Diameter\n1,mm,6\n').t).assumed.includes('length'));
});

test('files that are not UTF-8 are read too', () => {
  const text = 'Tool,Diameter\n1,6\n';
  assert.deepEqual(decodeToolList(new TextEncoder().encode(`\uFEFF${text}`)), { text, exact: true });
  assert.deepEqual(decodeToolList(new Uint8Array([0xff, 0xfe, 0x54, 0])), { text: 'T', exact: true });
  assert.deepEqual(decodeToolList(new Uint8Array([0x54, 0xd8])), { text: 'TØ', exact: false });
});
