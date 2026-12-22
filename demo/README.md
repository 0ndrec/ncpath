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
- Play, pause and scrub the program pose by pose; the HUD shows the block, mode,
  feed, rotary angles and tip position, the lines of the subprogram calls the
  block runs inside, and the work shift (`G52`, `G92`) it is drawn with.
  The block of the pose is marked in the G-code editor and scrolled into
  view, as long as the editor holds the program that was run.
- Pick the **machine** (`machines.json`): the ncpath default B/C trunnion,
  an A/C trunnion, the A table of the *Four-axis* example or the lathe of
  the *Shaft* example. The choice puts its `machine` (and, for the lathe,
  the turning dialect) into the settings and runs again; the rest of the
  settings stay. Settings with another machine show as *from the settings*.
- **loop** starts the playback again at the end.
- Open a **tool list** of a CAM system (CSV): each milling tool of the
  program is then drawn at its real size from its row (flat, ball, corner
  radius, drill point or chamfer; neck, shank, length out of the holder), and
  the HUD names it. The *Tools* panel lists the program's tools, says which
  the list lacks (drawn plain) and what it does not give. Columns are found
  by name, in any order: a tool number and a diameter are needed, the other
  names known are in `tools.js` (`COLUMNS`). Commas, semicolons, tabs and
  `|` separate; decimal commas, mm and inch, and Fusion's
  `Name (tool_name)` headers are read. A `Holders` section after the tools
  gives holder outlines. The list changes only the drawing: ncpath is not
  given it, and nothing checks the holder for collisions. The milling
  examples come with one (`tools.csv`).
- Colour by motion kind, by mode (Plain, Tilted, Tcp), by **subprogram call**
  (the blocks of one called body share a colour, the main program is grey) or
  by **work shift**; switch between part coordinates, machine coordinates and
  **table motion**.
- The *Shaft* example runs on a two-axis lathe with its own settings
  (`programs/shaft.settings.json`): facing, a `G71` roughing cycle whose
  contour is skipped with it, a finishing contour with both arc directions, a
  groove and a `G92` threading cycle. A lathe is shown from the front, Z to
  the right and X up, with the spindle centreline, the profile mirrored
  across it and the stock; the HUD gives X as a diameter. The insert of each
  tool is drawn from `machine.tools`: its corner points the way the tip
  number says, with the nose radius at the programmed point; an offset the
  table lacks is drawn as a plain amber corner.
- The *Fixture* example cuts four parts placed by `G52`, each by `M98 P100`,
  which calls `M98 P200 L3` for three slots stepped in `G91`, and a circle
  around a `G92` origin.
- **Table motion** builds the table-table machine from the `machine` settings:
  a static base with the tilt bearings, a cradle turning about the tilt axis
  and the rotary table on it, with the stock and the path on the table. During
  playback the cradle and the table turn by the pose angles while the spindle
  stays vertical and moves only in X Y Z, so you see how B/C carry the part
  under the tool. The scene uses the same transform as ncpath
  (machine = Tilt(t) · Rotary(r) · part); on load the page checks every pose
  against ncpath's `machine` coordinates and shows the largest gap in the
  status line, with a warning if it is larger than rounding. The view is
  offered only for `TableTable` machines; the base, cradle and stock are
  illustrative shapes sized to the program, not the real machine. A part cut
  all around the tilt axis (no half-plane through the axis holds the feed
  moves) cannot sit on a table: it is drawn on a fourth axis instead, a
  headstock with a chuck, the bar and a tailstock, with the same transform.
- The *Four-axis* example runs on a machine with an A table along X and no
  C words (`programs/four-axis.settings.json`): four flats cut with the table
  indexed by `G0 A..`, then a groove wrapped once around the bar with X and A
  moving together. It opens in the table motion view.
- A program that turns A on a machine without it (the default settings are
  a B/C table) has those blocks skipped as `ForeignAxis`; the page then
  offers **Use an A table**, which picks the A table machine and runs again
  in the table view. If the program names A or C but the table never turns,
  the status line says so: an angle set in a work offset is applied only
  where ncpath knows its value (from `initial.work_offsets`, `G10`, or `#`
  variables it can work out).
- Click a diagnostic, a finding or a skipped block to jump to that place in the
  program. The summary counts the subprogram calls expanded and nclex's
  diagnostics by severity.
- **Open** (Ctrl+O) or drop your own files: a program (any text file, `.nc`,
  `.tap`, `.mpf`…) runs; a `.json` file with `"format": "ncpath"` or an
  `.ndjson` file is output produced elsewhere and is shown as is; any other
  `.json` file is settings, and the program runs again with them. Open a
  program and its settings together to run one for a lathe. A `.csv` file is
  a tool list; it stays for the next programs opened until **Remove**. The names show
  in the example list and the panel headers; picking an example goes back to
  the example's own settings. Programs and settings must be UTF-8, as on the command line: a
  file the command line would refuse is refused here too. A UTF-8 byte order
  mark at the start of a file (Notepad writes one) is removed, as on the
  command line, and the status line says so.
- A light CAD look: grey panels and a graduated grey viewport, rapids red,
  cuts blue, arcs purple. On a phone the viewport is on top with its controls
  under it and the panel below (beside it when the phone is held sideways).

## Files

| file | what it is |
|---|---|
| `index.html`, `style.css`, `main.js` | the page |
| `wasi.js` | WASI preview1 host: arguments, stdin, stdout/stderr, read-only `/w` directory |
| `test-wasi.mjs` | runs `wasi.js` in Node and checks its output equals the native binary's |
| `tools.js` | reads tool lists (CSV) and works out a tool's outline |
| `test-tools.mjs` | checks `tools.js` in Node: `node --test demo/test-tools.mjs` |
| `tools.csv` | the tool list of the milling examples |
| `programs/*.nc` | example programs |
| `settings.json` | settings the examples run with |
| `machines.json` | the machines offered: `id`, `label`, `short`, and the `machine` (and `dialect`) put into the settings; none: ncpath's default. `tests/demo.rs` runs ncpath with each |
| `programs/<name>.settings.json` | settings of an example that needs its own (the lathe); the build scripts and `tests/demo.rs` use them |
| `data/*.json` | pre-built output; `tests/demo.rs` fails when it is stale |
