# Kinematics

Path building and analysis know the machine only through the `Kinematics`
trait (`src/kinematics/mod.rs`). Today there is one implementation,
`TableTable`.

## Conventions

- **Part coordinates**: the program's work coordinate system, fixed to the part.
- **Machine coordinates**: the tool tip along the machine X Y Z axes, relative
  to the work origin at zero rotary angles.
- **Angles**: `[tilt, rotary]` in degrees; the rotary axis is not wrapped.
- **Tool axis**: unit vector from the tip towards the spindle, in part
  coordinates.

## The trait

| method | meaning |
|---|---|
| `letters()` | program letters of `[tilt, rotary]` |
| `limits()` | tilt and rotary limits, X Y Z travel |
| `tool_axis(angles)` | tool axis in part coordinates |
| `part_to_machine(p, angles)` / `machine_to_part(m, angles)` | point transforms, inverse of each other |
| `angles(axis, near)` | inverse kinematics: angles within limits giving `axis`, nearest to `near`; `None` if unreachable |
| `validate()` | rejects parameters the formulas do not apply to |

## Table-table

A rotary table sits on a tilting axis; the spindle is fixed along machine +Z.
Each rotary axis has a `letter`, a direction `dir` (right-hand rule for a
positive angle) and a point `centre` on the axis at zero angles.

- Forward: the part is rotated by the rotary axis, then by the tilt axis, about
  their centres; the tool axis is machine +Z rotated back into the part.
- Inverse: closed form. Of the two solutions `(B, C)` and `(-B, C +- 180)`,
  the one within limits and nearest the previous angles wins; C is chosen
  without a jump through 360. At the pole (axis along the rotary axis) C keeps
  its previous value.
- Requirements (checked by `validate`): the rotary axis is parallel to Z at
  zero tilt, the tilt axis is perpendicular to Z, directions are non-zero and
  finite, letters differ, ranges have `min < max`.

The [demo](../demo/README.md) has a *table motion* view that animates this
model: the cradle turns by the tilt angle, the table by the rotary angle, and
the spindle only moves in X Y Z. It checks every pose against ncpath's
`machine` coordinates, so it doubles as a visual test of the transform.

The default is a Doosan DVF 5000 (B about -Y with centre Z=50, C about -Z),
taken from a SolidCAM machine file. The centres matter only without TCP; with
TCP only the directions matter.

## Adding a machine type

1. Add `src/kinematics/<type>.rs` with a struct that derives `Serialize`,
   `Deserialize`, `JsonSchema` and uses `#[serde(deny_unknown_fields)]`.
2. Implement `Kinematics` for it. `validate` must reject every configuration
   the formulas do not cover, with a message naming the field.
3. Add a variant to `enum Machine` and to its delegation in `inner()`.
4. In the tests, run `check(&machine)` on at least two realistic
   configurations. `check` verifies a unit tool axis, that the point transforms
   are inverse to each other, and that inverse kinematics reproduces the axis
   within the limits, over a grid of angles.
5. Add a test that compares a few poses with numbers from the machine's
   documentation or a trusted simulator. Plausible-looking output is not
   enough: a wrong axis direction looks plausible.
6. Regenerate the schemas (`cargo run -- --print-schema settings >
   schema/settings.schema.json`, same for `document` and `record`).

Head-head and head-table machines need the tool length (the pivot distance
changes the tip position), so they wait for tool table support. See the
[roadmap](../ROADMAP.md).
