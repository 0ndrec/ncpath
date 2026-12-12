# Changelog

All notable changes, including every change of the output and settings
formats. ncpath is at an experimental stage: until 1.0, minor versions may
change the formats (see [docs/output-format.md](docs/output-format.md)).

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
