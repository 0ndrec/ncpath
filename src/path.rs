//! Path building: G-code -> blocks of tool poses, and the list of blocks that
//! were not built, with reasons.
//!
//! Rule: better to skip a block and say why than to build it wrong. Axis
//! positions are tracked here from the motion words, not taken from nclex:
//! nclex treats X Y Z in service blocks (G4, G10, G52, G65, G68, G92, ...)
//! as motion.

use crate::arc::{ArcError, ArcMove, ArcRules};
use crate::dialect::dialect_calls;
use crate::gcode::{Code, DrillKind, GCode, LostAxes, ModeGroup, ReportAs, ReturnLevel};
use crate::geom::{Frame, V3, Z, dist, dot, lerp3, normalize, slerp};
use crate::kinematics::Kinematics;
pub use crate::macros::{Condition, Flow};
use crate::macros::{Does, Memory, NoVars, Val, Vars, add, read};
use crate::rapid::{Joints, dogleg};
use crate::settings::{Rapid, Settings};
use crate::states::ModalStates;
use crate::subprogram::{NotExpanded, Role, expand};
use crate::surface::SurfaceLaw;
use crate::words::{Words, xyz};
use nclex::dialect::Dialect;
use nclex::lex::TokenKind;
use nclex::modal::{self, Distance, FeedMode, Motion, Plane, SpeedMode};
use nclex::program::{Line, Program};
use nclex::state::State;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Kind of motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Kind {
    /// G0, rapid move.
    Rapid,
    /// G1, feed move.
    Linear,
    /// G2/G3, arc (helical too).
    Arc,
}

/// How block coordinates relate to the part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Mode {
    /// No TCP and no tilted plane: X Y Z are machine axes. With non-zero
    /// rotary axes the point is mapped through the machine kinematics.
    Plain,
    /// 3+2: X Y Z are in the G68.2 tilted plane; the tool axis is its Z.
    Tilted,
    /// 5 axes with TCP (G43.4/G43.5): X Y Z are the tool tip in part
    /// coordinates; the axis comes from the rotary axes or the I J K vector.
    Tcp,
}

/// Spindle direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Spindle {
    /// M3.
    Cw,
    /// M4.
    Ccw,
    /// M5, and also after M2/M19/M30.
    Stopped,
}

/// Program units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Units {
    /// G21.
    Mm,
    /// G20.
    Inch,
}

impl Units {
    fn of(state: &State) -> Self {
        match state.units() {
            modal::Units::Millimetre => Units::Mm,
            modal::Units::Inch => Units::Inch,
        }
    }
}

/// Cutter radius compensation. The path does not apply it: with `Left` and
/// `Right` the pose tips are the programmed contour, not the cutter centre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum CutterComp {
    /// G40.
    Off,
    /// G41.
    Left,
    /// G42.
    Right,
}

/// Constant surface speed: the spindle turns at `speed` by the
/// circumference at the tool, and at no more than `limit`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SurfaceSpeed {
    /// `S` as programmed: metres per minute, or feet per minute in an inch
    /// program (`gcode.turning.surface_speed`); `null` when unknown.
    pub speed: Option<f64>,
    /// The most revolutions per minute: the program's limit (`G50 S3000`) or
    /// the machine's (`machine.max_spindle_speed`), the lower. `null` when
    /// neither is given or the program's is unknown: then the revolutions, a
    /// feed per revolution and the time are unknown.
    pub limit: Option<f64>,
}

/// Machine modal state in the block: what a simulator needs besides the
/// geometry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Modal {
    pub units: Units,
    /// Work coordinate system: `G54` ... `G59`, `G54.1 P1` ..., or the code
    /// of a preset (`G92`, `G50` on a lathe) given where the tool's position
    /// was unknown, which begins a system of its own. Blocks of different
    /// systems are drawn in `G54`'s coordinates by `offset`, where it is
    /// known.
    pub wcs: String,
    /// The tool in the spindle, or at the cutting position of a turret: the
    /// `T` of the last load. A code of the dialect's effect `tool-change`
    /// (`M6`) loads it; a `T` before that only selects the next tool. In a
    /// dialect without such a code (a lathe's) the `T` word itself loads.
    /// `null` before the first load, and where its number is not known.
    pub tool: Option<i64>,
    /// Length offset (H).
    pub length_offset: Option<i64>,
    /// Spindle speed in revolutions per minute: `S`, or under constant surface
    /// speed (`G96`) on a lathe what it makes at the block's diameter.
    /// `null` when unknown, and where it changes along the block (`speeds`);
    /// in a rapid under `G96` too, as controls differ in when they change it
    /// there; and under `G96` on a milling machine.
    pub speed: Option<f64>,
    /// Constant surface speed (`G96`) on a lathe; left out without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_speed: Option<SurfaceSpeed>,
    /// `null` after an `M` word whose value is not known, until the program
    /// starts or stops the spindle.
    pub spindle: Option<Spindle>,
    /// `null` in the same case, until the program turns it on or off.
    pub coolant: Option<bool>,
    /// `null` after a `G` word whose value is not known, until the program
    /// gives it (`gcode.unread_g_code`).
    pub cutter_comp: Option<CutterComp>,
    /// The work coordinate shift the block is drawn with (`G52` and `G92`
    /// together), `[x, y, z, tilt, rotary]`: the tip of `X0` is at the shift.
    /// Left out when there is none.
    /// `null` for an axis whose shift is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift: Option<Shift>,
    /// The work offset of `wcs` less that of `G54` as the program began,
    /// `[x, y, z, tilt, rotary]`, by which the block is drawn in `G54`'s
    /// coordinates: from `initial.work_offsets` and what the program writes
    /// (`#5241=…`, `G10 L2`). `null` for an axis whose offset is not known:
    /// along it the block lies in its own system. Left out in `G54` when it
    /// is 0 on every axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<Shift>,
}

/// A work coordinate shift of `[x, y, z, tilt, rotary]`; `None` where
/// unknown.
pub type Shift = [Option<f64>; 5];

impl Modal {
    /// `Err` for a state this build cannot name: a newer nclex than the one
    /// in `Cargo.lock` reports it. Never guessed.
    fn of(
        state: &State,
        tool: Option<i64>,
        wcs: &str,
        shift: Shift,
        offset: Shift,
    ) -> Result<Self, String> {
        Ok(Self {
            shift: shift.iter().any(|&s| s != Some(0.0)).then_some(shift),
            offset: offset.iter().any(|&s| s != Some(0.0)).then_some(offset),
            units: Units::of(state),
            wcs: wcs.to_string(),
            tool,
            length_offset: state.length_offset(),
            speed: rpm(state),
            surface_speed: None,
            spindle: match state.spindle() {
                modal::Spindle::Clockwise => Some(Spindle::Cw),
                modal::Spindle::CounterClockwise => Some(Spindle::Ccw),
                modal::Spindle::Stopped => Some(Spindle::Stopped),
                other => {
                    return Err(format!(
                        "nclex reports a spindle state {other:?} that this ncpath does not know"
                    ));
                }
            },
            coolant: Some(state.coolant()),
            cutter_comp: Some(match state.compensation() {
                modal::Compensation::Off => CutterComp::Off,
                modal::Compensation::Left => CutterComp::Left,
                modal::Compensation::Right => CutterComp::Right,
            }),
        })
    }
}

/// Tool position seen from the part and from the machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Tool tip in part coordinates.
    pub tip: V3,
    /// Unit tool axis vector in part coordinates, from the tip towards the spindle.
    pub axis: V3,
    /// Machine rotary axis angles [tilt, rotary], degrees. Rotary is not
    /// wrapped to 0-360: full turns are kept.
    pub rotary: [f64; 2],
    /// Tool tip in machine coordinates at these angles. Without TCP and a
    /// tilted plane it equals the program X Y Z.
    pub machine: V3,
}

/// One program block, split into poses.
#[derive(Debug, Clone)]
pub struct Segment {
    /// Program line index (from zero).
    pub line: usize,
    pub kind: Kind,
    pub mode: Mode,
    /// Feed in program units per minute (G95 is converted through S);
    /// `None` for G0 and when the feed is unknown.
    pub feed: Option<f64>,
    pub modal: Modal,
    /// The G68.2/G68.4 tilted plane active in the block.
    pub frame: Option<Frame>,
    /// Poses from the start to the end of the block (at least two).
    pub poses: Vec<Pose>,
    /// The original lines of the calls the block is inside, outermost first;
    /// empty in the main program.
    pub calls: Vec<usize>,
    /// The drilling cycle (`G83`) the move is part of; `None` for a block
    /// of its own.
    pub cycle: Option<String>,
    /// How the revolutions change along the block; `None` when they do not,
    /// or are unknown.
    pub surface: Option<Varying>,
}

/// Revolutions that change along a block, and the feed per revolution if the
/// feed follows them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Varying {
    pub law: SurfaceLaw,
    pub per_rev: Option<f64>,
}

impl Segment {
    /// Tool tip points.
    pub fn tips(&self) -> impl Iterator<Item = V3> + '_ {
        self.poses.iter().map(|p| p.tip)
    }

    /// The length of the tip's path.
    fn length(&self) -> f64 {
        let steps = self.poses.windows(2);
        steps.map(|w| dist(w[0].tip, w[1].tip)).sum()
    }
}

/// Why a block was not built. In JSON, an object with a `reason` field. Codes
/// in the descriptions are the defaults from [`GCode`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "reason")]
pub enum SkipReason {
    /// The start or end along these axes is unknown: the axis has not been set
    /// yet or its position was lost (after a tilted plane, a machine coordinate
    /// move, probing, a subprogram, a cycle, a coordinate transform).
    UnknownPosition { axes: Vec<char> },
    /// A canned cycle (`G81` ..., on a lathe `G71` ... and `G90`) is not
    /// expanded, and why; `word` names the word for `UnknownWord` and
    /// `MissingWord`. On a lathe the blocks of the contour a cycle cuts (from
    /// `G71 P Q` to the block numbered `Q`) are skipped with it.
    CannedCycle {
        code: String,
        why: CycleNotBuilt,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        word: Option<char>,
    },
    /// An arc with neither a radius nor a centre in its plane, or, under a
    /// dialect with absolute centres, only one of the centre's two words.
    ArcWithoutCentre,
    /// The end of the arc is not on the circle through its start: the radii
    /// there differ by more than the dialect's `radius_tolerance`. The
    /// control would raise an alarm or cut a spiral.
    ArcRadiusMismatch { start: f64, end: f64 },
    /// The arc has words that change it on some controls, such as a number
    /// of turns (`gcode.arc_other_words`: `L`, `P`, `Q`), or a centre word
    /// across its plane that is not 0 (`K` in `G17`).
    ArcWords { words: Vec<char> },
    /// The radius is less than half the chord by more than
    /// `arc_radius_tolerance`; the control would raise an alarm.
    ArcRadiusTooSmall,
    /// The block needs `needed` poses, and `max_poses_per_segment` is `limit`.
    TooManyPoses { needed: usize, limit: usize },
    /// A move in machine coordinates or through a reference point (`G27`-`G30`,
    /// `G53`); the block's axes are unknown after it.
    MachineCoordinates { code: String },
    /// A probing move (`G31`): where it stops is unknown.
    Probe { code: String },
    /// A subprogram or macro call (`M98`, `G65`; motion blocks under `G66`)
    /// that is not expanded, and why; positions after it are unknown.
    Subprogram { code: String, why: NotExpanded },
    /// The block has words whose value ncpath does not know: a macro
    /// variable or an expression it cannot compute (`X#500` before the
    /// program writes `#500`, any under a dialect without FANUC macros), or
    /// a number out of range. The block is not followed: the axes it names
    /// are unknown after it (all of them for a `G` or `M` code, X Y Z in a
    /// cycle), and so is the feed for an `F` word. The codes in the block
    /// that are known (`G55`, `G43.4`) take effect. A call with such a word
    /// is `Subprogram`.
    ValueNotRead { words: Vec<char> },
    /// The block has text that is no word (`X#_OFSX` with a variable name the
    /// dialect does not give, `X1O.`, `X-`, `,R2.`): what the control does
    /// with it is not known. `text` are the pieces, as written. The block is
    /// not followed, as for `ValueNotRead`.
    TextNotRead { text: Vec<String> },
    /// The block has a macro statement with a part ncpath does not read and
    /// the control may run: NC words after `IF [...] THEN` or after an
    /// assignment (`IF [#1 EQ 1] THEN G0 X5.`, `#1=5 G0 X5.`), or a syntax
    /// it does not know. `text` are those parts, as written. Not reported
    /// where the condition is known to be false. The block is not followed,
    /// as for `ValueNotRead`: any letter in `text` may be a word. Every
    /// variable is unknown after it.
    StatementNotRead { text: Vec<String> },
    /// The control may not go on to the next line here: a jump, a loop or a
    /// branch, which ncpath does not follow. It reads the lines after it as
    /// they come, each once, so from here on the path may have blocks the
    /// control does not run, lack repeated ones, and start blocks where the
    /// control does not. `condition` is the statement's, as the control finds
    /// it the first time; a jump whose condition is known to be false is not
    /// reported, as the next line does follow. The block itself is built if
    /// it also moves. Every variable is unknown after it.
    ControlFlow {
        statement: Flow,
        condition: Condition,
    },
    /// The block moves in a mode that is not known: a `G` word before it had
    /// a value ncpath does not know (`G#1`) and may have changed `modes`
    /// (`gcode.unread_g_code`), or the program gave none (axis words before
    /// the first `G0` or `G1`, or after `G80`). The axes it names are unknown
    /// after it.
    ModeNotKnown { modes: Vec<ModeGroup> },
    /// The work coordinate shift along these axes is unknown: `code` set it
    /// by an incremental address (`G50 U10.`), which controls read
    /// differently, or in other units than the path's.
    UnknownShift { code: String, axes: Vec<char> },
    /// A coordinate transform the builder does not track is active
    /// (`G68`, `G51`, `G51.1`, `G12.1`, `G68.2` with `P`), or a shift (`G52`,
    /// `G92`) with a tilted plane or TCP. Or the block moves and also cancels
    /// a transform or a tilted plane that is, or may be, active (`G69 G0 X0`
    /// after `G68`; `code` is the cancelling one).
    Transform { code: String },
    /// The block has axis words and a code that leaves unclear whether they
    /// are a move: a `G` code the dialect does not know, without a motion code
    /// (`G100 X0 Y0`), or a motion code beside one with axis words of its own
    /// (`G50.1 G0 X0`). The block is not built; the axes it names are unknown
    /// after it.
    AxisWordsUnclear { code: String },
    /// Turning the axes to the tilted plane (`G53.1`). The turn itself is not
    /// built; `angles` are the angles after it by inverse kinematics, `null`
    /// if there are none within the axis limits or the plane is unknown.
    ToolAxisControl { angles: Option<[f64; 2]> },
    /// Offset or parameter data setting (`G10`, `G11`) is not modelled.
    OffsetData { code: String },
    /// The block writes these variables of the control
    /// (`gcode.system_variables`): a tool offset, a parameter, an alarm
    /// (`#3000=1`). What the write does on the control is not modelled; the
    /// variables keep their values for the program. Under `IF … THEN` with a
    /// condition not known, it may write them. The work offsets ncpath
    /// follows are not reported.
    SystemVariable { variables: Vec<u32> },
    /// Threading (`G32`) is not built: the spindle and the feed are
    /// synchronised. The tool ends where the block says.
    Threading { code: String },
    /// The block gives an axis both absolutely and by its incremental
    /// address (`X` and `U`): controls differ in which they take. The axis
    /// position is unknown after it.
    AbsoluteAndIncremental { axes: Vec<char> },
    /// A move in other units than the path's: the program changed units
    /// (`G20` after `G21`) after its first move or shift. Positions,
    /// shifts and the settings are in the units of the first; ncpath does
    /// not convert. The axes it moves are unknown after it.
    UnitsChanged { units: Units },
    /// A move of axes the machine model does not have: axes of the dialect
    /// that are neither linear nor the machine's rotary axes, such as `A` on a
    /// B/C table. The block is not built; the other axes in it end where it
    /// says, and later blocks are built as if these axes had not moved.
    ForeignAxis { axes: Vec<char> },
}

/// Why a canned cycle was not built. Codes and words in the descriptions
/// are the defaults of `gcode.drilling`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum CycleNotBuilt {
    /// Drilling cycles are not built: `gcode.drilling.expand` is off.
    Disabled,
    /// A cycle of a lathe: turning, threading, drilling and grooving cycles
    /// are not built.
    Turning,
    /// A cycle `gcode.drilling.cycles` does not list (`G84` tapping, `G76`
    /// fine boring, ...).
    NotListed,
    /// The block has a word the cycle does not define (`I`, a rotary axis):
    /// what the control does with it is not known.
    UnknownWord,
    /// A word the cycle needs was never given, or was last given with a value
    /// not known: the R level `R`, the bottom `Z`, or the peck depth `Q`
    /// (greater than 0).
    MissingWord,
    /// The block sets cycle data (`R`, `Q`, `K`) but has no axis word:
    /// whether the control drills a hole there differs.
    NoAxisWord,
    /// The positioning plane is not `G17`: the hole would not be along Z.
    Plane,
    /// TCP is on.
    Tcp,
    /// The hole position, the initial level or a level's shift is unknown.
    UnknownPosition,
    /// The levels are not in order: the R level must be below or at the
    /// initial level and above the bottom, and the peck clearance or retract
    /// at most the peck depth (more would take the tool above the R level
    /// after the first peck, which controls may not do).
    Levels,
    /// `R` or `Z` was given in the other distance mode (`G90`, `G91`) than
    /// the block's, and not given again.
    DistanceChanged,
    /// The tilted plane changed while the cycle was active.
    PlaneChanged,
    /// `peck_clearance` (for `G83`) or `peck_retract` (for `G73`) is not
    /// set: the moves between pecks are not known.
    PeckParameter,
    /// The repetition count is not a whole number from 1 to 9999.
    Repeat,
}

/// A block that was not built.
#[derive(Debug, Clone, PartialEq)]
pub struct Skipped {
    pub line: usize,
    /// The original lines of the calls the block is inside, outermost first.
    pub calls: Vec<usize>,
    pub reason: SkipReason,
}

/// The program end the build stopped at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProgramEnd {
    pub line: usize,
    /// The end code, for example `M30`.
    pub code: String,
    /// Lines with words after it, which were not read: subprogram bodies, for
    /// example, run only when called.
    pub blocks_after: usize,
}

/// Build result.
#[derive(Debug, Clone, Default)]
pub struct Toolpath {
    /// Built blocks, in the order they run.
    pub segments: Vec<Segment>,
    /// Blocks that could move the machine but were not built, in the order
    /// they run.
    pub skipped: Vec<Skipped>,
    /// Where the build stopped; `None` if the program has no end code and
    /// every line was read.
    pub end: Option<ProgramEnd>,
    /// What the expansion of subprogram calls read.
    pub subprograms: Subprograms,
    /// Presets given where the position was unknown, each beginning a
    /// coordinate system of its own, in the order they run.
    pub new_systems: Vec<NewSystem>,
}

/// A preset (`G92`, `G50` on a lathe) given where the position of `axes` was
/// unknown: a coordinate system of its own begins, so the path after it is
/// not placed relative to the path before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSystem {
    pub line: usize,
    pub code: String,
    pub axes: Vec<char>,
}

/// Subprogram calls expanded and the lines read from them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Subprograms {
    /// Calls expanded, each repetition counted.
    pub calls: usize,
    /// Lines read from called bodies, each repetition counted.
    pub lines: usize,
}

/// A canned cycle `code` not built, for `why`.
fn canned(code: String, why: CycleNotBuilt) -> SkipReason {
    SkipReason::CannedCycle {
        code,
        why,
        word: None,
    }
}

/// The spindle speed in revolutions per minute: the S word in G97, `None`
/// under constant surface speed (G96), where S is a surface speed.
fn rpm(state: &State) -> Option<f64> {
    match state.speed_mode() {
        SpeedMode::Rpm => state.speed().map(|s| s.to_f64()),
        _ => None,
    }
}

/// The codes that call: those of the settings and those of the dialect.
fn calls(d: &Dialect, g: &GCode, lathe: bool) -> Vec<Code> {
    let mut codes = g.subprogram_call.clone();
    codes.extend(dialect_calls(d, g, lathe));
    codes
}

/// Whether the line's words are not axis positions: a subprogram or macro
/// call (its words are arguments), a dwell (time) or data setting (offsets).
/// `calls` are the codes that call ([`calls`]).
fn not_axis_words(w: &Words, g: &GCode, calls: &[Code]) -> bool {
    w.any(calls).is_some() || w.any(&g.dwell).is_some() || w.any(&g.data_setting).is_some()
}

/// The first word of a lathe-only axis (`gcode.turning_axes`) in a block whose
/// words are axis positions: the line index, the letter and the block. Any
/// line counts, after the program end too: subprograms are part of the program.
pub fn turning_word(program: &Program, g: &GCode) -> Option<(usize, char, String)> {
    if g.turning_axes.is_empty() {
        return None;
    }
    let calls = calls(program.dialect(), g, false);
    program.lines().find_map(|line| {
        let letter = line.tokens().find_map(|t| match t.kind() {
            TokenKind::Word { address, .. } => {
                let a = address.to_ascii_uppercase();
                g.turning_axes.contains(&a).then_some(a)
            }
            _ => None,
        })?;
        if not_axis_words(&Words::of(&line), g, &calls) {
            return None;
        }
        Some((line.index(), letter, line.content().trim().to_string()))
    })
}

/// TCP mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tcp {
    Off,
    Angles,
    Vector,
}

/// An active transform the builder does not track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Active {
    /// The rule from `gcode.transforms` with this index.
    Rule(usize),
    /// A tilted plane given other than by Euler angles.
    TiltedOther,
}

/// State the builder tracks itself.
struct Tracker {
    tcp: Tcp,
    frame: Option<Frame>,
    /// Axis positions [X, Y, Z, tilt, rotary] in the work system: program
    /// coordinates plus the shift (`local`, `preset`); `None` means unknown.
    pos: [Option<f64>; 5],
    /// Axes whose position can be lost (mentioned by the program or unknown
    /// from the start). The others stay where they are.
    tracked: [bool; 5],
    vector: Option<V3>,
    /// Last machine angles: for continuity of inverse kinematics.
    angles: [f64; 2],
    wcs: String,
    /// Active transforms and their codes, for messages.
    active: Vec<(Active, String)>,
    /// Work coordinate shifts of [X, Y, Z, tilt, rotary]: local (`G52`) and
    /// preset (`G92`). An absolute word `v` is at `v + local + preset` in the
    /// work system; an incremental one needs no shift. `None`: unknown.
    local: [Option<f64>; 5],
    preset: [Option<f64>; 5],
    /// The work offset the block is drawn with, relative to `G54` as the
    /// program began: `offset` where known, 0 where not.
    work: [f64; 5],
    /// The work offset of the system relative to `G54`; `None` where not
    /// known.
    offset: Shift,
    /// The code that last left the shift of each axis not zero.
    shift_by: [Option<String>; 5],
    /// Modal threading (lathe): its code.
    threading: Option<String>,
    /// The contour blocks of a cycle being skipped (lathe): the sequence
    /// number of the last one, and the cycle's code.
    contour: Option<(f64, String)>,
    /// The units of the path: those of the first move or shift. `None`
    /// before it.
    units: Option<Units>,
    /// The units the feed was last given in.
    feed_units: Option<Units>,
    /// Where a drilling cycle returns after each hole (`G98`, `G99`).
    return_level: ReturnLevel,
    /// The data of the active drilling cycle; `None` outside one.
    cycle: Option<CycleData>,
    /// Modes a `G` word not read may have changed, until a code gives them.
    unknown: BTreeSet<ModeGroup>,
    /// Transforms such a word may have set or cancelled; not empty while
    /// `unknown` has `Transforms`.
    maybe: Vec<Active>,
    /// For each rule of `gcode.transforms` whose cancelling code names axes
    /// (`cancel_takes_axes`): the axes it is, or may be, active for.
    held: Vec<BTreeSet<char>>,
    /// The feed was last given while the units were not known.
    feed_unsure: bool,
    /// `S` was last given while what it is was not known (`G96`, `G97`).
    speed_unsure: bool,
    /// The program's limit of the revolutions under `G96`.
    limit: ProgramLimit,
    /// The units the surface speed was last given in.
    surface_units: Option<Units>,
    /// The last `G96` names an axis for the diameter that is not X, or not
    /// known.
    surface_axis_other: bool,
    /// The tool axis vector was last given by a word not read.
    vector_lost: bool,
    /// An `M` word not read may have changed the spindle, the coolant.
    spindle_unknown: bool,
    coolant_unknown: bool,
}

/// The limit of the revolutions a program gives (`G50 S3000`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum ProgramLimit {
    /// None so far.
    NotGiven,
    Is(f64),
    /// Given by a value not known, or perhaps given.
    NotKnown,
}

/// A level of a drilling cycle (`R`, `Z`) as given.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Level {
    /// In `G90`: the position as programmed, shifted when it is used (a
    /// `G52` given during the cycle moves it, as on FANUC).
    Absolute(f64),
    /// Given both absolutely and by an incremental address.
    Both,
    /// In `G91`: `R` from the initial level, `Z` from the R level.
    Incremental(f64),
}

/// What a drilling cycle keeps from block to block (FANUC: modal data).
#[derive(Debug, Clone, Copy)]
struct CycleData {
    /// Z when the cycle began; `None` if unknown.
    initial: Option<f64>,
    /// The tilted plane when it began.
    frame: Option<Frame>,
    r: Option<Level>,
    z: Option<Level>,
    /// Peck depth.
    q: Option<f64>,
}

/// The program letters of the axes [X, Y, Z, tilt, rotary] and how their
/// words are read.
struct Axes {
    /// `None` for an axis the machine does not have.
    letters: [Option<char>; 5],
    /// The dialect's incremental address of each axis (`U` for `X`).
    incremental: [Option<char>; 5],
    /// Factor from a word to the position: 0.5 for X given as a diameter.
    scale: [f64; 5],
}

/// Where a block's words put one axis.
enum End {
    /// No word for the axis.
    Same,
    /// An absolute word, already in program units: the shift is to be added.
    Absolute(f64),
    /// A distance from the start.
    By(f64),
    /// Both an absolute word and its incremental address.
    Both,
}

/// The sequence number of a line.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Number {
    None,
    Is(f64),
    /// Given by a value that is not known.
    NotRead,
}

impl Axes {
    /// The absolute and incremental-address words of axis `k`, scaled.
    fn words(&self, w: &Words, k: usize) -> (Option<f64>, Option<f64>) {
        let read = |a: Option<char>| a.and_then(|a| w.get(a)).map(|v| v * self.scale[k]);
        (read(self.letters[k]), read(self.incremental[k]))
    }

    fn mentions(&self, w: &Words, k: usize) -> bool {
        let (a, i) = self.words(w, k);
        a.is_some() || i.is_some()
    }

    /// Whether the block names axis `k` by a word whose value is not read.
    fn names_unread(&self, w: &Words, k: usize) -> bool {
        [self.letters[k], self.incremental[k]]
            .into_iter()
            .flatten()
            .any(|a| w.unread().contains(&a))
    }

    /// Whether the block names axis `k`, by a word that is read or in what is
    /// not.
    fn may_name(&self, w: &Words, k: usize) -> bool {
        self.mentions(w, k)
            || [self.letters[k], self.incremental[k]]
                .into_iter()
                .flatten()
                .any(|a| w.may_have(a))
    }

    /// Where the words of the block put axis `k`, in distance mode `absolute`.
    fn end(&self, w: &Words, k: usize, absolute: bool) -> End {
        match self.words(w, k) {
            (Some(_), Some(_)) => End::Both,
            (Some(v), None) if absolute => End::Absolute(v),
            (Some(v), None) | (None, Some(v)) => End::By(v),
            (None, None) => End::Same,
        }
    }

    /// The letter of axis `k`, for messages.
    fn name(&self, k: usize) -> char {
        self.letters[k].unwrap_or('?')
    }
}

impl Tracker {
    /// The whole shift of axis `k`.
    fn shift(&self, k: usize) -> Option<f64> {
        Some(self.local[k]? + self.preset[k]? + self.work[k])
    }

    /// The shifts of `G52` and `G92`, without the work offset.
    fn own_shift(&self) -> Shift {
        std::array::from_fn(|k| Some(self.local[k]? + self.preset[k]?))
    }

    /// Sets the shifts of axis `k` by `code`. No axis moves.
    fn reshift(&mut self, k: usize, local: Option<f64>, preset: Option<f64>, code: &str) {
        self.local[k] = local;
        self.preset[k] = preset;
        self.shift_by[k] = (self.own_shift()[k] != Some(0.0)).then(|| code.to_string());
    }

    fn forget(&mut self, axes: impl IntoIterator<Item = usize>) {
        for k in axes {
            if self.tracked[k] {
                self.pos[k] = None;
            }
        }
    }

    fn forget_linear(&mut self) {
        self.forget(0..3);
    }

    fn forget_all(&mut self) {
        self.forget(0..5);
    }

    fn has(&self, a: Active) -> bool {
        self.active.iter().any(|(b, _)| *b == a)
    }

    /// Whether the mode is known.
    fn knows(&self, mode: ModeGroup) -> bool {
        !self.unknown.contains(&mode)
    }

    /// The program sets or cancels the transform by a code of its own.
    fn settle(&mut self, a: Active) {
        self.maybe.retain(|b| *b != a);
        if self.maybe.is_empty() {
            self.unknown.remove(&ModeGroup::Transforms);
        }
    }
}

enum Outcome {
    Segment(Box<Segment>),
    /// The moves of a drilling cycle, in the order they run.
    Segments(Vec<Segment>),
    Skip(SkipReason),
    Nothing,
    /// The build cannot go on: see [`Modal::of`].
    Fail(String),
}

/// How the points of a block become poses: its mode, tilted plane and, for
/// TCP by vector, the tool axis vectors at its start and end.
#[derive(Clone, Copy)]
struct View {
    mode: Mode,
    frame: Frame,
    vectors: Option<(V3, V3)>,
}

/// Builds the path. The settings must pass [`Settings::validate`].
/// Subprogram calls are expanded first (`subprogram::expand`): the build
/// walks the expanded lines, and every line in the result is a line of
/// `program`.
///
/// # Errors
///
/// A state this build cannot name (see `Modal::of`), with its line.
pub fn toolpath(original: &Program, settings: &Settings) -> Result<Toolpath, String> {
    let m: &dyn Kinematics = &settings.machine;
    let g = &settings.gcode;
    let macros = settings.follows_macros();
    let e = expand(original, g, macros).map_err(|err| format!("expanding subprograms: {err}"))?;
    let program = e.program();
    let d = program.dialect();
    let lathe = settings.machine.lathe();
    let [tilt, rot] = m.letters();
    let [x, y, z] = g.linear_axes;
    // A lathe has X and Z; Y and the rotary axes of a lathe dialect are
    // foreign to it.
    let letters = match lathe {
        Some(_) => [Some(x), None, Some(z), None, None],
        None => [Some(x), Some(y), Some(z), tilt, rot],
    };
    let incremental_of = |a: char| {
        d.incremental_addresses()
            .find(|&(axis, _)| axis.eq_ignore_ascii_case(&a))
            .map(|(_, address)| address.to_ascii_uppercase())
    };
    let ax = Axes {
        letters,
        incremental: letters.map(|l| l.and_then(incremental_of)),
        scale: match lathe {
            Some(l) if l.diameter => [0.5, 1.0, 1.0, 1.0, 1.0],
            _ => [1.0; 5],
        },
    };
    let walk_end = e.end().map_or(program.line_count(), |end| end + 1);

    // Axes the program mentions, in the lines the build reads (up to the
    // main program end, with the bodies of expanded calls) and not as call
    // arguments, dwell time or offset data; a word with a macro value counts.
    // Turning to the plane sets the angles itself, so the rotary axes count
    // as mentioned too.
    let calls = calls(d, g, lathe.is_some());
    let mut used = [false; 5];
    for line in program.lines_in(0..walk_end) {
        let w = Words::of(&line);
        if !not_axis_words(&w, g, &calls) {
            for (k, u) in used.iter_mut().enumerate() {
                *u |= ax.mentions(&w, k) || ax.names_unread(&w, k);
            }
        }
        if w.any(&g.tilted_plane.tool_axis_control).is_some() {
            used[3] = true;
            used[4] = true;
        }
    }
    // Axes of the dialect the machine model does not have, with their
    // incremental addresses.
    let foreign: Vec<(char, Option<char>)> = d
        .axes()
        .filter(|&a| !letters.contains(&Some(a)))
        .map(|a| (a, incremental_of(a)))
        .collect();
    let init = &settings.initial;
    // An axis the machine does not have stays at 0.
    let pos: [Option<f64>; 5] = std::array::from_fn(|k| match init.position[k] {
        _ if letters[k].is_none() => Some(0.0),
        Some(v) => Some(v * ax.scale[k]),
        None if !used[k] && init.unused_axes_zero => Some(0.0),
        None => None,
    });
    let tracked: [bool; 5] =
        std::array::from_fn(|k| letters[k].is_some() && (used[k] || pos[k].is_none()));
    // The sequence number of each line, to find the end of a cycle's contour.
    let numbers: Vec<Number> = program
        .lines_in(0..walk_end)
        .map(|line| match line.facts().block_number() {
            Some(n) => Number::Is(n as f64),
            None if Words::of(&line)
                .unread()
                .contains(&d.block_address().to_ascii_uppercase()) =>
            {
                Number::NotRead
            }
            None => Number::None,
        })
        .collect();
    // The dialect's codes with an effect.
    let codes_with = |effect: fn(modal::Effect) -> bool| {
        d.codes()
            .filter(move |(_, _, code)| code.effects().iter().any(effect))
            .map(|(letter, number, _)| Code {
                letter: letter.to_ascii_uppercase(),
                number: number.to_f64(),
            })
    };
    // Codes that load the tool; without one, the tool word loads.
    let load_codes: Vec<Code> = codes_with(|e| matches!(e, modal::Effect::ToolChange)).collect();
    let tool_letter = d
        .address(nclex::dialect::WordRole::Tool)
        .map(|a| a.to_ascii_uppercase());
    // Codes of a motion other than threading, which they end. The cycles of
    // `turning` are other codes on a mill (`G90`, `G92`).
    let turning = lathe.map(|_| g.turning.cycles.iter().chain(&g.turning.contour_cycles));
    let motion_codes: Vec<Code> = codes_with(|e| matches!(e, modal::Effect::Motion(_)))
        .filter(|code| code.letter == 'G')
        .chain(turning.into_iter().flatten().copied())
        .collect();

    // A table that is not complete does not tell which codes are unknown.
    let known_codes = d.has_complete_table('G').then(|| {
        let mut known: Vec<f64> = d
            .codes()
            .filter(|(letter, _, _)| letter.eq_ignore_ascii_case(&'G'))
            .map(|(_, number, _)| number.to_f64())
            .collect();
        known.sort_by(f64::total_cmp);
        known
    });

    // The codes that give each mode a `G` word not read may change. A mode
    // without codes cannot change.
    let effects = |effect: fn(modal::Effect) -> bool| codes_with(effect).collect::<Vec<_>>();
    let mode_codes: Vec<(ModeGroup, Vec<Code>)> = ModeGroup::ALL
        .into_iter()
        .filter_map(|mode| {
            let codes = match mode {
                ModeGroup::Motion => {
                    let mut codes = effects(|e| matches!(e, modal::Effect::CancelCycle));
                    codes.extend(&motion_codes);
                    if lathe.is_some() {
                        codes.extend(&g.turning.threading);
                    }
                    codes
                }
                ModeGroup::Plane => effects(|e| matches!(e, modal::Effect::Plane(_))),
                ModeGroup::Distance => effects(|e| matches!(e, modal::Effect::Distance(_))),
                ModeGroup::Units => effects(|e| matches!(e, modal::Effect::Units(_))),
                ModeGroup::WorkSystem => {
                    [&g.work_offsets.codes[..], &g.work_offsets.extended].concat()
                }
                ModeGroup::Tcp => [&g.tcp.angles[..], &g.tcp.vector, &g.tcp.cancel].concat(),
                ModeGroup::CycleReturn => {
                    [&g.drilling.return_initial[..], &g.drilling.return_r].concat()
                }
                ModeGroup::FeedMode => effects(|e| matches!(e, modal::Effect::FeedMode(_))),
                ModeGroup::SpeedMode => effects(|e| matches!(e, modal::Effect::SpeedMode(_))),
                ModeGroup::CutterComp => effects(|e| matches!(e, modal::Effect::Compensation(_))),
                // Kept for each axis and each transform.
                ModeGroup::Shifts | ModeGroup::Transforms => return None,
            };
            (!codes.is_empty()).then_some((mode, codes))
        })
        .collect();

    // The axis of each variable of a work offset: the control's order.
    let order: Vec<char> = if g.work_offsets.axes.is_empty() {
        letters.iter().flatten().copied().collect()
    } else {
        g.work_offsets.axes.clone()
    };
    let control: [Option<u32>; 5] = std::array::from_fn(|k| {
        let letter = letters[k]?;
        let i = order.iter().position(|&c| c == letter)?;
        u32::try_from(i).ok()
    });
    let mut initial_vars = std::collections::BTreeMap::new();
    for (wcs, values) in &init.work_offsets {
        if let Some(base) = g.work_offsets.variables(wcs) {
            for (k, v) in values.iter().enumerate() {
                if let (Some(v), Some(i)) = (v, control[k]) {
                    initial_vars.insert(base + i, *v);
                }
            }
        }
    }

    let mut b = Builder {
        m,
        g,
        settings,
        macros,
        memory: Memory::new(
            initial_vars,
            g.work_offsets
                .codes
                .first()
                .and_then(|c| g.work_offsets.variables(&c.to_string()))
                .map(|first| (first, g.work_offsets.stride())),
            &g.work_offsets.aliases(),
        ),
        control,
        tool: None,
        arc: ArcRules {
            centre: g.arc_centre,
            radius: g.arc_radius,
            absolute_centres: program.dialect().absolute_arc_centres(),
            tol: settings.tol,
            radius_tolerance: settings.arc_radius_tolerance,
            end_tolerance: 0.0, // set for the units of each arc
            min_move: settings.min_move,
            max_points: settings.max_poses_per_segment,
        },
        ax,
        lathe: lathe.is_some(),
        foreign,
        numbers,
        motion_codes,
        calls,
        known_codes,
        cancelled: None,
        end_tolerance: [modal::Units::Millimetre, modal::Units::Inch]
            .map(|u| d.radius_tolerance(u).to_f64()),
        mode_codes,
        spindle_codes: effects(|e| matches!(e, modal::Effect::Spindle(_))),
        coolant_codes: effects(|e| matches!(e, modal::Effect::Coolant(_))),
        limit_codes: effects(|e| matches!(e, modal::Effect::SpeedLimit)),
        surface_codes: effects(|e| matches!(e, modal::Effect::SpeedMode(SpeedMode::Surface))),
        new_system: None,
        feed_letter: program.dialect().address(nclex::dialect::WordRole::Feed),
        speed_letter: program.dialect().address(nclex::dialect::WordRole::Speed),
        t: Tracker {
            tcp: Tcp::Off,
            frame: None,
            pos,
            tracked,
            vector: None,
            angles: [pos[3].unwrap_or(0.0), pos[4].unwrap_or(0.0)],
            wcs: init.wcs.clone(),
            active: Vec::new(),
            local: [Some(0.0); 5],
            preset: [Some(0.0); 5],
            work: [0.0; 5],
            offset: [Some(0.0); 5],
            shift_by: Default::default(),
            threading: None,
            contour: None,
            units: None,
            feed_units: None,
            return_level: g.drilling.default_return,
            cycle: None,
            unknown: BTreeSet::new(),
            maybe: Vec::new(),
            held: vec![BTreeSet::new(); g.transforms.len()],
            feed_unsure: false,
            speed_unsure: false,
            limit: ProgramLimit::NotGiven,
            surface_units: None,
            surface_axis_other: false,
            vector_lost: false,
            spindle_unknown: false,
            coolant_unknown: false,
        },
    };
    let mut out = Toolpath {
        subprograms: Subprograms {
            calls: e.calls,
            lines: e.lines,
        },
        ..Toolpath::default()
    };
    let mut states = ModalStates::new(program);
    // The expanded lines, so in the order they run.
    for (walk, line) in program.lines().enumerate().take(walk_end) {
        let (w, state) = if b.macros {
            (
                Words::read(&line, &b.memory),
                states.after(&line, &b.memory),
            )
        } else {
            (Words::of(&line), states.after(&line, &NoVars))
        };
        let state = state.map_err(|err| format!("line {}: {err}", e.line(walk) + 1))?;
        let loads = if load_codes.is_empty() {
            tool_letter.is_some_and(|t| w.get(t).is_some() || w.unread().contains(&t))
        } else {
            w.any(&load_codes).is_some()
        };
        if loads {
            b.tool = state.tool();
        }
        if !load_codes.is_empty() && w.unread().contains(&'M') {
            // It may load the tool.
            b.tool = None;
        }
        let at = e.line(walk);
        let outcome = b.block(&line, &state, &w, e.role(walk), walk);
        let mut set = Vec::new();
        let mut flows = Vec::new();
        if b.macros {
            // A call not expanded may write any variable.
            if matches!(outcome, Outcome::Skip(SkipReason::Subprogram { .. })) {
                b.memory.lose();
            }
            for token in line.tokens() {
                match token.kind() {
                    TokenKind::Macro => {
                        let ran = b.memory.run(token.text());
                        set.extend(ran.wrote.filter(|&n| b.sets_the_control(n)));
                        flows.extend(ran.flow);
                    }
                    // An assignment not read (`#_OFSX=…` with a name the
                    // dialect does not give): to which variable, is not known.
                    TokenKind::Other if token.text() == "=" => b.memory.lose(),
                    _ => {}
                }
            }
        } else {
            // The order of the lines is the control's all the same.
            for token in line.tokens().filter(|t| t.kind() == TokenKind::Macro) {
                let s = read(token.text(), &NoVars);
                if let Does::Flow(flow) = s.does {
                    flows.push((flow, s.condition));
                }
            }
        }
        if let Some((code, axes)) = b.new_system.take() {
            out.new_systems.push(NewSystem {
                line: at,
                code,
                axes,
            });
        }
        match outcome {
            Outcome::Segment(mut s) => {
                s.line = at;
                s.calls = e.calls(walk).to_vec();
                out.segments.push(*s);
            }
            Outcome::Segments(list) => {
                for mut s in list {
                    s.line = at;
                    s.calls = e.calls(walk).to_vec();
                    out.segments.push(s);
                }
            }
            Outcome::Skip(reason) => out.skipped.push(Skipped {
                line: at,
                calls: e.calls(walk).to_vec(),
                reason,
            }),
            Outcome::Nothing => {}
            Outcome::Fail(err) => return Err(format!("line {}: {err}", at + 1)),
        }
        for (statement, condition) in flows {
            // Under a block-skip mark the operator's switch decides.
            let condition = if line.facts().is_skipped() {
                Condition::Unknown
            } else {
                condition
            };
            out.skipped.push(Skipped {
                line: at,
                calls: e.calls(walk).to_vec(),
                reason: SkipReason::ControlFlow {
                    statement,
                    condition,
                },
            });
        }
        if !set.is_empty() {
            out.skipped.push(Skipped {
                line: at,
                calls: e.calls(walk).to_vec(),
                reason: SkipReason::SystemVariable { variables: set },
            });
        }
        if Some(walk) == e.end()
            && let Some(code) = w.any(&g.program_end)
        {
            out.end = Some(ProgramEnd {
                line: at,
                code: code.to_string(),
                blocks_after: e.unread_after_end(),
            });
        }
    }
    Ok(out)
}

struct Builder<'a> {
    m: &'a dyn Kinematics,
    g: &'a GCode,
    settings: &'a Settings,
    /// Macro statements and values are followed (`Settings::follows_macros`).
    macros: bool,
    /// The program's variables, work offsets among them.
    memory: Memory,
    /// The control's number of each axis, from 0: the axis of a work offset
    /// variable and of `G10`.
    control: [Option<u32>; 5],
    /// The tool loaded, not the one selected for the next change.
    tool: Option<i64>,
    arc: ArcRules,
    ax: Axes,
    /// The machine is a lathe: `gcode.turning` is read.
    lathe: bool,
    /// Dialect axes that are not in `ax.letters`, with their incremental
    /// addresses.
    foreign: Vec<(char, Option<char>)>,
    /// The sequence number (`N`) of each line walked.
    numbers: Vec<Number>,
    /// G codes of a motion other than threading.
    motion_codes: Vec<Code>,
    /// The codes that call, of the settings and of the dialect.
    calls: Vec<Code>,
    /// The G codes the dialect knows, in order; `None` where its table is not
    /// complete.
    known_codes: Option<Vec<f64>>,
    /// The code of this block that cancels a transform or a tilted plane
    /// that is, or may be, active.
    cancelled: Option<Code>,
    /// How much the radii at both ends of an arc may differ, in millimetres
    /// and in inches: the dialect's.
    end_tolerance: [f64; 2],
    /// The codes that give each mode a `G` word not read may change.
    mode_codes: Vec<(ModeGroup, Vec<Code>)>,
    /// The codes that start or stop the spindle, and the coolant.
    spindle_codes: Vec<Code>,
    coolant_codes: Vec<Code>,
    /// The codes with the limit of the revolutions, and those of constant
    /// surface speed.
    limit_codes: Vec<Code>,
    surface_codes: Vec<Code>,
    /// The code and axes of a preset of this block that began a system of
    /// its own.
    new_system: Option<(String, Vec<char>)>,
    /// The dialect's feed address.
    feed_letter: Option<char>,
    /// The dialect's speed address.
    speed_letter: Option<char>,
    t: Tracker,
}

impl Builder<'_> {
    /// The code to name for a shift of axis `k`: the `G52` or `G92` that set
    /// it, or else the work system.
    fn shift_code(&self, k: usize) -> String {
        self.t.shift_by[k]
            .clone()
            .unwrap_or_else(|| self.t.wcs.clone())
    }

    /// Sets the work offset of the block from the system and the variables.
    /// On a lathe the offsets are not applied.
    fn update_work(&mut self, units: Units) {
        let system = (!self.lathe)
            .then(|| self.g.work_offsets.variables(&self.t.wcs))
            .flatten();
        for k in 0..5 {
            let offset = if self.lathe || self.ax.letters[k].is_none() {
                Some(0.0)
            } else {
                system.and_then(|base| self.relative(base, k, units))
            };
            self.t.offset[k] = offset;
            self.t.work[k] = offset.unwrap_or(0.0);
        }
    }

    /// The work offset of axis `k` of the system whose variables begin at
    /// `base`, less that of `G54` as the program began; `None` if not known.
    fn relative(&self, base: u32, k: usize, units: Units) -> Option<f64> {
        let wo = &self.g.work_offsets;
        let i = self.control[k].filter(|&i| i < wo.stride())?;
        // Offsets are in the units of the path.
        if k < 3 && self.t.units.is_some_and(|u| u != units) {
            return None;
        }
        // The external offset adds to every system: once written, the
        // difference to the start is not known.
        if wo.external().is_some_and(|e| self.memory.written(e + i)) {
            return None;
        }
        let frame = wo.variables(&wo.codes.first()?.to_string())?;
        match self.memory.get(base + i) {
            Val::Offset { axis, plus } if u32::from(axis) == i => Some(plus),
            Val::Num(x) => Some(x - self.memory.initial(frame + i)?),
            _ => None,
        }
    }

    /// The data setting of `gcode.work_offsets.data` (FANUC's `G10 L2` and
    /// `G10 L20`), under macros: writes the work offset variables of the
    /// system it names, as given in `G90` and added in `G91`. `false` for
    /// any other data setting, which is not followed.
    fn offset_data(&mut self, w: &Words, absolute: bool) -> bool {
        let wo = &self.g.work_offsets;
        let Some(data) = wo.data.as_ref().filter(|_| self.macros && !self.lathe) else {
            return false;
        };
        if !w.has(data.code) {
            return false;
        }
        let (Some(kind), Some(system)) = (w.get(data.type_word), w.get(data.system_word)) else {
            return false;
        };
        let Some(base) = wo.data_system(kind, system) else {
            return false;
        };
        let stride = wo.stride();
        for k in 0..5 {
            let (Some(letter), Some(i)) = (self.ax.letters[k], self.control[k]) else {
                continue;
            };
            if i >= stride {
                continue;
            }
            if let Some(v) = w.get(letter) {
                let var = base + i;
                let value = if absolute {
                    Val::Num(v)
                } else {
                    add(self.memory.get(var), Val::Num(v))
                };
                self.memory.set(var, value);
            }
        }
        true
    }

    /// Whether a write to variable `n` sets something on the control that
    /// ncpath does not follow.
    fn sets_the_control(&self, n: u32) -> bool {
        let system =
            |&(first, last): &(u32, Option<u32>)| n >= first && last.is_none_or(|last| n <= last);
        let offset = || {
            let axis = self.g.work_offsets.axis_of(self.memory.canonical(n));
            // Offsets are not applied on a lathe, nor of an axis the
            // machine does not have.
            !self.lathe && axis.is_some() && self.control.contains(&axis)
        };
        self.g.system_variables.iter().any(system) && !offset()
    }

    /// Axes mentioned in the line, by an absolute word or an incremental
    /// address.
    fn mentioned(&self, w: &Words) -> Vec<usize> {
        (0..5).filter(|&k| self.ax.mentions(w, k)).collect()
    }

    /// Moves the tracked position to where the block's words put each axis,
    /// for a block that is not built. Where that cannot be known (a shift
    /// unknown, both kinds of word) the position becomes unknown.
    fn advance(&mut self, w: &Words, absolute: bool, shift: &[Option<f64>; 5]) {
        for (k, sh) in shift.iter().enumerate() {
            match self.ax.end(w, k, absolute) {
                End::Same => {}
                End::Absolute(v) => self.t.pos[k] = sh.map(|s| v + s),
                End::By(v) => self.t.pos[k] = self.t.pos[k].map(|p| p + v),
                End::Both => self.t.pos[k] = None,
            }
        }
    }

    /// The turning cycles and their contours, on a lathe: `Some` for a block
    /// that is one of them.
    fn turning_cycle(&mut self, w: &Words, walk: usize) -> Option<Outcome> {
        if let Some((q, code)) = self.t.contour.clone() {
            if self.numbers[walk] == Number::Is(q) {
                self.t.contour = None;
            }
            return Some(if !(0..5).any(|k| self.ax.may_name(w, k)) {
                Outcome::Nothing
            } else {
                Outcome::Skip(canned(code, CycleNotBuilt::Turning))
            });
        }
        let t = &self.g.turning;
        let contour = w.any(&t.contour_cycles);
        let code = contour.or_else(|| w.any(&t.cycles))?.to_string();
        self.t.forget_linear();
        // The control runs on after the contour's last block, if there is one
        // ahead; otherwise only this block is the cycle's.
        if contour.is_some() {
            let ahead = &self.numbers[walk + 1..];
            let end = w.get(t.contour_end);
            if let Some(q) = end
                && ahead.contains(&Number::Is(q))
            {
                self.t.contour = Some((q, code.clone()));
            } else if w.may_have(t.contour_end) || end.is_some() && ahead.contains(&Number::NotRead)
            {
                // Which block is the last is not known: no number equals
                // this one, so none after the cycle is built.
                self.t.contour = Some((f64::NAN, code.clone()));
            }
        }
        Some(Outcome::Skip(canned(code, CycleNotBuilt::Turning)))
    }

    /// How many pieces a turn of `turn` degrees needs (at least 1).
    fn pieces(&self, turn: f64) -> usize {
        if turn > 0.0 {
            (turn / self.settings.angle_step)
                .ceil()
                .clamp(1.0, usize::MAX as f64) as usize
        } else {
            1
        }
    }

    /// Notes which modes the block gives by codes of their own, and which it
    /// may change by a word that is not read.
    fn modes(&mut self, w: &Words) {
        for (mode, codes) in &self.mode_codes {
            if w.any(codes).is_some() {
                self.t.unknown.remove(mode);
            }
        }
        let wo = &self.g.work_offsets;
        if w.any(&wo.extended).is_some() && w.may_have(wo.number_word) {
            // `G54.1 P#1`.
            self.t.unknown.insert(ModeGroup::WorkSystem);
        }
        if w.any(&self.spindle_codes).is_some() {
            self.t.spindle_unknown = false;
        }
        if w.any(&self.coolant_codes).is_some() {
            self.t.coolant_unknown = false;
        }
        if w.unread().contains(&'M') {
            self.t.spindle_unknown = !self.spindle_codes.is_empty();
            self.t.coolant_unknown = !self.coolant_codes.is_empty();
        }
        if !w.unread().contains(&'G') {
            return;
        }
        let g = self.g;
        for &mode in &g.unread_g_code {
            match mode {
                ModeGroup::Shifts => {
                    for k in (0..5).filter(|&k| self.ax.may_name(w, k)) {
                        self.t.reshift(k, None, None, "G");
                    }
                }
                ModeGroup::Transforms => {
                    self.t.maybe = (0..self.g.transforms.len()).map(Active::Rule).collect();
                    let all: BTreeSet<char> = self.ax.letters.iter().flatten().copied().collect();
                    self.t.held.fill(all);
                    if !self.lathe && !self.g.tilted_plane.set.is_empty() {
                        self.t.maybe.push(Active::TiltedOther);
                    }
                    if !self.t.maybe.is_empty() {
                        self.t.unknown.insert(mode);
                    }
                }
                // A lathe has no TCP, so no such word turns it on.
                ModeGroup::Tcp if self.lathe => {}
                _ if self.mode_codes.iter().any(|(m, _)| *m == mode) => {
                    self.t.unknown.insert(mode);
                    if mode == ModeGroup::Tcp {
                        self.t.vector_lost = true;
                    }
                    if mode == ModeGroup::SpeedMode {
                        // A new mode needs a new `S`.
                        self.t.speed_unsure = true;
                    }
                }
                _ => {}
            }
        }
    }

    /// A block with axis words is not built while transforms are, or may be,
    /// active: what each of them loses. Under a modal macro (`G66`) the block
    /// calls it, and it may write any variable.
    fn lose_to_transforms(&mut self) {
        let rules: Vec<usize> = (0..self.g.transforms.len())
            .filter(|&i| {
                let me = Active::Rule(i);
                self.t.has(me) || self.t.maybe.contains(&me)
            })
            .collect();
        for rule in rules.into_iter().map(|i| &self.g.transforms[i]) {
            self.lose(rule.lost);
            if rule.report_as == ReportAs::Subprogram {
                self.memory.lose();
            }
        }
    }

    /// A block with a word whose value is not known, or with text that is no
    /// word: its codes that are read take effect, and what the rest may
    /// change is unknown after it.
    fn not_read(&mut self, state: &State, w: &Words, units: Units) -> Outcome {
        let g = self.g;
        let skip = Outcome::Skip(match (w.statements(), w.text()) {
            ([], []) => SkipReason::ValueNotRead {
                words: w.unread().to_vec(),
            },
            ([], text) => SkipReason::TextNotRead {
                text: text.to_vec(),
            },
            (statements, _) => SkipReason::StatementNotRead {
                text: statements.to_vec(),
            },
        });
        let unread = |a: char| w.unread().contains(&a);
        // An `M` code may be a call; a `G` code may be one, or data setting,
        // if the block has words for it.
        let arguments = |a: char| !['G', 'M', 'N'].contains(&a);
        if unread('M')
            || unread('G') && w.letters().chain(w.unread().iter().copied()).any(arguments)
        {
            self.memory.lose();
        }
        // A work offset written with a value not known.
        if let Some(d) = &g.work_offsets.data
            && w.has(d.code)
            && w.get(d.type_word)
                .is_none_or(|l| l == d.systems || Some(l) == d.extended)
        {
            self.memory.lose();
        }
        if unread('G') || unread('M') {
            self.t.forget_all();
        }
        if (self.t.tcp == Tcp::Vector || w.any(&g.tcp.vector).is_some())
            && g.tcp.vector_words.iter().any(|&a| w.may_have(a))
        {
            self.t.vector_lost = true;
        }
        if self.set_up(w, units).is_some() || not_axis_words(w, g, &self.calls) {
            // The words of a shift, a plane, a dwell or data setting are not
            // positions.
            return skip;
        }
        if self.lathe {
            self.threading(w);
        }
        let named: Vec<usize> = (0..5).filter(|&k| self.ax.may_name(w, k)).collect();
        if named.is_empty() && w.any(&g.machine_coordinates).is_some() {
            self.t.forget_all();
        }
        self.t.forget(named);
        self.lose_to_transforms();
        if matches!(state.motion(), Some(Motion::Cycle(_))) {
            self.t.forget_linear();
            self.cycle_words(state, w);
        }
        skip
    }

    /// Reads the codes that change how the blocks after them are read: the
    /// work system, TCP, shifts, transforms and the tilted plane. `Some` when
    /// the block's words belong to one of the last three: they are not a move.
    /// A code that only cancels one leaves them to the block, which may move
    /// (`G69 G0 Z50.`).
    fn set_up(&mut self, w: &Words, units: Units) -> Option<Outcome> {
        let g = self.g;
        self.cancelled = None;
        // Work coordinate system.
        if let Some(code) = w.any(&g.work_offsets.extended) {
            self.t.wcs = match w.get(g.work_offsets.number_word) {
                Some(n) => format!("{code} {}{n}", g.work_offsets.number_word),
                None => code.to_string(),
            };
        } else if let Some(code) = w.any(&g.work_offsets.codes) {
            self.t.wcs = code.to_string();
        }

        self.update_work(units);

        // TCP.
        if w.any(&g.tcp.angles).is_some() {
            self.t.tcp = Tcp::Angles;
        } else if w.any(&g.tcp.vector).is_some() {
            self.t.tcp = Tcp::Vector;
        } else if w.any(&g.tcp.cancel).is_some() {
            self.t.tcp = Tcp::Off;
        }

        // Work coordinate shifts.
        if self.shifts(w, units) {
            return Some(Outcome::Nothing);
        }

        // Coordinate transforms the builder does not track.
        let transform = self.update_transforms(w);

        // Tilted plane.
        let tp = &g.tilted_plane;
        if let Some(code) = w.any(&tp.cancel) {
            let had = self.t.frame.is_some() || self.t.has(Active::TiltedOther);
            if had || self.t.maybe.contains(&Active::TiltedOther) {
                self.cancelled = Some(code);
            }
            self.t.frame = None;
            self.t.active.retain(|(a, _)| *a != Active::TiltedOther);
            self.t.settle(Active::TiltedOther);
            if had {
                self.t.forget_linear();
            }
        }
        let set = w.any(&tp.set);
        let incremental = w.any(&tp.incremental);
        if let Some(code) = set.or(incremental) {
            let method = w.get(tp.method_word).unwrap_or(0.0);
            // Not known where: a word not read, or units not known.
            let unsure = !w.is_read() || !self.t.knows(ModeGroup::Units);
            let inside = incremental.is_some()
                && (self.t.has(Active::TiltedOther) || self.t.maybe.contains(&Active::TiltedOther));
            self.t.settle(Active::TiltedOther);
            if method != 0.0 || unsure || inside {
                // Other definition methods are not supported; a plane inside
                // an unknown one is unknown too.
                self.t.frame = None;
                if !self.t.has(Active::TiltedOther) {
                    let label = if method != 0.0 {
                        format!("{code} {}{method}", tp.method_word)
                    } else {
                        code.to_string()
                    };
                    self.t.active.push((Active::TiltedOther, label));
                }
            } else {
                let v = |a| w.get(a).unwrap_or(0.0);
                let local = Frame::euler(
                    tp.origin_words.map(v),
                    tp.euler_order,
                    tp.angle_words.map(v),
                );
                self.t.frame = Some(if incremental.is_some() && set.is_none() {
                    self.t.frame.unwrap_or(Frame::IDENTITY).then(&local)
                } else {
                    local
                });
            }
            self.t.forget_linear();
            if w.any(&tp.tool_axis_control).is_some() {
                return Some(self.tool_axis_control());
            }
            return Some(Outcome::Nothing); // the words here are plane parameters
        }
        if w.any(&tp.tool_axis_control).is_some() {
            return Some(self.tool_axis_control());
        }
        transform
    }

    /// Whether the block has a motion code of its own.
    fn own_motion(&self, w: &Words) -> bool {
        w.any(&self.motion_codes).is_some()
            || self.lathe && w.any(&self.g.turning.threading).is_some()
    }

    /// The first G code of the block that the dialect does not know.
    fn unknown_code(&self, w: &Words) -> Option<Code> {
        let known = self.known_codes.as_ref()?;
        let is_known = |c: f64| {
            let i = known.partition_point(|&k| k < c - 1e-6);
            known.get(i).is_some_and(|&k| k <= c + 1e-6)
        };
        let code = w.g_codes().iter().copied().find(|&c| !is_known(c))?;
        Some(Code::g(code))
    }

    /// Threading on a lathe, modal until another motion code.
    fn threading(&mut self, w: &Words) {
        if let Some(code) = w.any(&self.g.turning.threading) {
            self.t.threading = Some(code.to_string());
        } else if w.any(&self.motion_codes).is_some() {
            self.t.threading = None;
        }
    }

    /// The modes a block that moves needs and that are not known.
    fn modes_missing(&self, state: &State, threading: bool) -> Vec<ModeGroup> {
        let motion = state.motion();
        let arc = matches!(
            motion,
            Some(Motion::ArcClockwise | Motion::ArcCounterClockwise)
        );
        let cycle = matches!(motion, Some(Motion::Cycle(_)));
        ModeGroup::ALL
            .into_iter()
            .filter(|&mode| match mode {
                ModeGroup::Motion if motion.is_none() && !threading => true,
                ModeGroup::Plane if !(arc || cycle) => false,
                ModeGroup::CycleReturn if !cycle => false,
                // Kept for each axis.
                ModeGroup::Shifts => false,
                // The block is built, with these `null`.
                ModeGroup::FeedMode | ModeGroup::SpeedMode | ModeGroup::CutterComp => false,
                _ => !self.t.knows(mode),
            })
            .collect()
    }

    /// The modal state of a block built now.
    fn modal(&self, state: &State) -> Result<Modal, String> {
        let mut m = Modal::of(
            state,
            self.tool,
            &self.t.wcs,
            self.t.own_shift(),
            self.t.offset,
        )?;
        if self.t.speed_unsure {
            m.speed = None;
        }
        if !self.t.knows(ModeGroup::CutterComp) {
            m.cutter_comp = None;
        }
        if self.t.spindle_unknown {
            m.spindle = None;
        }
        if self.t.coolant_unknown {
            m.coolant = None;
        }
        Ok(m)
    }

    /// Reads what sets the revolutions: `S` as a speed or as a limit, and the
    /// axis of the surface speed.
    fn spindle_speed(&mut self, state: &State, w: &Words, units: Units) {
        let Some(s) = self.speed_letter else {
            return;
        };
        if w.any(&self.limit_codes).is_some() {
            // `S` is the limit, not the speed.
            if w.may_have(s) {
                self.t.limit = ProgramLimit::NotKnown;
            } else if let Some(v) = w.get(s) {
                self.t.limit = ProgramLimit::Is(v);
            }
        } else {
            if w.get(s).is_some() {
                self.t.speed_unsure = !self.t.knows(ModeGroup::SpeedMode);
                if state.speed_mode() == SpeedMode::Surface {
                    self.t.surface_units = self.t.knows(ModeGroup::Units).then_some(units);
                }
            }
            if w.unread().contains(&'G') && (w.get(s).is_some() || w.may_have(s)) {
                // The code not read may be the limit's.
                self.t.limit = ProgramLimit::NotKnown;
            }
        }
        if w.any(&self.surface_codes).is_some() {
            let rule = &self.g.turning.surface_speed;
            self.t.surface_axis_other = rule.axis_word.is_some_and(|a| {
                w.may_have(a) || w.get(a).is_some_and(|v| !rule.axis_values.contains(&v))
            });
        }
    }

    /// Constant surface speed on a lathe, if it is on: what the output says
    /// of it, and the law of the revolutions where it is known.
    fn surface_speed(
        &self,
        state: &State,
        units: Units,
    ) -> Option<(SurfaceSpeed, Option<SurfaceLaw>)> {
        if !self.lathe
            || state.speed_mode() != SpeedMode::Surface
            || !self.t.knows(ModeGroup::SpeedMode)
        {
            return None;
        }
        // Given in other units: not converted.
        let speed = (!self.t.speed_unsure && self.t.surface_units == Some(units))
            .then(|| state.speed())
            .flatten()
            .map(|s| s.to_f64());
        let machine = self
            .settings
            .machine
            .lathe()
            .and_then(|l| l.max_spindle_speed);
        let limit = match self.t.limit {
            ProgramLimit::NotGiven => machine,
            // What `G50 S0` does is not assumed.
            ProgramLimit::Is(v) if v > 0.0 => Some(machine.map_or(v, |m| m.min(v))),
            ProgramLimit::Is(_) | ProgramLimit::NotKnown => None,
        };
        let rule = &self.g.turning.surface_speed;
        let per_unit = match units {
            Units::Mm => rule.mm,
            Units::Inch => rule.inch,
        };
        // Whether the control takes the diameter with a local shift (`G52`)
        // or without it is not assumed.
        let zero = self.t.preset[0].filter(|_| self.t.local[0] == Some(0.0));
        let law = match (speed, limit, zero) {
            (Some(s), Some(limit), Some(zero)) if s > 0.0 && !self.t.surface_axis_other => {
                Some(SurfaceLaw {
                    reach: s * per_unit / (2.0 * std::f64::consts::PI),
                    limit,
                    zero,
                })
            }
            _ => None,
        };
        Some((SurfaceSpeed { speed, limit }, law))
    }

    /// The revolutions and the feed of a cutting block under constant surface
    /// speed, put into the segment; nothing without it.
    fn turn_at_surface_speed(&self, s: &mut Segment, state: &State, units: Units) {
        let Some((said, law)) = self.surface_speed(state, units) else {
            return;
        };
        s.modal.surface_speed = Some(said);
        s.modal.speed = None;
        let per_rev = self.feed_per_revolution(state, units);
        if s.kind == Kind::Rapid {
            return;
        }
        let speeds: Option<Vec<f64>> =
            law.and_then(|l| s.poses.iter().map(|p| l.rpm(p.tip[0])).collect());
        let Some((law, speeds)) = law.zip(speeds) else {
            return;
        };
        let (lo, hi) = speeds.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), &n| {
            (lo.min(n), hi.max(n))
        });
        if hi - lo <= 1e-9 * hi {
            s.modal.speed = Some(hi);
            if let Some(f) = per_rev {
                s.feed = Some(f * hi);
            }
            return;
        }
        s.surface = Some(Varying { law, per_rev });
        if let Some(f) = per_rev {
            s.feed = if f > 0.0 {
                let steps = s.poses.windows(2);
                let minutes: Option<f64> = steps.map(|w| law.minutes(w[0].tip, w[1].tip, f)).sum();
                minutes.map(|t| s.length() / t)
            } else {
                Some(0.0)
            };
        }
    }

    fn block(
        &mut self,
        line: &Line<'_>,
        state: &State,
        w: &Words,
        role: Role,
        walk: usize,
    ) -> Outcome {
        let g = self.g;
        let units = Units::of(state);
        self.arc.end_tolerance = self.end_tolerance[usize::from(units == Units::Inch)];
        self.modes(w);
        if self.feed_letter.is_some_and(|f| w.get(f).is_some()) {
            self.t.feed_units = Some(units);
            self.t.feed_unsure = !self.t.knows(ModeGroup::Units);
        }
        self.spindle_speed(state, w, units);
        if !self.lathe {
            self.cycle_data(state, w);
        }

        // Turning cycles first: their words are parameters, and their codes
        // (G92 on a lathe) may be in the lists for a mill.
        if self.lathe
            && let Some(outcome) = self.turning_cycle(w, walk)
        {
            return outcome;
        }

        // A block not read as a whole: where it goes is not known.
        // A call is left to the call rules below, which lose every position
        // when they cannot follow it.
        if !w.is_read() && w.any(&self.calls).is_none() {
            return self.not_read(state, w, units);
        }
        if let Some(outcome) = self.set_up(w, units) {
            return outcome;
        }

        // Service blocks nclex may treat as motion.
        if let Some(code) = w.any(&self.calls) {
            // An expanded call goes on into its body, positions known.
            let why = match role {
                Role::Expanded => return Outcome::Nothing,
                Role::NotExpanded(why) => why,
                Role::Plain | Role::Return => NotExpanded::NotExpandable,
            };
            self.t.forget_all();
            return Outcome::Skip(SkipReason::Subprogram {
                code: code.to_string(),
                why,
            });
        }
        if w.any(&g.dwell).is_some() {
            return Outcome::Nothing; // the axis words here are time
        }
        if let Some(code) = w.any(&g.data_setting) {
            if g.work_offsets.data.as_ref().is_some_and(|d| w.has(d.code)) {
                // The values are read in both modes.
                let modes: Vec<ModeGroup> = [ModeGroup::Distance, ModeGroup::Units]
                    .into_iter()
                    .filter(|&mode| !self.t.knows(mode))
                    .collect();
                if !modes.is_empty() {
                    self.memory.lose();
                    return Outcome::Skip(SkipReason::ModeNotKnown { modes });
                }
            }
            if self.offset_data(w, state.distance() == Distance::Absolute) {
                return Outcome::Nothing;
            }
            return Outcome::Skip(SkipReason::OffsetData {
                code: code.to_string(),
            });
        }
        if let Some(code) = w.any(&g.machine_coordinates) {
            let axes = self.mentioned(w);
            if axes.is_empty() {
                self.t.forget_all();
            } else {
                self.t.forget(axes);
            }
            return Outcome::Skip(SkipReason::MachineCoordinates {
                code: code.to_string(),
            });
        }
        if let Some(code) = w.any(&g.probe) {
            let axes = self.mentioned(w);
            self.t.forget(axes);
            return Outcome::Skip(SkipReason::Probe {
                code: code.to_string(),
            });
        }

        // Tool axis vector in the block (TCP by vector).
        let vector_start = self.t.vector;
        let vector_lost = self.t.vector_lost;
        if self.t.tcp == Tcp::Vector
            && let [Some(i), Some(j), Some(k)] = g.tcp.vector_words.map(|a| w.get(a))
        {
            let v = [i, j, k];
            if v.iter().all(|x| x.is_finite()) && dot(v, v) > 1e-18 {
                self.t.vector = Some(normalize(v));
                self.t.vector_lost = !self.t.knows(ModeGroup::Tcp);
            }
        }

        if !self.lathe {
            self.cycle_words(state, w);
        }
        let absolute = state.distance() == Distance::Absolute;
        // Positions are in the work system: an absolute word is shifted.
        let shift: [Option<f64>; 5] = std::array::from_fn(|k| self.t.shift(k));

        // The path keeps the units of its first move: a move in others is
        // not converted, and its axes are lost.
        // A full circle needs no axis word (`G2 I-5.`).
        let circle = (matches!(
            state.motion(),
            Some(Motion::ArcClockwise | Motion::ArcCounterClockwise)
        ) || !self.t.knows(ModeGroup::Motion))
            && g.arc_centre.iter().any(|&a| w.get(a).is_some());
        let turns = vector_start != self.t.vector;
        let moving = state.moves()
            || circle
            || turns
            || matches!(state.motion(), Some(Motion::Cycle(_)))
            || self.t.threading.is_some()
            || (self.lathe && w.any(&g.turning.threading).is_some());
        let mentioned = self.mentioned(w);
        let foreign_word = self
            .foreign
            .iter()
            .any(|(a, inc)| w.get(*a).is_some() || inc.is_some_and(|i| w.get(i).is_some()));
        let goes = !mentioned.is_empty() || foreign_word || circle || turns;
        if self.lathe {
            self.threading(w);
        }
        if goes {
            // Words beside an unknown code may be a move, a centre or
            // arguments; one of a motion code of the block is its move.
            let unclear = if self.own_motion(w) {
                None
            } else {
                self.unknown_code(w)
            };
            if let Some(code) = unclear {
                if matches!(state.motion(), Some(Motion::Cycle(_))) {
                    self.t.forget_linear();
                }
                if self.t.tcp == Tcp::Vector
                    && g.tcp.vector_words.iter().any(|&a| w.get(a).is_some())
                {
                    self.t.vector = vector_start;
                    self.t.vector_lost = true;
                }
                self.t.forget(mentioned);
                self.lose_to_transforms();
                return Outcome::Skip(SkipReason::AxisWordsUnclear {
                    code: code.to_string(),
                });
            }
            // Whether the control moves before or after it cancels is not
            // known.
            if let Some(code) = self.cancelled {
                self.t.forget(mentioned);
                self.lose_to_transforms();
                return Outcome::Skip(SkipReason::Transform {
                    code: code.to_string(),
                });
            }
            let modes = self.modes_missing(state, self.t.threading.is_some());
            if !modes.is_empty() {
                if !self.t.knows(ModeGroup::Motion)
                    || matches!(state.motion(), Some(Motion::Cycle(_)))
                {
                    // It is or may be a cycle.
                    self.t.forget_linear();
                }
                self.t.forget(mentioned);
                self.lose_to_transforms();
                return Outcome::Skip(SkipReason::ModeNotKnown { modes });
            }
        }
        if moving && goes {
            match self.t.units {
                None => self.t.units = Some(units),
                Some(u) if u != units => {
                    self.t.forget(mentioned);
                    return Outcome::Skip(SkipReason::UnitsChanged { units });
                }
                Some(_) => {}
            }
        }

        if let Some(code) = self.t.threading.clone() {
            if self.mentioned(w).is_empty() {
                return Outcome::Nothing;
            }
            self.advance(w, absolute, &shift);
            return Outcome::Skip(SkipReason::Threading { code });
        }

        // Cycle data without an axis word: controls differ in whether that
        // drills a hole.
        let dr = &g.drilling;
        if let (false, true, Some(Motion::Cycle(n))) = (self.lathe, dr.expand, state.motion())
            && dr.kind(n).is_some()
            && self.mentioned(w).is_empty()
            && [dr.r_word, dr.peck_word, dr.repeat_word]
                .iter()
                .any(|&a| w.get(a).is_some())
        {
            return Outcome::Skip(canned(
                Code::g(f64::from(n)).to_string(),
                CycleNotBuilt::NoAxisWord,
            ));
        }

        // A turning cycle stays modal (G90 X..): nclex may not count its
        // blocks as moves, the cycle branch below must see them.
        let cycle = matches!(state.motion(), Some(Motion::Cycle(_)));
        if !(state.moves() || circle || turns || self.lathe && cycle) {
            return Outcome::Nothing;
        }

        let foreign: Vec<char> = self
            .foreign
            .iter()
            .filter(|(a, inc)| w.get(*a).is_some() || inc.is_some_and(|i| w.get(i).is_some()))
            .map(|&(a, _)| a)
            .collect();

        if !goes {
            return Outcome::Nothing;
        }

        if let Some((active, code)) = self.t.active.first().cloned() {
            let (reason, lost) = match active {
                Active::Rule(i) => {
                    let rule = &g.transforms[i];
                    let reason = match rule.report_as {
                        ReportAs::Subprogram => SkipReason::Subprogram {
                            code,
                            why: NotExpanded::NotExpandable,
                        },
                        ReportAs::Transform => SkipReason::Transform { code },
                    };
                    (reason, rule.lost)
                }
                Active::TiltedOther => (SkipReason::Transform { code }, LostAxes::Linear),
            };
            self.lose(lost);
            // The others that are active too.
            self.lose_to_transforms();
            return Outcome::Skip(reason);
        }

        // A cycle before a foreign axis: its Z words are the hole bottom or
        // the turning end, not where the tool stays.
        if let Some(Motion::Cycle(n)) = state.motion() {
            let code = Code::g(f64::from(n)).to_string();
            let outcome = if self.lathe {
                Outcome::Skip(canned(code, CycleNotBuilt::Turning))
            } else {
                self.drill(state, w, n, absolute, &shift, units)
            };
            if !matches!(outcome, Outcome::Skip(_)) {
                return outcome;
            }
            if self.lathe {
                // Turning, threading and drilling cycles on a lathe end
                // where the control says, not where the words say.
                self.t.forget_linear();
            } else {
                // A cycle ends above the hole: X Y are known if given
                // absolutely; Z depends on the return mode and R.
                for k in 0..2 {
                    match self.ax.end(w, k, absolute) {
                        End::Absolute(v) => self.t.pos[k] = shift[k].map(|s| v + s),
                        End::By(_) | End::Both => self.t.forget([k]),
                        End::Same => {}
                    }
                }
                self.t.forget([2]);
            }
            let rotary: Vec<usize> = self.mentioned(w).into_iter().filter(|&k| k >= 3).collect();
            self.t.forget(rotary);
            return outcome;
        }
        if !foreign.is_empty() {
            self.advance(w, absolute, &shift);
            return Outcome::Skip(SkipReason::ForeignAxis { axes: foreign });
        }

        // Start and end along each axis.
        let mut start = [0.0; 5];
        let mut end = [0.0; 5];
        let mut missing = Vec::new();
        let mut unshifted = Vec::new();
        let mut both = Vec::new();
        for k in 0..5 {
            let s = self.t.pos[k];
            let e = match self.ax.end(w, k, absolute) {
                End::Absolute(v) => {
                    if shift[k].is_none() {
                        unshifted.push(k);
                    }
                    shift[k].map(|sh| v + sh)
                }
                End::By(v) => s.map(|s| s + v),
                End::Same => s,
                End::Both => {
                    both.push(self.ax.name(k));
                    None
                }
            };
            self.t.pos[k] = e;
            match (s, e) {
                (Some(s), Some(e)) => {
                    start[k] = s;
                    end[k] = e;
                }
                _ => missing.push(self.ax.name(k)),
            }
        }
        if !both.is_empty() {
            return Outcome::Skip(SkipReason::AbsoluteAndIncremental { axes: both });
        }
        if let Some(&k) = unshifted.first() {
            return Outcome::Skip(SkipReason::UnknownShift {
                code: self.shift_code(k),
                axes: unshifted.iter().map(|&k| self.ax.name(k)).collect(),
            });
        }
        if vector_lost && self.t.tcp == Tcp::Vector {
            missing.extend(g.tcp.vector_words);
        }
        if !missing.is_empty() {
            return Outcome::Skip(SkipReason::UnknownPosition { axes: missing });
        }
        if let Some(k) = (0..5).find(|&k| shift[k] != Some(0.0))
            && (self.t.frame.is_some() || self.t.tcp != Tcp::Off)
        {
            // How a shift and a tilted plane or TCP combine differs between
            // controls: not drawn.
            return Outcome::Skip(SkipReason::Transform {
                code: self.shift_code(k),
            });
        }

        let view = View {
            mode: self.mode(),
            frame: self.t.frame.unwrap_or(Frame::IDENTITY),
            vectors: match (self.t.tcp, vector_start.or(self.t.vector), self.t.vector) {
                (Tcp::Vector, Some(a), Some(b)) => Some((a, b)),
                _ => None,
            },
        };
        let mode = view.mode;
        let pose = |local: V3, b: f64, c: f64, f: f64, prev: [f64; 2]| {
            self.pose(view, local, [b, c], f, prev)
        };
        let feed = self.feed(state, units, state.motion() == Some(Motion::Rapid));

        let (s3, e3) = ([start[0], start[1], start[2]], [end[0], end[1], end[2]]);
        let (b0, b1, c0, c1) = (start[3], end[3], start[4], end[4]);
        let limit = self.settings.max_poses_per_segment;
        let too_many = |needed: usize| Outcome::Skip(SkipReason::TooManyPoses { needed, limit });

        let (kind, poses) = match state.motion() {
            Some(Motion::Rapid) => match self.straight_move(true, view, start, end) {
                Ok(poses) => (Kind::Rapid, poses),
                Err(reason) => return Outcome::Skip(reason),
            },
            Some(Motion::Linear) => match self.straight_move(false, view, start, end) {
                Ok(poses) => (Kind::Linear, poses),
                Err(reason) => return Outcome::Skip(reason),
            },
            Some(Motion::ArcClockwise) | Some(Motion::ArcCounterClockwise) => {
                // An arc leaves the start along both axes of its plane, also
                // where the block names one: `G17` on a lathe without Y.
                let [u, v, _] = state.plane().axes().map(xyz);
                let axes: Vec<char> = [u, v]
                    .into_iter()
                    .filter(|&k| self.ax.letters[k].is_none())
                    .map(|k| g.linear_axes[k])
                    .collect();
                if !axes.is_empty() {
                    return Outcome::Skip(SkipReason::ForeignAxis { axes });
                }
                // Centre words given absolutely are shifted like the ends.
                let centre_shift = match [shift[0], shift[1], shift[2]] {
                    [Some(x), Some(y), Some(z)] => [x, y, z],
                    _ if !self.arc.absolute_centres => [0.0; 3],
                    _ => {
                        let k = (0..3).find(|&k| shift[k].is_none()).unwrap_or(0);
                        return Outcome::Skip(SkipReason::UnknownShift {
                            code: self.shift_code(k),
                            axes: (0..3)
                                .filter(|&k| shift[k].is_none())
                                .map(|k| self.ax.name(k))
                                .collect(),
                        });
                    }
                };
                let arc = ArcMove {
                    plane: state.plane(),
                    clockwise: state.motion() == Some(Motion::ArcClockwise),
                    start: s3,
                    end: e3,
                    centre_shift,
                };
                let normal = self.arc.centre[xyz(state.plane().axes()[2])];
                let words: Vec<char> = w
                    .letters()
                    .filter(|a| {
                        g.arc_other_words.contains(a)
                            || *a == normal && !self.arc.absolute_centres && w.get(*a) != Some(0.0)
                    })
                    .collect();
                if !words.is_empty() {
                    return Outcome::Skip(SkipReason::ArcWords { words });
                }
                let mut turns = (b1 - b0).abs().max((c1 - c0).abs());
                if let Some((v0, v1)) = view.vectors {
                    turns = turns.max(dot(v0, v1).clamp(-1.0, 1.0).acos().to_degrees());
                }
                match arc.points(w, &self.arc, self.pieces(turns)) {
                    Ok(local) => (Kind::Arc, self.along(&pose, &local, [b0, b1, c0, c1])),
                    Err(ArcError::NoCentre) => return Outcome::Skip(SkipReason::ArcWithoutCentre),
                    Err(ArcError::RadiusMismatch { start, end }) => {
                        return Outcome::Skip(SkipReason::ArcRadiusMismatch { start, end });
                    }
                    Err(ArcError::RadiusTooSmall) => {
                        return Outcome::Skip(SkipReason::ArcRadiusTooSmall);
                    }
                    Err(ArcError::TooManyPoints { needed }) => return too_many(needed),
                }
            }
            _ => return Outcome::Nothing,
        };
        self.t.angles = poses.last().expect("at least two poses").rotary;

        let eps = self.settings.min_move;
        let moved = poses.windows(2).any(|w| {
            dist(w[0].tip, w[1].tip) > eps
                || dist(w[0].axis, w[1].axis) > eps
                || (w[0].rotary[0] - w[1].rotary[0]).abs() > eps
                || (w[0].rotary[1] - w[1].rotary[1]).abs() > eps
        });
        if !moved {
            return Outcome::Nothing;
        }
        let mut segment = Box::new(Segment {
            line: line.index(),
            kind,
            mode,
            feed,
            modal: match self.modal(state) {
                Ok(m) => m,
                Err(e) => return Outcome::Fail(e),
            },
            frame: self.t.frame,
            poses,
            calls: Vec::new(),
            cycle: None,
            surface: None,
        });
        self.turn_at_surface_speed(&mut segment, state, units);
        Outcome::Segment(segment)
    }

    /// Keeps the return level and where a drilling cycle began: modal, read
    /// in every block, before anything in it moves.
    fn cycle_data(&mut self, state: &State, w: &Words) {
        let dr = &self.g.drilling;
        if w.any(&dr.return_initial).is_some() {
            self.t.return_level = ReturnLevel::Initial;
        } else if w.any(&dr.return_r).is_some() {
            self.t.return_level = ReturnLevel::R;
        }
        if !matches!(state.motion(), Some(Motion::Cycle(_))) || !self.t.knows(ModeGroup::Motion) {
            self.t.cycle = None;
            return;
        }
        let (initial, frame) = (self.t.pos[2], self.t.frame);
        self.t.cycle.get_or_insert(CycleData {
            initial,
            frame,
            r: None,
            z: None,
            q: None,
        });
    }

    /// Reads the levels and the peck depth of a drilling cycle from a block
    /// in the cycle mode whose axis words are motion: not those of `G52`,
    /// `G10` or `G4`, which come before.
    fn cycle_words(&mut self, state: &State, w: &Words) {
        let dr = &self.g.drilling;
        let absolute = state.distance() == Distance::Absolute;
        let z = match self.ax.end(w, 2, absolute) {
            End::Absolute(v) => Some(Level::Absolute(v)),
            End::By(v) => Some(Level::Incremental(v)),
            End::Both => Some(Level::Both),
            End::Same => None,
        };
        let r = w.get(dr.r_word).map(|v| match absolute {
            true => Level::Absolute(v),
            false => Level::Incremental(v),
        });
        let q = w.get(dr.peck_word);
        // A value not read, or given in a mode not known, replaces the one
        // before it, and is not known itself.
        let known = self.t.knows(ModeGroup::Distance) && self.t.knows(ModeGroup::Units);
        let lost = |a: char| w.may_have(a) || (!known && w.get(a).is_some());
        let (r_lost, q_lost) = (lost(dr.r_word), lost(dr.peck_word));
        let z_lost = [self.ax.letters[2], self.ax.incremental[2]]
            .into_iter()
            .flatten()
            .any(lost);
        let Some(c) = self.t.cycle.as_mut() else {
            return;
        };
        c.r = if r_lost { None } else { r.or(c.r) };
        c.z = if z_lost { None } else { z.or(c.z) };
        c.q = if q_lost { None } else { q.or(c.q) };
    }

    /// The moves of drilling cycle `G<n>` in this block, one segment each, or
    /// why it is not built. Nothing is tracked here when it is not.
    fn drill(
        &mut self,
        state: &State,
        w: &Words,
        n: u16,
        absolute: bool,
        shift: &[Option<f64>; 5],
        units: Units,
    ) -> Outcome {
        let dr = &self.g.drilling;
        let code = Code::g(f64::from(n)).to_string();
        let no = |why| Outcome::Skip(canned(code.clone(), why));
        let no_word = |why, word| {
            Outcome::Skip(SkipReason::CannedCycle {
                code: code.clone(),
                why,
                word: Some(word),
            })
        };
        if !dr.expand {
            return no(CycleNotBuilt::Disabled);
        }
        let Some(kind) = dr.kind(n) else {
            return no(CycleNotBuilt::NotListed);
        };
        let mut allowed = vec![dr.r_word, dr.dwell_word, dr.repeat_word];
        allowed.extend(self.g.linear_axes);
        allowed.extend(&dr.other_words);
        if kind.pecks() {
            allowed.push(dr.peck_word);
        }
        if let Some(a) = w.letters().find(|a| !allowed.contains(a)) {
            return no_word(CycleNotBuilt::UnknownWord, a);
        }
        if state.plane() != Plane::XY {
            return no(CycleNotBuilt::Plane);
        }
        if self.t.tcp != Tcp::Off {
            return no(CycleNotBuilt::Tcp);
        }
        let repeats = w.get(dr.repeat_word).unwrap_or(1.0);
        if !(repeats.fract() == 0.0 && (1.0..=9999.0).contains(&repeats)) {
            return no(CycleNotBuilt::Repeat);
        }
        let c = self
            .t
            .cycle
            .expect("cycle data are kept before the block is built");
        if c.frame != self.t.frame {
            return no(CycleNotBuilt::PlaneChanged);
        }
        let Some(initial) = c.initial else {
            return no(CycleNotBuilt::UnknownPosition);
        };
        // A level as a position, given the one it is measured from.
        let level = |l: Option<Level>, word: char, from: f64| match l {
            None => Err(no_word(CycleNotBuilt::MissingWord, word)),
            Some(Level::Absolute(_)) if !absolute => Err(no(CycleNotBuilt::DistanceChanged)),
            Some(Level::Incremental(_)) if absolute => Err(no(CycleNotBuilt::DistanceChanged)),
            Some(Level::Both) => Err(no(CycleNotBuilt::UnknownPosition)),
            Some(Level::Absolute(v)) => shift[2]
                .map(|s| v + s)
                .ok_or(no(CycleNotBuilt::UnknownPosition)),
            Some(Level::Incremental(d)) => Ok(from + d),
        };
        let r = match level(c.r, dr.r_word, initial) {
            Ok(v) => v,
            Err(o) => return o,
        };
        let bottom = match level(c.z, self.g.linear_axes[2], r) {
            Ok(v) => v,
            Err(o) => return o,
        };
        let eps = self.settings.min_move;
        if !(bottom < r - eps && r <= initial + eps) {
            return no(CycleNotBuilt::Levels);
        }
        let peck = if kind.pecks() {
            let q = match c.q {
                Some(q) if q > eps => q,
                _ => return no_word(CycleNotBuilt::MissingWord, dr.peck_word),
            };
            let back = match kind {
                DrillKind::Peck => dr.peck_clearance,
                _ => dr.peck_retract,
            };
            let Some(back) = back else {
                return no(CycleNotBuilt::PeckParameter);
            };
            // More would come back in above the R level after the first
            // peck.
            if back > q + eps {
                return no(CycleNotBuilt::Levels);
            }
            Some((q, back))
        } else {
            None
        };
        if let Some(k) = (0..3).find(|&k| shift[k] != Some(0.0))
            && self.t.frame.is_some()
        {
            // As for any move: how a shift and a tilted plane combine
            // differs between controls.
            return Outcome::Skip(SkipReason::Transform {
                code: self.shift_code(k),
            });
        }
        let ret = match self.t.return_level {
            ReturnLevel::Initial => initial,
            ReturnLevel::R => r,
        };

        // The holes, from where the tool is.
        let pos = self.t.pos;
        let (Some(mut cx), Some(mut cy), Some(mut cz), Some(b), Some(cc)) =
            (pos[0], pos[1], pos[2], pos[3], pos[4])
        else {
            return no(CycleNotBuilt::UnknownPosition);
        };
        let at = |k: usize, from: f64| match self.ax.end(w, k, absolute) {
            End::Absolute(v) => shift[k].map(|s| v + s),
            End::By(v) => Some(from + v),
            End::Same => Some(from),
            End::Both => None,
        };
        // (rapid, from, to) in the work system.
        let mut moves: Vec<(bool, V3, V3)> = Vec::new();
        let limit = self.settings.max_poses_per_segment;
        for _ in 0..repeats as usize {
            let (Some(hx), Some(hy)) = (at(0, cx), at(1, cy)) else {
                return no(CycleNotBuilt::UnknownPosition);
            };
            moves.push((true, [cx, cy, cz], [hx, hy, cz]));
            // The moves along Z at the hole: (rapid, to).
            let mut zs: Vec<(bool, f64)> = vec![(true, r)];
            match peck {
                None => zs.push((false, bottom)),
                Some((q, back)) => {
                    let mut depth = r;
                    loop {
                        depth = (depth - q).max(bottom);
                        zs.push((false, depth));
                        if depth <= bottom + eps {
                            break;
                        }
                        if kind == DrillKind::Peck {
                            zs.push((true, r));
                        }
                        zs.push((true, depth + back));
                        if moves.len() + zs.len() > limit {
                            return Outcome::Skip(SkipReason::TooManyPoses {
                                needed: moves.len() + zs.len(),
                                limit,
                            });
                        }
                    }
                }
            }
            if kind.feeds_out() {
                zs.push((false, r));
            }
            zs.push((true, ret));
            let mut z = cz;
            for (rapid, to) in zs {
                moves.push((rapid, [hx, hy, z], [hx, hy, to]));
                z = to;
            }
            (cx, cy, cz) = (hx, hy, z);
            if moves.len() > limit {
                return Outcome::Skip(SkipReason::TooManyPoses {
                    needed: moves.len(),
                    limit,
                });
            }
        }

        let view = View {
            mode: self.mode(),
            frame: self.t.frame.unwrap_or(Frame::IDENTITY),
            vectors: None,
        };
        let modal = match self.modal(state) {
            Ok(m) => m,
            Err(e) => return Outcome::Fail(e),
        };
        let feed = self.feed(state, units, false);
        let mut segments = Vec::new();
        for (rapid, from, to) in moves {
            if dist(from, to) <= eps {
                continue;
            }
            let five = |p: V3| [p[0], p[1], p[2], b, cc];
            let poses = match self.straight_move(rapid, view, five(from), five(to)) {
                Ok(p) => p,
                Err(reason) => return Outcome::Skip(reason),
            };
            segments.push(Segment {
                line: 0,
                kind: if rapid { Kind::Rapid } else { Kind::Linear },
                mode: view.mode,
                feed: if rapid { None } else { feed },
                modal: modal.clone(),
                frame: self.t.frame,
                poses,
                calls: Vec::new(),
                cycle: Some(code.clone()),
                surface: None,
            });
        }
        if let Some(last) = segments.last().and_then(|s| s.poses.last()) {
            self.t.angles = last.rotary;
        }
        self.t.pos[0] = Some(cx);
        self.t.pos[1] = Some(cy);
        self.t.pos[2] = Some(cz);
        if segments.is_empty() {
            Outcome::Nothing
        } else {
            Outcome::Segments(segments)
        }
    }

    /// The mode of a block built now.
    fn mode(&self) -> Mode {
        match (self.t.tcp, self.t.frame) {
            (Tcp::Off, Some(_)) => Mode::Tilted,
            (Tcp::Off, None) => Mode::Plain,
            _ => Mode::Tcp,
        }
    }

    /// The pose at work point `local` with work angles `[b, c]` at block
    /// fraction `f`. `prev` are the previous pose's angles, for inverse
    /// kinematics.
    fn pose(&self, v: View, local: V3, [b, c]: [f64; 2], f: f64, prev: [f64; 2]) -> Pose {
        let m = self.m;
        let (tip, axis, rotary) = match v.mode {
            Mode::Tilted => (v.frame.point(local), v.frame.vector(Z), [b, c]),
            Mode::Tcp => match v.vectors {
                Some((v0, v1)) => {
                    let axis = slerp(v0, v1, f);
                    let rotary = m.angles(axis, prev).unwrap_or(prev);
                    (v.frame.point(local), axis, rotary)
                }
                None => (v.frame.point(local), m.tool_axis([b, c]), [b, c]),
            },
            Mode::Plain => (
                m.machine_to_part(local, [b, c]),
                m.tool_axis([b, c]),
                [b, c],
            ),
        };
        let machine = match v.mode {
            Mode::Plain => local,
            _ => m.part_to_machine(tip, rotary),
        };
        Pose {
            tip,
            axis,
            rotary,
            machine,
        }
    }

    /// The feed word where it and its mode are known.
    fn feed_word(&self, state: &State, units: Units) -> Option<f64> {
        // Given in other units: not converted.
        if self.t.feed_unsure
            || self.t.feed_units.is_some_and(|f| f != units)
            || !self.t.knows(ModeGroup::FeedMode)
        {
            return None;
        }
        state.feed().map(|f| f.to_f64())
    }

    /// The feed word as a feed per revolution; `None` in another mode and
    /// when unknown.
    fn feed_per_revolution(&self, state: &State, units: Units) -> Option<f64> {
        self.feed_word(state, units)
            .filter(|_| state.feed_mode() == FeedMode::PerRevolution)
    }

    /// The feed of a move in units per minute; `None` for a rapid and when
    /// unknown, as it is per revolution under constant surface speed (see
    /// `turn_at_surface_speed`).
    fn feed(&self, state: &State, units: Units, rapid: bool) -> Option<f64> {
        if rapid {
            return None;
        }
        let feed = self.feed_word(state, units)?;
        let rpm = |state| rpm(state).filter(|_| !self.t.speed_unsure);
        match state.feed_mode() {
            FeedMode::PerMinute => Some(feed),
            FeedMode::PerRevolution => rpm(state).map(|s| feed * s),
            // Inverse time or another mode this build does not know.
            _ => None,
        }
    }

    /// The poses of a straight move from `start` to `end`, `[X, Y, Z, tilt,
    /// rotary]` in the work system: a rapid (`G0`, built as `rapid` says) or
    /// a line.
    fn straight_move(
        &self,
        rapid: bool,
        v: View,
        start: [f64; 5],
        end: [f64; 5],
    ) -> Result<Vec<Pose>, SkipReason> {
        let m = self.m;
        let (mode, frame) = (v.mode, v.frame);
        let pose = |local: V3, b: f64, c: f64, f: f64, prev: [f64; 2]| {
            self.pose(v, local, [b, c], f, prev)
        };
        let (s3, e3) = ([start[0], start[1], start[2]], [end[0], end[1], end[2]]);
        let (b0, b1, c0, c1) = (start[3], end[3], start[4], end[4]);
        let mut turns = (b1 - b0).abs().max((c1 - c0).abs());
        if let Some((v0, v1)) = v.vectors {
            turns = turns.max(dot(v0, v1).clamp(-1.0, 1.0).acos().to_degrees());
        }
        let limit = self.settings.max_poses_per_segment;
        let too_many = |needed: usize| Err(SkipReason::TooManyPoses { needed, limit });
        let dogleg_rates = match self.settings.rapid {
            Rapid::Dogleg { rates, tcp } if rapid && (mode != Mode::Tcp || tcp) => Some(rates),
            _ => None,
        };
        Ok(match dogleg_rates {
            Some(rates) => {
                let p0 = pose(s3, b0, c0, 0.0, self.t.angles);
                let p1 = pose(e3, b1, c1, 1.0, p0.rotary);
                let joints = |p: &Pose| {
                    [
                        p.machine[0],
                        p.machine[1],
                        p.machine[2],
                        p.rotary[0],
                        p.rotary[1],
                    ]
                };
                let (nodes, _) = dogleg(joints(&p0), joints(&p1), rates);
                let legs: Vec<usize> = nodes
                    .windows(2)
                    .map(|l| self.pieces((l[1][3] - l[0][3]).abs().max((l[1][4] - l[0][4]).abs())))
                    .collect();
                let needed = legs.iter().fold(1usize, |a, &n| a.saturating_add(n));
                if needed > limit {
                    return too_many(needed);
                }
                let mut poses = vec![p0];
                for (leg, &n) in nodes.windows(2).zip(&legs) {
                    for i in 1..=n {
                        let j = lerp5(leg[0], leg[1], i as f64 / n as f64);
                        let (machine, rotary) = ([j[0], j[1], j[2]], [j[3], j[4]]);
                        let axis = match mode {
                            Mode::Tilted => frame.vector(Z),
                            _ => m.tool_axis(rotary),
                        };
                        poses.push(Pose {
                            tip: m.machine_to_part(machine, rotary),
                            axis,
                            rotary,
                            machine,
                        });
                    }
                }
                *poses.last_mut().expect("at least two poses") = p1;
                poses
            }
            None => {
                let n = self.pieces(turns);
                if n.saturating_add(1) > limit {
                    return too_many(n.saturating_add(1));
                }
                self.straight(&pose, s3, e3, [b0, b1, c0, c1], n)
            }
        })
    }

    /// A straight line in program coordinates in `n` pieces; when the axes turn,
    /// the tip in part coordinates follows a curve, hence the angle subdivision.
    fn straight(
        &self,
        pose: &dyn Fn(V3, f64, f64, f64, [f64; 2]) -> Pose,
        s: V3,
        e: V3,
        angles: [f64; 4],
        n: usize,
    ) -> Vec<Pose> {
        let local: Vec<V3> = (0..=n).map(|i| lerp3(s, e, i as f64 / n as f64)).collect();
        self.along(pose, &local, angles)
    }

    /// Poses through program points; angles [b0, b1, c0, c1] go linearly with the point fraction.
    fn along(
        &self,
        pose: &dyn Fn(V3, f64, f64, f64, [f64; 2]) -> Pose,
        local: &[V3],
        [b0, b1, c0, c1]: [f64; 4],
    ) -> Vec<Pose> {
        let last = (local.len() - 1).max(1) as f64;
        let mut prev = self.t.angles;
        local
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let f = i as f64 / last;
                let q = pose(p, b0 + (b1 - b0) * f, c0 + (c1 - c0) * f, f, prev);
                prev = q.rotary;
                q
            })
            .collect()
    }

    /// Turns the axes so the tool lies along the plane's Z.
    fn tool_axis_control(&mut self) -> Outcome {
        let angles = match self.t.frame {
            Some(frame) if !self.t.maybe.contains(&Active::TiltedOther) => {
                let near = match (self.t.pos[3], self.t.pos[4]) {
                    (Some(b), Some(c)) => [b, c],
                    _ => self.t.angles,
                };
                self.m.angles(frame.vector(Z), near)
            }
            None if self.t.has(Active::TiltedOther)
                || self.t.maybe.contains(&Active::TiltedOther) =>
            {
                None
            }
            Some(_) => None,
            None => return Outcome::Nothing, // does nothing without a plane
        };
        match angles {
            Some(a) => {
                self.t.pos[3] = Some(a[0]);
                self.t.pos[4] = Some(a[1]);
                self.t.angles = a;
            }
            None => self.t.forget([3, 4]),
        }
        Outcome::Skip(SkipReason::ToolAxisControl { angles })
    }

    fn lose(&mut self, lost: LostAxes) {
        match lost {
            LostAxes::Linear => self.t.forget_linear(),
            LostAxes::All => self.t.forget_all(),
        }
    }

    /// Sets and cancels the work coordinate shifts of `gcode.shifts`. `true`:
    /// the line is a shift, and it is not motion.
    ///
    /// On a lathe the preset is `gcode.turning.preset` (`G50`); `G92` is a
    /// threading cycle there, taken before. A value given by an incremental
    /// address (`G50 U10.`) makes the shift of its axis unknown: controls
    /// differ in what it means.
    fn shifts(&mut self, w: &Words, units: Units) -> bool {
        let sh = &self.g.shifts;
        let preset_codes = if self.lathe {
            &self.g.turning.preset
        } else {
            &sh.preset
        };
        // Each axis named: `Some(v)` for an absolute value, `None` for an
        // incremental address.
        // Neither is a value not read, or in units not known.
        let units_known = self.t.knows(ModeGroup::Units);
        let named: [Option<Option<f64>>; 5] = std::array::from_fn(|k| match self.ax.words(w, k) {
            _ if !self.ax.may_name(w, k) => None,
            (Some(v), None) if !self.ax.names_unread(w, k) && units_known => Some(Some(v)),
            _ => Some(None),
        });
        // A shift is in the units of the path; one given in others (or the
        // path's first, which fixes them) is not converted: unknown.
        if let Some(code) = w.any(&sh.local).or_else(|| w.any(preset_codes))
            && named.iter().any(Option::is_some)
            && units_known
        {
            match self.t.units {
                None => self.t.units = Some(units),
                Some(u) if u != units => {
                    let code = code.to_string();
                    for (k, v) in named.iter().enumerate() {
                        if v.is_some() {
                            self.t.reshift(k, None, None, &code);
                        }
                    }
                    return true;
                }
                Some(_) => {}
            }
        }
        if let Some(code) = w.any(&sh.local) {
            // Each axis named gets the value as its shift, in G91 too; the
            // others keep theirs.
            let code = code.to_string();
            for (k, v) in named.into_iter().enumerate() {
                if let Some(v) = v {
                    let preset = self.t.preset[k];
                    self.t.reshift(k, v, preset, &code);
                }
            }
            return true;
        }
        // `G50` alone on a lathe is neither a preset nor a limit: it is left to
        // the transforms, where it cancels the scaling.
        let alone = self.lathe
            && named.iter().all(Option::is_none)
            && self
                .speed_letter
                .is_none_or(|s| w.get(s).is_none() && !w.may_have(s));
        if let Some(code) = w.any(preset_codes).filter(|_| !alone) {
            // The tool, where it is, gets the position given, and the local
            // shift of the axis is cancelled; the axes not named keep theirs.
            // Without axis words (G92 S, a speed limit) nothing is shifted.
            let code = code.to_string();
            for (k, v) in named.into_iter().enumerate() {
                match (v, self.t.pos[k]) {
                    (None, _) => {}
                    (Some(Some(v)), None) => {
                        // Where the tool is, unknown (after G28): a system of
                        // its own begins, as a work system whose offset is
                        // unknown. The tool is at `v` in it.
                        self.t.reshift(k, Some(0.0), Some(0.0), &code);
                        self.t.pos[k] = Some(v);
                        self.t.wcs = code.clone();
                        let name = self.ax.name(k);
                        self.new_system
                            .get_or_insert_with(|| (code.clone(), Vec::new()))
                            .1
                            .push(name);
                    }
                    (Some(v), p) => {
                        let preset = v.zip(p).map(|(v, p)| p - v);
                        self.t.reshift(k, Some(0.0), preset, &code);
                    }
                }
            }
            return true;
        }
        if let Some(code) = w.any(&sh.preset_cancel) {
            // FANUC B-64602EN 5.19: the axes named lose every shift, local
            // and preset; the others are not touched.
            let code = code.to_string();
            for (k, v) in named.iter().enumerate() {
                if v.is_some() {
                    self.t.reshift(k, Some(0.0), Some(0.0), &code);
                }
            }
            return true;
        }
        false
    }

    /// The letters of the axes for whose address, or incremental address,
    /// `has` holds; those the machine does not have too.
    fn axes_with(&self, has: impl Fn(char) -> bool) -> BTreeSet<char> {
        let own = (0..5).filter_map(|k| Some((self.ax.letters[k]?, self.ax.incremental[k])));
        own.chain(self.foreign.iter().copied())
            .filter(|&(a, inc)| has(a) || inc.is_some_and(&has))
            .map(|(a, _)| a)
            .collect()
    }

    /// Sets and cancels the transforms from `gcode.transforms`. `Some`: the
    /// axis words of the line, if any, belong to one, and are not motion.
    fn update_transforms(&mut self, w: &Words) -> Option<Outcome> {
        let mut outcome = None;
        for (i, rule) in self.g.transforms.iter().enumerate() {
            let me = Active::Rule(i);
            let active = self.t.has(me);
            let cancel = |t: &mut Tracker| t.active.retain(|(a, _)| *a != me);
            if let Some(code) = w.any(&rule.cancel) {
                let on = active || self.t.maybe.contains(&me);
                let named = self.axes_with(|a| w.get(a).is_some() || w.may_have(a));
                if rule.cancel_takes_axes && !named.is_empty() {
                    if active {
                        self.lose(rule.lost);
                    }
                    if self.own_motion(w) {
                        // Which axes it cancels is as unclear as the move.
                        let axes: Vec<usize> = (0..5).filter(|&k| self.ax.may_name(w, k)).collect();
                        self.t.forget(axes);
                        outcome = Some(Outcome::Skip(SkipReason::AxisWordsUnclear {
                            code: code.to_string(),
                        }));
                        continue;
                    }
                    outcome = Some(Outcome::Nothing);
                    // For the axes named only; the others stay as they are,
                    // and so does one whose value is not read.
                    let unread = self.axes_with(|a| w.may_have(a));
                    let held = &mut self.t.held[i];
                    held.retain(|a| !named.contains(a) || unread.contains(a));
                    if on && !held.is_empty() {
                        continue;
                    }
                } else if on {
                    self.cancelled = Some(code);
                }
                self.t.held[i].clear();
                self.t.settle(me);
                if active {
                    cancel(&mut self.t);
                    self.lose(rule.lost);
                }
                continue;
            }
            let Some(code) = w.any(&rule.set) else {
                continue;
            };
            outcome = Some(Outcome::Nothing);
            let linear: Vec<f64> = (0..3).filter_map(|k| self.ax.words(w, k).0).collect();
            let any_axis = (0..5).any(|k| self.ax.may_name(w, k));
            if rule.zero_cancels && w.is_read() && linear.iter().all(|&v| v == 0.0) {
                self.t.settle(me);
                self.t.held[i].clear();
                if active {
                    cancel(&mut self.t);
                    self.lose(rule.lost);
                }
            } else if !rule.needs_axes || any_axis {
                self.t.settle(me);
                let named = self.axes_with(|a| w.get(a).is_some() || w.may_have(a));
                let letters = self.ax.letters.iter().flatten().copied();
                match named.is_empty() {
                    // For which axes, it does not say.
                    true => self.t.held[i].extend(letters),
                    false => self.t.held[i].extend(named),
                }
                if !active {
                    self.t.active.push((me, code.to_string()));
                }
                self.lose(rule.lost);
            }
        }
        outcome
    }
}

fn lerp5(a: Joints, b: Joints, f: f64) -> Joints {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::sub;
    use crate::kinematics::{Machine, TableTable};
    use crate::testutil::{close, run, run_with};

    const M: TableTable = TableTable::DOOSAN_DVF_5000;

    fn reasons(src: &str) -> Vec<(usize, SkipReason)> {
        run_with(src, &Settings::default())
            .skipped
            .into_iter()
            .map(|s| (s.line, s.reason))
            .collect()
    }

    fn unknown(axes: &str) -> SkipReason {
        SkipReason::UnknownPosition {
            axes: axes.chars().collect(),
        }
    }

    fn lines(segs: &[Segment]) -> Vec<usize> {
        segs.iter().map(|s| s.line).collect()
    }

    #[test]
    fn an_inch_program_stays_in_inches() {
        // Positions, arcs, feed and the arc tolerance are in the program's
        // units: nothing is converted.
        let src = "G20G90G94G17\nG0X0Y0Z1.B0C0\nG1X1.F10.\nG3X2.Y1.I0J1.\nM30\n";
        let mut s = Settings::default();
        s.initial.position = [Some(0.0), Some(0.0), Some(1.0), Some(0.0), Some(0.0)];
        let tp = run_with(src, &s);
        assert_eq!(tp.skipped, []);
        assert!(tp.segments.iter().all(|g| g.modal.units == Units::Inch));
        // The G0 to where the tool already is moves nothing: not output.
        assert_eq!(tp.segments[0].feed, Some(10.0));
        let arc = &tp.segments[1];
        assert!(close(arc.tips().last().unwrap(), [2.0, 1.0, 1.0]));
        for p in arc.tips() {
            // About (1, 1) with radius 1 inch, chords within tol = 0.01 inch.
            assert!(((p[0] - 1.0).hypot(p[1] - 1.0) - 1.0).abs() < 1e-9);
        }
        let n = arc.tips().count();
        let step = std::f64::consts::FRAC_PI_2 / (n - 1) as f64;
        assert!(1.0 - (step / 2.0).cos() <= s.tol);
        assert!(
            1.0 - (2.0 * step / 2.0).cos() > s.tol,
            "not more chords than needed"
        );
    }

    #[test]
    fn a_change_of_units_after_the_first_move_is_not_converted() {
        let src = "G21G90G17\nG0X0Y0Z25.4B0C0\nG1X25.4F254.\nG20\nG1X2.F10.\nG91G1X1.\n\
                   G21\nG90G1X0\nG1X10.Y5.\nG20F1.\nG21\nG1X20.\nG20\nG52X1.\nG21\n\
                   G1X5.\nM30\n";
        let inch = SkipReason::UnitsChanged { units: Units::Inch };
        assert_eq!(
            reasons(src),
            [
                (1, unknown("XYZBC")),
                (4, inch.clone()),
                (5, inch),
                // Back in millimetres X is lost: where the inch moves went
                // is not converted.
                (7, unknown("X")),
                // A shift given in inches is unknown in millimetres.
                (
                    15,
                    SkipReason::UnknownShift {
                        code: "G52".into(),
                        axes: vec!['X']
                    }
                ),
            ]
        );
        let segs = run(src);
        // A feed given in inches is not a feed in millimetres.
        let feeds: Vec<_> = segs.iter().map(|g| (g.line, g.feed)).collect();
        assert_eq!(feeds, [(2, Some(254.0)), (8, None), (11, None)]);
        // Units before the first move are free: an inch program may begin
        // in millimetres.
        assert_eq!(
            reasons("G21\nG20G90\nG0X0Y0Z1.B0C0\nG1X1.F10.\nM30\n").len(),
            1
        );
    }

    #[test]
    fn g68_2_line_is_not_a_move() {
        let src = "G90G0G17\nG54B0C0\nG0B45.C90.\nG68.2X0Y50.Z-10.I180.J45.K0.\nG53.1\n\
                   G90G0X10.Y0\nG43H1Z5.\nG1Z0F100\nG1X20.\nM30\n";
        let segs = run(src);
        // G0 X10 Y0: Z is unknown after G68.2, so the block is skipped.
        assert_eq!(lines(&segs), [7, 8]);
        assert!(segs.iter().all(|s| s.mode == Mode::Tilted));
        // Tip at G1 X20: the frame maps (20,0,0) into part coordinates.
        let f = Frame::euler_zxz([0.0, 50.0, -10.0], 180.0, 45.0, 0.0);
        let last = segs[1].poses.last().unwrap();
        assert!(close(last.tip, f.point([20.0, 0.0, 0.0])));
        assert!(close(last.axis, f.vector(Z)));
        assert_eq!(segs[1].frame, Some(f));
        let r = reasons(src);
        let at = |line: usize| r.iter().find(|x| x.0 == line).map(|x| &x.1);
        assert!(matches!(
            at(4),
            Some(SkipReason::ToolAxisControl { angles: Some(_) })
        ));
        let xyz = SkipReason::UnknownPosition {
            axes: vec!['X', 'Y', 'Z'],
        };
        assert_eq!(at(5), Some(&xyz));
        assert_eq!(
            at(6),
            Some(&SkipReason::UnknownPosition { axes: vec!['Z'] })
        );
    }

    #[test]
    fn g53_1_turns_axes_to_the_plane() {
        // Plane I0 J45: the tool along (0, -sin45, cos45) is B45 C270
        // (nearer to C90 than C-90); B-45 is outside the limits.
        let src = "G90G0G17\nG0X0Y0Z50.B45.C90.\nG68.2X0Y0Z0I0J45.K0\nG53.1\n\
                   G0X0Y0Z10.\nG1Z0F100\nM30\n";
        let segs = run(src);
        let p = segs.last().unwrap().poses[0];
        assert!(
            (p.rotary[0] - 45.0).abs() < 1e-9 && (p.rotary[1] - 270.0).abs() < 1e-9,
            "{:?}",
            p.rotary
        );
        assert!(close(M.tool_axis(p.rotary), p.axis));
    }

    #[test]
    fn arc_in_tilted_plane_stays_on_circle() {
        let segs = run("G90G0G17\nG54B0C0\nG68.2X0Y0Z0I30.J60.K10.\nG0X10.Y0Z0\n\
             G3X-10.Y0I-10.J0F100\nM30\n");
        let f = Frame::euler_zxz([0.0; 3], 30.0, 60.0, 10.0);
        let arc = segs.iter().find(|s| s.kind == Kind::Arc).unwrap();
        for p in arc.tips() {
            assert!((dist(p, f.origin) - 10.0).abs() < 1e-9);
            assert!(dot(sub(p, f.origin), f.vector(Z)).abs() < 1e-9);
        }
    }

    #[test]
    fn tcp_interpolates_rotary_axes_linearly() {
        let segs = run(
            "G90G0G17\nG54\nG0X0Y0Z50.B0C0\nG43.4H1\nG1X10.Y0Z0B20.C350.F500\n\
             G1X20.C370.\nG49\nM30\n",
        );
        let last = segs.last().unwrap();
        assert_eq!(last.mode, Mode::Tcp);
        assert_eq!(last.poses.len(), 21); // 20 deg of C at a 1 deg step
        let mid = last.poses[10];
        assert!(close(mid.tip, [15.0, 0.0, 0.0]));
        assert!(close(mid.axis, M.tool_axis([20.0, 360.0])));
    }

    #[test]
    fn plain_rotary_move_sweeps_an_arc() {
        // Without TCP, C turns under a fixed tool: the tip in part
        // coordinates follows a circle around the C axis.
        let segs = run("G90G0G17\nG54\nG0X30.Y0Z0B0C0\nG1C90.F500\nM30\n");
        let s = segs.last().unwrap();
        assert_eq!(s.mode, Mode::Plain);
        for p in s.tips() {
            assert!((p[0].hypot(p[1]) - 30.0).abs() < 1e-9);
        }
        assert!(close(s.poses.last().unwrap().tip, [0.0, 30.0, 0.0]));
    }

    #[test]
    fn poses_carry_angles_and_machine_coordinates() {
        let segs = run("G90G0G17\nG54\nG0X0Y0Z50.B0C0\nG43.4H1\nG1X40.Y0Z0B25.C90.F500\nM30\n");
        let end = *segs.last().unwrap().poses.last().unwrap();
        assert_eq!(end.rotary, [25.0, 90.0]);
        assert!(close(
            end.machine,
            M.part_to_machine([40.0, 0.0, 0.0], [25.0, 90.0])
        ));
        // Without TCP the machine coordinates are the program X Y Z.
        let plain = run("G90G0G17X0Y0Z0\nG1X10.F100\nM30\n");
        let p = plain[0].poses[1];
        assert!(close(p.machine, [10.0, 0.0, 0.0]) && p.rotary == [0.0, 0.0]);
    }

    #[test]
    fn g43_5_vector_gives_angles() {
        let v = M.tool_axis([30.0, 45.0]);
        let src = format!(
            "G90G0G17\nG54\nG0X0Y0Z50.\nG43.5H1\nG1X10.Y0Z0I{:.9}J{:.9}K{:.9}F500\nG1X20.\nM30\n",
            v[0], v[1], v[2]
        );
        let segs = run(&src);
        let r = segs.last().unwrap().poses.last().unwrap().rotary;
        assert!(
            (r[0] - 30.0).abs() < 1e-6 && (r[1] - 45.0).abs() < 1e-6,
            "{r:?}"
        );
    }

    #[test]
    fn xy_arcs_by_radius_and_centre() {
        let segs = run("G90G0G17X40.Y0Z0\nG3X60.Y20.I0J20.F100\nG2X80.Y40.R20.\nM30\n");
        assert_eq!(segs.len(), 2);
        for p in segs[1].tips() {
            assert!((dist(p, [80.0, 20.0, 0.0]) - 20.0).abs() < 1e-9);
        }
    }

    #[test]
    fn incremental_moves_follow_own_positions() {
        let segs = run("G90G0X0Y0Z0\nG91G1X10.F100\nY5.\nG90X0\nM30\n");
        assert!(close(
            *segs[0].tips().last().as_ref().unwrap(),
            [10.0, 0.0, 0.0]
        ));
        assert!(close(segs[1].tips().last().unwrap(), [10.0, 5.0, 0.0]));
        assert!(close(segs[2].tips().last().unwrap(), [0.0, 5.0, 0.0]));
    }

    #[test]
    fn feed_per_revolution_needs_revolutions_per_minute() {
        // G95: F per revolution. G97: S in rpm; G96: S a surface speed, so the
        // revolutions, the feed per minute and the time are unknown.
        let segs = run(
            "G21G90G17G0X0Y0Z0\nG95G97S1000M3\nG1X10.F0.2\nG96S200\nG1X20.\nG97S500\nG1X30.\nM30\n",
        );
        let feeds: Vec<_> = segs
            .iter()
            .map(|s| s.feed.map(|f| (f * 1e6).round() / 1e6))
            .collect();
        assert_eq!(feeds, [Some(200.0), None, Some(100.0)]);
        let speeds: Vec<_> = segs.iter().map(|s| s.modal.speed).collect();
        assert_eq!(speeds, [Some(1000.0), None, Some(500.0)]);
    }

    #[test]
    fn segments_carry_modal_state() {
        let segs = run("G21G90G17\nT5M6\nS8000M3\nM8\nG55\nG0X0Y0Z0\nG43H5G41D5G1X10.F300\nM30\n");
        let md = &segs.last().unwrap().modal;
        assert_eq!(md.units, Units::Mm);
        assert_eq!(md.wcs, "G55");
        assert_eq!(md.tool, Some(5));
        assert_eq!(md.length_offset, Some(5));
        assert_eq!(md.speed, Some(8000.0));
        assert_eq!(md.spindle, Some(Spindle::Cw));
        assert_eq!(md.coolant, Some(true));
        assert_eq!(md.cutter_comp, Some(CutterComp::Left));
        let segs = run("G54.1P3\nG0X0Y0Z0\nG1X1.F10\nM30\n");
        assert_eq!(segs[0].modal.wcs, "G54.1 P3");
    }

    /// The tool of each segment, by line.
    fn tools(tp: &Toolpath) -> Vec<(usize, Option<i64>)> {
        tp.segments.iter().map(|s| (s.line, s.modal.tool)).collect()
    }

    #[test]
    fn a_tool_word_selects_and_m6_loads() {
        // T2 right after the change and T3 in a cutting block only select
        // the next tool; the tool that cuts is the one M6 loaded.
        let src = "G21G90G17G0X0Y0Z5.\nT1\nM6\nT2\nG1X10.F100\nG1X20.T3\nG1X30.\nM6\n\
                   T4\nG1X40.\nT5M6\nG1X50.\nM6T6\nG1X60.\nT#1M6\nG1X70.\nM30\n";
        let mut s = Settings::default();
        s.initial.position = [Some(0.0); 5];
        let got = tools(&run_with(src, &s));
        let t = Some;
        assert_eq!(
            got,
            [
                (0, None),
                (4, t(1)),
                (5, t(1)),
                (6, t(1)),
                (9, t(3)),
                (11, t(5)),
                (13, t(6)),
                (15, None), // T#1: a tool, but which is not known
            ]
        );
    }

    #[test]
    fn a_tool_loaded_in_an_expanded_call_stays_loaded() {
        // Loads count in the order the program runs, not in line order: O10
        // stands after M30 and is called twice.
        let src = "G21G90G17G0X0Y0Z5.\nT1M6\nT2\nG1X10.F100\nM98P10\nG1X20.\nT3\nM98P10\n\
                   G1X40.\nM30\nO10\nG1Y5.\nM6\nG1Y0\nM99\n";
        let mut s = Settings::default();
        s.initial.position = [Some(0.0); 5];
        let t = Some;
        assert_eq!(
            tools(&run_with(src, &s)),
            [
                (0, None),
                (3, t(1)),
                (11, t(1)),
                (13, t(2)),
                (5, t(2)),
                (11, t(2)),
                (13, t(3)),
                (8, t(3)),
            ]
        );
    }

    #[test]
    fn the_dialect_says_what_loads_a_tool() {
        // M16 changes the tool on a Haas, not on a Fanuc. A lathe's dialect
        // has no such code: `a_lathe_tool_word_gives_the_tool_and_its_offset`.
        let src = "G21G90G17G0X0Y0Z5.\nT7M16\nT8\nG1X10.F100\nM30\n";
        let mut s = Settings::default();
        s.initial.position = [Some(0.0); 5];
        s.dialect = crate::settings::DialectSource::Builtin("haas-mill".into());
        assert_eq!(tools(&run_with(src, &s)), [(0, None), (3, Some(7))]);
        s.dialect = crate::settings::DialectSource::Builtin("fanuc-mill".into());
        assert_eq!(tools(&run_with(src, &s)), [(0, None), (3, None)]);
    }

    #[test]
    fn service_blocks_do_not_move_the_tool() {
        // Dwell G4 X, macro argument X, G10: not motion and do not move the position.
        let segs = run("G90G0X1.Y2.Z3.\nG4X5.\nG10L2P1X50.\nG0Y4.\nM30\n");
        assert_eq!(lines(&segs), [3]);
        assert!(close(segs[0].poses[0].tip, [1.0, 2.0, 3.0]));
        assert!(close(segs[0].tips().last().unwrap(), [1.0, 4.0, 3.0]));
    }

    #[test]
    fn call_arguments_and_lines_after_the_end_do_not_count_as_axes() {
        // B and C appear only as macro arguments, in a dwell, in offset data
        // and in a subprogram after M30: unused, so zero, and the moves build.
        let src = "G90G0X0Y0Z10.\nG65P9000B1.C0\nG4C2.\nG10L2P1B5.\nG0X0Y0Z10.\nG1X10.F100\nM30\nO2\nG0B30.C90.\nM99\n";
        let tp = run_with(src, &Settings::default());
        assert_eq!(lines(&tp.segments), [5]);
        assert!(tp.skipped.iter().all(|s| s.reason != unknown("BC")));
    }

    #[test]
    fn the_program_end_and_unread_blocks_are_reported() {
        let src = "G90G0X0Y0Z10.\nM30\n%\n\nO2\nG0X5.\n(comment only)\nM99\n";
        let tp = run_with(src, &Settings::default());
        assert_eq!(
            tp.end,
            Some(ProgramEnd {
                line: 1,
                code: "M30".into(),
                blocks_after: 3,
            })
        );
        assert_eq!(
            run_with("G90G0X0Y0Z10.\nG0X1.\n", &Settings::default()).end,
            None
        );
    }

    #[test]
    fn a_move_of_an_axis_the_machine_lacks_is_skipped_not_dropped() {
        // A is an axis of fanuc-mill; the default machine has B and C.
        let src = "G90G0X0Y0Z10.\nG0A90.X5.\nG0A0.\nG1X10.F100\nG91G0A5.Y1.\nG90G1Y5.\nM30\n";
        let foreign = || SkipReason::ForeignAxis { axes: vec!['A'] };
        assert_eq!(
            reasons(src),
            [
                (0, unknown("XYZ")),
                (1, foreign()),
                (2, foreign()),
                (4, foreign())
            ]
        );
        // The other axes of a skipped block end where it says.
        let segs = run(src);
        assert_eq!(lines(&segs), [3, 5]);
        assert!(close(segs[0].poses[0].tip, [5.0, 0.0, 10.0]));
        assert!(close(segs[1].poses[0].tip, [10.0, 1.0, 10.0]));
    }

    #[test]
    fn lathe_axis_words_are_found_outside_calls_and_comments() {
        let g = GCode::default();
        let find = |src: &str| {
            let p =
                Program::new(src, crate::dialect::dialect(&Settings::default()).unwrap()).unwrap();
            turning_word(&p, &g).map(|(line, c, _)| (line, c))
        };
        assert_eq!(
            find("G0X1.\n(U0 W0)\nG65P9000U1.W2.\nG4U1.\nG10L2P1W3.\nM30\n"),
            None
        );
        assert_eq!(find("G0X1.\nG28U0\n"), Some((1, 'U')));
        // A subprogram after the end is part of the program.
        assert_eq!(find("G0X1.\nM30\nO2\nG0W#1\nM99\n"), Some((3, 'W')));
        let mut off = GCode::default();
        off.turning_axes.clear();
        let p = Program::new(
            "G28U0\n",
            crate::dialect::dialect(&Settings::default()).unwrap(),
        )
        .unwrap();
        assert_eq!(turning_word(&p, &off), None);
    }

    #[test]
    fn an_expanded_call_keeps_positions_and_modal_state() {
        // G91 before the call holds in the body; the feed set in the body
        // holds after it; positions run on through the call.
        let src = "G90G0X0Y0Z10.\nG91\nM98P2L2\nG90G0X0.\nM30\nO2\nG1X10.F200\nM99\n";
        let tp = run_with(src, &Settings::default());
        // Only the first move, from an unknown start.
        let skipped: Vec<_> = tp.skipped.iter().map(|s| s.line).collect();
        assert_eq!(skipped, [0]);
        let ends: Vec<_> = tp
            .segments
            .iter()
            .map(|s| (s.line, s.calls.clone(), s.tips().last().unwrap()[0], s.feed))
            .collect();
        assert_eq!(
            ends,
            [
                (6, vec![2], 10.0, Some(200.0)),
                (6, vec![2], 20.0, Some(200.0)),
                (3, vec![], 0.0, None),
            ]
        );
        assert_eq!(tp.subprograms.calls, 2);
        assert_eq!(tp.subprograms.lines, 4);
        assert_eq!(
            tp.end.as_ref().map(|e| (e.line, e.blocks_after)),
            Some((4, 0))
        );
    }

    #[test]
    fn subprogram_calls_are_reported_and_lose_position() {
        let src = "G90G0X1.Y2.Z3.\nG0X2.\nM98P100\nG0X5.\nG65P9000X7.\nG0X1.Y1.Z1.\nG0X2.\nM30\n";
        assert_eq!(
            reasons(src),
            [
                (0, unknown("XYZ")),
                (
                    2,
                    SkipReason::Subprogram {
                        code: "M98".into(),
                        why: NotExpanded::NotFound
                    }
                ),
                (3, unknown("XYZ")),
                (
                    4,
                    SkipReason::Subprogram {
                        code: "G65".into(),
                        why: NotExpanded::NotExpandable
                    }
                ),
                (5, unknown("XYZ")),
            ]
        );
        assert_eq!(lines(&run(src)), [1, 6]);
    }

    #[test]
    fn machine_coordinate_moves_and_probing_lose_their_axes() {
        let src = "G90G0X0Y0Z50.\nG0X1.\nG91G28Z0\nG90G0X10.\nG53G0Z0\nG0Z20.\nG0Z30.\n\
                   G31X30.F100\nG0X0\nG0X5.\nM30\n";
        assert_eq!(
            reasons(src),
            [
                (0, unknown("XYZ")),
                (2, SkipReason::MachineCoordinates { code: "G28".into() }),
                (3, unknown("Z")),
                (4, SkipReason::MachineCoordinates { code: "G53".into() }),
                (5, unknown("Z")),
                (7, SkipReason::Probe { code: "G31".into() }),
                (8, unknown("X")),
            ]
        );
        assert_eq!(lines(&run(src)), [1, 6, 9]);
    }

    /// The end of each built block: (line, tip, shift).
    fn ends(src: &str) -> Vec<(usize, V3, Option<Shift>)> {
        run(src)
            .iter()
            .map(|s| (s.line, s.tips().last().unwrap(), s.modal.shift))
            .collect()
    }

    #[test]
    fn a_local_shift_moves_the_path_and_not_the_tool() {
        let src = "G90G0X0Y0Z10.\nG52X10.Y5.\nG0X0Y0\nG91G0X1.\nG90G52X0Y0Z0\nG0X0Y0\nM30\n";
        let sh = Some([Some(10.0), Some(5.0), Some(0.0), Some(0.0), Some(0.0)]);
        assert_eq!(
            ends(src),
            [
                (2, [10.0, 5.0, 10.0], sh),
                (3, [11.0, 5.0, 10.0], sh),
                (5, [0.0, 0.0, 10.0], None),
            ]
        );
        assert_eq!(reasons(src), [(0, unknown("XYZ"))]);
        // At G52 the tool stays: an incremental move right after it starts
        // where the tool is.
        let src = "G90G0X0Y0Z10.\nG52X10.\nG91G0X1.\nM30\n";
        assert_eq!(ends(src)[0].1, [1.0, 0.0, 10.0]);
    }

    #[test]
    fn an_arc_under_a_shift_is_shifted_whole() {
        let src = "G90G0X0Y0Z0\nG52X10.\nG0X10.Y0\nG3X0Y10.I-10.J0F100\nM30\n";
        let segs = run(src);
        let arc = segs.iter().find(|s| s.kind == Kind::Arc).unwrap();
        for q in arc.tips() {
            assert!(((q[0] - 10.0).hypot(q[1]) - 10.0).abs() < 1e-6, "{q:?}");
        }
        assert_eq!(arc.tips().last(), Some([10.0, 10.0, 0.0]));
    }

    #[test]
    fn a_preset_makes_the_current_position_the_one_given() {
        // Haas's example: G92 X2. Y2. at the origin, then back with G92 X-2. Y-2.
        let src = "G90G0G54X0Y0Z10.\nG92X2.Y2.\nG0G54X0Y0\nG92X-2.Y-2.\nG0G54X0Y0\nM30\n";
        assert_eq!(
            ends(src).iter().map(|e| e.1).collect::<Vec<_>>(),
            [[-2.0, -2.0, 10.0], [0.0, 0.0, 10.0]]
        );
        // G92 S is a speed limit, not a shift; G92.1 X0 cancels the preset.
        let src = "G90G0X5.Y0Z10.\nG92S3000\nG92X0\nG0X1.\nG92.1X0\nG0X1.\nM30\n";
        assert_eq!(
            ends(src).iter().map(|e| e.1[0]).collect::<Vec<_>>(),
            [6.0, 1.0]
        );
    }

    #[test]
    fn shifts_follow_fanucs_rules_axis_by_axis() {
        let x_y = |src: &str| {
            ends(src)
                .iter()
                .map(|e| [e.1[0], e.1[1]])
                .collect::<Vec<_>>()
        };
        // G52 sets the shift of the axes it names, in G91 too; the others
        // keep theirs.
        let src = "G90G0X0Y0Z10.\nG52X5.\nG52Y3.\nG0X0Y0\nG91G52X1.\nG90G0X0Y0\n\
                   G52X0\nG0X0Y0\nM30\n";
        assert_eq!(x_y(src), [[5.0, 3.0], [1.0, 3.0], [0.0, 3.0]]);
        // G92 cancels G52 on the axes it names only.
        let src = "G90G0X0Y0Z10.\nG52X1.Y1.\nG92X0\nG0X1.Y1.\nM30\n";
        assert_eq!(x_y(src), [[1.0, 2.0]]);
        // G92.1 clears every shift of the axes it names, and nothing without
        // axis words.
        let src = "G90G0X0Y0Z10.\nG52X1.Y1.\nG0X5.Y0\nG92X0\nG92.1\nG0X1.Y1.\n\
                   G92.1X0Y0\nG0X1.Y1.\nM30\n";
        assert_eq!(x_y(src), [[6.0, 1.0], [7.0, 2.0], [1.0, 1.0]]);
    }

    #[test]
    fn a_preset_where_the_position_is_unknown_begins_a_system_of_its_own() {
        // After G28 nobody knows where the tool is, but G92 says where it is
        // from now on: the blocks after it lie in a system of its own.
        let src = "G92X0Y0Z0\nG0X1.Y1.Z1.\nG91G0X1.\nM30\n";
        assert_eq!(reasons(src), []);
        let segs = run(src);
        assert_eq!(
            ends(src),
            [(1, [1.0, 1.0, 1.0], None), (2, [2.0, 1.0, 1.0], None)]
        );
        assert!(segs.iter().all(|s| s.modal.wcs == "G92"));
        let new = |line, axes: &str| NewSystem {
            line,
            code: "G92".into(),
            axes: axes.chars().collect(),
        };
        assert_eq!(
            run_with(src, &Settings::default()).new_systems,
            [new(0, "XYZ")]
        );
        // Where the position is known, G92 shifts: no system of its own.
        let src = "G90G0X5.Y0Z0\nG92X0\nG28Z0\nG92Z7.\nG0X1.\nM30\n";
        assert_eq!(
            run_with(src, &Settings::default()).new_systems,
            [new(3, "Z")]
        );
        // A shift with TCP is not drawn.
        let src = "G90G0X0Y0Z10.B0C0\nG52X1.\nG43.4H1\nG1X2.F100\nG49\nG1X3.\nM30\n";
        assert_eq!(
            reasons(src),
            [
                (0, unknown("XYZBC")),
                (3, SkipReason::Transform { code: "G52".into() })
            ]
        );
        assert_eq!(lines(&run(src)), [5]);
    }

    #[test]
    fn unsupported_transforms_skip_moves_until_cancelled() {
        let src = "G90G0X0Y0Z0\nG0X1.\nG51X0Y0P2.\nG1X5.F100\nG50\nG0X0Y0Z0\nG0X2.\n\
                   G68X0Y0R45.\nG1X5.\nG69\nG0X1.Y1.Z1.\nG51.1X0\nG1X2.\nG50.1\n\
                   G0X0Y0Z0\nG0X3.\nM30\n";
        let transform = |code: &str| SkipReason::Transform { code: code.into() };
        assert_eq!(
            reasons(src),
            [
                (0, unknown("XYZ")),
                (3, transform("G51")),
                (5, unknown("XYZ")),
                (8, transform("G68")),
                (10, unknown("XYZ")),
                (12, transform("G51.1")),
                (14, unknown("XYZ")),
            ]
        );
        assert_eq!(lines(&run(src)), [1, 6, 15]);
    }

    fn unclear(code: &str) -> SkipReason {
        SkipReason::AxisWordsUnclear { code: code.into() }
    }

    /// Where each segment ends, by line: X, Y, Z.
    fn tips_at(segs: &[Segment]) -> Vec<(usize, V3)> {
        let end = |s: &Segment| s.poses.last().unwrap().tip;
        segs.iter().map(|s| (s.line, end(s))).collect()
    }

    #[test]
    fn a_move_beside_a_code_that_cancels_nothing_is_built() {
        // Once such a move was neither built nor reported, and the next
        // one began at the old position.
        for code in ["G69", "G50", "G13.1", "G67"] {
            let src = format!("G90G0X0Y0Z0\n{code}G0Z50.\nG1X5.F100\n{code}X7.\nM30\n");
            let tp = run(&src);
            assert_eq!(
                tips_at(&tp),
                [
                    (1, [0.0, 0.0, 50.0]),
                    (2, [5.0, 0.0, 50.0]),
                    (3, [7.0, 0.0, 50.0])
                ],
                "{code}"
            );
            assert_eq!(reasons(&src), [(0, unknown("XYZ"))], "{code}");
        }
    }

    #[test]
    fn a_move_beside_a_code_that_cancels_a_transform_is_reported() {
        // Whether the control moves before or after it cancels is not known.
        let transform = |code: &str| SkipReason::Transform { code: code.into() };
        for (set, cancel) in [
            ("G68X0Y0R45.", "G69"),
            ("G51X0Y0P2.", "G50"),
            ("G68.2X0Y0Z0I0J0K30.", "G69"),
            ("G66P9000", "G67"),
        ] {
            let src = format!("G90G0X0Y0Z0\n{set}\n{cancel}G0X1.Y1.Z1.\nX2.Y2.Z2.\nX3.\nM30\n");
            assert_eq!(
                reasons(&src),
                [
                    (0, unknown("XYZ")),
                    (2, transform(cancel)),
                    (3, unknown("XYZ"))
                ],
                "{set}"
            );
            assert_eq!(lines(&run(&src)), [4], "{set}");
        }
    }

    #[test]
    fn a_reference_return_or_a_call_beside_a_cancelling_code_loses_positions() {
        let src = "G90G0X0Y0Z0\nG69G28Z0\nG0X1.Z1.\nG0X2.\nG69M98P5\nG0X3.\nM30\n";
        let r = reasons(src);
        assert_eq!(
            r[1],
            (1, SkipReason::MachineCoordinates { code: "G28".into() })
        );
        assert_eq!(r[2], (2, unknown("Z")));
        assert!(matches!(&r[3], (4, SkipReason::Subprogram { code, .. }) if code == "M98"));
        assert_eq!(r[4], (5, unknown("XYZ")));
    }

    #[test]
    fn axis_words_of_a_cancelling_code_are_not_a_move() {
        // `G50.1 X0` names the axis whose mirror it cancels.
        let src = "G90G0X0Y0Z0\nG1X5.F100\nG50.1X0\nG1Y1.\nG50.1\nG50.1G0X0\nG0X8.\nG0X9.\nM30\n";
        assert_eq!(
            reasons(src),
            [
                (0, unknown("XYZ")),
                (5, unclear("G50.1")),
                (6, unknown("X"))
            ]
        );
        assert_eq!(
            tips_at(&run(src)),
            [
                (1, [5.0, 0.0, 0.0]),
                (3, [5.0, 1.0, 0.0]),
                (7, [9.0, 1.0, 0.0])
            ]
        );
        // Another control's codes: Haas mirrors with G101 and G100.
        let src = src.replace("G50.1", "G100");
        let mut s = Settings::default();
        s.gcode.transforms = vec![crate::gcode::TransformRule {
            set: vec![Code::g(101.0)],
            cancel: vec![Code::g(100.0)],
            cancel_takes_axes: true,
            lost: LostAxes::Linear,
            needs_axes: false,
            zero_cancels: false,
            report_as: ReportAs::Transform,
        }];
        let tp = run_with(&src, &s);
        assert_eq!(lines(&tp.segments), [1, 3, 7]);
        assert_eq!(tp.skipped[1].reason, unclear("G100"));
    }

    #[test]
    fn a_mirror_is_cancelled_for_the_axes_named_only() {
        let src = "G90G0X0Y0Z0\nG1X5.F100\nG51.1X0Y0\nG50.1X0\nX1.Y1.Z1.\nG50.1Y0\n\
                   X2.Y2.Z2.\nX3.\nM30\n";
        let mirror = |code: &str| SkipReason::Transform { code: code.into() };
        // Y stays mirrored on line 4; built again from line 7.
        assert_eq!(
            reasons(src)[1..],
            [(4, mirror("G51.1")), (6, unknown("XYZ"))]
        );
        assert_eq!(lines(&run(src)), [1, 7]);
        // Without axes it ends for all of them.
        let all = src.replace("G50.1X0", "G50.1");
        assert_eq!(reasons(&all)[1..], [(4, unknown("XYZ"))]);
        // What does not say that Y is cancelled leaves it: another axis, a
        // value not read, a block that may also be a move.
        for block in ["G50.1Z0", "G50.1A0", "G50.1Y#500", "G50.1G0Y0"] {
            let r = reasons(&src.replace("G50.1Y0", block));
            assert!(r.contains(&(6, mirror("G51.1"))), "{block}: {r:?}");
            assert!(r.contains(&(7, mirror("G51.1"))), "{block}: {r:?}");
        }
        // A second mirror adds its axis to the first.
        let two = src.replace("G51.1X0Y0", "G51.1X0\nG51.1Y0");
        assert_eq!(reasons(&two)[1], (5, mirror("G51.1")));
        // After a word not read any axis may be mirrored.
        let r = |cancel: &str| {
            reasons(&format!(
                "{BEGIN}G#500\nG0G90G21G54G49\nG69\nG50\n{cancel}\nG13.1\nG67\n\
                 X5.Y5.Z5.B0C0\nX6.\nM30\n"
            ))
            .last()
            .cloned()
        };
        let modes = vec![ModeGroup::Transforms];
        assert_eq!(r("G50.1X0"), Some((11, SkipReason::ModeNotKnown { modes })));
        assert_eq!(r("G50.1"), Some((10, unknown("XYZBC"))));
        // By the settings' codes: Haas mirrors with G101 and G100.
        let mut s = Settings::default();
        s.gcode.transforms = vec![crate::gcode::TransformRule {
            set: vec![Code::g(101.0)],
            cancel: vec![Code::g(100.0)],
            cancel_takes_axes: true,
            lost: LostAxes::Linear,
            needs_axes: false,
            zero_cancels: false,
            report_as: ReportAs::Transform,
        }];
        let tp = run_with(&src.replace("G51.1", "G101").replace("G50.1", "G100"), &s);
        assert_eq!(tp.skipped[1].reason, mirror("G101"));
        assert_eq!(lines(&tp.segments), [1, 7]);
    }

    #[test]
    fn an_arc_whose_end_is_off_its_circle_is_not_drawn() {
        let r = |start: f64, end: f64| SkipReason::ArcRadiusMismatch { start, end };
        let src = "G90G0X0Y0Z0\nG1X10.F100\nG3X0Y11.I-10.\nG1X5.\nM30\n";
        assert_eq!(reasons(src)[1..], [(2, r(10.0, 11.0))]);
        // The end is known all the same.
        let tips = tips_at(&run(src));
        assert_eq!(tips.last(), Some(&(3, [5.0, 11.0, 0.0])));
        // A centre in the start point has no circle.
        assert_eq!(
            reasons("G90G0X0Y0Z0\nG1X10.F100\nG3X0Y10.I0J0\nM30\n")[1..],
            [(2, r(0.0, 14.142135623730951))]
        );
        // Within the dialect's tolerance, for the units of the program.
        let end = |units: &str, y: &str| {
            let src = format!("{units}G90G0X0Y0Z0\nG1X10.F100\nG3X0Y{y}I-10.\nM30\n");
            reasons(&src).len() == 1
        };
        assert!(end("G21", "10.003") && !end("G21", "10.004"));
        assert!(end("G20", "10.0003") && !end("G20", "10.0004"));
    }

    #[test]
    fn an_arc_with_words_that_may_change_it_is_not_drawn() {
        let arc = |words: &str, gcode: serde_json::Value| {
            let tp = run_gcode(
                &format!("G90G0X0Y0Z0\nG1X10.F100\nG3X10.Y0Z-3.I-10.{words}\nM30\n"),
                gcode,
            );
            tp.skipped.get(1).map(|k| k.reason.clone())
        };
        let default = || serde_json::json!({});
        let skip = |words: &str| {
            Some(SkipReason::ArcWords {
                words: words.chars().collect(),
            })
        };
        assert_eq!(arc("", default()), None);
        // Three turns on some controls, and a pitch across the plane.
        assert_eq!(arc("P3", default()), skip("P"));
        assert_eq!(arc("L3", default()), skip("L"));
        assert_eq!(arc("K1.", default()), skip("K"));
        assert_eq!(arc("K0", default()), None);
        // Which words is a setting.
        let other = serde_json::json!({ "arc_other_words": ["E"] });
        assert_eq!(arc("P3", other.clone()), None);
        assert_eq!(arc("E3", other), skip("E"));
        // In a block that is no arc they mean something else.
        let r = reasons("G90G0X0Y0Z0\nG1X10.F100\nG3X0Y10.R10.\nG4P500\nM98P2L1\nM30\nO2\nM99\n");
        assert_eq!(r, [(0, unknown("XYZ"))]);
    }

    #[test]
    fn an_arc_has_enough_poses_to_show_its_way_and_its_rotation() {
        let poses = |arc: &str| {
            let segs = run(&format!("{BEGIN}G1X1.Y0F100\nG1X2.\n{arc}\nM30\n"));
            let last = segs.last().unwrap();
            assert_eq!(last.kind, Kind::Arc, "{arc}");
            last.poses.clone()
        };
        // Within `tol` one chord would do, and a full circle be no move.
        assert_eq!(poses("G2I0.004").len(), 5);
        // A quarter turn with 90 degrees of C: `angle_step` holds here too.
        let p = poses("G3X1.Y1.I-1.C90.");
        assert_eq!(p.len(), 91);
        assert!(
            p.windows(2)
                .all(|w| w[1].rotary[1] - w[0].rotary[1] < 1.0 + 1e-9)
        );
    }

    #[test]
    fn a_circle_closes_after_sums_of_binary_numbers() {
        // 0.1 + 0.1 + 0.1 is not 0.3: a full circle all the same, not a
        // sliver of one.
        for code in ["G2", "G3"] {
            let segs = run(&format!(
                "{BEGIN}G1X0Y0F100\nG91X0.1\nX0.1\nX0.1\nG90{code}X0.3Y0I-5.\nM30\n"
            ));
            let s = segs.last().unwrap();
            let length: f64 = s.poses.windows(2).map(|w| dist(w[1].tip, w[0].tip)).sum();
            assert!(
                (length - 10.0 * std::f64::consts::PI).abs() < 0.05,
                "{length}"
            );
        }
    }

    #[test]
    fn axis_words_beside_an_unknown_g_code_are_not_a_move() {
        // They may be a centre, a setting or arguments.
        let src = "G90G0X0Y0Z0\nG1X5.F100\nG100X0Y0\nG1X6.\nG1Y1.\nG1X7.Y2.\n\
                   G187P1\nG1X8.\nG0G187X9.\nM30\n";
        assert_eq!(
            reasons(src),
            [
                (0, unknown("XYZ")),
                (2, unclear("G100")),
                (3, unknown("XY")),
                (4, unknown("Y")),
            ]
        );
        // Without axis words, or beside a motion code, as before.
        assert_eq!(lines(&run(src)), [1, 5, 7, 8]);
    }

    #[test]
    fn an_unknown_g_code_in_a_cycle_or_an_arc_loses_what_it_may_move() {
        let r = reasons("G90G0X0Y0Z5.\nG81X1.Y1.Z-1.R1.F100\nG100X2.\nG80G0X3.Z5.\nM30\n");
        assert_eq!(r[2], (2, unclear("G100")));
        assert_eq!(r[3].1, unknown("XYZ"));
        // A full circle ends where it begins: no position is lost.
        let src = "G90G17G0X5.Y0Z0\nG2I-5.F100\nG100I-5.\nG1X6.\nM30\n";
        assert_eq!(reasons(src), [(0, unknown("XYZ")), (2, unclear("G100"))]);
        assert_eq!(lines(&run(src)), [1, 3]);
    }

    #[test]
    fn g68_2_with_p_is_not_guessed() {
        let src = "G90G0X0Y0Z0B0C0\nG68.2P1X0Y0Z0I10.J20.K30.\nG0X1.Y1.Z1.\nG69\n\
                   G0X2.Y2.Z2.\nG0X3.\nM30\n";
        let r = reasons(src);
        assert_eq!(
            r[1],
            (
                2,
                SkipReason::Transform {
                    code: "G68.2 P1".into()
                }
            )
        );
        assert_eq!(r[2], (4, unknown("XYZ")));
        assert_eq!(lines(&run(src)), [5]);
    }

    #[test]
    fn modal_macro_call_skips_moves() {
        let r = reasons("G90G0X0Y0Z0\nG66P9000\nX10.\nG67\nG0X1.Y1.Z1.\nM30\n");
        assert_eq!(
            r,
            [
                (0, unknown("XYZ")),
                (
                    2,
                    SkipReason::Subprogram {
                        code: "G66".into(),
                        why: NotExpanded::NotExpandable
                    }
                ),
                (4, unknown("XYZ")),
            ]
        );
    }

    #[test]
    fn cycles_and_arcs_explain_themselves() {
        let r = reasons(
            "G90G0X0Y0Z10.\nG81X5.Y5.Z-2.R1.F100\nX10.\nG80\nG0Z10.\nG1X20.F100\n\
             G2X30.Y0\nG2X40.Y0R2.\nM30\n",
        );
        let cycle = || canned("G81".into(), CycleNotBuilt::Disabled);
        assert_eq!(
            r,
            [
                (0, unknown("XYZ")),
                (1, cycle()),
                (2, cycle()),
                (4, unknown("Z")),
                (6, SkipReason::ArcWithoutCentre),
                (7, SkipReason::ArcRadiusTooSmall),
            ]
        );
    }

    #[test]
    fn after_a_cycle_xy_are_known() {
        let segs = run("G90G0X0Y0Z10.\nG81X5.Y5.Z-2.R1.F100\nX10.\nG80\nG0Z10.\nG0Z20.\nM30\n");
        assert_eq!(lines(&segs), [5]);
        assert!(close(segs[0].poses[0].tip, [10.0, 5.0, 10.0]));
    }

    #[test]
    fn dogleg_rapid_bends_at_the_shorter_axis() {
        let mut settings = Settings::default();
        settings.rapid = Rapid::Dogleg {
            rates: [1000.0; 5],
            tcp: false,
        };
        let tp = run_with("G90G0X0Y0Z0\nG0X10.Y4.\nG1X0F100\nM30\n", &settings);
        let s = &tp.segments[0];
        assert_eq!(s.kind, Kind::Rapid);
        let tips: Vec<V3> = s.tips().collect();
        assert_eq!(tips.len(), 3);
        assert!(close(tips[1], [4.0, 4.0, 0.0]) && close(tips[2], [10.0, 4.0, 0.0]));
        // G1 does not change.
        assert_eq!(tp.segments[1].poses.len(), 2);
    }

    #[test]
    fn dogleg_rapid_with_rotation_keeps_kinematics_consistent() {
        let mut settings = Settings::default();
        settings.rapid = Rapid::Dogleg {
            rates: [10000.0, 10000.0, 10000.0, 1000.0, 1000.0],
            tcp: false,
        };
        let tp = run_with("G90G0X30.Y0Z5.B0C0\nG0X0Y30.B20.C90.\nM30\n", &settings);
        let s = &tp.segments[0];
        let Machine::TableTable(m) = settings.machine else {
            unreachable!()
        };
        for p in &s.poses {
            assert!(close(m.machine_to_part(p.machine, p.rotary), p.tip));
            assert!(close(m.tool_axis(p.rotary), p.axis));
        }
        let end = s.poses.last().unwrap();
        assert_eq!(end.rotary, [20.0, 90.0]);
        assert!(close(end.machine, [0.0, 30.0, 5.0]));
    }

    #[test]
    fn dogleg_is_off_under_tcp_by_default() {
        let mut settings = Settings::default();
        settings.rapid = Rapid::Dogleg {
            rates: [1000.0; 5],
            tcp: false,
        };
        let tp = run_with("G90G0X0Y0Z0B0C0\nG43.4H1\nG0X10.Y4.\nM30\n", &settings);
        assert_eq!(tp.segments.last().unwrap().poses.len(), 2);
    }

    fn lathe_with(src: &str, f: impl FnOnce(&mut Settings)) -> Toolpath {
        let mut s = Settings::default();
        s.dialect = crate::settings::DialectSource::Builtin("fanuc-turn".into());
        s.machine = Machine::Lathe(crate::kinematics::Lathe::default());
        s.initial.position = [Some(200.0), None, Some(100.0), None, None];
        f(&mut s);
        run_with(src, &s)
    }

    fn lathe(src: &str) -> Toolpath {
        lathe_with(src, |_| {})
    }

    /// (line, end of the tip [x, z]) of each segment.
    fn xz(tp: &Toolpath) -> Vec<(usize, [f64; 2])> {
        tp.segments
            .iter()
            .map(|s| {
                let e = s.tips().last().unwrap();
                (s.line, [e[0], e[2]])
            })
            .collect()
    }

    fn skips(tp: &Toolpath) -> Vec<(usize, SkipReason)> {
        tp.skipped
            .iter()
            .map(|s| (s.line, s.reason.clone()))
            .collect()
    }

    fn cycle(code: &str) -> SkipReason {
        canned(code.into(), CycleNotBuilt::Turning)
    }

    #[test]
    fn a_lathe_tool_word_gives_the_tool_and_its_offset() {
        let tools = |tp: &Toolpath| -> Vec<(Option<i64>, Option<i64>)> {
            tp.segments
                .iter()
                .map(|s| (s.modal.tool, s.modal.length_offset))
                .collect()
        };
        let src = "G0X20.Z2.\nT0303\nG0X30.\nT0304\nG0X40.\n";
        let tp = lathe(src);
        assert_eq!(tools(&tp)[1..], [(Some(3), Some(3)), (Some(3), Some(4))]);
        let tp = lathe_with(src, |s| {
            let Machine::Lathe(l) = &mut s.machine else {
                unreachable!()
            };
            l.tool_offset_digits = Some(0);
        });
        assert_eq!(tools(&tp)[1..], [(Some(303), None), (Some(304), None)]);
    }

    #[test]
    fn a_lathe_reads_x_as_a_diameter_and_u_w_as_increments() {
        let src = "G21G99\nG97S1000M3\nG0X20.Z2.\nG1Z0F0.2\nG3X40.Z-10.R10.\n\
                   G1W-20.\nU10.W-5.\nG2X60.Z-40.R5.\nM30\n";
        let tp = lathe(src);
        assert_eq!(skips(&tp), []);
        assert_eq!(
            xz(&tp),
            [
                (2, [10.0, 2.0]),
                (3, [10.0, 0.0]),
                (4, [20.0, -10.0]),
                (5, [20.0, -30.0]),
                (6, [25.0, -35.0]),
                (7, [30.0, -40.0]),
            ]
        );
        // Every tip lies in the XZ half-plane; the tool points along +X.
        for s in &tp.segments {
            assert!(
                s.poses
                    .iter()
                    .all(|p| p.tip[1] == 0.0 && p.axis == [1.0, 0.0, 0.0])
            );
            assert!(
                s.poses
                    .iter()
                    .all(|p| p.rotary == [0.0, 0.0] && p.machine == p.tip)
            );
        }
        // G3 turning towards the chuck is a convex corner: centre (10, -10),
        // so the middle of the arc bulges out to (17.07, -2.93).
        let arc = &tp.segments[2];
        assert_eq!(arc.kind, Kind::Arc);
        let c = [10.0, 0.0, -10.0];
        for p in &arc.poses {
            assert!((dist(p.tip, c) - 10.0).abs() < 1e-9);
            assert!(p.tip[0] >= 10.0 - 1e-9 && p.tip[2] >= -10.0 - 1e-9);
        }
        // G2 between the larger diameters is concave: centre (30, -35).
        let arc = &tp.segments[5];
        for p in &arc.poses {
            assert!((dist(p.tip, [30.0, 0.0, -35.0]) - 5.0).abs() < 1e-9);
        }
        // G99 F0.2 at 1000 rpm: 200 mm/min.
        assert_eq!(tp.segments[1].feed, Some(200.0));
        // With X as a radius, X20. is 20 from the axis.
        let tp = lathe_with("G0X20.Z2.\nM30\n", |s| {
            s.machine = Machine::Lathe(crate::kinematics::Lathe {
                diameter: false,
                ..Default::default()
            });
        });
        assert_eq!(xz(&tp), [(0, [20.0, 2.0])]);
    }

    #[test]
    fn turning_cycles_and_their_contours_are_skipped() {
        let src = "G0X52.Z2.\nG71U1.5R0.5\nG71P100Q200U0.4W0.1F0.25\nN100G0X20.\n\
                   G1Z-15.F0.1\nN200X52.\nG70P100Q200\nG0X200.Z100.\nG0X50.Z2.\n\
                   G90X46.Z-30.F0.2\nX42.\nG0X60.Z5.\nG1X10.\nM30\n";
        let tp = lathe(src);
        assert_eq!(
            skips(&tp),
            [
                (1, cycle("G71")),
                (2, cycle("G71")),
                (3, cycle("G71")),
                (4, cycle("G71")),
                (5, cycle("G71")),
                (6, cycle("G70")),
                // Where a cycle leaves the tool is not assumed.
                (7, unknown("XZ")),
                (9, cycle("G90")),
                (10, cycle("G90")),
                (11, unknown("XZ")),
            ]
        );
        assert_eq!(
            xz(&tp),
            [(0, [26.0, 2.0]), (8, [25.0, 2.0]), (12, [5.0, 5.0])]
        );
        // A contour whose last block is not ahead: only the cycle is skipped.
        let tp = lathe("G0X52.Z2.\nG71P100Q300U0.4W0.1F0.25\nG0X60.Z5.\nG0X70.\nM30\n");
        assert_eq!(skips(&tp), [(1, cycle("G71")), (2, unknown("XZ"))]);
        assert_eq!(lines(&tp.segments), [0, 3]);
    }

    #[test]
    fn threading_is_modal_and_ends_where_it_says() {
        let src = "G0X60.Z5.\nG32Z-20.F1.5\nX62.\nG0Z5.\nG32W-10.\nG1X70.F0.1\nM30\n";
        let tp = lathe(src);
        let thread = || SkipReason::Threading { code: "G32".into() };
        assert_eq!(skips(&tp), [(1, thread()), (2, thread()), (4, thread())]);
        assert_eq!(
            xz(&tp),
            [(0, [30.0, 5.0]), (3, [31.0, 5.0]), (5, [35.0, -5.0])]
        );
    }

    #[test]
    fn g50_presets_and_doubtful_words_on_a_lathe() {
        // G50 after G28: a system of its own, the tool at X200 Z100 in it.
        let src = "G28U0W0\nG50X200.Z100.\nG0X20.Z2.\nG50X0Z0\nG0X10.Z0\nM30\n";
        let tp = lathe(src);
        assert_eq!(
            skips(&tp),
            [(0, SkipReason::MachineCoordinates { code: "G28".into() })]
        );
        // G50 where the tool is known shifts: X0 Z0 is at (10, 2).
        assert_eq!(xz(&tp), [(2, [10.0, 2.0]), (4, [15.0, 2.0])]);
        assert_eq!(tp.segments[0].modal.wcs, "G50");
        assert_eq!(
            tp.segments[1].modal.shift,
            Some([Some(10.0), Some(0.0), Some(2.0), Some(0.0), Some(0.0)])
        );
        // G50 S is a speed limit; G92 on a lathe is a threading cycle.
        let tp = lathe("G50S2000\nG0X20.Z2.\nG92X19.Z-20.F1.5\nM30\n");
        assert_eq!(skips(&tp), [(2, cycle("G92"))]);
        assert_eq!(xz(&tp), [(1, [10.0, 2.0])]);
        // An incremental preset, and X with U in one block, are not guessed.
        let tp = lathe("G50U10.\nG0X20.Z2.\nG0X30.U4.\nG0Z0\nM30\n");
        assert_eq!(
            skips(&tp),
            [
                (
                    1,
                    SkipReason::UnknownShift {
                        code: "G50".into(),
                        axes: vec!['X'],
                    }
                ),
                (2, SkipReason::AbsoluteAndIncremental { axes: vec!['X'] }),
                (3, unknown("X")),
            ]
        );
    }

    #[test]
    fn y_and_c_are_foreign_to_a_lathe() {
        let src = "G0X20.Z2.\nG0C90.\nG0H10.\nG1Y5.F0.1\nG0X30.\nM30\n";
        let tp = lathe(src);
        let foreign = |a: char| SkipReason::ForeignAxis { axes: vec![a] };
        assert_eq!(
            skips(&tp),
            [(1, foreign('C')), (2, foreign('C')), (3, foreign('Y'))]
        );
        assert_eq!(xz(&tp), [(0, [10.0, 2.0]), (4, [15.0, 2.0])]);
        // An arc in XY or YZ moves Y without naming it.
        let tp = lathe("G0X20.Z2.\nG17G3X10.I-5.F0.1\nG19G2Z5.K1.\nG18G3X20.Z10.R20.\nM30\n");
        assert_eq!(skips(&tp), [(1, foreign('Y')), (2, foreign('Y'))]);
        assert_eq!(xz(&tp), [(0, [10.0, 2.0]), (3, [10.0, 10.0])]);
        // Constant surface speed without a limit: nothing says where the
        // revolutions stop near the centre.
        let tp = lathe("G0X20.Z2.\nG96S150M3\nG1Z0F0.1\nM30\n");
        assert_eq!(tp.segments[1].feed, None);
        assert_eq!(tp.segments[1].modal.speed, None);
        assert_eq!(
            tp.segments[1].modal.surface_speed,
            Some(SurfaceSpeed {
                speed: Some(150.0),
                limit: None
            })
        );
    }

    /// The revolutions of the last block of a lathe program: one value, one
    /// at each end, or unknown.
    fn ends_rpm(tp: &Toolpath) -> Vec<f64> {
        let s = tp.segments.last().unwrap();
        match s.surface {
            Some(v) => [s.poses[0], s.poses[s.poses.len() - 1]]
                .iter()
                .map(|p| v.law.rpm(p.tip[0]).unwrap().round())
                .collect(),
            None => s.modal.speed.into_iter().map(f64::round).collect(),
        }
    }

    #[test]
    fn the_surface_speed_needs_every_value_it_is_worked_out_from() {
        // At D100: 100000 / (pi 100) = 318 rpm; at D50, 637.
        const KNOWN: &str = "G50S2000\nG96S100M3\nG0X100.Z0\n";
        let last = |src: &str| {
            let tp = lathe(&format!("{src}G1Z-5.F0.1\nM30\n"));
            let line = tp.segments.last().map(|s| s.line);
            assert_eq!(line, Some(src.lines().count()), "{src}");
            ends_rpm(&tp)
        };
        assert_eq!(last(KNOWN), [318.0]);
        let tp = lathe(&format!("{KNOWN}G1X50.F0.1\nM30\n"));
        assert_eq!(ends_rpm(&tp), [318.0, 637.0]);
        for (block, rpm) in [
            // Where the control has its X0.
            ("G50X200.", Some(159.0)),
            // With G52 the diameter it takes is not assumed.
            ("G52X10.", None),
            ("G52X10.\nG52X0", Some(318.0)),
            // Not S, but the limit.
            ("G50S300", Some(300.0)),
            ("G50S#500", None),
            ("G50S0", None),
            ("G#500S200", None),
            ("S#500", None),
            ("S200", Some(637.0)),
            // The mode again without S.
            ("G97S500\nG96", None),
            ("G96S100P1", Some(318.0)),
            ("G96S100P2", None),
            ("G96S100P#500", None),
            ("G96S100P2\nG96S100", Some(318.0)),
            // Of the limit under G97 nothing.
            ("G50S300\nG97S500", Some(500.0)),
            // The limit stays from one G96 to the next.
            ("G97S500\nG96S1000", Some(2000.0)),
        ] {
            // After a word not read the modes are given again.
            let again = if block.starts_with("G#") {
                "\nG0G18G21G99G97S500\nG69\nG50\nG50.1X0Z0\nG13.1\nG67\nG96S100\nG54\nG0X100.Z0"
            } else {
                ""
            };
            let got = last(&format!("{KNOWN}{block}{again}\n"));
            assert_eq!(got, rpm.into_iter().collect::<Vec<_>>(), "{block}");
        }
        // `S` given in the other units, and `S` that may have been one of
        // `G97`: `G96` again, a mode already on for all that is read, does
        // not make it a surface speed.
        let first = "G50S2000\nG20G96S100M3\nG21\nG0X100.Z0\n";
        assert!(last(first).is_empty());
        assert_eq!(last(&format!("{first}G96S100\n")), [318.0]);
        let again = "G0G18G21G99G54\nG69\nG50\nG50.1X0Z0\nG13.1\nG67\nG50S2000\nG0X100.Z0\n";
        let unsure = format!("{KNOWN}G#500\nG21S200\nG96\n{again}");
        assert!(last(&unsure).is_empty());
        assert_eq!(last(&format!("{unsure}S200\n")), [637.0]);
        // Turning on the far side of the centre is not assumed; facing a
        // little past it is at the limit all the same.
        let far = lathe("G50S2000\nG96S100M3\nG0X-100.Z0\nG1Z-5.F0.1\nM30\n");
        assert!(ends_rpm(&far).is_empty());
        let past = lathe(&format!("{KNOWN}G1X-1.6F0.1\nM30\n"));
        assert_eq!(ends_rpm(&past), [318.0, 2000.0]);
    }

    #[test]
    fn the_surface_speed_is_read_by_the_settings() {
        const SRC: &str = "G96S100M3\nG0X100.Z0\nG1Z-5.F0.1\nM30\n";
        let with = |src: &str, limit: Option<f64>, f: &dyn Fn(&mut Settings)| {
            ends_rpm(&lathe_with(src, |s| {
                s.machine = Machine::Lathe(crate::kinematics::Lathe {
                    max_spindle_speed: limit,
                    ..Default::default()
                });
                f(s);
            }))
        };
        // The machine's limit alone, and the lower of the two.
        assert_eq!(with(SRC, Some(2000.0), &|_| {}), [318.0]);
        assert_eq!(with(SRC, Some(200.0), &|_| {}), [200.0]);
        let both = format!("G50S250\n{SRC}");
        assert_eq!(with(&both, Some(2000.0), &|_| {}), [250.0]);
        assert_eq!(with(&both, Some(200.0), &|_| {}), [200.0]);
        // The program's not known: neither is assumed.
        assert!(with(&format!("G50S#1\n{SRC}"), Some(200.0), &|_| {}).is_empty());
        // Feet per minute in an inch program: 12 * 300 / (pi 4) = 286.
        let inch = "G20G96S300M3\nG0X4.Z0\nG1Z-.5F.01\nM30\n";
        assert_eq!(with(inch, Some(2000.0), &|_| {}), [286.0]);
        // Another control's units, axis word and axis.
        let other = |s: &mut Settings| {
            s.gcode.turning.surface_speed = crate::gcode::SurfaceSpeedRule {
                mm: 2000.0,
                inch: 1.0,
                axis_word: Some('E'),
                axis_values: vec![7.0],
            };
        };
        let axis = |w: &str| SRC.replace("M3", &format!("{w}M3"));
        assert_eq!(with(&axis("E7"), Some(2000.0), &other), [637.0]);
        assert!(with(&axis("E1"), Some(2000.0), &other).is_empty());
        assert_eq!(with(&axis("P2"), Some(2000.0), &other), [637.0]);
        assert_eq!(
            with(&inch.replace("S300", "S3600"), Some(2000.0), &other),
            [286.0]
        );
        // X as a radius: D200.
        let radius = lathe_with(SRC, |s| {
            s.machine = Machine::Lathe(crate::kinematics::Lathe {
                max_spindle_speed: Some(2000.0),
                diameter: false,
                ..Default::default()
            });
        });
        assert_eq!(ends_rpm(&radius), [159.0]);
        let mut s = Settings::default();
        s.gcode.turning.surface_speed.mm = 0.0;
        assert!(s.validate().unwrap_err().contains("surface_speed.mm"));
    }

    #[test]
    fn an_arc_under_surface_speed_takes_the_integral_along_it() {
        // G3 R5 from r20 to r25, r = 20 + 5 sin t: the integral of
        // 2 pi r ds / (V f) is 2 pi 5 (20 pi/2 + 5) / (V f).
        let src = "G50S5000\nG96S100M3\nG0X40.Z0\nG3X50.Z-5.R5.F0.2\nM30\n";
        let tp = lathe_with(src, |s| s.tol = 1e-5);
        let a = crate::analysis::analyze(&tp, &Settings::default());
        let pi = std::f64::consts::PI;
        let want = 2.0 * pi * 5.0 * (10.0 * pi + 5.0) / (100_000.0 * 0.2);
        let time = a.stats[1].time.unwrap();
        assert!((time - want).abs() < 1e-5 * want, "{time} {want}");
        assert_eq!(a.untimed, 0);
        // The highest speed is at the start, the smallest radius: 0.2 mm at
        // 100000 / (pi 40) rpm, almost all of it along Z or X.
        let top = 0.2 * 100_000.0 / (pi * 40.0);
        let peak = a.stats[1].linear_speed[0].max(a.stats[1].linear_speed[2]);
        assert!(peak <= top && peak > 0.98 * top, "{peak} {top}");
        let tp = lathe(&src.replace("G50S5000", ""));
        assert_eq!(
            crate::analysis::analyze(&tp, &Settings::default()).untimed,
            1
        );
    }

    #[test]
    fn a_limit_does_not_make_a_speed_known() {
        // After `G#1`, `G97` gives the mode again but not the speed.
        let again = "G0G18G21G99G97G54\nG69\nG50\nG50.1X0Z0\nG13.1\nG67\n";
        let src = format!(
            "G0X100.Z0S500M3\nG#1\n{again}G50S3000\nG0X100.Z0\nG1Z-5.F0.1\nG1Z-6.S400\nM30\n"
        );
        let tp = lathe(&src);
        let speeds: Vec<_> = tp
            .segments
            .iter()
            .map(|s| (s.line, s.modal.speed, s.feed))
            .collect();
        assert_eq!(
            speeds,
            [
                (0, Some(500.0), None),
                (10, None, None),
                (11, Some(400.0), Some(40.0))
            ]
        );
    }

    // Drilling cycles, with output worked out by hand from FANUC's
    // descriptions of the 0i-F cycles.

    fn drilling(src: &str, edit: impl FnOnce(&mut crate::gcode::DrillingCodes)) -> Toolpath {
        let mut s = Settings::default();
        s.gcode.drilling.expand = true;
        s.gcode.drilling.peck_clearance = Some(0.5);
        s.gcode.drilling.peck_retract = Some(1.0);
        edit(&mut s.gcode.drilling);
        run_with(src, &s)
    }

    /// (line, rapid, start, end) of each segment.
    fn moves(tp: &Toolpath) -> Vec<(usize, bool, V3, V3)> {
        tp.segments
            .iter()
            .map(|s| {
                let p = &s.poses;
                (s.line, s.kind == Kind::Rapid, p[0].tip, p[p.len() - 1].tip)
            })
            .collect()
    }

    /// Z moves at hole (x, y): (rapid, from, to).
    fn at(x: f64, y: f64, zs: &[(bool, f64, f64)]) -> Vec<(bool, V3, V3)> {
        zs.iter()
            .map(|&(r, a, b)| (r, [x, y, a], [x, y, b]))
            .collect()
    }

    fn check(tp: &Toolpath, line: usize, want: &[(bool, V3, V3)]) {
        let got: Vec<(bool, V3, V3)> = moves(tp)
            .into_iter()
            .filter(|m| m.0 == line)
            .map(|m| (m.1, m.2, m.3))
            .collect();
        assert_eq!(got.len(), want.len(), "line {line}: {got:?}");
        for (g, w) in got.iter().zip(want) {
            assert!(
                g.0 == w.0 && close(g.1, w.1) && close(g.2, w.2),
                "line {line}: {g:?}, want {w:?}"
            );
        }
    }

    const START: &str = "G21G90G17G54\nG0X0Y0Z50.\nF200\n";

    #[test]
    fn g81_returns_to_r_in_g99_and_to_the_initial_level_in_g98() {
        let tp = drilling(
            &format!("{START}G99G81X10.Y5.Z-10.R2.\nG98X20.\nG80\nG0X0Y0\nM30\n"),
            |_| {},
        );
        let mut want = vec![(true, [0.0, 0.0, 50.0], [10.0, 5.0, 50.0])];
        want.extend(at(
            10.0,
            5.0,
            &[(true, 50.0, 2.0), (false, 2.0, -10.0), (true, -10.0, 2.0)],
        ));
        check(&tp, 3, &want);
        // From the R level, as G99 left it, back to the initial level.
        let mut want = vec![(true, [10.0, 5.0, 2.0], [20.0, 5.0, 2.0])];
        want.extend(at(20.0, 5.0, &[(false, 2.0, -10.0), (true, -10.0, 50.0)]));
        check(&tp, 4, &want);
        // After G80 the tool is known to be at the initial level.
        check(&tp, 6, &[(true, [20.0, 5.0, 50.0], [0.0, 0.0, 50.0])]);
        assert!(tp.skipped.iter().all(|s| s.line == 1), "{:?}", tp.skipped);
        let s = tp
            .segments
            .iter()
            .find(|s| s.line == 3 && s.kind == Kind::Linear);
        assert_eq!(s.unwrap().feed, Some(200.0));
        assert!(
            tp.segments
                .iter()
                .filter(|s| s.line == 3)
                .all(|s| s.cycle.as_deref() == Some("G81"))
        );
        assert_eq!(tp.segments.last().unwrap().cycle, None);
    }

    #[test]
    fn g83_backs_out_to_r_and_comes_back_to_the_clearance() {
        let tp = drilling(&format!("{START}G99G83X10.Y5.Z-10.R2.Q4.\nM30\n"), |_| {});
        let mut want = vec![(true, [0.0, 0.0, 50.0], [10.0, 5.0, 50.0])];
        want.extend(at(
            10.0,
            5.0,
            &[
                (true, 50.0, 2.0),
                (false, 2.0, -2.0),
                (true, -2.0, 2.0),
                (true, 2.0, -1.5),
                (false, -1.5, -6.0),
                (true, -6.0, 2.0),
                (true, 2.0, -5.5),
                (false, -5.5, -10.0),
                (true, -10.0, 2.0),
            ],
        ));
        check(&tp, 3, &want);
    }

    #[test]
    fn g73_backs_out_by_the_retract_only() {
        let tp = drilling(&format!("{START}G98G73X10.Y5.Z-7.R2.Q4.\nM30\n"), |_| {});
        let mut want = vec![(true, [0.0, 0.0, 50.0], [10.0, 5.0, 50.0])];
        want.extend(at(
            10.0,
            5.0,
            &[
                (true, 50.0, 2.0),
                (false, 2.0, -2.0),
                (true, -2.0, -1.0),
                (false, -1.0, -6.0),
                (true, -6.0, -5.0),
                (false, -5.0, -7.0),
                (true, -7.0, 50.0),
            ],
        ));
        check(&tp, 3, &want);
    }

    #[test]
    fn g85_feeds_out_to_r_then_rapids_to_the_initial_level() {
        let tp = drilling(&format!("{START}G98G85X10.Y5.Z-10.R2.\nM30\n"), |_| {});
        let mut want = vec![(true, [0.0, 0.0, 50.0], [10.0, 5.0, 50.0])];
        want.extend(at(
            10.0,
            5.0,
            &[
                (true, 50.0, 2.0),
                (false, 2.0, -10.0),
                (false, -10.0, 2.0),
                (true, 2.0, 50.0),
            ],
        ));
        check(&tp, 3, &want);
    }

    #[test]
    fn in_g91_r_is_from_the_initial_level_z_from_r_and_repeats_step() {
        // Initial 50, R 48 below it (2), bottom 12 below R (-10); three holes
        // 10 apart in X.
        let tp = drilling(&format!("{START}G91G99G81X10.Z-12.R-48.K3\nM30\n"), |_| {});
        let ends: Vec<V3> = moves(&tp).iter().map(|m| m.3).collect();
        let want = [
            [10.0, 0.0, 50.0],
            [10.0, 0.0, 2.0],
            [10.0, 0.0, -10.0],
            [10.0, 0.0, 2.0],
            [20.0, 0.0, 2.0],
            [20.0, 0.0, -10.0],
            [20.0, 0.0, 2.0],
            [30.0, 0.0, 2.0],
            [30.0, 0.0, -10.0],
            [30.0, 0.0, 2.0],
        ];
        assert_eq!(ends.len(), want.len(), "{ends:?}");
        assert!(
            ends.iter().zip(&want).all(|(a, b)| close(*a, *b)),
            "{ends:?}"
        );
    }

    #[test]
    fn the_first_block_drills_where_the_tool_is() {
        // No X Y in the cycle block: the hole is at the current position.
        let tp = drilling(
            &format!("{START}G0X3.Y4.\nG98G81Z-5.R1.\nX6.\nM30\n"),
            |_| {},
        );
        check(
            &tp,
            4,
            &at(
                3.0,
                4.0,
                &[(true, 50.0, 1.0), (false, 1.0, -5.0), (true, -5.0, 50.0)],
            ),
        );
        assert_eq!(moves(&tp).iter().filter(|m| m.0 == 5).count(), 4);
    }

    #[test]
    fn levels_are_shifted_like_z() {
        let tp = drilling(
            &format!("{START}G52Z-20.\nG98G81X10.Y0Z-10.R2.\nM30\n"),
            |_| {},
        );
        let ends: Vec<V3> = moves(&tp)
            .iter()
            .filter(|m| m.0 == 4)
            .map(|m| m.3)
            .collect();
        let want = [
            [10.0, 0.0, 50.0],
            [10.0, 0.0, -18.0],
            [10.0, 0.0, -30.0],
            [10.0, 0.0, 50.0],
        ];
        assert!(
            ends.iter().zip(&want).all(|(a, b)| close(*a, *b)),
            "{ends:?}"
        );
    }

    #[test]
    fn a_shift_in_the_cycle_moves_the_levels_and_its_words_are_not_levels() {
        // G52 Z-20 between two holes: its Z is a shift, not the bottom, and
        // the R level and the bottom of the next hole move with it.
        let tp = drilling(
            &format!("{START}G98G81X10.Y0Z-10.R2.\nG52Z-20.\nX20.\nG80\nM30\n"),
            |_| {},
        );
        check(
            &tp,
            5,
            &[
                (true, [10.0, 0.0, 50.0], [20.0, 0.0, 50.0]),
                (true, [20.0, 0.0, 50.0], [20.0, 0.0, -18.0]),
                (false, [20.0, 0.0, -18.0], [20.0, 0.0, -30.0]),
                (true, [20.0, 0.0, -30.0], [20.0, 0.0, 50.0]),
            ],
        );
    }

    #[test]
    fn a_cycle_in_a_tilted_plane_drills_along_its_z() {
        // The plane turned 90 degrees about X: its Z is -Y of the part.
        let src = "G21G90G17G54\nG0X0Y0Z50.B0C0\nG68.2X0Y0Z0I0J90.K0\nG0X0Y0Z20.\nF100\n\
                   G98G81X5.Y0Z-3.R1.\nM30\n";
        let tp = drilling(src, |_| {});
        let segs: Vec<&Segment> = tp.segments.iter().filter(|s| s.line == 5).collect();
        assert_eq!(segs.len(), 4);
        assert!(segs.iter().all(|s| s.mode == Mode::Tilted));
        let bottom = segs[2].poses.last().unwrap().tip;
        let frame = Frame::euler([0.0; 3], ['Z', 'X', 'Z'], [0.0, 90.0, 0.0]);
        assert!(close(bottom, frame.point([5.0, 0.0, -3.0])), "{bottom:?}");
    }

    #[test]
    fn the_default_return_level_is_a_setting() {
        let tp = drilling(&format!("{START}G81X10.Y0Z-10.R2.\nM30\n"), |d| {
            d.default_return = ReturnLevel::R;
        });
        assert!(close(moves(&tp).last().unwrap().3, [10.0, 0.0, 2.0]));
    }

    #[test]
    fn a_cycle_that_cannot_be_followed_says_why() {
        let why = |src: &str, edit: fn(&mut crate::gcode::DrillingCodes)| -> SkipReason {
            let tp = drilling(&format!("{START}{src}\nM30\n"), edit);
            let last = tp.skipped.last().unwrap();
            assert!(tp.segments.iter().all(|s| s.line != last.line), "{src}");
            last.reason.clone()
        };
        let not = |why| canned("G81".into(), why);
        let word = |code: &str, why, w| SkipReason::CannedCycle {
            code: code.into(),
            why,
            word: Some(w),
        };
        let keep = |_: &mut crate::gcode::DrillingCodes| {};
        use CycleNotBuilt as C;
        assert_eq!(why("G81X1.Z-1.R1.", |d| d.expand = false), not(C::Disabled));
        assert_eq!(
            why("G84X1.Z-1.R1.", keep),
            canned("G84".into(), C::NotListed)
        );
        assert_eq!(
            why("G81X1.Z-1.R1.I2.", keep),
            word("G81", C::UnknownWord, 'I')
        );
        assert_eq!(
            why("G81X1.Z-1.R1.B10.", keep),
            word("G81", C::UnknownWord, 'B')
        );
        assert_eq!(
            why("G81X1.Z-1.R1.Q1.", keep),
            word("G81", C::UnknownWord, 'Q')
        );
        assert_eq!(why("G81X1.Z-1.", keep), word("G81", C::MissingWord, 'R'));
        assert_eq!(why("G81X1.R1.", keep), word("G81", C::MissingWord, 'Z'));
        assert_eq!(why("G83X1.Z-1.R1.", keep), word("G83", C::MissingWord, 'Q'));
        assert_eq!(why("G81X1.Z-1.R1.\nR2.", keep), not(C::NoAxisWord));
        assert_eq!(why("G18G81X1.Z-1.R1.", keep), not(C::Plane));
        assert_eq!(why("G43.4H1G81X1.Z-1.R1.", keep), not(C::Tcp));
        assert_eq!(why("G81X1.Z3.R2.", keep), not(C::Levels));
        assert_eq!(why("G81X1.Z-1.R60.", keep), not(C::Levels));
        assert_eq!(why("G81X1.Z-1.R1.\nG91X1.", keep), not(C::DistanceChanged));
        assert_eq!(
            why("G83X1.Z-1.R1.Q1.", |d| d.peck_clearance = None),
            canned("G83".into(), C::PeckParameter)
        );
        assert_eq!(
            why("G83X1.Z-1.R1.Q0.4", keep),
            canned("G83".into(), C::Levels)
        );
        // A clearance equal to the peck depth comes back in at R: built.
        let tp = drilling(&format!("{START}G83X1.Z-1.R1.Q0.5\nM30\n"), keep);
        assert!(tp.segments.iter().any(|s| s.cycle.is_some()));
        assert_eq!(why("G81X1.Z-1.R1.K0", keep), not(C::Repeat));
        assert_eq!(why("G81X1.Z-1.R1.K1.5", keep), not(C::Repeat));
        let tp = drilling("G21G90G17\nG81X1.Y1.Z-1.R1.F100\nM30\n", |_| {});
        assert_eq!(tp.skipped.last().unwrap().reason, not(C::UnknownPosition));
    }

    // Words ncpath does not read.

    #[test]
    fn a_macro_word_not_known_is_not_followed_and_its_axis_is_lost() {
        let r =
            reasons("G90G0X0Y0Z10.\nG1X1.F100\nG0X#500\nG1Y5.\nX2.\nG0X[1+#501]Y3.\nY4.\nM30\n");
        let not_read = |w: &str| SkipReason::ValueNotRead {
            words: w.chars().collect(),
        };
        assert_eq!(
            r,
            [
                (0, unknown("XYZ")),
                (2, not_read("X")),
                (3, unknown("X")),
                // Absolute, but from an unknown start.
                (4, unknown("X")),
                (5, not_read("X")),
                (6, unknown("XY")),
            ]
        );
    }

    /// The end of the last segment of each line, in X and Y.
    fn xy_ends(src: &str) -> Vec<(usize, f64, f64)> {
        let mut out: Vec<(usize, f64, f64)> = Vec::new();
        for s in run(src) {
            let p = s.tips().last().unwrap();
            if let Some(last) = out.last_mut().filter(|l| l.0 == s.line) {
                *last = (s.line, p[0], p[1]);
            } else {
                out.push((s.line, p[0], p[1]));
            }
        }
        out
    }

    #[test]
    fn a_macro_word_with_a_known_value_is_read() {
        let src = "G90G0X0Y0Z10.\n#500=7.\n#1=#500/2\nG0X#500\nG0X[1+2]Y#1\n\
                   G0X-#1Y-[#500-1]\nG#2X0Y0\nM30\n";
        assert!(reasons(&src.replace("G#2X0Y0\n", ""))[1..].is_empty());
        assert_eq!(
            xy_ends(&src.replace("G#2X0Y0\n", "")),
            [(3, 7.0, 0.0), (4, 3.0, 3.5), (5, -3.5, -6.0)]
        );
        // A G code by a variable: #2 is not known.
        assert_eq!(
            reasons(src)[1..],
            [(6, SkipReason::ValueNotRead { words: vec!['G'] })]
        );
        let src = src.replace("G#2", "#2=1\nG#2");
        assert_eq!(xy_ends(&src).last(), Some(&(7, 0.0, 0.0)));
        assert!(reasons(&src)[1..].is_empty());
    }

    #[test]
    fn codes_feeds_speeds_and_tools_by_a_variable_count() {
        let src = "G21G90G17G0X0Y0Z5.\n#1=1\n#2=300.\n#3=7\nT#3M6\nS[#2*4]M3\n\
                   G1X10.F100.\nG0X20.\nG#1X30.F#2\nX40.\nT#1\nX50.S#0F#0\nF#500S#500\nX60.\nM30\n";
        let mut s = Settings::default();
        s.initial.position = [Some(0.0); 5];
        let got: Vec<_> = run_with(src, &s)
            .segments
            .iter()
            .filter(|g| g.line > 0)
            .map(|g| (g.line, g.kind, g.feed, g.modal.speed, g.modal.tool.unwrap()))
            .collect();
        let v = Some;
        assert_eq!(
            got,
            [
                (6, Kind::Linear, v(100.0), v(1200.0), 7),
                (7, Kind::Rapid, None, v(1200.0), 7),
                (8, Kind::Linear, v(300.0), v(1200.0), 7),
                (9, Kind::Linear, v(300.0), v(1200.0), 7),
                (11, Kind::Linear, v(300.0), v(1200.0), 7),
                // #500 is not known.
                (13, Kind::Linear, None, None, 7),
            ]
        );
    }

    #[test]
    fn a_vacant_word_is_left_out() {
        let src = "G90G0X0Y0Z10.\nX4.\n#1=#0\nG0X#1Y5.\nM30\n";
        assert!(reasons(src)[1..].is_empty());
        assert_eq!(xy_ends(src), [(1, 4.0, 0.0), (3, 4.0, 5.0)]);
    }

    #[test]
    fn a_jump_or_a_call_not_expanded_makes_every_variable_unknown() {
        let not_read = SkipReason::ValueNotRead { words: vec!['X'] };
        let taken = "#1=5.\nG90G0X0Y0Z10.\nIF[#1EQ5]GOTO10\nG0X#1\nN10M30\n";
        let jump = SkipReason::ControlFlow {
            statement: Flow::Goto,
            condition: Condition::True,
        };
        assert_eq!(reasons(taken)[1..], [(2, jump), (3, not_read.clone())]);
        let not_taken = taken.replace("EQ5", "EQ6");
        assert!(reasons(&not_taken)[1..].is_empty());
        assert_eq!(xy_ends(&not_taken), [(3, 5.0, 0.0)]);
        let call = "#1=5.\nG90G0X0Y0Z10.\nG65P9000A1.\nG0X#1\nM30\n";
        let r = reasons(call);
        assert_eq!(r.last(), Some(&(3, not_read)));
    }

    fn flow(statement: Flow, condition: Condition) -> SkipReason {
        SkipReason::ControlFlow {
            statement,
            condition,
        }
    }

    fn statement(text: &str) -> SkipReason {
        SkipReason::StatementNotRead {
            text: vec![text.into()],
        }
    }

    #[test]
    fn every_line_the_control_may_not_go_on_from_is_reported() {
        use Condition::{False, None as Always, True, Unknown};
        let src = format!(
            "{BEGIN}#1=1\nWHILE[#1LE3]DO1\nG91X1.\n#1=#1+1\nEND1\nIF[#1EQ4]GOTO20\nG90X9.\n\
             N20#1=1\nIF[#1EQ2]GOTO30\nIF[#1EQ2]THEN\nX8.\nELSE\nG0X7.GOTO30\n/GOTO30\nN30M30\n"
        );
        assert_eq!(
            reasons(&src)[1..],
            [
                (4, flow(Flow::Loop, True)),
                (7, flow(Flow::Loop, Always)),
                (8, flow(Flow::Goto, Unknown)),
                // Line 11: not taken.
                (12, flow(Flow::Branch, False)),
                (14, flow(Flow::Branch, Unknown)),
                (15, flow(Flow::Goto, Always)),
                // The operator's switch decides.
                (16, flow(Flow::Goto, Unknown)),
            ]
        );
        // The lines are built as they come, one that jumps too.
        let lines: Vec<usize> = run(&src).iter().map(|s| s.line).collect();
        assert_eq!(lines, [2, 5, 9, 13, 15]);
    }

    #[test]
    fn jumps_are_reported_where_macros_are_not_followed() {
        let src = format!("{BEGIN}#1=1\nIF[#1EQ2]GOTO5\nN5X5.\nIF[#1EQ2]THEN X6.\nM30\n");
        let mut off = Settings::default();
        off.gcode.macros = Some(false);
        let mut iso = Settings::default();
        iso.dialect = crate::settings::DialectSource::Builtin("generic-iso".into());
        for s in [off, iso] {
            let r: Vec<_> = run_with(&src, &s)
                .skipped
                .into_iter()
                .map(|k| (k.line, k.reason))
                .collect();
            assert_eq!(
                r[1..],
                [
                    (4, flow(Flow::Goto, Condition::Unknown)),
                    (6, statement("X6."))
                ]
            );
        }
    }

    #[test]
    fn words_in_a_statement_are_reported_and_what_they_may_change_is_lost() {
        // Each on line 3; then X, Y and Z one by one: those lost are skipped.
        for (block, text, lost) in [
            ("IF[#1EQ0]THEN X5.", "X5.", Some("X")),
            ("IF[1EQ1]THEN X5.Y#2", "X5.Y#2", Some("XY")),
            ("#1=5 Z5.", "Z5.", Some("Z")),
            ("IF[#1EQ0]THEN F100.", "F100.", None),
            ("IF[#1EQ0]THEN M98P5", "M98P5", Some("XYZBC")),
        ] {
            let r = reasons(&format!("{BEGIN}{block}\nX7.\nY7.\nZ7.\nM30\n"));
            assert_eq!(r[1], (3, statement(text)), "{block}");
            let next = r.get(2).map(|(_, reason)| reason.clone());
            assert_eq!(next, lost.map(unknown), "{block}");
        }
        // Known to be false: the control does none of it.
        let r = reasons(&format!("{BEGIN}#1=1\nIF[#1EQ2]THEN G91X5.\nX7.\nM30\n"));
        assert!(r[1..].is_empty(), "{r:?}");
    }

    #[test]
    fn modes_and_the_feed_a_statement_may_set_are_not_known_after_it() {
        let src = format!("{BEGIN}G1X2.F100.\nIF[#1EQ0]THEN F500.S900T3\nX3.\nF200.X4.\nM30\n");
        let feeds: Vec<(usize, Option<f64>)> = run(&src).iter().map(|s| (s.line, s.feed)).collect();
        assert_eq!(
            feeds,
            [(2, None), (3, Some(100.0)), (5, None), (6, Some(200.0))]
        );
        let r = reasons(&format!("{BEGIN}IF[#1EQ0]THEN G91\nX3.\nM30\n"));
        assert_eq!(r[1], (3, statement("G91")));
        assert!(
            matches!(&r[2], (4, SkipReason::ModeNotKnown { modes }) if modes.contains(&ModeGroup::Distance)),
            "{r:?}"
        );
    }

    #[test]
    fn a_variable_after_a_statement_in_the_same_line_is_not_the_one_before_it() {
        let r = reasons(&format!("{BEGIN}#1=5.\n#1=6.(C)G0X#1\nX3.\nM30\n"));
        assert_eq!(
            r[1],
            (4, SkipReason::ValueNotRead { words: vec!['X'] }),
            "{r:?}"
        );
        // The condition would be false with the value before.
        let r = reasons(&format!("{BEGIN}#1=5.\n#1=6.(C)IF[#1EQ6]THEN X5.\nM30\n"));
        assert_eq!(r[1], (4, statement("X5.")));
    }

    #[test]
    fn a_call_or_a_body_with_words_in_a_statement_is_not_expanded() {
        let call = |why| SkipReason::Subprogram {
            code: "M98".into(),
            why,
        };
        let r = reasons(&format!("{BEGIN}M98P2#1=5 X5.\nM30\nO2\nX5.\nM99\n"));
        assert_eq!(r[1..], [(3, call(NotExpanded::Arguments))]);
        for body in ["IF[#1EQ1]THEN M99", "#1=5 M99"] {
            let r = reasons(&format!("{BEGIN}M98P2\nM30\nO2\n{body}\nX5.\nM99\n"));
            assert_eq!(r[1..], [(3, call(NotExpanded::MacroStatements))], "{body}");
        }
    }

    #[test]
    fn if_then_sets_a_variable_by_its_condition() {
        let src = "G90G0X0Y0Z10.\n#1=2.\nIF[#1GT1]THEN#2=10.\nIF[#1GT5]THEN#3=1.\n\
                   #3=#3+1\nG0X#2Y#3\nM30\n";
        // #3 was never written: #3+1 is unknown.
        assert_eq!(
            reasons(src)[1..],
            [(5, SkipReason::ValueNotRead { words: vec!['Y'] })]
        );
        let src = src.replace("#3=#3+1", "#3=1");
        assert!(reasons(&src)[1..].is_empty());
        assert_eq!(xy_ends(&src), [(5, 10.0, 1.0)]);
    }

    /// Settings of a table with A (tilt about -X) and C, as the demo's
    /// four-axis example, with work offsets.
    fn a_table(offsets: &str) -> Settings {
        let json = format!(
            r#"{{"initial":{{"position":[0,0,100,0,0],"work_offsets":{{{offsets}}}}},
            "machine":{{"type":"TableTable",
            "tilt":{{"letter":"A","dir":[-1,0,0],"centre":[0,0,0]}},
            "rotary":{{"letter":"C","dir":[0,0,-1],"centre":[0,0,0]}},
            "tilt_range":[-360,360],"rotary_range":null,
            "travel":[[-500,500],[-300,300],[-400,400]]}}}}"#
        );
        serde_json::from_str(&json).unwrap()
    }

    /// Each segment's line, end tip, machine point and angles.
    fn poses(tp: &Toolpath) -> Vec<(usize, V3, V3, [f64; 2])> {
        tp.segments
            .iter()
            .map(|s| {
                let p = s.poses.last().unwrap();
                (s.line, p.tip, p.machine, p.rotary)
            })
            .collect()
    }

    fn same_poses(a: &Toolpath, b: &Toolpath) {
        let (a, b) = (poses(a), poses(b));
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.0, y.0);
            assert!(dist(x.1, y.1) < 1e-9, "{x:?} {y:?}");
            assert!(dist(x.2, y.2) < 1e-9, "{x:?} {y:?}");
            assert!((x.3[0] - y.3[0]).abs() < 1e-9 && (x.3[1] - y.3[1]).abs() < 1e-9);
        }
    }

    #[test]
    fn a_system_from_settings_is_drawn_in_g54s_coordinates() {
        let s = a_table(r#""G54":[10,20,-100,0,0],"G55":[110,-30,-90,0,null]"#);
        let src = "G90G54G0X0Y0Z10.\nG55G0X0Y0\nG1Z5.F100\nG56G0X1.\nG54G0X0Y0\nM30\n";
        let tp = run_with(src, &s);
        assert!(tp.skipped.is_empty());
        let ends: Vec<(usize, V3)> = tp
            .segments
            .iter()
            .map(|g| (g.line, g.poses.last().unwrap().tip))
            .collect();
        // G55 is G54 plus (100, -50, 10): the tool does not move when the
        // system changes, and Z5 in G55 is Z15 in G54.
        let want = [
            (0, [0.0, 0.0, 10.0]),
            (1, [100.0, -50.0, 10.0]),
            (2, [100.0, -50.0, 15.0]),
            // G56 is not known: along every axis it lies in its own system.
            (3, [1.0, -50.0, 15.0]),
            (4, [0.0, 0.0, 15.0]),
        ];
        assert_eq!(ends.len(), want.len());
        for ((l, p), (wl, wp)) in ends.iter().zip(want) {
            assert_eq!(*l, wl);
            assert!(dist(*p, wp) < 1e-9, "line {l}: {p:?}");
        }
        let offsets: Vec<Option<Shift>> = tp.segments.iter().map(|g| g.modal.offset).collect();
        assert_eq!(
            offsets,
            [
                None,
                Some([Some(100.0), Some(-50.0), Some(10.0), Some(0.0), None]),
                Some([Some(100.0), Some(-50.0), Some(10.0), Some(0.0), None]),
                Some([None; 5]),
                None,
            ]
        );
        // The shift of G52 and G92 is reported apart.
        assert!(tp.segments.iter().all(|g| g.modal.shift.is_none()));
    }

    #[test]
    fn an_offset_written_by_the_program_turns_the_table() {
        // G59's A is G54's A plus 90, and its X Y Z G54's: as if G54 turned
        // the table to A90.
        let by_offset = "G90G54G0X0Y0Z50.A0\n#5321=#5221\n#5322=#5222\n#5323=#5223\n\
                         #10=90.\n#[5324]=#5224+#10\nG59G0A0.\nG1Z18.F300\nX10.\nG54G0A0.\n\
                         G1X0.\nM30\n";
        let by_angle = "G90G54G0X0Y0Z50.A0\n\n\n\n\n\nG54G0A90.\nG1Z18.F300\nX10.\n\
                        G54G0A0.\nG1X0.\nM30\n";
        let s = a_table("");
        let a = run_with(by_offset, &s);
        let b = run_with(by_angle, &s);
        assert!(a.skipped.is_empty() && b.skipped.is_empty());
        same_poses(&a, &b);
        assert_eq!(poses(&a)[1].3, [90.0, 0.0]);
        assert_eq!(
            a.segments[1].modal.offset,
            Some([Some(0.0), Some(0.0), Some(0.0), Some(90.0), None])
        );
        // Without the X Y Z of G59, those lie in G59's own system.
        let partial = by_offset.replace("#5321=#5221", "");
        let c = run_with(&partial, &s);
        same_poses(&a, &c);
        assert_eq!(
            c.segments[1].modal.offset,
            Some([None, Some(0.0), Some(0.0), Some(90.0), None])
        );
    }

    #[test]
    fn g10_l2_writes_an_offset_absolute_or_added() {
        let s = a_table(r#""G54":[0,0,0,0,0]"#);
        let src = "G90G54G0X0Y0Z10.\nG10L2P2X100.Y-50.\nG91G10L2P2X5.\nG90G55G0X1.Y1.\nM30\n";
        let tp = run_with(src, &s);
        assert!(tp.skipped.is_empty(), "{:?}", tp.skipped);
        assert!(dist(poses(&tp)[1].1, [106.0, -49.0, 10.0]) < 1e-9);
        // Without G54's value, an absolute G10 says nothing of the
        // difference; an added one to G54 itself does.
        let s = a_table("");
        let tp = run_with(src, &s);
        assert_eq!(tp.segments[1].modal.offset.unwrap()[0], None);
        let src = "G90G54G0X0Y0Z10.\nG91G10L2P1X5.\nG90G0X0Y0\nM30\n";
        let tp = run_with(src, &s);
        assert!(dist(poses(&tp)[1].1, [5.0, 0.0, 10.0]) < 1e-9);
        // Other data setting stays skipped.
        let tp = run_with("G90G0X0Y0Z10.\nG10L1P1R5.\nM30\n", &s);
        assert!(matches!(
            tp.skipped[0].reason,
            SkipReason::OffsetData { .. }
        ));
    }

    #[test]
    fn an_offset_lost_is_not_guessed() {
        let s = a_table(r#""G54":[0,0,0,0,0],"G55":[100,0,0,0,0]"#);
        let offset_x = |src: &str| run_with(src, &s).segments.last().unwrap().modal.offset;
        let base = "G90G54G0X0Y0Z10.\nG55\nG0Z5.\nM30\n";
        assert_eq!(offset_x(base).unwrap()[0], Some(100.0));
        // The external offset, a write not known, a jump, a G10 with a
        // value not known.
        for change in ["#5201=1.", "#5241=#3000", "GOTO5", "G10L2P2X#3000"] {
            let src = base.replace("G55\n", &format!("{change}\nG55\n"));
            assert_eq!(offset_x(&src).map(|o| o[0]), Some(None), "{change}");
        }
    }

    #[test]
    fn an_offset_with_a_tilted_plane_or_tcp_is_not_drawn() {
        let s = a_table(r#""G54":[0,0,0,0,0],"G55":[100,0,0,0,0]"#);
        let tp = run_with("G90G55G0X0Y0Z10.\nG43.4H1\nG0X1.\nM30\n", &s);
        assert_eq!(
            tp.skipped.last().map(|k| &k.reason),
            Some(&SkipReason::Transform { code: "G55".into() })
        );
    }

    #[test]
    fn work_offsets_follow_the_settings_not_fanucs_numbers() {
        // A control of its own: A is its first axis, 10 variables per
        // system from #8000, no external offset, and offset data by G10 Q1.
        let mut s = a_table("");
        let wo = &mut s.gcode.work_offsets;
        wo.axes = vec!['A', 'X', 'Y', 'Z', 'C'];
        wo.variables = Some(crate::gcode::OffsetVariables {
            stride: 10,
            external: None,
            first: 8000,
            extended: Vec::new(),
            older: None,
        });
        wo.data = Some(crate::gcode::OffsetData {
            code: Code::g(10.0),
            type_word: 'Q',
            system_word: 'P',
            systems: 1.0,
            extended: None,
        });
        s.validate().unwrap();
        let angle = |src: &str| poses(&run_with(src, &s)).last().unwrap().3[0];
        // G55's A is #8010, G54's #8000.
        assert_eq!(
            angle("G90G54G0X0Y0Z50.\n#8010=#8000+45.\nG55G0A0.\nM30\n"),
            45.0
        );
        // FANUC's numbers mean nothing here.
        let fanuc = "G90G54G0X0Y0Z50.\n#5244=#5224+45.\nG55G0A1.\nM30\n";
        assert_eq!(angle(fanuc), 1.0);
        assert_eq!(angle("G90G54G0X0Y0Z50.\nG10Q1P2A30.\nG55G0A0.\nM30\n"), 0.0);
        let g54 = "G90G54G0X0Y0Z50.\n#8000=#8000+30.\nG0A0.\nM30\n";
        assert_eq!(angle(g54), 30.0);
        let by_data = "G90G54G0X0Y0Z50.\nG91G10Q1P1A30.\nG90G0A0.\nM30\n";
        assert_eq!(angle(by_data), 30.0);
        // Macros off: not read, whatever the dialect.
        s.gcode.macros = Some(false);
        let tp = run_with("G90G0X0Y0Z50.\n#1=5.\nG0X#1\nM30\n", &s);
        assert!(matches!(
            tp.skipped.last().map(|k| &k.reason),
            Some(SkipReason::ValueNotRead { .. })
        ));
    }

    /// The variables reported as the control's, by line.
    fn system_writes(src: &str, s: &Settings) -> Vec<(usize, Vec<u32>)> {
        run_with(src, s)
            .skipped
            .iter()
            .filter_map(|k| match &k.reason {
                SkipReason::SystemVariable { variables } => Some((k.line, variables.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_write_to_a_variable_of_the_control_is_reported() {
        let s = Settings::default();
        let src = "#1=1\n#500=2.\n#2001=5.\n#[3000+#1]=0\nIF[#1EQ2]THEN#3000=1\n\
                   IF[#600EQ2]THEN#3000=1\n#5241=#5221+5.\n#5201=1.\n#7001=3.\n#2502=4.\n\
                   #5226=1.\nG0X0\nM30\n";
        // #5241 (G55 X), #5201 (external), #7001 (G54.1 P1 X) and #2502 (an
        // older number of #5241) are followed; #5226 is the offset of an axis
        // the machine does not have.
        assert_eq!(
            system_writes(src, &s),
            [
                (2, vec![2001]),
                (3, vec![3001]),
                (5, vec![3000]),
                (10, vec![5226])
            ]
        );
        // It moves nothing: positions stay known.
        let src = "G90G0X0Y0Z10.\n#3006=1\nG0X5.\nM30\n";
        assert_eq!(xy_ends(src), [(2, 5.0, 0.0)]);
        // In a body, at each repetition; not with macros off.
        let src = "M98P2L2\nM30\nO2\n#3006=1\nM99\n";
        assert_eq!(system_writes(src, &s), [(3, vec![3006]), (3, vec![3006])]);
        let mut off = Settings::default();
        off.gcode.macros = Some(false);
        assert!(system_writes(src, &off).is_empty());
    }

    #[test]
    fn system_variables_follow_the_settings_not_fanucs_numbers() {
        let mut s = Settings::default();
        s.gcode.system_variables = vec![(50, None), (10, Some(12))];
        s.gcode.work_offsets.variables = Some(crate::gcode::OffsetVariables {
            stride: 6,
            external: None,
            first: 55,
            extended: Vec::new(),
            older: None,
        });
        s.validate().unwrap();
        // #55 is the offset of X, the first axis: followed.
        let src = "#9=1\n#10=1\n#12=1\n#13=1\n#50=1\n#55=1\n#2001=1\nM30\n";
        assert_eq!(
            system_writes(src, &s),
            [(1, vec![10]), (2, vec![12]), (4, vec![50]), (6, vec![2001])]
        );
        s.gcode.system_variables = Vec::new();
        assert!(system_writes(src, &s).is_empty());
        s.gcode.system_variables = vec![(60, Some(50))];
        assert!(s.validate().unwrap_err().contains("system_variables"));
    }

    #[test]
    fn a_lathes_offsets_are_not_followed_so_a_write_is_reported() {
        let mut s = Settings::default();
        s.dialect = crate::settings::DialectSource::Builtin("fanuc-turn".into());
        s.machine =
            serde_json::from_str(r#"{"type":"Lathe","travel":[[-5,160],[-400,110]],"tools":[]}"#)
                .unwrap();
        s.validate().unwrap();
        assert_eq!(system_writes("#5241=1.\nM30\n", &s), [(0, vec![5241])]);
    }

    #[test]
    fn a_called_body_runs_its_assignments_at_each_repetition() {
        let src = "G90G0X0Y0Z10.\n#1=0\nM98P2L3\nG0Y#1\nM30\n\
                   O2\n#1=#1+5.\nIF[#1GT5.]THEN#2=#1\nG0X#1\nM99\n";
        assert_eq!(xy_ends(src), [(8, 15.0, 0.0), (3, 15.0, 15.0)]);
    }

    #[test]
    fn a_variable_written_by_name_and_a_loop_lose_every_variable() {
        // `WH` is Haas's short form of `WHILE`.
        for statement in [
            "#_OFSX=1.",
            "[#_OFSX]=1.",
            "WHILE[#1LT9]DO1",
            "WH[#1LT9]DO1",
            "WH [ #1 LT 9 ] DO1",
        ] {
            let src = format!("G90G0X0Y0Z10.\n#1=5.\n{statement}\nG0X#1\nM30\n");
            assert_eq!(
                reasons(&src).last(),
                Some(&(3, SkipReason::ValueNotRead { words: vec!['X'] })),
                "{statement}"
            );
        }
    }

    #[test]
    fn work_offsets_in_settings_name_known_systems() {
        let mut s = Settings::default();
        s.initial
            .work_offsets
            .insert("G54.1 P3".into(), [Some(1.0), None, None, None, None]);
        assert!(s.validate().is_ok());
        s.initial.work_offsets.insert("G60".into(), [None; 5]);
        assert!(s.validate().unwrap_err().contains("G60"));
    }

    #[test]
    fn macros_are_read_only_under_a_dialect_with_fanuc_macros() {
        let mut s = Settings::default();
        s.dialect = crate::settings::DialectSource::Builtin("generic-iso".into());
        let src = "G90G0X0Y0Z10.\n#1=5.\nG0X#1\nM30\n";
        let tp = run_with(src, &s);
        assert_eq!(
            tp.skipped.last().map(|k| &k.reason),
            Some(&SkipReason::ValueNotRead { words: vec!['X'] })
        );
        s.dialect = crate::settings::DialectSource::Builtin("haas-mill".into());
        let tp = run_with(src, &s);
        assert_eq!(tp.skipped.len(), 1);
        assert_eq!(tp.segments.last().map(|g| g.line), Some(2));
    }

    #[test]
    fn a_feed_not_read_is_unknown_until_given_again() {
        let src = "G90G0X0Y0Z10.\nG0X0Y0\nF#1\nG1X1.\nF100.\nG1X2.\nM30\n";
        let segs = run(src);
        let feeds: Vec<(usize, Option<f64>)> = segs.iter().map(|s| (s.line, s.feed)).collect();
        assert_eq!(feeds, [(3, None), (5, Some(100.0))]);
    }

    #[test]
    fn a_g_code_not_read_loses_every_axis_and_a_call_is_a_call() {
        let not_read = |w: &str| SkipReason::ValueNotRead {
            words: w.chars().collect(),
        };
        let r = reasons("G90G0X0Y0Z10.\nG0X1.\nG#1X2.\nG0Y1.\nM30\n");
        let modes = vec![
            ModeGroup::Distance,
            ModeGroup::Units,
            ModeGroup::WorkSystem,
            ModeGroup::Tcp,
            ModeGroup::Transforms,
        ];
        let not_known = SkipReason::ModeNotKnown { modes };
        assert_eq!(r[1..], [(2, not_read("G")), (3, not_known)]);
        let r = reasons("G90G0X0Y0Z10.\nG0X1.\nM98P#1\nG0Y1.\nM30\n");
        let call = SkipReason::Subprogram {
            code: "M98".into(),
            why: NotExpanded::Arguments,
        };
        assert_eq!(r[1..], [(2, call), (3, unknown("XYZ"))]);
    }

    #[test]
    fn a_number_out_of_range_is_not_read() {
        let r = reasons("G90G0X0Y0Z10.\nG0X1.\nX1234567890123456789\nM30\n");
        assert_eq!(r[1..], [(2, SkipReason::ValueNotRead { words: vec!['X'] })]);
    }

    fn not_known(modes: &[ModeGroup]) -> SkipReason {
        SkipReason::ModeNotKnown {
            modes: modes.to_vec(),
        }
    }

    /// Runs `src` with `gcode` settings given as JSON.
    fn run_gcode(src: &str, gcode: serde_json::Value) -> Toolpath {
        let s = serde_json::from_value(serde_json::json!({ "gcode": gcode })).unwrap();
        run_with(src, &s)
    }

    const BEGIN: &str = "G21G17G90G94G54\nG0X0Y0Z10.B0C0\nG0X1.\n";

    #[test]
    fn a_block_with_text_that_is_no_word_is_skipped_and_loses_the_axes_it_may_name() {
        // Each on line 3; then X, Y and Z one by one: those lost are skipped.
        for (block, piece, lost) in [
            ("X#_OFSXY5.", "X#_OFSXY5.", "XY"),
            ("XY5.", "XY5.", "XY"),
            ("X-Y5.", "X-", "XY"),
            ("X5.Y5.?", "?", "XY"),
        ] {
            let r = reasons(&format!("{BEGIN}{block}\nX7.\nY7.\nZ7.\nM30\n"));
            let text = SkipReason::TextNotRead {
                text: vec![piece.to_string()],
            };
            assert_eq!(r[1], (3, text), "{block}");
            // The first move after it lacks them all.
            assert_eq!(r[2], (4, unknown(lost)), "{block}");
        }
    }

    #[test]
    fn a_call_or_a_return_with_text_not_read_is_not_expanded() {
        let call = |why| SkipReason::Subprogram {
            code: "M98".into(),
            why,
        };
        let r = reasons(&format!("{BEGIN}M98P2?\nM30\nO2\nX5.\nM99\n"));
        assert_eq!(r[1..], [(3, call(NotExpanded::Arguments))]);
        let r = reasons(&format!("{BEGIN}M98P2\nM30\nO2\nX5.\nM99?\n"));
        assert_eq!(r[1..], [(3, call(NotExpanded::ReturnJump))]);
    }

    #[test]
    fn the_codes_read_in_a_block_not_read_take_effect() {
        let wcs = |src: &str| run(src).last().map(|s| s.modal.wcs.clone());
        assert_eq!(
            wcs(&format!("{BEGIN}G55X#500\nX5.\nX6.\nM30\n")).as_deref(),
            Some("G55")
        );
        // TCP is on after it.
        let segs = run(&format!("{BEGIN}G43.4H#500\nX5.\nM30\n"));
        assert_eq!(segs.last().map(|s| s.mode), Some(Mode::Tcp));
        assert_eq!(segs.last().map(|s| s.modal.length_offset), Some(None));
        // A shift, a tilted plane and a rotation not known.
        let r = reasons(&format!("{BEGIN}G52X#500\nX5.\nG52X0\nX6.\nM30\n"));
        let shift = SkipReason::UnknownShift {
            code: "G52".into(),
            axes: vec!['X'],
        };
        assert_eq!(r[2], (4, shift));
        for code in ["G68.2X#500Y0Z0I0J10.K0", "G68X0Y0R#500"] {
            let r = reasons(&format!("{BEGIN}{code}\nX5.Y5.Z5.\nM30\n"));
            assert!(
                matches!(&r[2], (4, SkipReason::Transform { .. })),
                "{code}: {r:?}"
            );
        }
    }

    #[test]
    fn after_a_g_code_not_read_blocks_wait_for_every_mode() {
        use ModeGroup::{Distance, Motion, Tcp, Transforms, Units, WorkSystem};
        // Each code gives its own mode; a block is built when none is missing.
        let r = reasons(&format!(
            "{BEGIN}G#500\nX5.Y5.Z5.\nG0X5.Y5.Z5.\nG90X5.Y5.Z5.\nG21X5.Y5.Z5.\nG54X5.Y5.Z5.\n\
             G49X5.Y5.Z5.\nG69\nG50\nG50.1X0Y0Z0B0C0\nG13.1\nG67\nX5.Y5.Z5.B0C0\nX6.\nM30\n"
        ));
        let skipped: Vec<_> = r.iter().filter(|(l, _)| *l > 3).cloned().collect();
        let all = [Motion, Distance, Units, WorkSystem, Tcp, Transforms];
        for (k, (line, reason)) in skipped[..6].iter().enumerate() {
            assert_eq!((*line, reason), (4 + k, &not_known(&all[k..])));
        }
        let lost = SkipReason::UnknownPosition {
            axes: skipped[6..]
                .iter()
                .filter_map(|(_, r)| match r {
                    SkipReason::UnknownPosition { axes } => Some(axes.clone()),
                    _ => None,
                })
                .flatten()
                .collect(),
        };
        assert_eq!(skipped[6..], [(15, lost)]);
        let segs = run(&format!(
            "{BEGIN}G#500\nG0G90G21G54G49\nG69\nG50\nG50.1X0Y0Z0B0C0\nG13.1\nG67\n\
             X5.Y5.Z5.B0C0\nX6.\nM30\n"
        ));
        assert_eq!(segs.last().map(|s| s.line), Some(11));
    }

    #[test]
    fn what_a_g_code_not_read_may_change_is_a_setting() {
        let src = format!("{BEGIN}G#500\nX5.Y5.Z5.B0C0\nX6.\nM30\n");
        let last = |unread: serde_json::Value| {
            let tp = run_gcode(&src, serde_json::json!({ "unread_g_code": unread }));
            let skip = tp.skipped.last().map(|k| (k.line, k.reason.clone()));
            (tp.segments.last().map(|s| s.line), skip)
        };
        // Nothing: only the positions are lost.
        let (line, skip) = last(serde_json::json!([]));
        assert_eq!(line, Some(5));
        assert!(matches!(
            skip,
            Some((4, SkipReason::UnknownPosition { .. }))
        ));
        let (line, skip) = last(serde_json::json!(["Distance", "FeedMode"]));
        assert_eq!(line, Some(2));
        assert_eq!(skip, Some((5, not_known(&[ModeGroup::Distance]))));
    }

    #[test]
    fn a_mode_is_given_by_the_codes_of_the_settings() {
        // Another control: TCP by G234, ended by G249.
        let gcode = |unread| {
            serde_json::json!({
                "unread_g_code": unread,
                "tcp": { "angles": ["G234"], "vector": [], "cancel": ["G249"] }
            })
        };
        let run = |cancel: &str| {
            let src = format!("{BEGIN}G#500\n{cancel}\nX5.Y5.Z5.B0C0\nX6.\nM30\n");
            let tp = run_gcode(&src, gcode(["Tcp"]));
            tp.segments.last().map(|s| s.line)
        };
        assert_eq!(run("G249"), Some(6));
        assert_eq!(run("G49"), Some(2));
    }

    #[test]
    fn feed_and_speed_wait_for_their_modes() {
        let s = |src: &str| {
            let g = serde_json::json!({ "unread_g_code": ["FeedMode", "SpeedMode", "CutterComp"] });
            let tp = run_gcode(&format!("{BEGIN}{src}\nM30\n"), g);
            let last = tp.segments.last().unwrap().clone();
            (last.feed, last.modal.speed, last.modal.cutter_comp)
        };
        let off = Some(CutterComp::Off);
        let move_to = "G1X5.Y5.Z5.B0C0F100.S900\nX6.";
        assert_eq!(s(move_to), (Some(100.0), Some(900.0), off));
        assert_eq!(s(&format!("G#500\n{move_to}")), (None, None, None));
        assert_eq!(
            s(&format!("G#500\nG94G97G40\n{move_to}")),
            (Some(100.0), Some(900.0), off)
        );
        // `S` given while its meaning was not known stays unknown.
        assert_eq!(s(&format!("G#500S900\n{move_to}\nG94G97G40\nX7.")).1, None);
    }

    #[test]
    fn an_m_code_not_read_loses_what_an_m_code_sets() {
        let src = format!("{BEGIN}T1M6\nS900M3\nM8\nM#500\nG0X5.Y5.Z5.B0C0\nX6.\n");
        let segs = run(&format!("{src}M30\n"));
        let last = &segs.last().unwrap().modal;
        assert_eq!((last.tool, last.spindle, last.coolant), (None, None, None));
        let segs = run(&format!("{src}M5\nM9\nX7.\nM30\n"));
        let last = &segs.last().unwrap().modal;
        assert_eq!(
            (last.spindle, last.coolant),
            (Some(Spindle::Stopped), Some(false))
        );
    }

    #[test]
    fn axis_words_without_a_mode_of_motion_are_reported() {
        let motion = not_known(&[ModeGroup::Motion]);
        let r = reasons("G21G90\nX5.Y5.Z5.\nM30\n");
        assert_eq!(r, [(1, motion.clone())]);
        let r = reasons(&format!("{BEGIN}G80\nX5.\nG0X6.\nM30\n"));
        assert_eq!(r[1..], [(4, motion), (5, unknown("X"))]);
    }

    #[test]
    fn a_full_circle_needs_no_axis_word() {
        // Centre (6, 0), radius 5: down to X1 and back, 10 pi long.
        let segs = run(&format!("{BEGIN}G1X11.F100.\nG2I-5.\nI-2.J0\nM30\n"));
        let circles: Vec<&Segment> = segs.iter().filter(|s| s.kind == Kind::Arc).collect();
        assert_eq!(circles.len(), 2);
        for (c, r) in circles.iter().zip([5.0, 2.0]) {
            let (first, last) = (c.poses[0].tip, c.poses[c.poses.len() - 1].tip);
            assert!(
                close(first, [11.0, 0.0, 10.0]) && close(last, first),
                "{first:?}"
            );
            let left = c.poses.iter().map(|p| p.tip[0]).fold(f64::MAX, f64::min);
            assert!((left - (11.0 - 2.0 * r)).abs() < 0.02, "{left}");
        }
    }

    #[test]
    fn a_cycle_level_not_read_is_not_the_one_before() {
        let g = serde_json::json!({ "drilling": { "expand": true } });
        let src = "G21G17G90G94G54\nG0X0Y0Z10.\nG81X5.Y5.Z-5.R2.F100.\nX6.R#500\nX7.Y5.\nM30\n";
        let tp = run_gcode(src, g);
        assert!(
            tp.segments.iter().all(|s| s.line < 3),
            "drawn with the old R"
        );
        let last = tp.skipped.last().unwrap();
        assert_eq!(last.line, 4);
        assert!(matches!(last.reason, SkipReason::CannedCycle { .. }));
    }

    #[test]
    fn a_feed_before_text_not_read_is_unknown() {
        let segs = run(&format!("{BEGIN}G1X2.F100.\nF#_X\nX3.\nX4.\nM30\n"));
        assert_eq!(segs.last().map(|s| (s.line, s.feed)), Some((6, None)));
    }

    #[test]
    fn a_contour_whose_end_is_not_read_has_none_of_its_blocks_drawn() {
        let mut s: Settings = serde_json::from_value(serde_json::json!({
            "dialect": { "builtin": "fanuc-turn" }, "machine": { "type": "Lathe" }
        }))
        .unwrap();
        s.initial.position = [Some(100.0), Some(0.0), Some(100.0), Some(0.0), Some(0.0)];
        let src = |q: &str, n: &str| {
            format!(
                "G21G97G99G54\nG0X50.Z5.\nG71U2.R1.\nG71P10{q}U0.4W0.1F0.3\n\
                 N10G0X20.\n{n}X45.\nG0X60.Z6.\nX61.\nM30\n"
            )
        };
        let after = |q: &str, n: &str| {
            let tp = run_with(&src(q, n), &s);
            tp.segments
                .iter()
                .filter(|g| g.line > 3)
                .map(|g| g.line)
                .collect::<Vec<_>>()
        };
        assert_eq!(after("Q20", "N20"), [7]);
        assert_eq!(after("Q#500", "N20"), [] as [usize; 0]);
        assert_eq!(after("Q20", "N#500"), [] as [usize; 0]);
    }
}
