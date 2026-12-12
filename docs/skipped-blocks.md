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
| subprogram or macro call (`M98`, `G65`) | all |
| canned cycle | Z, and X Y when given incrementally |
| transform set or cancelled | per rule: X Y Z or all |
| tool axis control (`G53.1`) | none: the angles come from inverse kinematics; lost only if there is no solution |

## Reasons

| reason | fields | what happened | what to do |
|---|---|---|---|
| `UnknownPosition` | `axes` | the start or end along these axes is unknown | expected once after each event above; set `initial.position` for the program start |
| `CannedCycle` | `code` | a canned cycle (`G81` ...) is not expanded | the holes are not drawn; planned, see the roadmap |
| `ArcWithoutCentre` | | an arc with neither R nor a centre word in its plane | the program is wrong for the active plane |
| `ArcRadiusTooSmall` | | R is below half the chord by more than `arc_radius_tolerance` | the control would alarm; check the program |
| `TooManyPoses` | `needed`, `limit` | the block needs more poses than `max_poses_per_segment` | raise the limit, or `tol` / `angle_step` |
| `MachineCoordinates` | `code` | a move in machine coordinates or via the reference point | expected; the next move is skipped too (`UnknownPosition`) |
| `Probe` | `code` | a probing move: where it stops is unknown | expected |
| `Subprogram` | `code` | a subprogram or macro call, or motion under a modal macro | subprograms are not expanded yet |
| `Transform` | `code` | motion while a transform ncpath does not model is active (`G52`, `G92`, `G68`, `G51`, `G51.1`, `G12.1`, or a tilted plane given other than by Euler angles) | the path under it is not drawn |
| `ToolAxisControl` | `angles` | `G53.1` turns the rotary axes to the plane; the turn itself is not drawn | informational: `angles` are the resulting `[tilt, rotary]`, or `null` if unreachable |
| `OffsetData` | `code` | `G10` / `G11` data setting | offsets written by the program are not applied |

## Things that are not skipped, but worth knowing

- **Cutter radius compensation** is reported in `modal.cutter_comp` but not
  applied: the tip is the programmed contour.
- **Work offsets** are not known to ncpath: blocks in G55 lie in G55's own
  coordinates. `modal.wcs` tells which system a block is in.
- **Program end** (`M30`, `M2`, `M99` by default) stops reading; lines after it
  are ignored.
- **Blocks without movement** (every pose within `min_move`) are not output.
