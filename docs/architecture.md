# Architecture

ncpath is one binary crate. Data flows in one direction:

```
 settings JSON ──► settings::Settings ──validate──┐
                                                  ▼
 G-code ──► nclex (dialect from settings) ──► path::toolpath ──► analysis::analyze ──► json::Parts
              modal state per line             segments + skipped     findings + stats     document / NDJSON
```

| module | responsibility |
|---|---|
| `main.rs` | arguments, reading input, atomic output file, exit codes |
| `settings` | every parameter, defaults, validation that names the field |
| `gcode` | program syntax as data: codes, letters, transform rules (Fanuc defaults) |
| `dialect` | builds the nclex dialect from the settings and registers missing codes |
| `words` | the G/M codes and address values of one line |
| `path` | the builder: position tracking, modes (Plain, Tilted, Tcp), poses, skip reasons |
| `arc` | G2/G3 centre from I J K or R, chord subdivision, helical arcs |
| `rapid` | dogleg G0 nodes in joint space |
| `geom` | vectors, matrices, frames, Euler angles, slerp |
| `kinematics` | the `Kinematics` trait, `Machine` enum, property `check`, table-table |
| `analysis` | limits, pole, angle jumps, frame mismatch, dither, time and speeds |
| `json` | output types, rounding, document and NDJSON writers, JSON Schemas |

## Rules the code follows

- **No hard-coded machine or control knowledge.** Codes, letters, tolerances
  and limits come from `Settings`. Fanuc values are defaults, not assumptions.
- **No silent degradation.** When a result cannot be exact (unknown position,
  too many poses, an unsupported transform), the block is skipped with a
  reason instead of being approximated or clamped.
- **Validate at the boundary.** Settings are validated once, before parsing;
  the builder may assume they are valid.
- **The output is the contract.** The JSON Schemas in `schema/` are generated
  from the types and checked by tests (`tests/schema.rs`), as is the demo data
  (`tests/demo.rs`).

## Tests

| where | what |
|---|---|
| unit tests in each module | geometry, arcs, dogleg, kinematics properties, builder behaviour per G-code feature, settings validation |
| `tests/cli.rs` | the binary as a pipeline: stdin, NDJSON, exit codes, invalid settings, atomic `-o` |
| `tests/schema.rs` | committed schemas equal the generated ones; output validates |
| `tests/demo.rs` | the demo's pre-built JSON is fresh |
| `demo/test-wasi.mjs` | the WASI build in the browser host gives the native output |
| CI | fmt, clippy, tests on Linux and Windows; WASI output equals native under wasmtime |
