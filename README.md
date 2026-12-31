# ncpath `[experimental stage]`

> **[experimental stage]** The tool works and is tested, but the output and
> settings formats may still change before 1.0, and it has been checked only
> against synthetic programs so far. Do not rely on it to judge whether a
> program is safe to run on a machine.

A command-line pipeline tool: **G-code in, JSON out**, with the tool path and
everything a simulator needs. One binary for **Windows**, **Linux** and **WASI**
(`wasm32-wasip1`: wasmtime, wasmer, Node, browsers). G-code parsing is done by
[nclex](https://crates.io/crates/nclex).

- **3 axes**: G0/G1/G2/G3, G17/G18/G19, helical arcs, centre from I J K or R.
- **3+2**: tilted plane `G68.2` (Euler angles, configurable order), `G68.4`,
  `G69`, `G53.1` through inverse kinematics.
- **5 axes**: TCP by angles (`G43.4`) and by vector (`G43.5`); without TCP, the
  machine's forward kinematics (table-table; Doosan DVF 5000 by default).
- **Two-axis lathe** (FANUC G code system A): X as a diameter, `U`/`W`
  increments, feed per revolution, the revolutions under `G96`, `G50` presets, `T0303` as tool and
  offset, a tool table with tip number and nose radius for the simulator;
  turning cycles and threading are reported, not guessed.
- **Macro variables** (FANUC Custom Macro B): assignments and expressions in
  program order, in `M98` bodies too; a value that is not known is reported,
  never guessed. Jumps, loops and `G65` are not run, and each is reported.
- **Work offsets** `G54`-`G59` and `G54.1 P` from the settings, `G10 L2` or
  macro writes, drawn in `G54`'s coordinates where the difference is known.
- **Drilling cycles** of a mill (`G81`-`G83`, `G73`, `G85`, `G86`, `G89`) as
  their moves, off by default: not yet checked against a control.
- **Doubtful moves are reported, not drawn**: an arc whose end is off its
  circle, a move under a mirror or a rotation. After a jump or a loop the
  lines are built as they come, and the jump is reported.
- **G0** as a straight line or as a dogleg along the machine axes.
- **Analysis**: axis limits, pole passes, angle jumps, plane mismatch, dither,
  axis speeds, cutting time.

**Reliability over completeness.** A block that cannot be built exactly is not
built; it is listed in `skipped` with a reason. ncpath tracks axis positions
itself and never guesses one it has lost.

## Download

Pre-built binaries are on the [releases page](https://github.com/0ndrec/ncpath/releases):
Windows (x86_64), Linux (x86_64 glibc and static musl, aarch64), WASI
(`.wasm`) and a ready-to-serve demo archive, with `SHA256SUMS`. Releases are
marked as pre-releases while ncpath is experimental.

## Quick start

```sh
cargo build --release
ncpath part.nc > part.json
cat part.nc | ncpath - | jq '.summary'
ncpath --print-settings > machine.json          # every setting with its default
ncpath -s machine.json --ndjson part.nc | my-simulator
```

```sh
cargo build --release --target wasm32-wasip1   # rustup installs the target from rust-toolchain.toml
wasmtime run --dir .::/w target/wasm32-wasip1/release/ncpath.wasm /w/part.nc > part.json
```

ncpath builds with Rust 1.100.1, pinned in `rust-toolchain.toml` (with
rustup, `cargo` picks it up; `rust-version` is 1.100).

Only JSON goes to stdout; errors go to stderr. Exit codes: 0 done, 1 error,
2 bad arguments.

## Output at a glance

```jsonc
{
  "format": "ncpath", "version": 5,
  "summary":  { "segments": 15, "skipped": 3, "cutting_time": 0.63, ... },
  "findings": [ { "line": 17, "kind": "Pole", "text": "..." } ],
  "skipped":  [ { "line": 20, "reason": "UnknownPosition", "axes": ["X", "Y", "Z"] } ],
  "segments": [ {
    "line": 32, "kind": "Linear", "mode": "Tcp", "feed": 500,
    "tip": [x0, y0, z0, x1, ...], "axis": [...], "machine": [...], "rotary": [b0, c0, ...]
  } ]
}
```

## Demo

[`demo/`](demo) is a three.js page that runs the WASI build in the browser:
edit G-code, run it, play the tool along the path, watch the table tilt and
turn under a fixed spindle or a lathe insert follow the profile, inspect
findings and skipped blocks, open your own programs. It is online at
**https://0ndrec.github.io/ncpath/**, published from `main`; to run it
locally:

```sh
./demo/build.sh            # or: pwsh demo/build.ps1
python3 -m http.server -d demo   # from the repository root
```

## Documentation

- [Usage](docs/usage.md): options, exit codes, pipelines, WASI
- [Output format](docs/output-format.md): document, NDJSON, every field
- [Settings](docs/settings.md): dialect, G-code syntax, machine, thresholds
- [Settings examples](examples/settings/README.md): one setting at a time, each tested
- [Skipped blocks](docs/skipped-blocks.md): position tracking and every reason
- [Kinematics](docs/kinematics.md): conventions, table-table, adding machines
- [Architecture](docs/architecture.md): modules and tests
- [Roadmap](ROADMAP.md)

JSON Schemas: [`schema/`](schema) (also `ncpath --print-schema document|record|settings`).

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

CI runs these on Linux and Windows, builds the WASI binary and checks that its
output equals the native output.

To release: bump `version` in `Cargo.toml`, update [CHANGELOG.md](CHANGELOG.md),
then push a tag `v<version>`. The release workflow checks that the tag matches
the version, runs the tests, builds every platform, smoke-tests the binaries
and publishes the archives with checksums.

## License

MIT or Apache-2.0, at your option.
