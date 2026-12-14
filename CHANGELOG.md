# Changelog

All notable changes, including every change of the output and settings
formats. ncpath is at an experimental stage: until 1.0, minor versions may
change the formats (see [docs/output-format.md](docs/output-format.md)).

## 0.2.0 (2026-12-14)

Output format version 2 and new settings: consumers that match exhaustively
must be updated.

### Fixed

- Axis words that are macro call arguments (`G65 P9000 B1. C0`), dwell time or
  offset data, and lines after the program end, no longer count as axes the
  program uses. Before, such a letter kept a machine axis the program never
  moves unknown, and every move after a subprogram call was skipped.
- A move of an axis the machine model does not have (`G0 A90.` on a B/C
  table) was dropped without a word. It is now skipped with the new reason
  `ForeignAxis`.
- Lines after the program end were ignored without a word. The new
  `summary.program_end` gives the end line, its code and the number of lines
  with words after it.
- A turning program could give segments built with milling kinematics. A
  program with a lathe axis word (`gcode.turning_axes`, default `U W`) and a
  turning dialect (default plane ZX, such as `fanuc-turn`) are now refused
  with exit code 1.

### Changed

- nclex 0.6. The output of the same program and settings is unchanged by it.
- Output format version 2: `summary.program_end`, skip reason `ForeignAxis`.
- Settings: `gcode.turning_axes`.

## 0.1.0 (2026-12-12)

First public version.

- Command-line pipeline tool for Windows, Linux and WASI (`wasm32-wasip1`).
- Output format version 1: one JSON document or NDJSON; JSON Schemas in `schema/`.
- 3 axes, 3+2 (G68.2/G68.4/G53.1), 5-axis TCP (G43.4/G43.5); dogleg rapids.
- Table-table kinematics with a property test suite.
- Own position tracking and 11 skip reasons.
- Every code, letter and threshold configurable; nclex dialect built-in or from a file.
- Kinematic analysis: limits, pole, angle jumps, frame mismatch, dither, speeds, time.
- three.js demo running the WASI build in the browser, with table motion.
