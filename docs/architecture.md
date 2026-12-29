# Architecture

ncpath is one crate: a library (`src/lib.rs`, the pipeline) and the
command around it (`src/main.rs`). The library is not published and its
interface may change; it exists so that the command, the tests and the fuzz
targets run the same code. Data flows in one direction:

```
 settings JSON ──► settings::Settings ──validate──┐
                                                  ▼
 G-code ──► nclex (dialect from settings) ──► path::toolpath ──► analysis::analyze ──► json::Parts
              modal state per line             segments + skipped     findings + stats     document / NDJSON
```

| module | responsibility |
|---|---|
| `main.rs` | arguments, reading input, atomic output file, exit codes |
| `lib.rs` | the pipeline in one call (`with_parts`), the turning-program refusal |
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
| `tests/reference.rs` | reference programs in `tests/reference/` against output worked out by hand in their `.expect.json`: every segment's end, arc centres, radii and direction, lengths within what the chords allow, feeds, times, skipped blocks, bounds |
| `tests/examples.rs` | every settings example in `examples/settings/` run on its program, with the effect its README describes checked against a run without it; every example file must have a check and a section |
| `tests/demo.rs` | the demo's pre-built JSON is fresh |
| `tests/properties.rs` | property tests (proptest) through the whole pipeline: arcs by centre and by R in every plane, helical too, and dogleg rapids. `PROPTEST_CASES` sets how many cases (256 by default) |
| `tests/unread.rs` | property tests of what is not read: random mill and lathe programs with one value hidden (an unwritten variable, an unknown name, stray text) against the same with the value written, and with one block put behind an unknown condition (`IF [...] THEN`) against the same with and without it; every block is drawn the same or is in `skipped` |
| `fuzz/` | cargo-fuzz targets: arbitrary programs on six machine setups (`program`) and arbitrary settings on four programs (`settings`); a run must refuse or give a document and NDJSON that validate against the schemas and agree |
| `demo/test-wasi.mjs` | the WASI build in the browser host gives the native output |
| CI | fmt, clippy, tests on Linux and Windows; WASI output equals native under wasmtime; all with the Rust of `rust-toolchain.toml`, checked by `.github/scripts/rust.sh` |

## Fuzzing

libFuzzer needs a nightly toolchain (so `+nightly`: the pinned toolchain of
`rust-toolchain.toml` is stable) and, on Windows, the address sanitizer
runtime of MSVC; on Linux (or WSL) it works as is:

```sh
cargo install cargo-fuzz
sh fuzz/seed.sh   # the example programs and settings as a start
cargo +nightly fuzz run program fuzz/corpus/program -- -dict=fuzz/gcode.dict -max_total_time=600
cargo +nightly fuzz run settings fuzz/corpus/settings -- -max_total_time=600
```

`program` reads its input as a few choices (machine and dialect, `tol`,
`angle_step`, `max_poses_per_segment`, rapids, a known start, drilling
cycles on or off, digits) and then the program text; `fuzz/seed.sh` puts the
example programs behind eleven bytes of such choices. CI runs each target for two minutes. A finding is saved in `fuzz/artifacts/`; run it
again with `cargo +nightly fuzz run <target> <file>`, and add the input as a
test when it is fixed.

