# Roadmap

ncpath is at an **experimental stage**. This roadmap says where it is going and,
as important, what each step must prove before it counts as done. The guiding
rule does not change: **reliability over completeness**. A feature lands only
when its geometry is exact or its limits are reported as skipped blocks.

Each milestone has a goal, the work, and exit criteria. Versions are targets,
not dates.

## Where we are: 0.3 (experimental)

- Command-line pipeline tool for Windows, Linux and WASI; one JSON document or
  NDJSON; JSON Schemas checked by tests.
- 3 axes (G0/G1/G2/G3, helical arcs, planes), 3+2 (G68.2/G68.4/G53.1 with
  Euler angles), 5-axis TCP (G43.4 angles, G43.5 vector).
- Table-table kinematics with a property-test suite; dogleg rapids.
- Two-axis lathe (FANUC G code system A): X as a diameter, `U`/`W`, feed per
  revolution, `G50`, tool and offset from `T`, a tool table for the insert.
- Subprograms in the same file (`M98`, `M97`) expanded; work coordinate
  shifts (`G52`, `G92`, `G92.1`) followed exactly; nclex's lint diagnostics
  beside the path.
- Own position tracking with 16 explicit skip reasons.
- Every code, letter and threshold configurable; nclex dialect selectable or
  loaded from a file.
- Kinematic analysis: limits, pole, angle jumps, frame mismatch, dither, speeds,
  cutting time; a preset that begins a system of its own and a tool missing
  from a lathe's table are reported.
- Property tests of arcs and rapids and fuzzing of the whole pipeline.
- Browser demo running the WASI build with three.js, mills and lathes,
  online at https://0ndrec.github.io/ncpath/; it opens your own files.
- No silent losses known: moves of axes the machine lacks, a change of units,
  the program end and the blocks after it are reported, and turning programs
  are refused on a milling machine.

Known gaps: canned cycles (milling and turning), threading and coordinate
transforms are skipped, not built; one milling machine type; time ignores
acceleration; validated against synthetic programs and a few private ones,
not yet against a control or a trusted simulator.

## 0.3: Trust

Goal: evidence that what ncpath builds is right, and that it never crashes.

- **Reference corpus.** Real programs from CAM posts (Fanuc, Haas, Siemens ISO)
  with expected output checked against a control or a trusted simulator, kept
  as golden tests with a tolerance. Each new feature adds cases.
- **Fuzzing and property tests** (done; the 24 h run is the exit criterion
  below): `cargo fuzz` on the whole pipeline (arbitrary text and arbitrary
  settings: no panic, output always validates against the schema); property
  tests for arcs (endpoints, radius, chord tolerance, direction, helix) and
  the dogleg (monotonic, time-optimal per axis).
- **Releases** (done). Tagged releases build Windows, Linux (x86_64, aarch64, static
  musl) and WASI binaries with checksums; a changelog that lists every format
  change.
- **Demo on GitHub Pages** (done): https://0ndrec.github.io/ncpath/, published
  from `main` by `.github/workflows/pages.yml` with the `.wasm` built from the
  same commit, once the pre-built JSON matches the native binary and the
  browser's WASI host gives the same output for every example.
- **Inch programs** (done): G20 output stays in inches end to end; ncpath
  converts no units, and a program that changes units after its first move
  is reported, not drawn in mixed units.
- **Diagnostics** (done): nclex's lint in the output, so that a consumer sees
  unknown codes, conflicting words and doubtful arcs beside the path.
- **Subprograms in the same file** (done): `M98 P` and Haas `M97 P` expanded
  with repeat counts, nested calls and the modal state carried through; a call
  that cannot be followed exactly is skipped with the reason.
- **Work coordinate shifts** (done): `G52`, `G92` and `G92.1` followed
  exactly, axis by axis, by FANUC's rules; a shift that cannot be known is
  reported, not guessed.
- **Two-axis lathe** (done, minimal): FANUC G code system A with X as a
  diameter, `U`/`W`, feed per revolution and `G50`; turning cycles,
  threading, Y and C are reported, not built; `T0303` gives tool and
  offset, and `machine.tools` the insert. Next: the cycles' start-point
  return from a documented source, `G96` revolutions from the diameter and
  the `G50 S` limit, then the cycles themselves (0.4).

Exit criteria: corpus of at least 20 real programs passing; 24 h of fuzzing
without a finding; release artifacts produced by CI only.

0.3.0 was released on 2026-12-18 with two of them still open. The 24 h run
had found a crash (a block with both `M98` and `M97`), fixed in 0.3.0; the
24 h run on the fixed code had just begun. The reference corpus is not built
yet. Both go on as 0.3.x work; a finding is fixed in a patch release.

## 0.4: Fewer gaps

Goal: build what is skipped today, where it can be built exactly.

- **Canned cycles** G73, G74, G76, G81-G89 with G98/G99, R, Q, P, L/K repeats,
  expanded into feed and rapid moves per the configured control. Cycle
  semantics go into `gcode` settings, not code.
- **Coordinate transforms**: G68 2-D rotation and G51.1 mirror modelled
  exactly, and shifts with a tilted plane or TCP; scaling (G51) only when
  uniform. Unsupported combinations stay skipped.
- **Subprograms from other files**: M98 P / M198 resolved from a
  configurable program directory; missing programs reported as skipped, not
  errors. G65 and macro variables (`#`) only where nclex evaluates them.
- **Work offsets table**: optional G54-G59 / G54.1 values in settings, so
  blocks in different systems land in one coordinate frame.

Exit criteria: every new construct has golden tests from real controls;
`summary.skipped` on the corpus drops measurably; nothing previously exact
changes output.

## 0.5: More machines

Goal: the common five-axis layouts.

- **Tool table** in settings (length and radius per H/D) and tool changes
  tracked per block; output carries the tool geometry.
- **Head-head** and **head-table** kinematics (they need the tool length for
  the pivot); four-axis machines with one rotary axis; rotary axes on A/B/C in
  any combination the closed-form inverse supports.
- **Machine import** from common machine definition formats where the format
  is documented, with the imported values shown by `--print-settings`.
- **Presets**: a `presets/` directory of settings for typical controls and
  machines, each with a test program and expected output. Values marked as
  verified or as examples.

Exit criteria: each kinematics passes `check` and matches documentation
numbers for at least two real machines; presets load without warnings.

## 0.6: Simulation-grade output

Goal: what a simulator needs beyond geometry.

- **Time model** with per-axis acceleration and jerk limits and look-ahead
  approximation, kept separate from the ideal time; both reported.
- **Event timeline**: spindle, coolant, tool change, dwell and program stop
  events with their place in the pose stream.
- **Cutter compensation** (G41/G42) as an opt-in, with clear rules for corner
  types, or a precise report when the contour cannot be offset.
- **Large programs**: streaming input and bounded memory for NDJSON, so
  programs of millions of lines run in constant memory.
- **Compact output option** (for example binary arrays alongside JSON
  metadata) if NDJSON size proves a bottleneck in practice.

Exit criteria: time within a stated tolerance of measured machine times on
the corpus; a 10-million-line program runs in bounded memory.

## 1.0: Stable

- Output format frozen as version `1.x`; additions only in a backward
  compatible way, announced in advance.
- Settings format frozen likewise; a migration note for any change.
- Documentation complete for every field and reason; the demo covers every
  mode.
- Supported platforms tested in CI on every commit.

## Not planned

These stay out of scope so the tool stays small and verifiable:

- material removal simulation, collision checking, machine 3-D models (the job
  of the simulator that consumes ncpath output);
- writing or post-processing G-code;
- guessing: no "best effort" geometry for constructs that cannot be built
  exactly.

## How to help

Real programs with known-good results are the most valuable contribution: a
program, the machine and control, and either measured positions or output from
a trusted simulator. Open an issue before large changes, especially new
kinematics or format changes.
