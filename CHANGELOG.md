# Changelog

All notable changes, including every change of the output and settings
formats. ncpath is at an experimental stage: until 1.0, minor versions may
change the formats (see [docs/output-format.md](docs/output-format.md)).

## 0.5.0 (2026-12-31)

Output format version 5: consumers that match exhaustively must be updated.
Before updating:

- a dialect file based on `fanuc-mill` or `haas-mill` needs
  `"base_revision": 6`;
- settings that replace `gcode.transforms` need a rule for `G68` and `G51`, and
  `"cancel_takes_axes": true` in the rule of `G50.1`;
- some arcs that were drawn are in `skipped` now, because where the control
  goes is not known or the program is wrong; see *Fixed*.

### Added

- `ControlFlow`, a new reason in `skipped`: a jump, a loop or a branch (`GOTO`,
  `WHILE`, `DO`, `END`, `IF [...]` alone, `ELSE`), after which the control may go
  on at another line, with its `statement` and what is known of its
  `condition`. ncpath still builds the lines as they come; until now it did so
  without a word. A jump whose condition is known to be false is not reported.
  See docs/skipped-blocks.md, *Jumps and loops*.
- `StatementNotRead`, a new reason in `skipped`: a block with words in a macro
  statement (`IF [#1 EQ 1] THEN G0 X5.`, `#1=5 G0 X5.`), or a syntax in it that
  ncpath does not read.
- Lathe under constant surface speed (`G96`): the revolutions are worked out
  from the diameter, up to the lower of the program's limit (`G50 S`) and the
  new setting `machine.max_spindle_speed`, so `modal.speed`, a `feed` per
  revolution and `time` are known. Where they change along a block, `speeds`
  and `feeds`, new in a segment, give them at each pose, `feed` is the mean and
  `time` the integral. Without a limit they stay `null`. See
  docs/settings.md, *Constant surface speed*.
- `modal.surface_speed`: `S` and the limit of the revolutions under `G96` on a
  lathe.
- `summary.untimed`: how many cutting blocks `cutting_time` leaves out because
  their feed is unknown.
- `gcode.turning.surface_speed`: the units of `S` and the axis word of `G96`.
- `AxisWordsUnclear`, a new reason in `skipped`: axis words that may not be a
  move, beside a `G` code the dialect does not know (`G100 X0 Y0`), or with a
  motion code beside a code that takes axis words of its own (`G50.1 G0 X0`).
- `ArcRadiusMismatch` and `ArcWords`, new reasons in `skipped`; see *Fixed*.
- `gcode.arc_other_words`: the words that make an arc `ArcWords`; `L`, `P` and
  `Q` by default.
- `cancel_takes_axes` in a rule of `gcode.transforms`: whether the axis words
  beside its cancelling code belong to it; on by default for `G50.1` only.
- A code that the dialect says is a `call` is one that cannot be expanded,
  without a setting: a dialect file with such a code was refused until it was
  in `gcode.subprogram_call`.
- Demo: *Summary* says from which line on the order of the lines is not
  followed, and how many blocks the cutting time leaves out; the state line
  shows the revolutions of a lathe.
- Demo: more for working with a program in the *G-code* panel: line numbers
  with marks at skipped blocks, findings and diagnostics, colours, search and
  replace over the whole program, going to a line, saving with the line ends
  of the file opened. Clicking a line shows the tool at the end of that block
  and says what the block does. Changes not saved are kept when another
  program is opened.
- Demo: *Operations*, the cutting time and length from one tool to the next,
  and going through the path block by block.
- Demo: the state of the calculation under **Run**: what the page is doing, for
  how long, how much is done where that is known, and **Stop**.
- Demo: the material each tool takes away from the stock, at any tilt, forwards
  and back; it can be switched off. The *Stock* panel sets what the part is cut
  from, and says when it is only guessed. Not on a lathe.
- Demo: a warning of rapid moves whose cutter goes through what is left of the
  stock: a list, a mark at the line and a note over the picture. Only against a
  stock that was set, not a guessed one; not the shank, the holder or the
  fixture.
- Demo: which part of the path is drawn: all, behind the tool, a short trail,
  ahead of the tool, this operation or none, with or without rapids.

### Changed

- nclex 0.7.4. **`fanuc-mill` and `haas-mill` are revision 6: a dialect file
  based on either is refused until its `base_revision` is 6.** `G54.1` and the
  Haas offsets `G110`-`G129` are no longer `unknown-code`, and Haas's `G47`,
  which engraves a text, is a call, no longer drawn as a move. Settings that
  replace `gcode.transforms` must keep a rule for `G68` and `G51`: both
  dialects say now that their axis words are not a move.
- Demo: one view, the machine in motion; the views in part and in machine
  coordinates are gone. The fourth axis is drawn without a tailstock.
- Demo: ncpath output is opened by itself, not together with a program,
  settings or other output; the page says so instead of showing only the last.

### Fixed

- **A move in one block with a code that cancels a transform was lost without a
  report** (`G69 G0 Z50.`, `G50 G1 X0`, `G67`), and the next move was drawn
  from the old position; a `G28` or a call in such a block was lost too. The
  move is built now, or reported as `Transform` where the transform was active.
- `G50.1 X0` ended the mirror of every axis, though it names X only: after
  `G51.1 X0 Y0` the moves were drawn as if Y were not mirrored. The transform
  stays active now until each axis is cancelled.
- **An arc whose end is not on its circle was drawn** with a straight jump to
  the end, up to the whole difference of the radii, and only a diagnostic said
  so. It is `ArcRadiusMismatch` now, and so is an arc about its own start
  point, which was drawn as a line. The tolerance is the dialect's.
- On a lathe an arc in `G17` or `G19` was drawn off to the side, along a Y
  axis the lathe does not have. It is `ForeignAxis` now.
- An arc with a number of turns (`P3`, `L3`) was drawn as one turn, and a
  pitch across the plane (`K` in `G17`) ignored. They are `ArcWords` now.
- A full circle with a radius below half of `tol` was lost without a report,
  and other small arcs were drawn with two or three chords. A chord spans a
  quarter turn at most now.
- An arc with a rotary move beside it (`G3 X0 Y10. I-10. C90.`) did not keep
  to `angle_step`.
- With absolute arc centres, a missing centre word was taken as the start
  point's; the arc is `ArcWithoutCentre` now.
- Axis words beside a `G` code the dialect does not know were drawn as a move
  of the modal motion (`G1`, then `G100 X0 Y0`), though they may be a centre
  or arguments. They are `AxisWordsUnclear` now, and the axes unknown after it.
- `arc-radius-mismatch` was reported for a right arc after a block whose axis
  words are not a move (`G68`, `G51`, `G50.1`, `G92.1`, `G68.2`, `G66`, `G31`).
- Words after `IF [...] THEN`, `ELSE` or an assignment in the same block were
  dropped without a report, and the blocks after them were drawn as if the
  axes, modes and feed had not changed. Now what they may change is unknown,
  unless the condition is known to be false.
- On a lathe no block was built after a `G` word that is not read, whatever
  codes followed: ncpath waited for TCP to be cancelled, which a lathe does not
  have, and did not take `G50` alone as the end of scaling.
- After two assignments in one block (`#1=1 #2=2`) `#2` kept its old value.
- A block with an assignment and, after a comment, a word with that variable
  read the value before the assignment; it is `ValueNotRead` now.
- A block of a turning cycle's contour whose axis words are not read was left
  out of `skipped`.
- Demo: the page no longer freezes on a long program. ncpath runs in a
  worker, the result comes in pieces and is drawn in short turns, the editor
  shows a long program 2000 lines at a time and long lists 500 entries at a
  time. The result shown is replaced only by a complete one. With a program of
  95 000 lines the longest pause measured fell from 3.3 s to 0.09 s.
- Demo: the note on a table that never turns looks only at the program the
  result was made from, not at one left in the editor when output is opened.
- Demo: a lens cutter of a tool list is drawn with the arc of its profile
  radius and its corner radius, not with a flat end. A cutter whose form is not
  drawn as it is (barrel, dovetail, thread mill, an unknown type) is named in
  the *Tools* panel (`drawn plain: form`); it was drawn plain without a word.

## 0.4.0 (2026-12-29)

Output format version 4: consumers that match exhaustively must be updated.
A program with macro values, an unread word or drilling cycles may give other
segments and other reasons in `skipped` than with 0.3.0; see *Fixed*.

### Added

- Reference programs with output worked out by hand, not taken from ncpath
  (`tests/reference/`, `tests/reference.rs`): lines, arcs in G17, G18 and
  G19 by I/J/K and by R (both signs), a helix, G91, G52, G92 and G92.1,
  `M98 L3`, a skipped `G81`, an inch program and a two-axis lathe. Each
  segment's end, each arc's centre, radius and direction, lengths and times
  are checked, and every pose against its circle.
- Settings examples (`examples/settings/`): a known start position, dogleg
  rapids, speed and travel checks, finer arcs, a Haas A/C trunnion, machine
  M codes through a dialect file, Fanuc's `M98 P30100`, a lathe, an inch
  program and a quieter lint, each with a program to run it on and a page
  on what it changes, and the rules of a settings file in one place. A test
  checks every example's described effect.
- Drilling cycles of a mill, **off by default** (`gcode.drilling`, see
  docs/settings.md): with `expand: true`, `G81`, `G82`, `G83`, `G73`,
  `G85`, `G86` and `G89` are built as their rapid and feed moves, with
  `G98`/`G99`, `R`, `Q`, `K` repeats, `G91`, shifts and tilted planes.
  `G83` and `G73` need the control's peck clearance and retract
  (`peck_clearance`, `peck_retract`). Worked out from FANUC's description,
  not yet checked against a control. A hand-worked reference program
  (`tests/reference/drilling.nc`) checks every move.

- Macro variables under the FANUC dialects (`fanuc-mill`, `fanuc-turn`,
  `haas-mill`; see docs/macros.md): assignments run in program order, and
  a word with a macro value (`G0 X#1`, `X[#1+2.]`, `G#2`) is read when its
  value is known; a vacant one is left out, as on the control. A value
  ncpath cannot compute exactly is unknown, never guessed: a variable read
  before it is written (except `#0` and `G54`'s offsets), an unknown
  function, a division by zero, a negative arc tangent, and every variable
  after a jump, a loop or a call that is not expanded. Such a word is still
  `ValueNotRead`.

- Work offsets (see docs/settings.md, `gcode.work_offsets`): a block in
  `G55`-`G59` or `G54.1 P…` is drawn in `G54`'s coordinates, along each axis
  where the difference of the offsets is known: from `initial.work_offsets`
  and from what the program writes, by macro variables or `G10 L2`/`L20`.
  The rotary part turns the table, so a program that indexes A through a
  work offset shows the turns. Where the difference is not known the block
  lies in its own system, as before. Segments have `modal.offset`. The
  variable numbers, the control's axis order, the data setting and whether
  macros are read are settings (`work_offsets.variables`, `axes`, `data`,
  `gcode.macros`), FANUC's by default. A hand-worked reference program
  (`tests/reference/mill-offsets.nc`) checks every move.
- `M98` bodies with assignments (`#1=…`, `IF … THEN #1=…`) are expanded where
  macros are followed, and the assignments run at each repetition. A body with
  a jump or a loop is still `MacroStatements`. A hand-worked reference program
  (`tests/reference/mill-calls.nc`) checks it.
- `SystemVariable`, a new reason in `skipped`: a block that writes variables
  of the control (`#2001=…`, `#3000=1`) other than the work offsets ncpath
  follows, with their numbers. Which are the control's is the setting
  `gcode.system_variables`, `[[1000, null]]` by default. No position is lost.
- `TextNotRead`, a new reason in `skipped`: a block with text that is no word
  (`X#_OFSXY5.` with a name the dialect does not give, `X1O.`, `X-`), with the
  pieces in `text`. A call with such text is not expanded.
- `ModeNotKnown`, a new reason in `skipped`: a move in a mode that is not known,
  with the `modes`, after a `G` word that was not read or where the program
  gave none. What such a `G` word may have changed is the setting
  `gcode.unread_g_code`, every mode by default.
- Property tests of what is not read (`tests/unread.rs`): in random mill and
  lathe programs one value is hidden, and every block must be drawn as in the
  program with the value written, or be in `skipped`.
- The output's `settings.gcode.macros` says whether macros were followed, not
  `null`.
- `gcode.drilling.other_words`: the words a cycle block may have besides
  its own, until now fixed in the code.

- Demo: the work offset in the HUD, and colours by work system.
- Demo: tool lists of CAM systems (CSV) draw the program's milling tools and
  holders at their real size, and a loop checkbox repeats the playback.
- Demo: a machine drawn for each type (`demo/models.js`): a trunnion with
  towers as high as its tilt range needs, a fourth axis with a chuck or a
  plate, and, new, a lathe with a chuck and a turret; the spindle's nose is
  over the tool. The view is now called *machine in motion*. The page draws
  only when something changes and frees the scene it replaces.
- Demo: a machine selector (B/C trunnion, A/C trunnion, A table, lathe;
  `demo/machines.json`, each checked by `tests/demo.rs`), and the block of
  the pose marked in the G-code editor.
- Demo: new example programs, whole parts programmed as a shop does: an
  impeller (five axes), a hydraulic block (3+2), a bearing housing, link
  plates in four vises, a camshaft (four axes) and a spindle (lathe), with a
  tool list for them and drilling cycles drawn. `demo/make-programs.mjs`
  writes them. They replace the short ones.
- Demo: a fourth axis drawn with a chuck and a tailstock for a part cut all around
  the tilt axis, and an offer to run a program that turns A on the A table
  when the settings' machine has no A.

### Changed

- **Output format version 4.** Segments of a drilling cycle have `cycle`,
  the cycle's code. A skipped `CannedCycle` has `why` (`Disabled`,
  `NotListed`, `Turning`, or what kept it from being followed exactly) and,
  for a missing or unknown word, `word`. Settings have `gcode.drilling`.

- Built with Rust 1.100.1, pinned in `rust-toolchain.toml` for CI, releases,
  the Pages demo and local builds; every workflow checks that it builds with
  that version. `rust-version` is 1.100 (was 1.88, which nothing tested).

- nclex 0.7.3. A dialect file may give the names of macro variables written
  without brackets (`variable_names`), so that `X#_OFSXY5.` is read as two words;
  the value of a named variable stays unknown. The dialect revisions are the
  same. `feed-missing` is no longer reported when the feed is given by a macro
  value, and `[#_ALM]=1` and Haas's loop `WH [ … ] DO1` no longer give
  `bad-macro`, `unexpected-char` and `word-no-value`.

- `modal.spindle`, `modal.coolant` and `modal.cutter_comp` are `null` after an
  `M` or `G` word that was not read and may have changed them.

### Fixed

- A block that ncpath reads only in part is never drawn or dropped without a
  report:
  - text that is no word was left out of the block, which was drawn without it
    or missing from the path;
  - after a `G` word whose value is not known the blocks were drawn in the
    modes from before it;
  - the codes that are read beside a value that is not (`G55 X#500`,
    `G43.4 H#500`, `G52 X#500`, `G68.2 X#500`) were ignored, and the blocks
    after them drawn as if they were not there;
  - `R`, `Z` or `Q` of a drilling cycle given by a value not known kept the one
    before, and a lathe contour (`G71 P10 Q#1`) whose last block is not known
    was drawn as moves;
  - an `M` word not read kept the tool, the spindle and the coolant.
- A full circle without an axis word (`G2 I-5.`, or `I-5.` alone after `G2`) was
  missing from the path without a report. It is built, and checked by a
  hand-worked reference program (`tests/reference/mill-circles.nc`).
- Axis words with no motion mode, before the first motion code or after `G80`,
  were dropped without a report; they are skipped as `ModeNotKnown`.
- Under a modal macro (`G66`) a block that is skipped for another reason too makes
  every variable unknown, as the macro may write them.
- `F`, `S`, `T`, `H`, `M` and `G` words with a macro value (`F#101`) set the
  feed, the speed, the tool and the modes. The feed and the speed stayed as
  they were, without a report, so feeds and cutting times could be wrong. A
  value not known makes the feed and the speed unknown.
- A dogleg rapid (`rapid.type` `Dogleg`) in a tilted plane could get an extra
  pose at its start, from a rounding error along an axis that does not move,
  and not the same on every platform.
- `summary.max_linear_speed` and `max_rotary_speed` name the first of the
  blocks that are equally fast; a rounding error could pick another one.
- `modal.tool` is the tool loaded, not the one selected for the next change:
  after `T1 M6` a block with `T2` gave tool 2 before `M6` loaded it, so a
  program that selects the next tool right after each change had the wrong
  tool in every segment, and the demo drew it. It now follows nclex 0.7.2's
  `tool_loads`: `M6` (the dialect's `tool-change` codes) loads, and the `T`
  word where a dialect has no such code, as on a lathe. The path was not
  affected.
- A dwell or data setting with a word whose value is not known (`G10 L2 P2
  X#1`) lost the position of that axis, as if it were a move.
- The contour end of a lathe cycle is found by the dialect's block number,
  not by an `N` fixed in the code.

- A word whose value is a macro variable or an expression (`G0 X#500`,
  `X[1+2]`), or a number out of range, was dropped without a word: the
  block was drawn as if it did not move along that axis, and an `F#1` kept
  the previous feed. Such a block is now skipped as `ValueNotRead` (a new
  reason, part of format version 4) and the axes it names, or the feed,
  are unknown after it.

- `docs/settings.md` now says that `machine` and `rapid` must be given whole
  for their `type` (a `TableTable` needs `tilt`, `rotary`, `tilt_range` and
  `travel`), and that lists replace the defaults rather than add to them.
- A UTF-8 byte order mark at the start of the program, the settings or a
  dialect file (Notepad writes one) is ignored. The program gave a spurious
  `unexpected-char` warning on its first line, and the settings and dialect
  files were refused as invalid JSON.

## 0.3.0 (2026-12-18)

Output format version 3: consumers that match exhaustively must be updated.

### Added

- Diagnostics of nclex's lint beside the path: unknown codes, repeated
  addresses, conflicting codes, arcs whose radii differ, a feed move before
  the spindle starts and the rest of nclex's codes, each with its line,
  block, severity, category, code and message. `summary.diagnostics` counts
  them by severity, the NDJSON stream has `diagnostic` records and
  `end.diagnostics`, and the demo shows them in a panel. They do not stop the
  build or change the exit code.
- Settings `diagnostics.enabled` and `diagnostics.ignore`; an ignored code
  that nclex does not have is an error.
- Subprogram calls in the same file are expanded: `M98 P` runs the program
  `O` of that number, Haas `M97 P` the block `N` of that number, `L` times,
  with calls inside calls. The modal state passes into the body and back as
  on the control. Blocks of a called body keep their line in the file and get
  `calls`, the lines of the calls they run inside; `summary.subprograms`
  counts the calls and lines. The demo shows both. Settings
  `gcode.subprograms`; `M97` joins `gcode.subprogram_call`.
- Work coordinate shifts `G52` and `G92` (and `G92.1`) are followed exactly
  instead of skipping every move until they are cancelled: the path lies
  where the tool goes, and `modal.shift` says by how much. The rules are
  FANUC's, axis by axis: `G52` sets the shift of the axes it names, in
  `G91` too; `G92` cancels it on the axes it names only; `G92.1` clears
  every shift of the axes it names. A `G92` where the position is unknown
  (after `G28`) begins a system of its own, which `modal.wcs` names; a shift
  given by an incremental address is unknown, and absolute moves along it
  are skipped with the new reason `UnknownShift`. Settings `gcode.shifts`;
  `G52` and `G92` leave `gcode.transforms`.
- **Two-axis lathe**: `machine.type` `Lathe` (`diameter`, `tool_direction`,
  `travel`) with a turning dialect such as `fanuc-turn` (FANUC's G code
  system A). X is read as a diameter and `I`, `R` as radii; `U` and `W` move
  X and Z by their value; `G99` feed per revolution becomes units per minute
  through S under `G97`; `G50 X Z` is a preset. The path is the tip's profile,
  `[radius, 0, z]`. Turning cycles (`G70`-`G76`, `G90`, `G92`, `G94`) are
  skipped as `CannedCycle`, with the contour blocks of `G71`-`G73 P Q`;
  threading (`G32`) is skipped with the new reason `Threading`, and a block
  with both `X` and `U` with the new reason `AbsoluteAndIncremental`. Y and
  C of a lathe dialect are `ForeignAxis`. Settings `gcode.turning`. nclex's
  `arc-r-too-small` and `arc-radius-mismatch` are not run where X is a
  diameter. A turning program on a milling machine is still refused, and the
  message says to set `machine.type`; a lathe with a dialect that is not a
  turning one is refused too.
- Lathe tools: `T0303` is tool 3 with offset 3 (`machine.tool_offset_digits`,
  2 by default as on FANUC), and `machine.tools` gives each offset's
  imaginary tip number, nose radius and insert angle for a simulator; the
  finding `ToolNotInTable` names an offset the table lacks. The path stays
  the programmed point.
- Finding `NewSystem`: a preset where the position is unknown begins a
  coordinate system of its own, and the output says so first.
- Property tests of arcs (by centre and by R, every plane, helical) and
  dogleg rapids through the whole pipeline, and cargo-fuzz targets for
  arbitrary programs and arbitrary settings whose output must validate
  against the schemas (`tests/properties.rs`, `fuzz/`). The pipeline is a
  library inside the crate for them; the command is unchanged.
- Demo: the *Shaft* lathe example with its own settings and tool table, a
  front view of the lathe (Z to the right, X up) with the centreline, the
  mirrored profile and the stock, the insert of each tool on its holder, and
  X as a diameter, the offset, nose radius and tip in the HUD.
- Demo: the *Fixture* example (`G52`, nested `M98` with `L`, `G92`), colour by
  subprogram call and by work shift, and the call lines and shift in the HUD.
  The legend sits under the HUD lines and no longer covers them.
- The demo is published on GitHub Pages, https://0ndrec.github.io/ncpath/,
  from `main`, with the `.wasm` of the same commit, after checking its
  output against the native binary for every example.
- Demo: an **Open** button (and Ctrl+O) for your own files, so phones can
  open them too: a program, settings, ncpath output, or a program with its
  settings at once. A file that is not UTF-8 is refused, as on the command
  line, rather than shown with its bytes replaced. A UTF-8 byte order mark
  at the start (Notepad writes one) is removed, and the status line says so;
  the command line still warns about it as an unexpected character.
- A call that is not expanded says why: `Subprogram` skips have `why`
  (`NotFound`, `MacroStatements`, `Recursive`, `TooManyLines` and the rest).

### Fixed

- A block with both a call and a local call (`M98` and `M97`) whose `N`
  block is the first line of the file crashed ncpath. Such a block is now
  not expanded, as `Ambiguous`, whatever its target (found by fuzzing).
- A program that changed units after its first move (`G20` after `G21`)
  kept its positions in the old units and drew moves that do not exist,
  with feeds in the wrong units. The path now keeps the units of its first
  move or shift: a move in others is skipped with the new reason
  `UnitsChanged` and loses its axes, a shift given in others is unknown, a
  feed given in others is `null`. See [Units](docs/settings.md#units).
- Settings with a number far out of scale (a start position of 1e287, a
  rapid rate of 1e-300) were accepted and made lengths or times infinite,
  written as `null` where the format promises a number. Found by fuzzing.
  Every number in the settings is now 0 or between 1e-9 and 1e9 in
  magnitude; see [Numbers](docs/settings.md#numbers).
- Under constant surface speed (`G96`) the `S` word is a surface speed, not
  revolutions: a feed per revolution (`G95`) was multiplied by it, so the
  feed per minute and the time were wrong without a word. `modal.speed`,
  `feed` and the time are now `null` there.
- A spindle speed limit (`G92 S` on a mill, `G50 S` on a lathe) was shown as
  the spindle speed in `modal.speed`. nclex 0.7 keeps it apart.

### Changed

- `gcode.subprograms.max_lines` defaults to 1000000 (was 5000000): a short
  program that expanded to five million lines needed about 7 GB of memory.
  See [Memory](docs/settings.md#memory).
- nclex 0.7 (feature `state`, formerly `sim`). Dialect revisions:
  `fanuc-mill`, `fanuc-turn`, `haas-mill` and `siemens-iso` 5,
  `generic-iso` 6; a dialect file must name them in `base_revision`.
- A dialect with incremental addresses (`U` moving `X`, as in `fanuc-turn`
  now) is refused, even with `gcode.turning_axes` empty: ncpath reads
  positions only from axis words, so such moves would be lost.
- A dialect whose codes have axis words that are not a move (`call`,
  `no-move`, `set-position` in nclex 0.7) is refused unless the `gcode`
  settings handle each such code: as a call, a dwell, data setting or a
  transform. The built-in mill dialects pass with the default settings.
- A feed mode or spindle state that a newer nclex might add is reported:
  an unknown feed mode gives `feed: null`, an unknown spindle state ends the
  run with exit code 1 instead of a guessed value.
- `segments` and `skipped` are in the order the blocks run, which is the
  line order unless a call is expanded. `summary.program_end.blocks_after`
  counts only the lines after the end that no expanded call read.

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
