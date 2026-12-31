# Output format

ncpath writes either **one JSON document** (default) or **NDJSON** (`--ndjson`,
one record per line). Both carry the same data. The JSON Schemas are in
[`schema/`](../schema) and printed by `ncpath --print-schema <kind>`; tests
check that the committed files match the binary and that the output validates.

Current format: `"format": "ncpath"`, `"version": 5`. The version grows with
any incompatible change; a consumer should check both fields.

## Conventions

| quantity | unit / convention |
|---|---|
| lengths, positions | program units (`modal.units`: `Mm` or `Inch`), the same in every segment: a move in other units is skipped (`UnitsChanged`) |
| angles | degrees; the rotary axis is not wrapped to 0-360 (full turns are kept) |
| time | minutes |
| feed, linear speed | program units per minute |
| rotary speed | degrees per minute |
| `line` | program line index **from zero** (add 1 for an editor line number) |
| tool axis | unit vector from the tip towards the spindle, part coordinates |
| numbers | rounded to `--digits` (default 4); `-0` is written as `0` |

**Part coordinates** are the program's work coordinate system (G54 ... as
active in the block), fixed to the part. **Machine coordinates** are the tool
tip position along the machine X Y Z axes relative to the G54 origin at zero
rotary angles. Without TCP and without a tilted plane, machine coordinates
equal the program X Y Z.

## Document

```jsonc
{
  "format": "ncpath",
  "version": 5,
  "generator": "ncpath 0.5.0",
  "stride": { "tip": 3, "axis": 3, "machine": 3, "rotary": 2 },
  "settings": { /* the complete effective settings */ },
  "summary": { ... },
  "diagnostics": [ ... ],
  "findings": [ ... ],
  "skipped": [ ... ],
  "segments": [ ... ]
}
```

### `summary`

| field | meaning |
|---|---|
| `lines` | lines in the program |
| `segments`, `skipped`, `poses` | numbers of built blocks, skipped blocks, poses |
| `cutting_length`, `rapid_length` | tip path length of feed moves and of G0 |
| `cutting_time` | minutes of feed moves, without acceleration (G0 excluded) |
| `untimed` | feed moves whose time is unknown (`time` is `null`): `cutting_time` does not count them and is too short if this is not 0 |
| `tilt_used` | `[min, max]` tilt angle, or `null` |
| `rotary_travel` | total rotary axis travel, degrees |
| `max_rotary_speed` | `[tilt, rotary]`, each `{ "value", "line" }` or `null` |
| `max_linear_speed` | `[x, y, z]`, each `{ "value", "line" }` or `null` |
| `bounds` | `{ "min": [x,y,z], "max": [x,y,z] }` of the tip in part coordinates, or `null` |
| `program_end` | `{ "line", "code", "blocks_after" }`: the end of the main program, where reading stopped, and how many lines with words follow it that no expanded call read (bodies of programs never called, or of calls that were not expanded); `null` if the program has no end code |
| `diagnostics` | `{ "errors", "warnings", "infos" }`: how many diagnostics of each severity (all zero when `diagnostics.enabled` is off) |
| `subprograms` | `{ "calls", "lines" }`: subprogram calls expanded and lines read from their bodies, each repetition counted |

### `segments`

One element per built block, in the order the blocks run: the blocks of an
expanded subprogram call come where the call is, once per repetition.

| field | meaning |
|---|---|
| `line`, `block` | line index in the program file and its text |
| `calls` | for a block of a called body: the lines of the calls it runs inside, outermost first (`[2, 40]`: line 2 called a body whose line 40 called this one). Left out in the main program |
| `cycle` | for a move of a drilling cycle built by [`gcode.drilling`](settings.md#gcodedrilling): the cycle's code (`G83`). Each hole is a rapid to X Y, a rapid to the R level, the cycle's moves and the return, one segment each, all with the cycle block's `line`. Left out otherwise |
| `kind` | `Rapid` (G0), `Linear` (G1), `Arc` (G2/G3, helical too) |
| `mode` | `Plain` (no TCP, no tilted plane), `Tilted` (3+2), `Tcp` (5-axis TCP) |
| `feed` | units per minute (G95 converted through the revolutions); `null` for G0 or unknown. Where it changes along the block (`feeds`), the mean: length by time |
| `speeds` | the revolutions per minute at each pose, where they change along the block: on a lathe under [constant surface speed](settings.md#constant-surface-speed) with X changing. Left out where they do not change or are unknown |
| `feeds` | the feed at each pose, units per minute, where it changes along the block: feed per revolution with `speeds`. Left out otherwise |
| `modal` | `units`, `wcs` (`G54` ..., or `G92` / `G50` for a system a preset began where the position was unknown), `tool` (the tool loaded, by `M6`: a `T` before it only selects the next one and changes nothing here; on a lathe the `T` word loads; `null` before the first load), `length_offset` (on a lathe the offset number of the `T` word), `speed` (rpm; under constant surface speed, `G96`, on a lathe those at the block's diameter, and `null` where they change along the block, see `speeds`, in a rapid and on a milling machine), `surface_speed` (on a lathe under `G96`: `{ "speed", "limit" }`, `S` as programmed and the most revolutions per minute, each `null` where not known; left out otherwise), `spindle` (`Cw`/`Ccw`/`Stopped`), `coolant`, `cutter_comp` (`Off`/`Left`/`Right`), each `null` after an `M` or `G` word that was not read and may have changed it, and `shift`: the work coordinate shift of `G52` and `G92` together, `[x, y, z, tilt, rotary]` (`null` where unknown), left out when there is none; and `offset`: the work offset of `wcs` less `G54`'s as the program began, `[x, y, z, tilt, rotary]`, by which the block is drawn in `G54`'s coordinates (`null` where unknown: along that axis the block lies in its own system), left out in `G54` when it is 0 |
| `frame` | tilted plane `{ "origin": [3], "rot": [[3],[3],[3]] }` (columns are the plane axes), or `null` |
| `length`, `time` | tip path length; minutes (`null` for G0 or unknown feed) |
| `rotary_speed`, `linear_speed` | highest axis speeds within the block |
| `tip` | flat `[x0, y0, z0, x1, y1, z1, ...]`, part coordinates; on a lathe `[radius, 0, z]` |
| `axis` | flat tool axis vectors, same layout |
| `machine` | flat tip positions in machine coordinates |
| `rotary` | flat `[tilt0, rotary0, tilt1, rotary1, ...]` |

A segment has at least two poses: the first is the start of the block, the last
its end. Poses in between come from arc chords (`tol`), rotary subdivision
(`angle_step`) and dogleg rapids. The number of poses is `tip.length /
stride.tip`. The flat arrays go straight into a `Float32Array` or a vertex
buffer.

Cutter radius compensation is **not** applied: with `cutter_comp` `Left` or
`Right` the tip is the programmed contour, not the cutter centre.

### `diagnostics`

What [nclex](https://github.com/0ndrec/nclex)'s lint finds in the program
itself: codes the dialect does not know, two words of one address in a block,
conflicting codes, arcs whose radii differ beyond the dialect's tolerance, a
feed move before the spindle starts, and so on. They do not stop the build and
do not change the exit code; they tell a consumer where the program is in
doubt. A path built from a block with an error diagnostic may not be what the
control would do.

| field | meaning |
|---|---|
| `line` | line index from zero, or `null` for the whole program (such as no program end) |
| `block` | the line's text; `""` for the whole program |
| `severity` | `Error`, `Warning` or `Info` |
| `category` | `Syntax` (how a line is written), `Structure` (the words of one block together) or `Modal` (the modal state, positions and arcs) |
| `code` | nclex's stable code, such as `unknown-code` or `duplicate-address`; codes never change meaning |
| `message` | text for people |

Whole-program diagnostics come first, then by line, then by severity. Many
`unknown-code` diagnostics usually mean the wrong dialect: a Haas program read
as `fanuc-mill` does not know `G103`. Choose the dialect in the settings, or
leave codes out with `diagnostics.ignore`.

### `findings`

Problems found by the kinematic analysis. Each has `line`, `kind`, a
human-readable `text`, and fields that depend on `kind`:

| kind | fields | meaning |
|---|---|---|
| `RotaryLimit` | `axis`, `value`, `min`, `max` | a rotary axis outside its limits |
| `TravelLimit` | `axis`, `value`, `min`, `max` | a linear axis outside its travel (needs `checks.work_offset`) |
| `Pole` | `tilt`, `swing`, `alternative` | large rotary swing near zero tilt; `alternative`: a negative-tilt solution avoids it |
| `AngleJump` | `axis`, `delta` | rotation in one block above `checks.angle_change_limit` |
| `FrameMismatch` | `degrees` | the tilted plane axis differs from the axis given by the rotary angles |
| `Speed` | `axis`, `speed`, `max` | axis speed above `checks.max_*_speed` |
| `Dither` | `axis`, `reversals`, `amplitude`, `until` | many tiny direction reversals up to line `until` |
| `NewSystem` | `code`, `axes` | a preset (`G92`, `G50` on a lathe) where the position of `axes` was unknown begins a coordinate system of its own: the path after it is not placed relative to the path before. These come first |
| `ToolNotInTable` | `offset` | a lathe's `machine.tools` is given and lacks this offset number, where the program first uses it |

### `skipped`

Blocks that could have moved the machine but were not built, and blocks that do
something ncpath does not follow, such as a jump (`ControlFlow`), in the order
they run. A line may have more than one entry, and a segment too. Each has `line`, `block`, `calls` (as in segments, left out in the main
program), `reason`, and fields that depend on `reason`. See
[Skipped blocks](skipped-blocks.md) for every reason.

## NDJSON

```
{"type":"header","format":"ncpath","version":5,"generator":"…","stride":{…},"settings":{…},"summary":{…}}
{"type":"diagnostic","line":4,"block":"G77 X5.","severity":"Warning","category":"Structure","code":"unknown-code","message":"G77 is not in profile fanuc-mill"}
{"type":"finding","line":17,"kind":"Pole",…}
{"type":"skipped","line":20,"block":"G0 X10. Y0 Z20.","reason":"UnknownPosition","axes":["X","Y","Z"]}
{"type":"segment","line":9,"block":"G43 H1 Z5.",…}
…
{"type":"end","diagnostics":1,"findings":2,"skipped":3,"segments":15}
```

- The first record is always `header`. It already contains the summary, so a
  consumer can allocate buffers before the segments arrive.
- Then all `diagnostic`, then all `finding`, then all `skipped`, then all
  `segment` records, each with
  the same fields as in the document.
- The last record is `end`. No `end`, or counts that differ from what was
  received, means the stream was cut off.

Validate one line with [`schema/record.schema.json`](../schema/record.schema.json).

## Compatibility promise (until 1.0)

While ncpath is experimental, `version` may grow between minor releases. Every
change of the format is listed in the release notes. Adding a new `reason`,
`kind` or field is treated as an incompatible change too, because consumers
may match exhaustively.
