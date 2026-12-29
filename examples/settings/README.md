# Settings examples

Each file here changes one thing, and the table says what changes in the
output. Run an example on the program next to it:

```sh
ncpath -s examples/settings/known-start.json tests/data/sample.nc
```

`tests/examples.rs` runs every example and checks the effect described here,
so the files and this page cannot drift apart. The full list of fields is in
[docs/settings.md](../../docs/settings.md), and `ncpath --print-settings -s
<file>` prints what a file gives, every default filled in.

## How a settings file is read

- **Start from nothing.** `{}` is a valid file: every field has a default (a
  Fanuc mill, the Doosan DVF 5000 kinematics). Write only what differs.
- **Objects merge, lists replace.** `{"checks": {"max_linear_speed": 2000}}`
  changes one check and keeps the others. A list is taken whole:
  `{"gcode": {"program_end": ["M30"]}}` makes `M30` the only program end, it
  does not add `M30` to `M2` and `M99`.
- **An object with a `type` is given whole.** `machine` and `rapid` are one
  of several kinds, so their default fields belong to the default kind only:
  - a `TableTable` machine needs `tilt`, `rotary`, `tilt_range` and `travel`
    (`rotary_range` may be left out: unlimited);
  - a `Lathe` needs only `"type": "Lathe"`, the rest has defaults;
  - a `Dogleg` rapid needs `rates` (`tcp` may be left out: `false`).
- **A typo is an error.** An unknown field stops ncpath and names the fields
  it expected, so a misspelt setting never passes silently.
- **Numbers are checked.** Every number is 0 or between 1e-9 and 1e9 in
  magnitude, and fields such as `tol` must be greater than zero; the error
  names the field.
- **Lengths are in the program's units.** ncpath converts nothing: an inch
  program needs `tol`, rates, travel and limits in inches (see
  [`inch.json`](inch.json)).
- **Paths are relative to the settings file.** A dialect file named in
  `dialect.file` is looked for next to the settings, not in the current
  directory.
- **Text is UTF-8.** A byte order mark at the start of a file is ignored.

## Examples

| file | program to run it on | what it changes |
|---|---|---|
| [`known-start.json`](known-start.json) | `tests/data/sample.nc` | the machine position before the first line |
| [`dogleg-rapid.json`](dogleg-rapid.json) | `tests/reference/mill-arcs.nc` | `G0` moves each axis at its own rate |
| [`speed-and-travel-checks.json`](speed-and-travel-checks.json) | `demo/programs/impeller.nc` | speed limits and where the part is on the machine |
| [`fine-arcs.json`](fine-arcs.json) | `tests/data/sample.nc` | how closely arcs and rotary moves are followed |
| [`haas-trunnion.json`](haas-trunnion.json) | [`haas-trunnion.nc`](haas-trunnion.nc) | another machine and control: A/C trunnion, Haas `G234` |
| [`shop-m-codes.json`](shop-m-codes.json) | [`shop-m-codes.nc`](shop-m-codes.nc) | the control's own M codes, through a dialect file |
| [`drilling.json`](drilling.json) | `tests/reference/drilling.nc` | drilling cycles (`G81`, `G83` ...) drawn as their moves |
| [`fanuc-subprograms.json`](fanuc-subprograms.json) | [`fanuc-subprograms.nc`](fanuc-subprograms.nc) | how `M98 P30100` is read |
| [`lathe.json`](lathe.json) | `demo/programs/shaft.nc` | a two-axis lathe with its tool table |
| [`inch.json`](inch.json) | `tests/reference/inch.nc` | settings for an inch program |
| [`quiet-lint.json`](quiet-lint.json) | `tests/reference/inch.nc` | a diagnostic you do not want reported |

### `known-start.json`

```json
{ "initial": { "position": [0, 0, 100, 0, 0] } }
```

Without it, where the machine stands before the first line is unknown, so
the first move of each axis cannot be drawn and is skipped as
`UnknownPosition`. Give the position when you know it, for example after a
tool change at a fixed point. The order is `[X, Y, Z, tilt, rotary]`; `null`
leaves one axis unknown. On `sample.nc` one move fewer is skipped.

### `dogleg-rapid.json`

The default draws `G0` as a straight line, like `G1`. `Dogleg` moves each
machine axis at its own rapid rate, `[X, Y, Z, tilt, rotary]` in units and
degrees per minute, until it arrives, as Fanuc's non-linear positioning does.
A rapid that moves axes by different amounts then has a corner: in
`mill-arcs.nc` the rapid at line 11, from X0 Y0 to X30 Y5, goes through
X5 Y5. The rates here are an example: take them from the machine's
documentation. `"tcp": true` uses the dogleg under `G43.4` too; many controls
move `G0` in a straight line there.

### `speed-and-travel-checks.json`

The checks of speed and travel are off by default, because they need numbers
only the machine has:

- `max_rotary_speed`, `[tilt, rotary]` degrees per minute, and
  `max_linear_speed`, units per minute: each block faster than that is a
  `Speed` finding. The limits here are low on purpose: on
  `impeller.nc` the C axis goes over 1000 degrees per minute;
- `work_offset`, where `G54` zero is in machine coordinates, and
  `tool_length`: with them, moves past `machine.travel` are `TravelLimit`
  findings.

### `fine-arcs.json`

`tol` is the largest distance between an arc and the chords that draw it
(default 0.01, program units); `angle_step` the largest rotary turn between
two poses (default 1 degree). Smaller values follow the shape more closely
and give more poses: on `sample.nc` about four times as many. Lengths are
sums of the chords, so they get slightly longer, towards the true arc.

### `haas-trunnion.json`

A machine with a tilting A axis and a rotary C table, and a Haas control:
the dialect `haas-mill`, and TCP switched on by `G234` instead of `G43.4`.
`gcode.system_variables` leaves out `#10000`-`#10999`, common variables on a
Haas: the program's `#10500=…` is not reported as a write to the control.
Note that `machine` is given whole, as an object with a `type` must be. The
axis directions, centres and limits are placeholders: take them from the
machine documentation. A wrong direction gives a path that looks plausible
and is wrong.

### `shop-m-codes.json`

Machines add M codes of their own (clamps, chip conveyors, probes). A code
the dialect does not know is an `unknown-code` warning; `shop-m-codes.nc`
gives two of them, for `M10` and `M11`. The dialect file
[`shop-m-codes.dialect.json`](shop-m-codes.dialect.json) takes `fanuc-mill`
and adds the two codes, and the warnings are gone. The path does not change:
these codes move nothing.

`base_revision` is the revision of the built-in dialect the file was written
for. When a release of ncpath changes that dialect, the file is refused with
a message that names both revisions, so the rules never change unnoticed.

Do not use `diagnostics.ignore` with `unknown-code` for this: it would also
hide a code mistyped in a program.

### `drilling.json`

Drilling cycles are skipped by default (`CannedCycle` with `why`
`Disabled`): their moves are not yet checked against a control. `expand`
draws them: each hole is a rapid to X Y, a rapid to the R level, the feed
moves to the bottom and the return, one segment each, marked with `cycle`.
On `drilling.nc` the six cycle blocks become 38 moves, and the move after
`G80` is no longer skipped, since the tool is known to be at the last
return level.

`G83` and `G73` back out between pecks by amounts the control keeps in
parameters (FANUC 5115 and 5114), not in the program: `peck_clearance` and
`peck_retract` give them. Without them those two cycles stay skipped
(`why` `PeckParameter`). The values here are an example: take them from
the machine. For a Haas, set `"repeat_word": "L"`. All the fields are in
[docs/settings.md](../../docs/settings.md#gcodedrilling).

### `fanuc-subprograms.json`

`M98 P30100` means "program 0100, three times" on a Fanuc and "program
30100" on a Haas. The default, `"refuse"`, expands neither when both could be
meant: in `fanuc-subprograms.nc` the call is skipped as `Subprogram` with
`why` `Ambiguous`. `"split"` reads it as Fanuc does, and the body runs three
times (`summary.subprograms.calls` is 3); `"whole"` reads it as Haas does.

### `lathe.json`

A lathe needs `"type": "Lathe"` and a turning dialect, `fanuc-turn`; a
milling dialect is refused, because `G90`, `G92` and the feed codes mean
other things on a lathe. `diameter: true` reads X as a diameter.
`tool_offset_digits: 2` reads `T0303` as tool 3 with offset 3. `tools` is the
offset table: the tip number and nose radius are passed on for drawing the
insert, and an offset the program uses that the table lacks is a
`ToolNotInTable` finding. `travel` is `[[x_min, x_max], [z_min, z_max]]`,
X as a radius.

### `inch.json`

ncpath converts no units: the output is in the program's units, and so must
the settings be. For an inch program, `tol`, `min_move`, the rapid rates, the
machine's centres and travel and `max_linear_speed` are in inches here. The
defaults are millimetres: with them `tol` would be 0.01 inch, a quarter of a
millimetre. Degrees stay degrees.

### `quiet-lint.json`

`diagnostics.ignore` lists the lint codes not to report. `inch.nc` moves
before it starts the spindle, a `cutting-without-spindle` warning that this
file hides. A misspelt code is an error that lists the valid ones;
`"enabled": false` turns the lint off entirely.
