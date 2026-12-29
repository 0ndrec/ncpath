# Skipped blocks

A skipped block is one that could have moved the machine but that ncpath did
not build, because the geometry would not be exact. Every skipped block is
listed in `skipped` with its line, text and a `reason`. A gap in the path is
always explained; there are no silent gaps.

## How positions are tracked

ncpath keeps its own position for each axis `[X, Y, Z, tilt, rotary]` in
program coordinates, from the axis words of motion blocks and G90/G91. It
does not take positions from nclex, because nclex treats axis words in service
blocks (G4 dwell, G10, G52, G65 arguments, G68, G92 ...) as motion.

A position is **known** or **unknown**. It becomes unknown when something
moves the axis in a way ncpath does not model, and becomes known again when an
absolute axis word sets it. A move needs both its start and its end; if either
is unknown along any axis, the block is skipped with `UnknownPosition` and the
end is remembered if it is now known. So after a position is lost, exactly one
move is skipped: the one that brings the axis back to a known place.

| event | positions lost |
|---|---|
| program start | as in `initial.position` (axes the program never mentions are 0 with `unused_axes_zero`) |
| tilted plane set or cancelled (`G68.2`, `G68.4`, `G69`) | X Y Z |
| machine coordinate move (`G28`, `G53`, ...) | the axes it mentions, all if none |
| probing (`G31`) | the axes it mentions |
| subprogram or macro call that is not expanded (`G65`, an `M98` that cannot be followed) | all |
| canned cycle | Z, and X Y when given incrementally |
| transform set or cancelled | per rule: X Y Z or all |
| tool axis control (`G53.1`) | none: the angles come from inverse kinematics; lost only if there is no solution |
| a move in other units than the path's (`UnitsChanged`) | the axes it moves |
| a word whose value is not known, a macro variable or an expression (`ValueNotRead`) | the axes it names, X Y Z in a cycle, all for a `G` code |

## Reasons

| reason | fields | what happened | what to do |
|---|---|---|---|
| `UnknownPosition` | `axes` | the start or end along these axes is unknown | expected once after each event above; set `initial.position` for the program start |
| `CannedCycle` | `code`, `why`, `word` | a canned cycle (`G81` ...; on a lathe `G70`-`G76`, `G90`, `G92`, `G94`) that was not built, and why: `Disabled` (`gcode.drilling.expand` is off, the default), `NotListed` (tapping, fine boring ...), `Turning` (a lathe cycle), or a reason the cycle could not be followed exactly (`UnknownWord` and `MissingWord` with `word`, `NoAxisWord`, `Plane`, `Tcp`, `UnknownPosition`, `Levels`, `DistanceChanged`, `PlaneChanged`, `PeckParameter`, `Repeat`; see [`gcode.drilling`](settings.md#gcodedrilling)). On a lathe the contour blocks of `G71`-`G73` (from the cycle to the block numbered `Q`) are skipped with the cycle | the holes and turning passes are not drawn. The next move is skipped too (`UnknownPosition`) |
| `Threading` | `code` | threading (`G32`) on a lathe, modal | the thread is not drawn; the tool ends where the block says |
| `UnitsChanged` | `units` | a move in other units (`Mm`, `Inch`) than the path's, which are those of its first move or shift: ncpath does not convert (see [Units](settings.md#units)) | keep one unit in a program; the axes moved are unknown after it |
| `AbsoluteAndIncremental` | `axes` | a block gives an axis both absolutely and by its incremental address (`X` and `U`): controls differ in which they take | fix the block; the axis is unknown after it |
| `ArcWithoutCentre` | | an arc with neither R nor a centre word in its plane | the program is wrong for the active plane |
| `ArcRadiusTooSmall` | | R is below half the chord by more than `arc_radius_tolerance` | the control would alarm; check the program |
| `TooManyPoses` | `needed`, `limit` | the block needs more poses than `max_poses_per_segment` | raise the limit, or `tol` / `angle_step` |
| `MachineCoordinates` | `code` | a move in machine coordinates or via the reference point | expected; the next move is skipped too (`UnknownPosition`) |
| `Probe` | `code` | a probing move: where it stops is unknown | expected |
| `Subprogram` | `code`, `why` | a subprogram or macro call that was not expanded, or motion under a modal macro (`G66`) | see [below](#subprogram-calls) |
| `ValueNotRead` | `words` | a word whose value ncpath does not know: a macro variable or an expression it cannot compute (`G0 X#500` before the program writes `#500`; any under a dialect without FANUC macros, see [macro variables](macros.md)), or a number out of range | the block is not drawn; the axes it names are unknown after it (every axis for a `G` code, X Y Z in a cycle; a call is `Subprogram`), and the feed for an `F` word until the next readable one |
| `Transform` | `code` | motion while a transform ncpath does not model is active (`G68`, `G51`, `G51.1`, `G12.1`, or a tilted plane given other than by Euler angles), or under a shift (`G52`, `G92`) with a tilted plane or TCP | the path under it is not drawn |
| `UnknownShift` | `code`, `axes` | an absolute move along axes whose work coordinate shift is unknown: `code` set it by an incremental address (`G50 U10.`), which controls read differently (see `gcode.shifts` in [Settings](settings.md#gcodeshifts)) | set the shift with an absolute value |
| `ToolAxisControl` | `angles` | `G53.1` turns the rotary axes to the plane; the turn itself is not drawn | informational: `angles` are the resulting `[tilt, rotary]`, or `null` if unreachable |
| `OffsetData` | `code` | `G10` / `G11` data setting other than a work offset ncpath follows (`gcode.work_offsets.data`) | tool offsets and parameters written by the program are not applied |
| `SystemVariable` | `variables` | the block writes these variables of the control (`#2001=…`, `#3000=1`; `gcode.system_variables`), or may write them under a condition not known; work offsets ncpath follows are not reported. The block may be drawn too, if it also moves | what the write does on the control (a tool offset, a parameter, an alarm) is not applied; no position is lost. Correct `gcode.system_variables` if your control has common variables there |
| `ForeignAxis` | `axes` | a move of an axis of the dialect the machine model does not have (`A` on a B/C table) | the block is not drawn; the other axes in it end where it says, later blocks are built as if these axes had not moved. Use a machine model with these axes, or accept the gap |

## Subprogram calls

An `M98` (program of the same file) or `M97` (block of the same program) is
expanded when ncpath can follow it exactly. When it cannot, the call is
skipped as `Subprogram` and `why` says what stopped it:

| `why` | the call | what to do |
|---|---|---|
| `NotExpandable` | is a macro call (`G65`, whose words are arguments), a call of a program outside the file (`M198`), or motion under a modal macro (`G66`) | ncpath does not run macros |
| `Arguments` | has no number word, a number or repeat count that is not a whole number (or a count below 1), or one given by a macro variable | |
| `AxisWords` | has axis words too | |
| `BlockSkip` | or the return of the body has a block-skip mark (`/`): the operator's switch decides | |
| `NotFound` | names a program or block the file does not have | put the subprogram in the same file |
| `Ambiguous` | names a program or block that is in the file twice, or a packed number (see `packed_repeat`), or has both a call and a local call (`M98` and `M97`), so it does not say which it is | |
| `NoReturn` | runs a body without a return before the next program, a `%`, a program end or the end of the file | |
| `ReturnJump` | runs a body that returns with a jump (`M99 P`) | |
| `MacroStatements` | runs a body with a jump or a loop (`GOTO`, `IF … GOTO`, `WHILE`), or a macro statement ncpath does not read; any macro statement where macros are not followed (`gcode.macros`) | see [macro variables](macros.md#subprograms) |
| `Recursive` | runs a body it is already inside | |
| `TooDeep` | is deeper than `gcode.subprograms.max_depth` | |
| `TooManyLines` | would read more lines than `gcode.subprograms.max_lines`, with the calls inside it | raise the limit |

A call that is not expanded does not stop the others: an outer call is still
expanded when a call inside its body is not.

## Things that are not skipped, but worth knowing

- **Cutter radius compensation** is reported in `modal.cutter_comp` but not
  applied: the tip is the programmed contour.
- **Work offsets** as set on the control are not known to ncpath. A block in
  `G55` is drawn in `G54`'s coordinates where their difference is known, from
  `initial.work_offsets` or what the program writes; otherwise it lies in
  `G55`'s own. `modal.wcs` tells which system a block is in, `modal.offset`
  the difference (`null` for an axis where it is not known).
- **Program end** (`M30`, `M2`, `M99` by default) of the main program stops
  reading. `summary.program_end` says where, and how many lines with words
  follow it that no expanded call read.
- **Expanded calls** are not skipped: their bodies are built where the call is,
  and their blocks have `calls`. See `gcode.subprograms` in
  [Settings](settings.md#gcodesubprograms).
- **Turning programs on a milling machine are refused**, not skipped: a block
  with a lathe axis word (`gcode.turning_axes`, `U` and `W` by default)
  outside a call, a dwell or data setting ends the run with exit code 1, and
  so does a turning dialect (default plane ZX with these letters as axes) or
  any dialect with incremental addresses, such as `fanuc-turn`. A lathe
  program read as a mill program would give a path that looks right and is
  not. With `machine.type` `Lathe` they are built; a lathe with a dialect
  that is not a turning one is refused the same way.
- **Blocks without movement** (every pose within `min_move`) are not output.
