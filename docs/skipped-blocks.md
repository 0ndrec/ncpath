# Skipped blocks

A skipped block is one that could have moved the machine but that ncpath did
not build, because the geometry would not be exact. Every skipped block is
listed in `skipped` with its line, text and a `reason`. A gap in the path is
always explained; there are no silent gaps. Two reasons are not gaps but
things ncpath does not follow: `SystemVariable`, and `ControlFlow`, after
which the lines may not run in the order they are drawn.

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
| subprogram or macro call that is not expanded (`G65`, an `M98` that cannot be followed, a code that the dialect says is a `call`) | all |
| canned cycle | Z, and X Y when given incrementally |
| transform set or cancelled | per rule: X Y Z or all; and the axes of a move in the block that cancels it |
| axis words that may not be a move (`AxisWordsUnclear`) | the axes the block names, X Y Z in a cycle |
| tool axis control (`G53.1`) | none: the angles come from inverse kinematics; lost only if there is no solution |
| a move in other units than the path's (`UnitsChanged`) | the axes it moves |
| a word whose value is not known, a macro variable or an expression (`ValueNotRead`), text that is no word (`TextNotRead`), or a part of a macro statement (`StatementNotRead`) | the axes it names or may name, X Y Z in a cycle, all for a `G` or `M` code |
| a move in a mode that is not known (`ModeNotKnown`) | the axes it moves, X Y Z where it may be a cycle |

## Reasons

| reason | fields | what happened | what to do |
|---|---|---|---|
| `UnknownPosition` | `axes` | the start or end along these axes is unknown | expected once after each event above; set `initial.position` for the program start |
| `CannedCycle` | `code`, `why`, `word` | a canned cycle (`G81` ...; on a lathe `G70`-`G76`, `G90`, `G92`, `G94`) that was not built, and why: `Disabled` (`gcode.drilling.expand` is off, the default), `NotListed` (tapping, fine boring ...), `Turning` (a lathe cycle), or a reason the cycle could not be followed exactly (`UnknownWord` and `MissingWord` with `word`, `NoAxisWord`, `Plane`, `Tcp`, `UnknownPosition`, `Levels`, `DistanceChanged`, `PlaneChanged`, `PeckParameter`, `Repeat`; see [`gcode.drilling`](settings.md#gcodedrilling)). On a lathe the contour blocks of `G71`-`G73` (from the cycle to the block numbered `Q`) are skipped with the cycle | the holes and turning passes are not drawn. The next move is skipped too (`UnknownPosition`) |
| `Threading` | `code` | threading (`G32`) on a lathe, modal | the thread is not drawn; the tool ends where the block says |
| `UnitsChanged` | `units` | a move in other units (`Mm`, `Inch`) than the path's, which are those of its first move or shift: ncpath does not convert (see [Units](settings.md#units)) | keep one unit in a program; the axes moved are unknown after it |
| `AbsoluteAndIncremental` | `axes` | a block gives an axis both absolutely and by its incremental address (`X` and `U`): controls differ in which they take | fix the block; the axis is unknown after it |
| `ArcWithoutCentre` | | an arc with neither R nor a centre word in its plane; under a dialect with absolute centres, one with only one of the two words, too | the program is wrong for the active plane |
| `ArcRadiusMismatch` | `start`, `end` | the end of the arc is not on the circle through its start: the radii at both, in the units of the program, differ by more than the dialect's `radius_tolerance_mm` or `radius_tolerance_inch`. A control stops with an alarm, or cuts a spiral | check the program; if the control takes it, raise the tolerance in a [dialect file](settings.md) |
| `ArcWords` | `words` | the arc has words that change it on some controls: `L`, `P` or `Q` (a number of turns, a radius that grows; `gcode.arc_other_words`), or a centre word across its plane that is not 0 (`K` in `G17`) | if the control ignores the word, take it out of `gcode.arc_other_words` |
| `ArcRadiusTooSmall` | | R is below half the chord by more than `arc_radius_tolerance` | the control would alarm; check the program |
| `TooManyPoses` | `needed`, `limit` | the block needs more poses than `max_poses_per_segment` | raise the limit, or `tol` / `angle_step` |
| `MachineCoordinates` | `code` | a move in machine coordinates or via the reference point | expected; the next move is skipped too (`UnknownPosition`) |
| `Probe` | `code` | a probing move: where it stops is unknown | expected |
| `Subprogram` | `code`, `why` | a subprogram or macro call that was not expanded, or motion under a modal macro (`G66`) | see [below](#subprogram-calls) |
| `ValueNotRead` | `words` | a word whose value ncpath does not know: a macro variable or an expression it cannot compute (`G0 X#500` before the program writes `#500`; any under a dialect without FANUC macros, see [macro variables](macros.md)), or a number out of range | the block is not drawn; the axes it names are unknown after it (every axis for a `G` or `M` code, X Y Z in a cycle; a call is `Subprogram`), and the feed for an `F` word until the next readable one. The codes of the block that are read (`G55` in `G55 X#500`) take effect |
| `TextNotRead` | `text` | the block has text that is no word: a variable name the dialect does not give (`X#_OFSXY5.`), a letter for a digit (`X1O.`), a missing value (`X-`). `text` are the pieces as written | fix the block, or give the name in the [dialect file](settings.md#dialect) (`variable_names`). As for `ValueNotRead`, for every letter in the text that may be an axis |
| `StatementNotRead` | `text` | the block has a macro statement with a part ncpath does not read and the control may run: words after `IF [...] THEN`, `ELSE` or an assignment (`IF [#1 EQ 1] THEN G0 X5.`, `#1=5 G0 X5.`), or a syntax it does not know. `text` are those parts as written. Not reported where the condition is known to be false: nothing is run | put the words in a block of their own. As for `ValueNotRead`, for every letter in `text`; every macro variable is unknown after it |
| `ControlFlow` | `statement`, `condition` | the control may not go on to the next line here: a jump (`Goto`), the start or end of a loop (`Loop`) or of lines under a condition (`Branch`). The block is drawn if it also moves. See [below](#jumps-and-loops) | check the lines after it by hand, or write the program out without the jump |
| `ModeNotKnown` | `modes` | the block moves, and `modes` it needs are not known: a `G` word before it was not read and may have changed them, or the program gave none (axis words before the first `G0` or `G1`, or after `G80`). See [below](#modes-after-a-g-code-that-is-not-read) | give the modes in the program (`G90 G21 G17 G0` ...) after such a word, or narrow `gcode.unread_g_code` |
| `Transform` | `code` | motion while a transform ncpath does not model is active (`G68`, `G51`, `G51.1`, `G12.1`, or a tilted plane given other than by Euler angles), or under a shift (`G52`, `G92`) with a tilted plane or TCP. Also a move in the block that cancels a transform or a tilted plane that is active (`G69 G0 X0` after `G68`; `code` is `G69`): whether the control moves before or after it cancels is not known | the path under it is not drawn; put the cancelling code in a block of its own |
| `AxisWordsUnclear` | `code` | axis words that may not be a move: beside a `G` code the dialect does not know, with no motion code in the block (`G100 X0 Y0`: a centre, a setting or arguments?), or a motion code beside a code with axis words of its own (`G50.1 G0 X0`) | say what the code does in the [dialect file](settings.md#dialect) or in `gcode`, or put the move in a block of its own. A code that is unknown and has no axis words, or a motion code beside it (`G0 G187 X5.`), changes nothing here |
| `UnknownShift` | `code`, `axes` | an absolute move along axes whose work coordinate shift is unknown: `code` set it by an incremental address (`G50 U10.`), which controls read differently (see `gcode.shifts` in [Settings](settings.md#gcodeshifts)) | set the shift with an absolute value |
| `ToolAxisControl` | `angles` | `G53.1` turns the rotary axes to the plane; the turn itself is not drawn | informational: `angles` are the resulting `[tilt, rotary]`, or `null` if unreachable |
| `OffsetData` | `code` | `G10` / `G11` data setting other than a work offset ncpath follows (`gcode.work_offsets.data`) | tool offsets and parameters written by the program are not applied |
| `SystemVariable` | `variables` | the block writes these variables of the control (`#2001=…`, `#3000=1`; `gcode.system_variables`), or may write them under a condition not known; work offsets ncpath follows are not reported. The block may be drawn too, if it also moves | what the write does on the control (a tool offset, a parameter, an alarm) is not applied; no position is lost. Correct `gcode.system_variables` if your control has common variables there |
| `ForeignAxis` | `axes` | a move of an axis of the dialect the machine model does not have (`A` on a B/C table), or an arc in a plane with such an axis (`G17` on a lathe without Y) | the block is not drawn; the other axes in it end where it says, later blocks are built as if these axes had not moved. Use a machine model with these axes, or accept the gap |

## Modes after a `G` code that is not read

After `G#500` with a value that is not known ncpath cannot tell which mode the
word set, so every mode it may have set is unknown until the program gives it
by a code of its own. Nothing is drawn in a mode that is only assumed. Which
modes those are is the setting `gcode.unread_g_code`, all of these by default:

| mode | given again by (default codes) | while it is not known |
|---|---|---|
| `Motion` | `G0`, `G1`, a cycle ... | moves are skipped |
| `Plane` | `G17`, `G18`, `G19` | arcs and cycles are skipped |
| `Distance` | `G90`, `G91` | moves are skipped, and `G10 L2` writes unknown offsets |
| `Units` | `G20`, `G21` | as `Distance` |
| `WorkSystem` | `G54` ... `G59`, `G54.1 P` | moves are skipped |
| `Shifts` | `G92.1 X0` ..., for each axis | absolute moves of the axes that the block with the `G` word names are skipped as `UnknownShift` |
| `Tcp` | `G43.4`, `G43.5`, `G49` | moves are skipped; not on a lathe, which has no TCP |
| `Transforms` | the cancelling code of each: `G69`, `G50`, `G50.1`, `G13.1`, `G67` | moves are skipped |
| `CycleReturn` | `G98`, `G99` | cycles are skipped |
| `FeedMode` | `G94`, `G95` | moves are built, `feed` is `null` |
| `SpeedMode` | `G96`, `G97`, then a new `S` | moves are built, `modal.speed` is `null`; a block with `S` too may have given the limit of `G96` (`G50 S`), which is unknown until given again |
| `CutterComp` | `G40`, `G41`, `G42` | moves are built, `modal.cutter_comp` is `null` |

`ModeNotKnown` lists in `modes` what is still missing. An `M` word that is not
read may be a call or a tool change: every axis is unknown after it, and
`modal.tool`, `modal.spindle` and `modal.coolant` are `null` until given again.

## Jumps and loops

ncpath does not follow jumps and loops. It reads the lines as they come, each
once, and reports as `ControlFlow` every line after which the control may go on
elsewhere:

| `statement` | lines |
|---|---|
| `Goto` | `GOTO n`, `IF [...] GOTO n` |
| `Loop` | `WHILE [...] DO n` (Haas `WH`), `DO n`, `END n` |
| `Branch` | `IF [...]` with no statement on its line, `ELSE` |

| `condition` | the statement's condition when ncpath comes to it |
|---|---|
| `None` | it has none: a `GOTO` alone, `DO`, `END` |
| `True`, `False` | known |
| `Unknown` | it depends on a value not known, on a block-skip mark (`/`), on an `IF` in a line before (`ELSE`), or is not in FANUC's syntax; always where macros are not followed (`gcode.macros`) |

An `IF ... GOTO` whose condition is known to be false is **not** reported: the
control goes on to the next line, as ncpath does.

**From the first `ControlFlow` on, do not take the path for the control's.** The
blocks after it are each drawn exactly as written, but the control may not run
some of them, may run others many times, and may come to a block from another
place or in other modes than those of the line before it.

A jump may also stand in what ncpath does not read at all (`StatementNotRead`,
`TextNotRead`). A block with a block-skip mark is always built, and is not
reported unless it jumps.

A jump in a subprogram keeps the call from being expanded (`MacroStatements`),
so it is the call that is reported.

## Subprogram calls

An `M98` (program of the same file) or `M97` (block of the same program) is
expanded when ncpath can follow it exactly. When it cannot, the call is
skipped as `Subprogram` and `why` says what stopped it:

| `why` | the call | what to do |
|---|---|---|
| `NotExpandable` | is a macro call (`G65`, whose words are arguments), a code that the dialect says is a `call`, a call of a program outside the file (`M198`), or motion under a modal macro (`G66`) | ncpath does not run macros |
| `Arguments` | has no number word, a number or repeat count that is not a whole number (or a count below 1), or one given by a macro variable; or the block has text that is no word (`M98 P2?`), or words in a macro statement (`M98 P2 #1=5 X5.`) | |
| `AxisWords` | has axis words too | |
| `BlockSkip` | or the return of the body has a block-skip mark (`/`): the operator's switch decides | |
| `NotFound` | names a program or block the file does not have | put the subprogram in the same file |
| `Ambiguous` | names a program or block that is in the file twice, or a packed number (see `packed_repeat`), or has both a call and a local call (`M98` and `M97`), so it does not say which it is | |
| `NoReturn` | runs a body without a return before the next program, a `%`, a program end or the end of the file | |
| `ReturnJump` | runs a body that returns with a jump (`M99 P`), or whose return has text that is no word | |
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
