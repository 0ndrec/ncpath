# Settings

Everything that depends on the machine or the control lives in the settings;
nothing is hard-coded. Settings are a JSON file passed with `-s`:

- missing fields take their defaults, so a file can be as small as `{}`;
- objects merge with the defaults field by field, lists replace them whole
  (`"program_end": ["M30"]` leaves `M30` the only program end);
- `machine` and `rapid` are chosen by their `type`, and the defaults belong
  to the default type only: a `TableTable` machine needs `tilt`, `rotary`,
  `tilt_range` and `travel`, a `Dogleg` rapid needs `rates`;
- an unknown field is an error (a typo never passes silently);
- the whole file is validated before the program is read; the error names the
  field, for example `gcode: arc_radius: 'X' is an axis letter`.

[Examples](../examples/settings/README.md), each tested, show one setting
at a time and what it changes in the output.

`ncpath --print-settings` prints the complete effective settings;
[`schema/settings.schema.json`](../schema/settings.schema.json) describes every
field and works for editor completion.

## Top level

| field | default | meaning |
|---|---|---|
| `dialect` | `{"builtin": "fanuc-mill"}` | how nclex parses the program |
| `gcode` | Fanuc milling | which codes mean what, which letters carry which words |
| `initial` | see below | machine state before the first line |
| `tol` | `0.01` | largest chord deviation from an arc, program units; a chord spans a quarter turn at most |
| `angle_step` | `1.0` | degrees of rotary motion per pose |
| `arc_radius_tolerance` | `0.0005` | how much R may be below half the chord before the arc is rejected |
| `min_move` | `1e-9` | movements below this count as zero |
| `max_poses_per_segment` | `100000` | a block needing more poses is skipped (`TooManyPoses`), never coarsened |
| `rapid` | `{"type": "Linear"}` | how G0 is built |
| `machine` | Doosan DVF 5000 | kinematics, limits and travel |
| `checks` | see below | analysis thresholds |
| `diagnostics` | see below | which of nclex's lint diagnostics to report |

## `dialect`

```json
{ "dialect": { "builtin": "haas-mill" } }
{ "dialect": { "file": "dialects/shop.json" } }
```

Built-in dialects: `fanuc-mill`, `fanuc-turn`, `haas-mill`, `siemens-iso`,
`generic-iso`. A file is an [nclex](https://crates.io/crates/nclex) dialect file
in JSON (format 2), for example one that extends a built-in:

```json
{ "format": 2, "name": "shop", "base": "fanuc-mill", "base_revision": 6 }
```

`base_revision` must match the nclex release ncpath is built with (6 for `fanuc-mill` and `haas-mill` since nclex 0.7.4); nclex reports
the expected value if it does not. A relative path is resolved against the
directory of the settings file. Codes named in `gcode` that the dialect does not
know are added to it.

The names a macro variable may have without brackets are a key of the file too,
`"variable_names": ["_OFSX", "_OFSZ"]`: see
[named variables](macros.md#named-variables). ncpath follows macros under a
dialect file only with `gcode.macros` at `true`.

A dialect is refused when ncpath could not follow it: it has incremental
addresses (`U` moving `X`), or a code whose axis words it says are not a move
(`no-move`, `set-position`) is missing from the `gcode` setting that handles
it: `dwell`, `data_setting`, `shifts` or `transforms`. The message names the
code and the setting.

A code that the dialect says is a `call`, such as a cycle of the machine's own,
needs no setting: it is a call that cannot be expanded, reported as
`Subprogram`, and every position is lost after it.

## `gcode`

Codes are strings: `"G43.4"`, `"M98"`. Letters are single uppercase characters.

| field | default | meaning |
|---|---|---|
| `linear_axes` | `["X","Y","Z"]` | linear axis letters |
| `arc_centre`, `arc_radius` | `["I","J","K"]`, `"R"` | arc words |
| `arc_other_words` | `["L","P","Q"]` | words that change an arc on some controls (a number of turns, a radius that grows): an arc with one is skipped as `ArcWords`. Empty: they are ignored |
| `tcp.angles` | `["G43.4"]` | TCP, axis from rotary angles |
| `tcp.vector` | `["G43.5"]` | TCP, axis from a vector |
| `tcp.cancel` | `["G49","G43","G44"]` | leaves TCP |
| `tcp.vector_words` | `["I","J","K"]` | tool axis vector letters |
| `tilted_plane.set` | `["G68.2"]` | tilted plane in part coordinates |
| `tilted_plane.incremental` | `["G68.4"]` | tilted plane inside the current one |
| `tilted_plane.cancel` | `["G69"]` | leaves the tilted plane |
| `tilted_plane.tool_axis_control` | `["G53.1"]` | turns the axes to the plane |
| `tilted_plane.origin_words`, `angle_words` | `X Y Z`, `I J K` | plane origin and Euler angles |
| `tilted_plane.euler_order` | `["Z","X","Z"]` | rotation axes of the Euler angles, in order |
| `tilted_plane.method_word` | `"P"` | a block where it is not 0 is skipped: only Euler angles are supported |
| `work_offsets.codes` | `G54`-`G59` | work coordinate systems |
| `work_offsets.extended`, `number_word` | `["G54.1"]`, `"P"` | numbered systems |
| `work_offsets.axes` | `[]` | the control's axes in its own order, the order of the offset variables and of `data`'s axis words; empty: X, Y, Z, then the machine's tilt and rotary axes |
| `work_offsets.variables` | FANUC's, see below | the macro variables that hold the work offsets; `null` for none |
| `work_offsets.data` | `G10 L2` / `L20`, see below | the data setting that writes a work offset; `null` skips every data setting |
| `macros` | `null` | macro variables and expressions ([macro variables](macros.md)): `true` follows them, `false` does not read them, `null` follows them under `fanuc-mill`, `fanuc-turn` and `haas-mill`; the output's `settings` say which it was |
| `system_variables` | `[[1000, null]]` | the control's own macro variables, as ranges `[first, last]`, `null` for no last: a write to one is reported as `SystemVariable`, unless ncpath follows it (`work_offsets.variables`). `[]` reports none |
| `unread_g_code` | all: `Motion`, `Plane`, `Distance`, `Units`, `WorkSystem`, `Shifts`, `Tcp`, `Transforms`, `CycleReturn`, `FeedMode`, `SpeedMode`, `CutterComp` | what a `G` word whose value is not known (`G#1`) may have changed. Each is unknown after it until the program gives it by a code of its own, and a block that needs it is skipped as `ModeNotKnown` ([which codes, and what is skipped](skipped-blocks.md#modes-after-a-g-code-that-is-not-read)). Leave out only what such words in your programs are known not to change: `["WorkSystem"]` where `G#1` always selects a work offset. The positions are lost with `[]` too |
| `program_end` | `M30 M2 M99` | no lines are read after it |
| `subprogram_call` | `M97 M98 M198 G65` | a call: expanded when it is in `subprograms` and can be followed exactly, otherwise skipped with all positions lost |
| `subprograms` | see below | which calls are expanded and how |
| `dwell` | `G4` | axis words are time, not motion |
| `data_setting` | `G10 G11` | offset data: skipped (`OffsetData`), except a work offset written by `work_offsets.data` |
| `machine_coordinates` | `G27 G28 G29 G30 G53` | moves outside the work system; the axes mentioned are lost |
| `probe` | `G31` | probing; the axes mentioned are lost |
| `shifts` | see below | work coordinate shifts (`G52`, `G92`), followed exactly |
| `transforms` | see below | coordinate transforms ncpath does not model |
| `turning_axes` | `["U","W"]` | lathe-only axis letters: on a milling machine a program that moves one, or a turning dialect (default plane ZX) with one as an axis, is refused. Empty turns the check off, for a mill with such axes. A dialect with incremental addresses (`U` for `X`) is refused on a mill either way. Not used on a lathe |
| `turning` | see below | the codes of a lathe, read only when `machine.type` is `Lathe` |
| `drilling` | see below | drilling cycles of a mill (`G81`, `G83` ...): off by default |

### `gcode.work_offsets`

A block in a work system other than the first of `codes` (`G54`) is drawn in
`G54`'s coordinates, shifted by the difference of the two offsets, along each
axis where that difference is known; along the others it lies in its own
system, as `modal.offset` (`null`) says. The difference comes from
`initial.work_offsets` and from what the program writes to the offset
variables (under macros) or by `data`. The rotary part turns the table: a
program that indexes A by its `G59` offset (`#5324=#5224+90.` then
`G59 G0 A0.`) turns the table by 90°. Offsets are not applied on a lathe,
under a tilted plane or TCP (a block with a known offset there is skipped as
`Transform`), and along a linear axis in units other than the path's.

```json
{ "gcode": { "work_offsets": {
  "axes": [],
  "variables": {
    "stride": 20,
    "external": 5201,
    "first": 5221,
    "extended": [ { "numbers": [1, 48], "first": 7001 },
                  { "numbers": [49, 300], "first": 14961 } ],
    "older": { "first": 2500, "axis_stride": 100, "axes": 4 }
  },
  "data": { "code": "G10", "type_word": "L", "system_word": "P",
            "systems": 2, "extended": 20 }
} } }
```

| field | meaning |
|---|---|
| `variables.stride` | variables per system: axis `i` (from 0, in the order of `axes`) of a system that begins at `v` is `v + i` |
| `variables.external` | the first variable of the external offset, which adds to every system; once the program writes it, no difference is known. `null`: none |
| `variables.first` | the first variable of the first of `codes`; the next system begins `stride` later |
| `variables.extended` | the first variables of the numbered systems of the first `extended` code, by number ranges; the system `n` of a range begins at `first + stride * (n - numbers[0])` |
| `variables.older` | older numbers of the same variables: axis `i` of system `s` (0 the external offset, 1 the first of `codes`, …) is `first + axis_stride * i + s`, for the first `axes` axes; `null` for none |
| `data.code`, `type_word`, `system_word` | the data setting and its words: FANUC's `G10 L2 P…` |
| `data.systems` | the type for the external offset (`P0`) and the systems of `codes` (`P1` the first) |
| `data.extended` | the type for the numbered systems of the first `extended` code (`G10 L20 P3` is `G54.1 P3`); `null` for none |

Values written by `data` are set under `G90` and added under `G91`, and are
followed only under macros (`gcode.macros`), whose variables hold them. A
control with other numbers is described by its own values here; one without
offset variables by `"variables": null`, with the offsets in
`initial.work_offsets`.

### `gcode.subprograms`

A call listed here is replaced by the lines of the called body, up to and with
its return, as many times as it repeats. nclex then reads the expanded lines as
one program, so modal state passes into the body and back as on the control: a
`G91` before the call holds in the body, a feed set in the body holds after
it. Every block in the output keeps its line in the file and the lines of the
calls it runs inside (`calls`). The rules are from Haas's pages for `M97`,
`M98` and `M99`; Fanuc's manuals are not public, so `packed_repeat` leaves the
choice to you.

| field | default | meaning |
|---|---|---|
| `call` | `["M98"]` | call of a program of the same file by its number: `M98 P100` runs `O100` (or `O0100`, `O00100`) |
| `local_call` | `["M97"]` | call of a block of the same program by its number: `M97 P100` runs from `N100` |
| `return` | `["M99"]` | the end of a called body. In the main program it is the program end, as `program_end` says |
| `number_word` | `"P"` | the word with the program or block number |
| `repeat_word` | `"L"` | the word with the repeat count; `null` for none |
| `packed_repeat` | `"refuse"` | how a `call` number of more than four digits is read. `"split"`: the last four digits are the program, the ones before the repeat count (`P30100`: `O0100` three times; Fanuc). `"whole"`: the number is the program (`O30100`; Haas). `"refuse"`: whole, unless the last four digits name a program of the file too; then the call is not expanded (`Ambiguous`) |
| `max_depth` | `10` | calls inside one another; a deeper one is not expanded. A limit of ncpath, not of a control |
| `max_lines` | `1000000` | lines read from called bodies, each repetition counted. A call that would go over it, with the calls inside it, is not expanded at all: a few levels of `L99` would make billions of lines. Each line read can become a segment, and a million segments take about 1.5 GB of memory (see [Memory](#memory)) |

A call is expanded only when it can be followed exactly. Otherwise it is skipped
as before, with all positions lost, and the skipped block says why (`why`, see
[Skipped blocks](skipped-blocks.md#subprogram-calls)). Calls in
`subprogram_call` but in neither list (`G65`, `M198`) are never expanded.
Lint diagnostics are of the program as written, not of the expanded lines.

### `gcode.shifts`

A shift moves every work system (`G54`...) alike and stays when another is
selected; setting one moves no axis. Positions are kept in the work system:
an absolute word `X10.` under a shift of 5 ends at 15, an incremental one
moves by its value. Each segment has the shift it was drawn with in
`modal.shift`. The rules are FANUC's (0i-F descriptions, B-64602EN, 5.18.3 and
5.19) and Haas's, axis by axis:

| field | default | meaning |
|---|---|---|
| `local` | `["G52"]` | local shift: each axis named gets the value as its shift, replacing the one before, in `G91` too; the axes not named keep theirs. `G52 X0` cancels it on X |
| `preset` | `["G92"]` | preset: the tool, where it is, gets the position given, and the local shift of each axis named is cancelled; the axes not named keep both their shifts. Without axis words (`G92 S3000`, a speed limit) nothing is shifted |
| `preset_cancel` | `["G92.1"]` | work system preset (`G92.1 X0`): the axes named lose every shift, local and preset; the others are not touched, and without axis words nothing is |

A preset where the position of an axis is unknown (`G92` after `G28`)
begins a system of its own along it, as a work system whose offset is
unknown: the tool is at the position given, the blocks after it lie in that
system, and `modal.wcs` names the code. A preset or local shift given by an
incremental address (`G50 U10.` on a lathe) makes the shift unknown, as
controls read it differently: absolute moves along that axis are then skipped
as `UnknownShift` until the shift is known again. A system of its own is a
`NewSystem` finding: the path before it and after it are drawn in one scene
but are not placed relative to each other. A program starts with no shift, as after a reset; a control
may keep a shift past the program end (FANUC parameter 1202#3 for `G52`; `G92`
until power-off on a Haas), so a program that relies on one from before needs
it set again. How a shift combines with a tilted plane or TCP differs between
controls: such moves are skipped as `Transform`.

### `gcode.turning`

Read only when the machine is a `Lathe`, and there before every other list:
on a lathe `G92` is a threading cycle, not a preset, and `G50` a preset, not
the end of scaling. The defaults follow FANUC's G code system A, as nclex's
`fanuc-turn` does.

| field | default | meaning |
|---|---|---|
| `cycles` | `G70`-`G76`, `G90`, `G92`, `G94` | turning, threading and grooving cycles, not expanded: skipped as `CannedCycle`, and so are the blocks after while the cycle stays modal (`G90 X..` then `X..`). Their words are cycle parameters (`U` in `G71 U1.5 R0.5` is a depth of cut). Where the tool is after a cycle is unknown |
| `contour_cycles` | `G71 G72 G73` | cycles that cut a contour given by sequence numbers (`G71 P100 Q200`): the blocks from the cycle to the one numbered `Q` are the cycle's data and are skipped with it as `CannedCycle`, since the control runs on after the last of them. If no block with that number follows, only the cycle block is skipped |
| `contour_end` | `"Q"` | the word with the sequence number of the contour's last block |
| `threading` | `G32 G34` | threading, modal: each block skipped as `Threading` until another motion code; the tool ends where the block says |
| `preset` | `["G50"]` | preset, as `shifts.preset` (`G92` on a mill): `G50 X200. Z100.` gives the tool that position; `G50 S2500`, a speed limit, shifts nothing, and `G50` alone cancels the scaling of `transforms` |
| `surface_speed` | see below | how `S` is read under constant surface speed (`G96`) |

`gcode.turning.surface_speed`; what comes of it is in
[Constant surface speed](#constant-surface-speed):

| field | default | meaning |
|---|---|---|
| `mm` | `1000` | path units per minute in one unit of `S` in a millimetre program: `S` in metres per minute |
| `inch` | `12` | the same in an inch program: `S` in feet per minute |
| `axis_word` | `"P"` | the word of the `G96` block that says which axis gives the diameter (`G96 S200 P1`); `null`: there is none, and it is X |
| `axis_values` | `[0, 1]` | the values of `axis_word` that mean X; with another the revolutions are unknown |

The codes themselves (`G96`, `G97`, the limit `G50 S`) are those of the
dialect with the effects `speed-surface`, `speed-rpm` and `speed-limit`.

### `gcode.drilling`

Drilling cycles of a milling machine. **Off by default** (`expand: false`):
the cycles are then skipped as `CannedCycle` with `why: "Disabled"`, as in
0.3. When on, the moves were worked out from FANUC's description of the
0i-F cycles but are not yet checked against a control, so turn it on for a
control that does what is described here. Not read on a lathe.

| field | default | meaning |
|---|---|---|
| `expand` | `false` | build the cycles listed in `cycles` |
| `cycles` | see below | each cycle code with what it does; a code the dialect does not know as a canned cycle is an error |
| `return_initial`, `return_r` | `["G98"]`, `["G99"]` | return to the initial level or to the R level after each hole |
| `default_return` | `"Initial"` | the return level before the program selects one (`Initial` or `R`) |
| `r_word`, `peck_word`, `dwell_word`, `repeat_word` | `"R"`, `"Q"`, `"P"`, `"K"` | the R level, the depth of each peck, the dwell, the number of repetitions (Haas: `"L"`) |
| `peck_clearance` | `null` | how far above the depth reached `G83` comes back in at rapid before the next peck (FANUC parameter 5115); `null` skips such cycles (`PeckParameter`) |
| `peck_retract` | `null` | how far `G73` backs out after each peck (FANUC parameter 5114); `null` skips such cycles |
| `other_words` | `G M N O F S T H D` | other words a cycle block may have, which do not change its path; any other word keeps the cycle skipped (`UnknownWord`) |

`cycles` maps a code to one of:

| kind | default code | the moves at each hole, after the rapid to the R level |
|---|---|---|
| `Drill` | `G81` | feed to the bottom, rapid out |
| `DrillDwell` | `G82` | as `Drill`; the dwell is not drawn |
| `Peck` | `G83` | feed `Q` deeper, rapid out to R, rapid in to `peck_clearance` above the depth reached, and again until the bottom; rapid out |
| `HighSpeedPeck` | `G73` | feed `Q` deeper, rapid back `peck_retract`, and again until the bottom; rapid out |
| `Bore` | `G85` | feed to the bottom, feed out to R (then rapid to the initial level under `G98`) |
| `BoreDwell` | `G89` | as `Bore`; the dwell is not drawn |
| `BoreSpindleStop` | `G86` | as `Drill`; the spindle stop does not change the path |

Tapping (`G84`, `G74`), fine boring (`G76`), back boring (`G87`) and `G88`
are not listed, and stay skipped (`why: "NotListed"`).

How a hole is built:

- Each block in the cycle mode drills one hole (or `K` holes): a rapid to
  X Y at the current height, a rapid to the R level, the moves of the
  table above, and the return. A block with no axis word drills nothing,
  unless it gives `R`, `Q` or `K`: then it is skipped (`NoAxisWord`), as
  controls differ.
- The **initial level** is Z when the cycle mode began (after `G80` or
  another motion code); changing from one cycle to another keeps it, and so
  are `R`, `Z` and `Q` kept until given again.
- In `G90`, `R` and `Z` are positions, shifted like Z by the `G52` or
  `G92` in force at each hole (the words of a `G52` block in the cycle mode
  are its shift, not cycle data). In
  `G91`, `R` is the distance from the initial level, `Z` the distance from
  the R level, and X Y move by their value before each repetition. A level
  given in one mode and used in the other is skipped (`DistanceChanged`).
- After the cycle (`G80`) the tool is where the last return left it.
- Each move is a segment of its own with the block's `line` and `cycle`
  set to the code (see [Output format](output-format.md#segments)). Under a
  tilted plane (`G68.2`) the moves are along the plane's Z.

A cycle is skipped, with the reason in `why`, if: a word other than G M N O
F S T H D, the linear axes and the cycle's words is given (`UnknownWord`,
with `word`: `I`, a rotary axis, or `Q` in a cycle that does not peck); `R`,
`Z` or `Q` was never given (`MissingWord`); the plane is not `G17`
(`Plane`); TCP is on (`Tcp`); the R level is above the initial level or not
above the bottom, or `peck_clearance` / `peck_retract` is greater than `Q`
(`Levels`); the tilted plane changed during the cycle (`PlaneChanged`); `K`
is not a whole number from 1 to 9999 (`Repeat`); or a position it needs is
unknown (`UnknownPosition`). See [Skipped blocks](skipped-blocks.md).

```json
{ "gcode": { "drilling": { "expand": true, "peck_clearance": 0.5, "peck_retract": 0.25 } } }
```

### `gcode.transforms`

While a transform is active, motion blocks are skipped (reason `Transform` or
`Subprogram`). Each rule:

| field | meaning |
|---|---|
| `set`, `cancel` | codes that activate and cancel it |
| `cancel_takes_axes` | the axis words beside a `cancel` code belong to it (`G50.1 X0`: the axis whose mirror it cancels). The transform is active until every axis its `set` codes named is cancelled, or a `cancel` code comes without axis words, which cancels all of them; after a `G` word that is not read, every axis of the machine counts. `false`, the default: they are a move in the same block (`G69 G0 Z50.`), built if the transform is not active and otherwise skipped as `Transform` |
| `lost` | `Linear` or `All`: which positions are lost when it changes |
| `needs_axes` | only a block with axis words activates it |
| `zero_cancels` | a block whose linear axis words are all zero cancels it |
| `report_as` | `Transform` or `Subprogram` |

Defaults: `G68`/`G69`, `G51`/`G50`, `G51.1`/`G50.1` (with
`cancel_takes_axes`), `G12.1`/`G13.1`, and modal macros `G66`/`G66.1`/`G67`. A code may not be both a shift and a
transform.

Validation rejects letters used twice (an axis letter as an arc word, a rotary
axis letter that clashes with X Y Z), reserved addresses (`G M N O F S T H`),
Euler axes other than X Y Z, negative code numbers and transforms without a
`set` code.

## Numbers

Every number in the settings is 0, or between 1e-9 and 1e9 in magnitude; a
settings file with another is refused, and the error names the field.
Program numbers have at most 18 digits (nclex), so with these bounds every
length, time and speed ncpath computes is a finite number.

## Memory

ncpath builds the whole path before it writes it, NDJSON too: about 1.5 KB
of memory for each segment, more for a segment with many poses, and the
output is about a third of that. A program of a million moves needs about
1.5 GB; the browser demo, a 32-bit WebAssembly program, has at most 4 GB.
A program that expands to more than `gcode.subprograms.max_lines` lines is
not expanded (see [`gcode.subprograms`](#gcodesubprograms)).

## Units

ncpath converts no units. The output is in the program's units
(`modal.units`), and so are the lengths in the settings: `tol`, `min_move`,
`initial.position`, the machine's centres, travel and nose radii, the rapid
rates and `checks.max_linear_speed`. An inch program (`G20`) needs settings
in inches; the defaults are millimetres.

The path keeps the units of its first move or shift. A program that changes
units after it (`G20` after moves in `G21`) is not converted: its moves in
the other units are skipped as `UnitsChanged` and lose the axes they move,
a shift given in the other units is unknown, and a feed given in them is not
a feed (`null`) until `F` is given again. A change before the first move,
or back and forth between moves without moving, is free.

## `initial`

| field | default | meaning |
|---|---|---|
| `wcs` | `"G54"` | work coordinate system before the first line |
| `position` | `[null, null, null, null, null]` | `[X, Y, Z, tilt, rotary]`; `null` is unknown. On a lathe X is as the program gives it (a diameter), and the axes it does not have are 0 |
| `unused_axes_zero` | `true` | axes the program never mentions stand at 0 |
| `work_offsets` | `{}` | work offsets as set on the control, by system (`"G54"`, `"G55"`, `"G54.1 P3"`): `[X, Y, Z, tilt, rotary]` in the units of the path, `null` unknown. Only differences count: give `G54` with the others for a system's difference to it (see [`gcode.work_offsets`](#gcodework_offsets)) |

With an unknown start, the first move of an axis is skipped (`UnknownPosition`):
ncpath does not know where it starts. Give `position` when you know where the
machine is, for example after a tool change at a fixed position.

## `rapid`

```json
{ "rapid": { "type": "Linear" } }
{ "rapid": { "type": "Dogleg", "rates": [36000, 36000, 36000, 3000, 3000], "tcp": false } }
```

`Linear` builds G0 as a straight line in program coordinates, like G1.
`Dogleg` moves each machine axis at its own rapid rate (`[X, Y, Z, tilt,
rotary]`, units and degrees per minute) until it arrives, like Fanuc
non-linear positioning, without acceleration. `tcp: true` uses the dogleg
under TCP too; many controls move G0 along a straight tip line under TCP.

## `machine`

```json
{
  "machine": {
    "type": "TableTable",
    "tilt":   { "letter": "B", "dir": [0, -1, 0], "centre": [0, 0, 50] },
    "rotary": { "letter": "C", "dir": [0, 0, -1], "centre": [0, 0, 0] },
    "tilt_range": [-30, 110],
    "rotary_range": null,
    "travel": [[-350, 275], [-225, 225], [-400, 0]]
  }
}
```

`dir` follows the right-hand rule for a positive angle; `centre` is a point on
the axis in machine coordinates at zero angles. The centres matter only for
blocks without TCP. See [Kinematics](kinematics.md) for the model and its
requirements.

A two-axis lathe needs a turning dialect, such as `fanuc-turn`:

```json
{
  "dialect": { "builtin": "fanuc-turn" },
  "machine": {
    "type": "Lathe", "diameter": true, "tool_direction": [1, 0, 0], "travel": null,
    "max_spindle_speed": null, "tool_offset_digits": null,
    "tools": [ { "offset": 3, "tip": 3, "nose_radius": 0.4, "insert_angle": 55 } ]
  }
}
```

| field | default | meaning |
|---|---|---|
| `diameter` | `true` | X words and their incremental address `U` give the diameter (diameter programming); `I` and `R` are radii either way. False: X is a radius |
| `tool_direction` | `[1, 0, 0]` | unit vector from the tool tip towards the holder, given as the tool axis of every pose |
| `travel` | `null` | `[[x_min, x_max], [z_min, z_max]]`, X as a radius; `null` is not checked |
| `max_spindle_speed` | `null` | the most revolutions per minute the spindle turns at under constant surface speed, whatever the program allows; `null`: only the program's `G50 S` counts |
| `tool_offset_digits` | `null` | how many of the lowest digits of a `T` word are the offset number, as FANUC parameter 5002#0 sets it: `T0303` is tool 3 with offset 3 (`modal.tool` 3, `modal.length_offset` 3). `null`: the dialect's, and 2 if it has none; `0`: the whole word is the tool number |
| `tools` | `[]` | the tools by offset number, as the control's offset table gives them; empty is not checked. Each: `offset`; `tip`, the imaginary tool tip number (below); `nose_radius`; `insert_angle`, the included angle of the cutting corner in degrees (80, 55, 35 rhombic, 60 triangle, 90 square), `null` for round or unknown, for drawing only |

The tip number says where the programmed point lies from the nose centre,
as FANUC numbers it: 1 (+X +Z), 2 (+X -Z), 3 (-X -Z), 4 (-X +Z) at the
corner of the square around the nose, one nose radius along each axis;
5 (+Z), 6 (+X), 7 (-Z), 8 (-X) one nose radius along that axis; 0 and 9 the
centre itself. Turning outside towards the chuck is usually 3, boring 2.
The path is the programmed point; ncpath does not apply nose radius
compensation (`G41`, `G42`), and the table does not change the path: it is
passed on for a simulator to draw the insert, and an offset the program
uses that the table lacks is a `ToolNotInTable` finding.

The path is the profile the tool tip follows: `tip` is `[radius, 0, z]`, the
same in machine coordinates, and the rotary angles are 0. `U` and `W` (the
dialect's incremental addresses) move X and Z by their value, whatever the
distance mode; a block with both `X` and `U` is skipped as
`AbsoluteAndIncremental`. `initial.position` gives X as the program would, as
a diameter. Y and C (and their addresses `V`, `H`) are axes of the dialect a
two-axis lathe does not have: their moves are skipped as `ForeignAxis`, so
milling with live tools is not drawn. The feed per revolution (`G99`) becomes
units per minute through S under `G97`, and through the diameter under `G96`
(below). Where X is a
diameter, nclex's checks `arc-r-too-small` and `arc-radius-mismatch` are not
run: they measure the chord with X as a radius. ncpath's own radius check
(`ArcRadiusTooSmall`) reads X right.

### Constant surface speed

Under `G96 S200` the spindle turns at `1000 * 200 / (pi * D)` revolutions per
minute, or `12 * S / (pi * D)` in an inch program, and at no more than the
limit. `D` is the diameter of the programmed point in the program's
coordinates, so `G50 X` moves it. In a block along Z the revolutions stay the
same; in a facing cut, a taper or an arc they change with X, and under feed
per revolution the feed changes with them. The time is the exact integral
over each straight step (an arc is its chords).

The limit is the lower of the program's (`G50 S3000`) and
`max_spindle_speed`. The revolutions, a feed per revolution and the time are
`null`, not guessed, where

- neither limit is given: nothing says where the revolutions stop towards the
  centre. Give `max_spindle_speed` for programs without `G50 S`;
- `S` or the program's limit is not known: a value not read, `G50 S0`, `G96`
  again without a new `S`, an `S` given in other units;
- `G96` names another axis (`axis_word`);
- `G52` shifts X: whether the control takes the diameter with it is not
  assumed;
- the tool cuts beyond the centre (X below 0) by more than the radius where
  the limit holds. Facing a little past the centre is known: the spindle is
  at the limit there.

For a rapid the revolutions are not stated: controls differ in whether they
follow X there or change once for the end of the block. The rules were taken
from the usual description of `G96` and are not yet checked against a control.

## `checks`

| field | default | meaning |
|---|---|---|
| `pole_zone` | `5` | \|tilt\| at most this counts as near the pole, degrees |
| `pole_swing` | `20` | rotary swing per block near the pole that is reported |
| `angle_change_limit` | `130` | largest rotation per block |
| `frame_tolerance` | `0.01` | allowed tilted plane / rotary angle disagreement, degrees |
| `dither_amplitude`, `dither_count` | `0.01`, `5` | reversals smaller than this, this many in a row |
| `max_rotary_speed` | `null` | `[tilt, rotary]` degrees per minute; `null` turns the check off |
| `max_linear_speed` | `null` | units per minute |
| `work_offset` | `null` | G54 origin in machine coordinates; needed for `TravelLimit` |
| `tool_length` | `0` | added to machine Z for travel checks |
| `limit_tolerance` | `1e-6` | how far past a limit is still fine |

## `diagnostics`

| field | default | meaning |
|---|---|---|
| `enabled` | `true` | run nclex's lint on the program; `false` gives no diagnostics (counts all zero) |
| `ignore` | `[]` | codes not to report, such as `["tool-not-changed", "speed-without-spindle"]`. Each must be a code of nclex's lint: a misspelt one is an error that lists the codes |

See [Output format](output-format.md#diagnostics) for what they mean.

## Examples

[`examples/settings`](../examples/settings/README.md) has a file for each
common case, with a program to run it on: a known start position, dogleg
rapids, speed and travel checks, finer arcs, a Haas with an A/C trunnion,
machine M codes through a dialect file, Fanuc's `M98 P30100`, a lathe with
its tool table, an inch program and a quieter lint. A test runs every one
and checks the effect its page describes.
