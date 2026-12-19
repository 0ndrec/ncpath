# Usage

```
ncpath [options] <program.nc | ->
```

ncpath reads one G-code program (a file, or stdin when the argument is `-`)
and writes JSON. Only JSON goes to stdout; messages go to stderr.

The program, the settings and a dialect file are UTF-8 text; anything else is
an error. A byte order mark at the start of a file (Notepad writes one) is
ignored.

## Options

| option | meaning |
|---|---|
| `-o, --output <file>` | write to a file instead of stdout |
| `-s, --settings <file>` | settings in JSON ([Settings](settings.md)); missing fields use defaults |
| `--ndjson` | one record per line instead of one document |
| `--digits <n>` | digits after the decimal point, 0-12 (default 4) |
| `--full-precision` | no rounding |
| `--pretty` | indented document (not with `--ndjson`) |
| `--print-settings` | print the effective settings (defaults, or merged with `-s`) and exit |
| `--print-schema <kind>` | print a JSON Schema: `document`, `record` or `settings` |
| `-h, --help` / `-V, --version` | help / version |

## Exit codes

| code | meaning | stdout |
|---|---|---|
| 0 | done | the JSON |
| 1 | error: unreadable file, invalid settings, a program nclex cannot parse, a turning program or dialect, a dialect ncpath cannot follow (incremental addresses, codes the `gcode` settings do not handle), write failure | empty |
| 2 | bad arguments | empty |

A program with skipped blocks still exits with 0: skipped blocks are part of
the result (see [Skipped blocks](skipped-blocks.md)). Check
`summary.skipped` if your pipeline must reject them.

## Output file

With `-o`, ncpath writes to a new temporary file next to the target
(`.name.N.tmp`), flushes it to disk and renames it over the target only after
the whole output was written. On any error the temporary file is removed and an
existing target is left untouched. A reader never sees a truncated file.

## Pipelines

```sh
# summary of a program
ncpath part.nc | jq '.summary'

# fail a CI step when any block was skipped
test "$(ncpath -s machine.json part.nc | jq '.summary.skipped')" -eq 0

# stream a large program into a simulator, segment by segment
ncpath --ndjson -s machine.json part.nc | my-simulator

# start a settings file from the defaults
ncpath --print-settings > machine.json
```

In NDJSON mode, the last record is `end` with the number of records of each
kind. A consumer that does not see `end`, or sees different counts, knows the
stream was cut off.

## Platforms

ncpath is a single binary with no runtime dependencies. Releases on GitHub
carry ready-made archives for every platform below, plus `SHA256SUMS`.

| platform | build | run |
|---|---|---|
| Windows | `cargo build --release` | `target\release\ncpath.exe` |
| Linux | `cargo build --release` | `target/release/ncpath` |
| WASI | `cargo build --release --target wasm32-wasip1` (the pinned toolchain in `rust-toolchain.toml` has the target) | any WASI runtime, see below |

The WASI build produces byte-identical output to the native builds (rounded
output; CI checks this).

### WASI

A WASI program sees only the directories it is given:

```sh
wasmtime run --dir .::/w ncpath.wasm -s /w/machine.json /w/part.nc > part.json
wasmtime run ncpath.wasm - < part.nc > part.json            # stdin needs no directory
wasmtime run --dir .::/w ncpath.wasm /w/part.nc -o /w/part.json
```

The [demo](../demo/README.md) runs the same `.wasm` in a browser with a small
JavaScript WASI host.

## Precision

Numbers are rounded to 4 digits by default; `-0` is written as `0`. Rounding
makes the output identical across platforms whose math libraries differ in the
last bit. `--full-precision` writes the exact `f64` values, which may then
differ in the last digit between platforms.
