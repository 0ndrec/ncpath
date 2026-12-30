# ncpath demo

A small three.js page that runs **ncpath compiled to WebAssembly (WASI)** in
the browser and shows its output: the tool path, the tool and its axis, tilted
planes, diagnostics, findings and skipped blocks. Nothing is mocked: the page
calls the same binary as the command line, through a minimal WASI host in
[`wasi.js`](wasi.js).

## Run

Online: **https://0ndrec.github.io/ncpath/**. Every push to `main` publishes
it (`.github/workflows/pages.yml`): the workflow builds `ncpath.wasm` from
that commit, checks that `data/` is what the native binary prints and that
`wasi.js` gives the same output for every example, and publishes the page
and the files it loads, nothing else.

Locally:

```sh
./demo/build.sh                     # or: pwsh demo/build.ps1
python3 -m http.server -d demo      # from the repository root; any static file server works
# open http://localhost:8000
```

`build.sh` / `build.ps1` build `ncpath.wasm` (with rustup, the pinned
toolchain of `rust-toolchain.toml` brings the `wasm32-wasip1` target), copy it next to `index.html` and regenerate
the pre-built JSON in `data/`. Without `ncpath.wasm` the page still opens and
shows the pre-built JSON, but cannot run edited programs.

The page loads three.js from jsDelivr (pinned to 0.171.0), so it needs network
access the first time.

## What you can do

- Pick an example or edit the G-code and the settings, then **Run**
  (Ctrl+Enter). Errors from ncpath (bad settings, a missing file) show as they
  would on the command line.
- Long programs do not freeze the page: ncpath runs in a background thread
  (a worker) and the picture is built in short turns. Under **Run** the page
  says what it is doing and for how long: calculating the path (ncpath says
  nothing until it is done, so only the time is shown), reading the result
  and drawing it, with the share done. **Stop** ends it; the view keeps the
  result before until the new one is complete, and also when a run fails or
  another replaces it.
- A program of more than 4000 lines is shown in the editor 2000 lines at a
  time, with **Earlier** and **Later**; all of it is kept and all of it runs,
  with the changes made in any part. The part follows the block of the pose.
  Long lists show 500 entries, say how many more there are and add them on a
  click.
- Play, pause and scrub the program pose by pose; the HUD shows the block, mode,
  feed, rotary angles and tip position, the lines of the subprogram calls the
  block runs inside, the work system with its offset from `G54`, and the
  work shift (`G52`, `G92`) it is drawn with.
  The block of the pose is marked in the G-code editor and scrolled into
  view, as long as the editor holds the program that was run.
- Pick the **machine** (`machines.json`): the ncpath default B/C trunnion,
  an A/C trunnion, the A table of the *Camshaft* example or the lathe of
  the *Spindle* example. The choice puts its `machine` (and, for the lathe,
  the turning dialect) into the settings and runs again; the rest of the
  settings stay. Settings with another machine show as *from the settings*.
- **loop** starts the playback again at the end.
- Open a **tool list** of a CAM system (CSV): each milling tool of the
  program is then drawn at its real size from its row (flat, ball, corner
  radius, lens by its profile radius, drill point or chamfer; neck, shank,
  length out of the holder), and the HUD names it. The *Tools* panel lists the program's tools, says which
  the list lacks (drawn plain) and what it does not give; *form* there means a
  cutter not drawn as it is (barrel, dovetail, thread mill, or a type `tools.js`
  does not know), but plain at its diameter. Columns are found
  by name, in any order: a tool number and a diameter are needed, the other
  names known are in `tools.js` (`COLUMNS`). Commas, semicolons, tabs and
  `|` separate; decimal commas, mm and inch, and Fusion's
  `Name (tool_name)` headers are read. A `Holders` section after the tools
  gives holder outlines. The list changes only the drawing: ncpath is not
  given it, and nothing checks the holder for collisions. The milling
  examples share one (`tools.csv`).
- Colour by motion kind, by mode (Plain, Tilted, Tcp), by **subprogram call**
  (the blocks of one called body share a colour, the main program is grey) or
  by **work shift** or **work system** (with its offset, which a program may
  change).
- Choose which part of the **path** is drawn (`trace.js`): all of it, faint
  where the tool has not been; only behind the tool; a short trail (half the
  size of the path long); only ahead of the tool; the operation the tool is in;
  or none. **rapids**, **tool axis** and **planes** show or hide those.
- **material** takes away what each tool cuts from the stock, at any tilt, as
  the program plays, steps or jumps, back too (`carve.js`, in a worker of its
  own); the surface cut is lighter than the stock's own. It is a picture, not a
  check:
  - The cutter is the one of the tool list, as long as its cutting length. A
    tool whose size is not known cuts nothing, and the page names it. Shank,
    holder and rapids cut nothing either.
  - The surface is as fine as its grid (about 2.5 million points, a part of
    130 x 90 x 27 mm in cells of 0.5 mm); the *Stock* panel says how fine.
  - ncpath does not apply `G41`/`G42`. Those blocks cut nothing unless **G41,
    G42 for wear only** is ticked: then the path is the tool's centre already.
  - Not on a lathe: `machine.tools` does not say how wide an insert is.
- **Stock** is what the part is cut from: boxes, round bars and turned
  profiles, in the part's coordinates. The examples bring theirs
  (`data-stock` in `index.html`). For another program it is guessed from the
  feed moves, and the page says so; set the real one here. It changes only the
  drawing: ncpath is not given it. **This is the stock** takes the guess as it
  is.
- **Rapids through material** warns of rapid moves whose cutter goes through
  what is left of the stock at that moment: a list (click one to see the place
  where the tool comes to it), a mark at the line in the editor and a note over
  the picture. It is a warning, not a proof that the rest is safe:
  - Only the cutter is looked at, as long as its cutting length: not the
    shank, the holder, the fixture or the machine. Feed moves are not
    judged.
  - It is as good as the stock. A guessed stock is not checked at all: it
    reaches to where the tool goes in and out, and good programs would be
    warned of. Nor is anything checked with **material** off, or on a lathe.
  - Material less than one cell of the grid thick is not seen (about 0.5 mm on
    a part of 130 x 90 x 27 mm). A tool thinner than one and a half cells, one
    of unknown size, and rapids under `G41`/`G42` (without the wear box) are
    not checked, and the panel says so.
  - Blocks that cut nothing here, and those in *Skipped blocks*, leave material
    standing that the control's tool takes: a warning after them may be wrong.
    The panel says so for the first kind.
  - The program is checked as far as the tool has been shown; it opens at its
    end, so all of it is, unless the stock or the tools change on the way.
- The picture is the **machine in motion**: the machine of the settings is
  drawn around the path (`models.js`). The shapes are illustrative and sized to the program, not
  the real machine; where the axes lie and how they turn are the settings'.
  - *Trunnion*: two towers with the bearings, the cradle on the tilt axis and
    the round table on it, with a fixture, the stock and the path. The towers
    are as high as the cradle needs to swing through `tilt_range`.
  - *Fourth axis*: a headstock on a machine table. A part cut all around the
    tilt axis (no half-plane through the axis holds the feed moves) is a bar in
    a three-jaw chuck; another is on a plate. Drawn when the program never turns the rotary axis and either the
    part is cut all around or `tilt_range` is a full turn.
  - *Lathe*: headstock, chuck with the bar, bed, and a turret that carries
    the tool in X and Z, with the station of the tool number in use. The
    chuck does not spin.

  Amber marks show the turn: on the cradle and its tower, the edge of the
  table, the first jaw. The spindle stays vertical and moves only in X Y Z,
  so you see how the axes carry the part under the tool. The scene uses the
  same transform as ncpath (machine = Tilt(t) · Rotary(r) · part); on load
  the page checks every pose against ncpath's `machine` coordinates and shows
  the largest gap in the status line, with a warning if it is larger than
  rounding.
- A **lathe** is shown from the front, Z to the right and X up. It has the spindle centreline, the profile mirrored
  across it and the stock; the HUD gives X as a diameter. The insert of each
  tool is drawn from `machine.tools`: its corner points the way the tip
  number says, with the nose radius at the programmed point; an offset the
  table lacks is drawn as a plain amber corner.
- A program that turns A on a machine without it (the default settings are
  a B/C table) has those blocks skipped as `ForeignAxis`; the page then
  offers **Use an A table**, which picks the A table machine and runs again. If the program names A or C but the table never turns,
  the status line says so: an angle set in a work offset is applied only
  where ncpath knows its value (from `initial.work_offsets`, `G10`, or `#`
  variables it can work out).
- Click a diagnostic, a finding or a skipped block to jump to that place in the
  program. The summary counts the subprogram calls expanded and nclex's
  diagnostics by severity, and says after which line jumps and loops, which
  ncpath does not follow, may change the order of the lines (`ControlFlow`).
- **Open** (Ctrl+O) or drop your own files: a program (any text file, `.nc`,
  `.tap`, `.mpf`…) runs; a `.json` file with `"format": "ncpath"` or an
  `.ndjson` file is output produced elsewhere and is shown as is; any other
  `.json` file is settings, and the program runs again with them. Output is
  opened by itself; output that was cut off is refused. Open a
  program and its settings together to run one for a lathe. A `.csv` file is
  a tool list; it stays for the next programs opened until **Remove**. The names show
  in the example list and the panel headers; picking an example goes back to
  the example's own settings. Programs and settings must be UTF-8, as on the command line: a
  file the command line would refuse is refused here too. A UTF-8 byte order
  mark at the start of a file (Notepad writes one) is removed, as on the
  command line, and the status line says so.
- The **G-code** panel is an editor for the program:
  - line numbers, with a mark where ncpath has something to say: a red square
    for a skipped block, a red dot for an error, an orange one for a finding
    or a warning (point at it to read it), and the words in colours (not on
    iPhone and iPad, where the field shows plain text);
  - click a line, or move the caret with the keys: the view shows the tool at
    the end of that block, and the line under the field says what the block
    does, or why nothing is drawn. A line that moves the tool several times (a
    cycle, a subprogram) shows its next move at each click;
  - **Find** (Ctrl+F; Enter and Shift+Enter, F3) searches the whole program,
    upper and lower case alike; *word* finds `G1` but not `G10` or `G1.5`.
    **Replace** changes one place (Ctrl+Z takes it back), **All** every one,
    also in the parts of a long program not shown, with a button to undo it;
  - **Line** (Ctrl+G) goes to a line;
  - **Save** (Ctrl+S) gives the program to the browser as a file, under the
    name it was opened with and with the same line ends (`CR LF` stays
    `CR LF`). Mixed line ends become the most frequent ones, and the status
    line says so. A program with unsaved changes is kept when you open
    another: a button brings it back with its settings;
  - blocks are not renumbered: `GOTO`, `P` and `Q` may name the numbers.
- **Operations** lists the blocks from one tool to the next, with the cutting
  time and length of each; skipped blocks are not in them. Click one to go to
  its beginning.
- The buttons beside **Play**, or the left and right arrow keys, go one block
  back or on, to the end of the block.
- A light CAD look: grey panels and a graduated grey viewport, rapids red,
  cuts blue, arcs purple. On a phone the viewport is on top with its controls
  under it and the panel below (beside it when the phone is held sideways).

## The examples

Parts made up for the demo, programmed the way a shop does: the next tool is
selected right after each change (`T2` after `T1 M6`), holes are drilled with
cycles, repeated work is in subprograms.

| example | what to look at |
|---|---|
| **Impeller** (`impeller.nc`) | five axes together under `G43.4`: seven channels roughed in three layers with a ball mill, then the hub finished between the blades. With the machine in motion B and C carry the part under the tool in every block; the findings name the blocks near the pole and the turn back of C |
| **Hydraulic block** (`manifold.nc`) | 3+2: a `G68.2` plane and `G53.1` for four 45° faces and four sides, with the ports milled and drilled in the plane by subprograms, down to a gallery in the middle. Skipped blocks list each `G53.1` with its angles, and the first move after it: where the tool is in the new plane is unknown until then |
| **Bearing housing** (`housing.nc`) | three axes, seven tools: facing, helical boring, arcs, `G41` contours, `G81`, `G83` and `G73` drawn as their moves. `G84` tapping is not built and is listed as skipped |
| **Link plates** (`fixture.nc`) | four vises: `G55`-`G57` set from `G54` by macro variables, each tool visits all four through `M98`, slots placed by `G52`, passes repeated with `L` in `G91`. Opens coloured by subprogram call; try *by work system* and *by shift* |
| **Camshaft** (`camshaft.nc`) | an A table along X (`programs/camshaft.settings.json`): a hexagon and cross holes with A indexed, two plate cams with Z and A moving together and a barrel cam groove with X and A |
| **Spindle** (`shaft.nc`) | a two-axis lathe (`programs/shaft.settings.json`): roughing passes, a finishing contour with `G42`, grooves, parting off. The `G92` thread is not built and is listed as skipped |

The settings they run with (`settings.json`) draw drilling cycles, which
ncpath leaves off by default, with a clearance of 1 mm between pecks (0.5 mm
for `G73`): on a control these are parameters. They also leave out
`tool-not-changed`, a note that nclex gives for every tool selected ahead of
its change. Your own programs opened on the page run with the same settings.

## Files

| file | what it is |
|---|---|
| `index.html`, `style.css`, `main.js` | the page |
| `models.js` | the machines drawn around the path: trunnion, fourth axis, lathe |
| `worker.js`, `job.js` | the background thread: runs ncpath or reads an output file, and sends the document in pieces |
| `excerpt.js` | the part of a long program shown in the editor |
| `gcode.js` | the text work of the editor: search, colours, line ends, what the document says of each line, operations |
| `wasi.js` | WASI preview1 host: arguments, stdin, stdout/stderr, read-only `/w` directory |
| `test-wasi.mjs` | runs `wasi.js` in Node and checks its output equals the native binary's |
| `tools.js` | reads tool lists (CSV) and works out a tool's outline |
| `trace.js` | which part of the path is drawn |
| `carve.js`, `carve-worker.js` | the stock and the material each tool takes from it, and the worker it runs in |
| `test-carve.mjs` | checks `carve.js` and `trace.js` in Node: `node --test demo/test-carve.mjs` |
| `test-gcode.mjs` | checks `gcode.js` in Node: `node --test demo/test-gcode.mjs` |
| `test-tools.mjs` | checks `tools.js` in Node: `node --test demo/test-tools.mjs` |
| `test-job.mjs` | checks `job.js` and `excerpt.js` in Node: `node --test demo/test-job.mjs`; with `NCPATH_WASM=<ncpath.wasm>` also every example against `data/` |
| `tools.csv` | the tool list of the milling examples |
| `programs/*.nc` | example programs, written by `make-programs.mjs` |
| `make-programs.mjs` | works out the examples' paths and writes them: `node demo/make-programs.mjs`, then `build.sh` for `data/` |
| `settings.json` | settings the examples run with |
| `machines.json` | the machines offered: `id`, `label`, `short`, and the `machine` (and `dialect`) put into the settings; none: ncpath's default. `tests/demo.rs` runs ncpath with each |
| `programs/<name>.settings.json` | settings of an example that needs its own (the camshaft, the lathe); the build scripts and `tests/demo.rs` use them |
| `data/*.json` | pre-built output; `tests/demo.rs` fails when it is stale |
