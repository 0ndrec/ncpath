# Roadmap

ncpath is at an **experimental stage**. This roadmap says where it is going and,
as important, what each step must prove before it counts as done. The guiding
rule does not change: **reliability over completeness**. A feature lands only
when its geometry is exact or its limits are reported as skipped blocks.

Each milestone has a goal, the work, and exit criteria. Versions are targets,
not dates. Every item in every milestone follows the same rules:

- built from a documented source (the control's manual), not from a guess;
- tested against expected output, from a control or a trusted simulator
  where the item is about geometry;
- what it cannot build exactly stays skipped, with its reason;
- nothing that was exact before changes its output.

## Where we are: 0.5 (experimental)

- Command-line pipeline tool for Windows, Linux and WASI; one JSON document or
  NDJSON; JSON Schemas checked by tests.
- 3 axes (G0/G1/G2/G3, helical arcs, planes), 3+2 (G68.2/G68.4/G53.1 with
  Euler angles), 5-axis TCP (G43.4 angles, G43.5 vector).
- Table-table kinematics with a property-test suite; dogleg rapids.
- Two-axis lathe (FANUC G code system A): X as a diameter, `U`/`W`, feed per
  revolution, the revolutions under `G96`, `G50`, tool and offset from `T`, a
  tool table for the insert.
- Subprograms in the same file (`M98`, `M97`) expanded; work coordinate
  shifts (`G52`, `G92`, `G92.1`) followed exactly; nclex's lint diagnostics
  beside the path.
- Macro variables and expressions evaluated in program order, work offsets
  from the settings, `G10 L2` and macro writes, and milling drilling cycles
  as their moves (opt-in).
- Own position tracking with 25 explicit skip reasons; a mode that is not known
  is reported, not assumed.
- Every code, letter and threshold configurable; nclex dialect selectable or
  loaded from a file.
- Kinematic analysis: limits, pole, angle jumps, frame mismatch, dither, speeds,
  cutting time; a preset that begins a system of its own and a tool missing
  from a lathe's table are reported.
- Property tests of arcs and rapids and fuzzing of the whole pipeline.
- Browser demo running the WASI build with three.js, mills and lathes,
  online at https://0ndrec.github.io/ncpath/; it opens your own files.
- Moves of axes the machine lacks, a change of units, a block read only in
  part, the program end and the blocks after it are reported, and turning
  programs are refused on a milling machine.

Known gaps, each shown in the output rather than guessed:

- **Reported, not followed:** jumps and loops (`GOTO`, `WHILE`): the lines are
  built as they come, and `ControlFlow` in `skipped` says where the control may
  go elsewhere.
- **Skipped, not built:** words after `IF ... THEN`, turning cycles, tapping and the milling cycles
  that are not turned on, threading, coordinate transforms (`G68`, `G51.1`, `G51`), calls of programs in other
  files and macro calls (`G65`).
- **Not applied, shown in `modal`:** cutter radius compensation (`G41`/`G42`:
  the path is the programmed contour, `modal.cutter_comp` says which side), and
  a work offset that is not known (the block lies in its own system's
  coordinates: `modal.offset` is `null` there).
- **Unknown under constant surface speed** (`G96`) on a lathe: the
  revolutions, `feed` and `time` where no limit is given (neither `G50 S` nor
  `machine.max_spindle_speed`), and under `G52 X`.
- **Machines and time:** one milling machine type (table-table); time ignores
  acceleration.
- **Validation:** against synthetic programs and a few private ones, not yet
  against a control or a trusted simulator.

## 0.3: Trust

Goal: evidence that what ncpath builds is right, and that it never crashes.

- **Reference corpus** (open):
  - at least 20 real programs from CAM posts and controls: Fanuc, Haas and
    Siemens ISO mills and a FANUC lathe;
  - each with its machine settings and its expected output, checked against
    a control or a trusted simulator, and a note of where it came from;
  - kept as golden tests with a stated tolerance: a change in the output
    fails the test until the expected file is reviewed;
  - each new feature and each fixed bug adds a case;
  - meanwhile, two checks that need no real program: reference programs
    with output worked out by hand (done: `tests/reference/`, mill, inch and
    lathe), and the same programs through LinuxCNC's interpreter, an
    independent implementation, on the subset the two dialects share
    (planned). Neither replaces a control: they catch errors of geometry
    and of reading, not where a given control differs.
- **Fuzzing and property tests** (done):
  - `cargo fuzz` targets for arbitrary program text and arbitrary settings:
    no panic, and the output always validates against the schema;
  - a short run of each target in CI on every push; long runs by hand
    ([docs/architecture.md](docs/architecture.md));
  - property tests for arcs (endpoints, radius, chord tolerance, direction,
    helix) and the dogleg (monotonic, time-optimal per axis);
  - every finding gets a regression test with its fix.
- **Releases** (done):
  - a tag `vX.Y.Z` that must match `Cargo.toml`; the tests run again before
    anything is built;
  - Windows, Linux (x86_64, aarch64, static musl) and WASI binaries, the demo
    archive and `SHA256SUMS`, built by CI only;
  - the wasmtime that checks the WASI build is pinned to a version, so that a
    release does not depend on what "latest" is that day;
  - Rust 1.100.1 (done): pinned in `rust-toolchain.toml` for CI, releases,
    Pages and local builds; `.github/scripts/rust.sh` installs it in every
    workflow and fails unless `rustc` is that version; `rust-version` is
    1.100, so the version declared is the version tested. Later moves are
    deliberate: one commit that changes the pin, with the full checks and
    the fuzz targets run on it;
  - a changelog that lists every format change.
- **Demo on GitHub Pages** (done):
  - https://0ndrec.github.io/ncpath/, published from `main` by
    `.github/workflows/pages.yml`;
  - the `.wasm` is built from the same commit and published only when the
    pre-built JSON matches the native binary and the browser's WASI host gives
    the same output for every example;
  - your own files are read in the browser and sent nowhere; text must be
    UTF-8, as on the command line.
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
- **Two-axis lathe** (done, minimal):
  - built: FANUC G code system A with X as a diameter, `U`/`W`, feed per
    revolution and `G50`; `T0303` gives tool and offset, and `machine.tools`
    the insert;
  - reported, not built: turning cycles, threading, and moves of Y and C;
  - next steps are in 0.4: lathe speeds, then the cycles and threading.

Exit criteria:

- corpus of at least 20 real programs passing: **open**;
- 24 h of fuzzing without a finding: **met** on 2026-12-19. The first run
  found a crash (a block with both `M98` and `M97`), fixed in 0.3.0 with a
  regression test; the run on the fixed code (the code of 0.3.0) went 24 h,
  2.6 million programs and 276 million settings files, without a finding;
- release artifacts produced by CI only: **met**.

0.3.0 was released on 2026-12-18 with the first two open; the fuzzing one
was met the next day. The corpus goes on as 0.3.x work, and a finding of
later fuzzing is fixed in a patch release. 0.4 depends on the corpus:
its exit criteria are measured on it.

## 0.4 and 0.5: Fewer gaps

Goal: build what is skipped today, where it can be built exactly. A construct
that is not yet tested against a control or a simulator stays skipped.

- **Milling canned cycles:**
  - `G73`, `G81`-`G83`, `G85`, `G86`, `G89` with `G98`/`G99`, `R`, `Q`, `P`
    and `K` repeats, expanded into feed and rapid moves: **done, opt-in**
    (`gcode.drilling.expand`), from FANUC's description and a hand-worked
    reference program;
  - the semantics of each control (Fanuc, Haas and Siemens ISO differ in
    details such as the repeat word, `K` or `L`) in `gcode` settings, not in
    code: **done** for the words, the return codes and the peck parameters;
  - a word the configured control does not define keeps the cycle skipped:
    **done**;
  - on by default once checked against a control or a simulator, with the
    moves compared one by one;
  - tapping (`G84`, `G74`) and boring with a shift (`G76`, `G87`): need the
    control's parameters for the shift and the spindle; later.
- **Lathe speeds:** **done**
  - under `G96`, the revolutions from the diameter, capped by the lower of
    `G50 S` and `machine.max_spindle_speed`, so that `feed` and `time` are
    known rather than `null`; time is the integral along the block;
  - `modal.speed` gives those revolutions, `speeds` and `feeds` their values
    at each pose where they change;
  - open: checked by hand-worked numbers only, not against a control.
- **Turning cycles** (FANUC G code system A; on a lathe `G74` and `G76` are
  not the milling cycles of the same numbers):
  - first, where the tool returns after a cycle, from a documented source:
    until then the position after a cycle stays unknown, as today;
  - single cycles `G90` and `G94`, then finishing `G70`, then roughing
    `G71`-`G73` from their contour, then `G74`/`G75` drilling and grooving;
  - a contour the cycle's rules do not allow (for example one that is not
    monotonic for a type I `G71`) is skipped with the cycle, not
    approximated.
- **Threading:**
  - `G32`, the `G92` threading cycle and `G76` drawn as their passes, from
    their documented parameters;
  - their time from the feed per revolution and the spindle speed; under
    `G96` the passes are drawn and the time stays unknown.
- **Coordinate transforms:**
  - `G68` 2-D rotation and `G51.1` mirror modelled exactly;
  - shifts with a tilted plane or TCP;
  - scaling (`G51`) only when uniform; other combinations stay skipped.
- **Subprograms from other files:**
  - `M98 P` / `M198` resolved from a configurable program directory;
  - a missing program is reported as skipped, not as an error;
  - `G65` macro calls once macro variables below are in.

Status: 0.4.0 was released on 2026-12-29 with what is marked done above and the
steps of macro variables and work offsets below (docs/macros.md,
`gcode.work_offsets`), with a view of the offsets in the demo. The exit
criteria are not met: they need programs from real controls. The rest goes on
as 0.4.x work or, where the output format changes, a later minor version.
Open there: `#14001` as another number of `#7001`, and Haas's `#10100` of
`#100`.

0.5.0 (2026-12-31) goes on with this milestone, with a new output format, 5:
lathe speeds; a jump, a loop and words in a macro statement reported (following
them is not planned yet); a mirror cancelled axis by axis; arcs that cannot be
known reported, and the rest checked against a calculation of their own. The
milestones after it moved by one number. Next:

- **Exact arcs in the output:** centre, plane, radius and sweep of each arc
  beside its poses, for a consumer that draws or cuts arcs as arcs.

The macro variables and work offsets of 0.4.0, step by step:

- **Macro variables** (FANUC Custom Macro B), evaluated by ncpath: nclex
  lexes macros and does not run them, by its goals. Steps, each with its
  tests before it is used:
  1. an expression evaluator: numbers, `#n`, `#[expr]`, `+ - * /`, `MOD`,
     brackets, and `SIN COS TAN ASIN ACOS ATAN SQRT ABS ROUND FIX FUP LN
     EXP POW`, angles in degrees; a value is a number, vacant (FANUC's
     `<vacant>`) or unknown, and an unknown value spreads to everything
     computed from it; a division by zero, a syntax ncpath does not read or
     a function it does not know gives unknown, never a guess;
  2. a work offset variable read before the program writes it is a value
     relative to the same axis of `G54` (`#5221 + d`): adding or taking a
     number keeps it relative, anything else makes it unknown, so the
     common post-processor pattern `#5324=#5224+90.` gives "G59 A is G54 A
     plus 90" without the machine's offsets;
  3. statements in program order, through expanded calls: `#i=expr`,
     `#[expr]=expr`, `IF [cond] THEN #i=expr`; a jump or a loop (`GOTO`,
     `IF ... GOTO`, `WHILE`, `DO`, `END`) is not followed, and every
     variable is unknown after it;
     an `M98` body with assignments and `IF ... THEN` only is expanded;
     one with a jump or a loop is `MacroStatements`;
  4. words with a macro value (`X#500`, `X[#1+2.]`) read through the
     evaluator: a vacant value leaves the address out, as FANUC does; an
     unknown one keeps the block skipped as `ValueNotRead`;
  5. writes to system variables other than the work offsets are not
     followed and are reported (`gcode.system_variables`); reads of them are unknown;
  6. other controls' macro languages (Siemens R parameters, Heidenhain Q)
     stay unread: on by dialect, `fanuc-mill`, `haas-mill`, `fanuc-turn`.
- **Work offsets** (`G54`-`G59`, `G54.1 P`, the external offset):
  1. the table: `G54` is ncpath's frame, as today; each other system is
     known relative to it, absolute from settings, or unknown;
  2. written by the program: the system variables (`#5201`-`#5340`,
     `#7001`- for `G54.1`, 20 per system) and `G10 L2 P` / `G10 L20 P`, in
     `G90` and `G91`;
  3. applied: a block in another system is drawn in `G54`'s frame, shifted
     by the difference, and its rotary angles turned by the rotary part of
     the offset, so that an axis indexed by its work offset
     (`G59 G0 A0.` after `#5324=#5224+90.`) turns the table;
  4. a block in a system whose offset is unknown is drawn as today, in its
     own system, and `modal.wcs` says which; nothing is assumed;
  5. the offset in force on each segment in the output, and the demo turns
     the table by it.
- **Tests for both**, written before each step is used:
  - evaluator: precedence, each function against its definition (`ROUND`
    and `FIX` of negative halves), vacant in arithmetic and in assignment,
    unknown spreading, `#[...]`, division by zero, relative values through
    `+` and `-` only, and a property test that no input panics;
  - statements: a four-axis side indexed through a work offset (the angle
    normalised by `FIX`, then `#[5224+20*[#10-1]]=#5224+#12`),
    `IF ... THEN`, a `GOTO` making later values unknown;
  - work offsets: hand-worked reference programs: a part cut in `G54` and
    `G55` from settings values, `G10 L2` and `#5241` writes, a four-sided
    part indexed through `G59`'s A offset with the table angle and the
    machine coordinates of every pose worked out by hand, and every
    existing reference program unchanged.

Exit criteria: every new construct has golden tests from real controls;
`summary.skipped` on the corpus drops measurably; nothing previously exact
changes output.

## 0.6: More machines

Goal: the common five-axis layouts.

- **Tool table for mills** (the lathe already has one for its inserts,
  `machine.tools`):
  - length and radius per `H`/`D` in settings;
  - tool changes tracked per block; the output carries the tool geometry.
- **Kinematics:**
  - head-head and head-table, which need the tool length for the pivot;
  - four-axis machines with one rotary axis; rotary axes on A/B/C in any
    combination the closed-form inverse supports;
  - each with the property tests table-table has (forward and inverse agree,
    limits, pole, angle jumps).
- **Machine import** from common machine definition formats where the format
  is documented, with the imported values shown by `--print-settings`.
- **Presets:**
  - a `presets/` directory of settings for typical controls and machines;
  - each with a test program and expected output;
  - values marked as verified or as examples.

Exit criteria: each kinematics passes `check` and matches documentation
numbers for at least two real machines; presets load without warnings.

## 0.7: Simulation-grade output

Goal: what a simulator needs beyond geometry.

- **Time model:**
  - per-axis acceleration and jerk limits with a look-ahead approximation;
  - kept separate from the ideal time; both reported.
- **Event timeline**: spindle, coolant, tool change, dwell and program stop
  events with their place in the pose stream.
- **Cutter compensation** (`G41`/`G42`):
  - opt-in; off by default, the path stays the programmed contour;
  - clear rules for corner types, from the control's manual;
  - a contour that cannot be offset is reported precisely, not offset
    approximately.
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
- Every released platform tested in CI on every commit. Today CI tests
  Windows, Linux x86_64 and WASI on every push; musl and aarch64 are built
  only for a release.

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
