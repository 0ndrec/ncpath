# Macro variables

Under the dialects of controls with FANUC Custom Macro B (`fanuc-mill`,
`fanuc-turn`, `haas-mill`), or wherever `gcode.macros` is `true`, ncpath
follows the program's macro variables:
it runs each assignment in program order and reads a word whose value is a
variable or an expression (`G0 X#500`, `X[#1+2.]`, `G#2`) when that value is
known. Under any other dialect, and under a dialect file, a word with a macro
value is not read, and the block is skipped as `ValueNotRead`; so it is
everywhere when `gcode.macros` is `false`.

The rule is the same as everywhere in ncpath: a value is computed exactly or
not at all. A value ncpath does not know is never guessed.

## Values

A variable is one of:

| value | when |
|---|---|
| a number | written by the program, from numbers it knows |
| vacant | `#0`, or written from a vacant value (`#1=#0`) |
| `G54`'s offset plus a number | a work offset of the first system (`G54`, `#5221`-`#5240` by default) that neither the program nor `initial.work_offsets` gives, and what `+` and `-` make of it (`#5224+90.`) |
| unknown | anything else |

A variable the program reads before it writes it is **unknown**, except
`#0`, the offsets of `G54` and the offsets given in `initial.work_offsets`:
a control keeps common variables (`#100`-`#199`, `#500`-`#999`) and may keep
the others between programs. Which variables hold the work offsets is
`gcode.work_offsets.variables` ([settings](settings.md#gcodework_offsets)).

## Expressions

- numbers, `#n`, `#[expr]` (a variable number must be a whole number from
  0; another is unknown, since the control may round it);
- `+ - * /` and brackets `[ ]`, with `* /` before `+ -`;
- `MOD` of whole numbers from 0; `AND`, `OR`, `XOR` give unknown;
- `SIN COS TAN ASIN ACOS ATAN SQRT ABS ROUND FIX FUP LN EXP POW`, angles in
  degrees. `ROUND` rounds a half away from zero; `FIX` truncates towards
  zero and `FUP` away from it (`FIX[-1.2]` is -1, `FUP[-1.2]` is -2);
- `ATAN[a]/[b]` and `ATAN[a,b]`; a negative arc tangent or arc sine is
  unknown, since a parameter of the control chooses its range;
- vacant counts as 0 in arithmetic and in functions (`#1+2` is 2 when `#1`
  is vacant); a vacant variable alone stays vacant;
- `G54`'s offset plus a number stays one through `+` and `-` with a number,
  and the difference of two of the same axis is a number; anything else of
  it is unknown;
- a division by zero, a function ncpath does not know (`BIN`, `BCD`, named
  variables) or a syntax it does not read gives unknown, and so does
  everything computed from an unknown value.

### Named variables

A variable may be written by a name. In brackets, `X[#_OFSX]` or `[#_ALM]=1`,
the text says where the name ends, and it is read under every dialect. Without
brackets it does not: `X#_OFSXY5.` is `X#_OFSX` and `Y5.` only on a control
that knows `_OFSX`. Such names are given in the
[dialect file](settings.md#dialect), as `variable_names`; none is built in.
The value of a named variable is not known to ncpath: a block with one in a
word is `ValueNotRead`.

A name without brackets that the dialect does not give is text ncpath does not
read: the block is skipped as `TextNotRead`, and every axis whose letter is in
that text is unknown after it (see [skipped blocks](skipped-blocks.md)).

## Statements

| statement | what ncpath does |
|---|---|
| `#n=expr`, `#[expr]=expr` | writes the variable; a write to `#0` is ignored, and a variable number not known, a variable written by its name (`#_OFSX=…`, `[#_OFSX]=…`) or a syntax ncpath does not read makes every variable unknown |
| `IF [cond] THEN #n=expr` | writes it when the condition is true; when the condition is not known, `#n` becomes unknown |
| `IF [cond] GOTO n` | nothing when the condition is false; otherwise reported as `ControlFlow`, and every variable becomes unknown |
| `GOTO`, `WHILE` (or Haas's `WH`), `DO`, `END`, `IF [cond]` alone, `ELSE` | reported as `ControlFlow`; every variable becomes unknown |
| words after `IF [cond] THEN`, `ELSE` or an assignment (`IF [#1 EQ 1] THEN G0 X5.`), or a part not read | nothing when the condition is false; otherwise the block is skipped as `StatementNotRead`, and every variable becomes unknown |

Conditions compare with `EQ NE GT LT GE LE`, joined by `AND`, `OR` and `XOR`
in brackets (`[[#1 GT 0] AND [#2 EQ 0]]`). Vacant differs from 0 under `EQ`
and `NE`, and is 0 under the others.

ncpath walks the lines in order and does not follow jumps or loops: the
lines after a `GOTO` are still built as they come, and the jump is in `skipped`
([jumps and loops](skipped-blocks.md#jumps-and-loops)). No variable is known
after it, and one in a word after a statement in the same line is not read. A block with a block-skip mark (`/`) is built, and
its statements are run.

### System variables

Some variables are the control's own: a write to one sets a tool offset or a
parameter, or raises an alarm (`#3000=1`). ncpath does not model what it does
there, so it reports the block as `SystemVariable` with the numbers written
([skipped blocks](skipped-blocks.md)); under `IF … THEN` with a condition not
known, those it may write. The value is kept for the program, and positions
stay known. Not reported are the work offsets ncpath follows, and a write to a
variable whose number is not known.

Which variables are the control's is the setting
[`gcode.system_variables`](settings.md#gcode): `#1000` and up by default, as
on a FANUC control. A Haas has common variables at `#10000`-`#10999`:
[`haas-trunnion.json`](../examples/settings/haas-trunnion.json) leaves them
out.

### Subprograms

A call that is not expanded (`G65`, `G66`, an `M98` that cannot be
followed) may write any variable, so every variable is unknown after it.

An expanded `M98` call is walked in place, with the caller's variables, and
its assignments run at each repetition. A body with a jump or a loop, or a
statement ncpath does not read, is not expanded (`MacroStatements`), as it may
not run from its first line to its last.

## Words

A word whose value is known is read as if the number were written: `G0 X#1`
with `#1` at 7.5 is `G0 X7.5`. The control rounds such a value to its least
input increment; ncpath uses it as computed, a difference below half that
increment.

The same holds for the modal words: `G#1`, `M#2`, `F#101`, `S[#1*2]`, `T#3`,
`H#3`.

A word whose value is vacant is left out, as on the control: `G0 X#1 Y5.`
with `#1` vacant moves Y only.

A word whose value is unknown, or `G54`'s offset plus a number, is not read:
the block is skipped as `ValueNotRead` (see
[skipped blocks](skipped-blocks.md)). A feed, a speed, a tool or a length
offset not read is unknown until the next one. A `G` code not read loses every
position and every mode it may have set: the blocks after it are skipped as
`ModeNotKnown` until the program gives those modes again (see
[skipped blocks](skipped-blocks.md#modes-after-a-g-code-that-is-not-read)).

## Work offsets

A write to a work offset variable (`#5241=…`) or by `G10 L2` is followed,
and a block in that system is drawn in `G54`'s coordinates by the
difference, the rotary part turning the table: see
[`gcode.work_offsets`](settings.md#gcodework_offsets).

## Not yet

- writes to other system variables are reported, not acted on;
- `#14001`-`#14960` are not read as the same variables as `#7001`-`#7960`;
- `G65` and `G66` bodies are not run, nor an `M98` body with a jump or a
  loop (`MacroStatements`).
