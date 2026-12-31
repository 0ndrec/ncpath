//! Program syntax as settings: which codes mean what and which letters carry
//! which words. Defaults are Fanuc for a milling machine.

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

/// A G or M code: `"G43.4"`, `"M98"`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Code {
    /// `G` or `M`.
    pub letter: char,
    pub number: f64,
}

impl Code {
    /// The same code: same letter, numbers equal to 1e-6.
    pub fn same(self, other: Code) -> bool {
        self.letter == other.letter && (self.number - other.number).abs() < 1e-6
    }

    pub const fn g(number: f64) -> Self {
        Self {
            letter: 'G',
            number,
        }
    }

    pub const fn m(number: f64) -> Self {
        Self {
            letter: 'M',
            number,
        }
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = format!("{:.3}", self.number);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        write!(f, "{}{s}", self.letter)
    }
}

impl FromStr for Code {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("code {s:?}: expected G or M and a number, for example \"G43.4\"");
        let mut chars = s.chars();
        let letter = chars
            .next()
            .map(|c| c.to_ascii_uppercase())
            .ok_or_else(bad)?;
        if letter != 'G' && letter != 'M' {
            return Err(bad());
        }
        let rest = chars.as_str();
        if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Err(bad());
        }
        let number: f64 = rest.parse().map_err(|_| bad())?;
        Ok(Self { letter, number })
    }
}

impl Serialize for Code {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Code {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for Code {
    fn schema_name() -> Cow<'static, str> {
        "Code".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": "^[GMgm][0-9]+(\\.[0-9]+)?$",
            "description": "A G or M code, for example \"G43.4\"."
        })
    }
}

fn codes(list: &[Code]) -> Vec<Code> {
    list.to_vec()
}

/// What a G code can change for the blocks after it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub enum ModeGroup {
    /// The kind of motion: `G0`, `G1`, `G2`, a cycle, `G80`.
    Motion,
    /// The plane of arcs: `G17`, `G18`, `G19`.
    Plane,
    /// Absolute or incremental words: `G90`, `G91`.
    Distance,
    /// `G20`, `G21`.
    Units,
    /// The work coordinate system: `work_offsets.codes` and `extended`.
    WorkSystem,
    /// The work coordinate shifts of the axes the block names: `shifts`.
    Shifts,
    /// TCP on or off: `tcp`.
    Tcp,
    /// Coordinate transforms and the tilted plane: `transforms`,
    /// `tilted_plane`.
    Transforms,
    /// Where a drilling cycle returns: `G98`, `G99`.
    CycleReturn,
    /// Feed per minute or per revolution: `G94`, `G95`. While it is not
    /// known, blocks are built with the feed `null`.
    FeedMode,
    /// What `S` is: `G97`, `G96`. While it is not known, blocks are built
    /// with the speed `null`.
    SpeedMode,
    /// `G40`, `G41`, `G42`. While it is not known, blocks are built with
    /// `cutter_comp` `null`.
    CutterComp,
}

impl ModeGroup {
    pub const ALL: [Self; 12] = [
        Self::Motion,
        Self::Plane,
        Self::Distance,
        Self::Units,
        Self::WorkSystem,
        Self::Shifts,
        Self::Tcp,
        Self::Transforms,
        Self::CycleReturn,
        Self::FeedMode,
        Self::SpeedMode,
        Self::CutterComp,
    ];
}

/// Program codes and word letters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GCode {
    /// Linear axis letters [X, Y, Z].
    pub linear_axes: [char; 3],
    /// Arc centre letters for axes X Y Z.
    pub arc_centre: [char; 3],
    /// Arc radius letter.
    pub arc_radius: char,
    /// Words that change an arc on some controls: the number of its turns, or
    /// a radius that grows. An arc with one is not built.
    pub arc_other_words: Vec<char>,
    pub tcp: TcpCodes,
    pub tilted_plane: TiltedPlaneCodes,
    pub work_offsets: WorkOffsetCodes,
    /// Program end: no lines are read after it. Where the program ended and
    /// how many lines follow is in `summary.program_end`.
    pub program_end: Vec<Code>,
    /// Subprogram or macro call. A call of `subprograms.call` or
    /// `subprograms.local_call` is expanded when it can be; any other, and one
    /// that cannot be expanded, is skipped and positions after it are unknown.
    pub subprogram_call: Vec<Code>,
    /// How subprogram calls are expanded.
    pub subprograms: SubprogramCodes,
    /// Dwell: axis words in the block are time, not motion.
    pub dwell: Vec<Code>,
    /// Offset and parameter data setting.
    pub data_setting: Vec<Code>,
    /// Macro variables and expressions (FANUC Custom Macro B, see
    /// docs/macros.md): followed when `true`, not read when `false`;
    /// `null` follows them under the built-in dialects `fanuc-mill`,
    /// `fanuc-turn` and `haas-mill`.
    pub macros: Option<bool>,
    /// The control's own macro variables, as ranges `[first, last]`, with
    /// `null` for the last of a range that has no end. A write
    /// to one sets something on the control (a tool offset, a parameter, an
    /// alarm), so it is reported as `SystemVariable`, unless ncpath follows
    /// it (`work_offsets.variables`). The others only hold values.
    pub system_variables: Vec<(u32, Option<u32>)>,
    /// What a `G` word whose value ncpath does not know (`G#1`) may have
    /// changed. Each of these is unknown after it, until the program gives
    /// it by a code of its own, and a block that needs one is skipped as
    /// `ModeNotKnown`. All of them by default; leave out only what the `G`
    /// words of your programs are known not to change.
    pub unread_g_code: Vec<ModeGroup>,
    /// Moves in machine coordinates and through a reference point.
    pub machine_coordinates: Vec<Code>,
    /// Probing move.
    pub probe: Vec<Code>,
    /// Shifts of the work coordinates the builder follows exactly.
    pub shifts: ShiftCodes,
    /// Coordinate transforms the builder does not track: while any of them is
    /// active, motion blocks are skipped.
    pub transforms: Vec<TransformRule>,
    /// Axis letters only a lathe has (Fanuc: `U` and `W`, the incremental X
    /// and Z). On a milling machine a dialect that makes one of them an axis
    /// is refused, and so is a program with one of them in a block that is
    /// not a call, a dwell or data setting. Empty: no check. Not used on a
    /// lathe.
    pub turning_axes: Vec<char>,
    /// Codes of a lathe, read only when the machine is a `Lathe`.
    pub turning: TurningCodes,
    /// Drilling cycles of a mill (`G81` ...), expanded into moves when
    /// `expand` is on. Not used on a lathe.
    pub drilling: DrillingCodes,
}

/// What a drilling cycle does between the R level and the hole bottom, and
/// how it comes back. From FANUC's descriptions of the 0i-F canned cycles;
/// Haas's pages describe the same moves for these codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum DrillKind {
    /// `G81`: feed to the bottom, rapid out.
    Drill,
    /// `G82`: feed to the bottom, dwell, rapid out.
    DrillDwell,
    /// `G83`: pecks of `Q`, each followed by a rapid out to the R level and a
    /// rapid back in to `peck_clearance` above the depth reached; rapid out
    /// from the bottom.
    Peck,
    /// `G73`: pecks of `Q`, each followed by a rapid back of `peck_retract`;
    /// rapid out from the bottom.
    HighSpeedPeck,
    /// `G85`: feed to the bottom, feed back to the R level.
    Bore,
    /// `G89`: feed to the bottom, dwell, feed back to the R level.
    BoreDwell,
    /// `G86`: feed to the bottom, spindle stop, rapid out.
    BoreSpindleStop,
}

impl DrillKind {
    /// Whether the cycle pecks, and so needs the peck depth word.
    pub fn pecks(self) -> bool {
        matches!(self, DrillKind::Peck | DrillKind::HighSpeedPeck)
    }

    /// Whether it comes back from the bottom to the R level at the feed.
    pub fn feeds_out(self) -> bool {
        matches!(self, DrillKind::Bore | DrillKind::BoreDwell)
    }
}

/// The return level after a hole when the program has selected none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ReturnLevel {
    /// The level the cycle started at (`G98`).
    Initial,
    /// The R level (`G99`).
    R,
}

/// Drilling cycles of a mill, in the positioning plane `G17` (the hole along
/// Z). Each hole: a rapid to X Y at the current level, a rapid to the R
/// level, the cycle's moves to the hole bottom `Z`, and a return to the
/// initial level (`G98`) or the R level (`G99`). In `G91`, `R` is the
/// distance from the initial level and `Z` the distance from the R level, and
/// X Y move by their value for each repetition. A cycle that cannot be
/// followed exactly is skipped as `CannedCycle`, with `why`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DrillingCodes {
    /// Build the cycles. Off by default: until they are checked against a
    /// control, they are skipped as before.
    pub expand: bool,
    /// Each cycle code with what it does. A code the dialect does not know
    /// as a canned cycle is an error; a cycle not listed (`G84` tapping,
    /// `G76` fine boring) stays skipped.
    pub cycles: std::collections::BTreeMap<String, DrillKind>,
    /// Return to the initial level after each hole.
    pub return_initial: Vec<Code>,
    /// Return to the R level after each hole.
    pub return_r: Vec<Code>,
    /// The return level before the program selects one (FANUC: `G98` after
    /// a reset).
    pub default_return: ReturnLevel,
    /// The word with the R level.
    pub r_word: char,
    /// The word with the depth of each peck (`G83`, `G73`), greater than 0.
    pub peck_word: char,
    /// The word with the dwell at the bottom. Allowed in every cycle: a dwell
    /// does not change the path, and its time is not counted (as `G4`).
    pub dwell_word: char,
    /// The word with the number of repetitions (FANUC `K`, Haas `L`); 1 when
    /// not given.
    pub repeat_word: char,
    /// How far above the depth reached a `Peck` cycle comes back in at
    /// rapid before the next peck (FANUC parameter 5115). `null`: unknown,
    /// and such cycles are skipped.
    pub peck_clearance: Option<f64>,
    /// How far a `HighSpeedPeck` cycle backs out after each peck (FANUC
    /// parameter 5114). `null`: unknown, and such cycles are skipped.
    pub peck_retract: Option<f64>,
    /// Other words a cycle block may have, which do not change its path:
    /// codes, block number, feed, speed, tool, offsets. A word not listed
    /// here, among the axes or the cycle's own words keeps the cycle
    /// skipped (`UnknownWord`).
    pub other_words: Vec<char>,
}

impl Default for DrillingCodes {
    fn default() -> Self {
        let cycles = [
            ("G73", DrillKind::HighSpeedPeck),
            ("G81", DrillKind::Drill),
            ("G82", DrillKind::DrillDwell),
            ("G83", DrillKind::Peck),
            ("G85", DrillKind::Bore),
            ("G86", DrillKind::BoreSpindleStop),
            ("G89", DrillKind::BoreDwell),
        ];
        Self {
            expand: false,
            cycles: cycles.iter().map(|(c, k)| (c.to_string(), *k)).collect(),
            return_initial: codes(&[Code::g(98.0)]),
            return_r: codes(&[Code::g(99.0)]),
            default_return: ReturnLevel::Initial,
            r_word: 'R',
            peck_word: 'Q',
            dwell_word: 'P',
            repeat_word: 'K',
            peck_clearance: None,
            peck_retract: None,
            other_words: vec!['G', 'M', 'N', 'O', 'F', 'S', 'T', 'H', 'D'],
        }
    }
}

impl DrillingCodes {
    /// What the cycle selected by `G<number>` does, if it is listed.
    pub fn kind(&self, number: u16) -> Option<DrillKind> {
        self.cycles.iter().find_map(|(code, kind)| {
            let c: Code = code.parse().ok()?;
            c.same(Code::g(f64::from(number))).then_some(*kind)
        })
    }

    /// The listed cycle codes, parsed; `Err` names one that is not a G code.
    pub fn cycle_codes(&self) -> Result<Vec<Code>, String> {
        self.cycles
            .keys()
            .map(|k| match k.parse::<Code>() {
                Ok(c) if c.letter == 'G' => Ok(c),
                _ => Err(format!(
                    "drilling.cycles: {k:?} - must be a G code, for example \"G81\""
                )),
            })
            .collect()
    }
}

/// Codes of a lathe in FANUC's G code system A. They are read only when the
/// machine is a `Lathe`, and there they come before every other list: `G92`
/// is a threading cycle on a lathe, not a preset, and `G50` a preset, not
/// the end of scaling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TurningCodes {
    /// Turning cycles, not expanded: the block is skipped as `CannedCycle`,
    /// and so are the blocks after it while the cycle stays modal (`G90`,
    /// `G92`, `G94`). The tool's position after a cycle is unknown. The
    /// words of these blocks are cycle parameters (`U` in `G71 U1.5 R0.5`
    /// is a depth of cut), never moves.
    pub cycles: Vec<Code>,
    /// Cycles that cut a contour given by sequence numbers (`G71 P100
    /// Q200`): the contour blocks, from the cycle to the block numbered by
    /// `contour_end` (`N200`), are the cycle's data and are skipped with it,
    /// as the control runs on after the last of them. Cycles too, whether or
    /// not also in `cycles`.
    pub contour_cycles: Vec<Code>,
    /// The word with the sequence number of the contour's last block.
    pub contour_end: char,
    /// Threading (`G32`), modal: each block is skipped as `Threading`; the
    /// tool ends where it says.
    pub threading: Vec<Code>,
    /// Preset (`G50 X100. Z50.`), as `shifts.preset`: the tool, where it is,
    /// gets the position given. `G50 S2000`, a speed limit, shifts nothing.
    pub preset: Vec<Code>,
    /// Constant surface speed (`G96`).
    pub surface_speed: SurfaceSpeedRule,
}

/// How a lathe's control reads the surface speed `S` of `G96`. The codes that
/// turn it on and off, and the one that gives the limit (`G50 S3000`), are
/// those of the dialect with the effects `speed-surface`, `speed-rpm` and
/// `speed-limit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SurfaceSpeedRule {
    /// Path units per minute in one unit of `S` in a millimetre program:
    /// 1000 for metres per minute.
    pub mm: f64,
    /// The same in an inch program: 12 for feet per minute.
    pub inch: f64,
    /// The word that says which axis gives the diameter (`G96 S200 P1`);
    /// `null`: there is none, and it is X.
    pub axis_word: Option<char>,
    /// The values of `axis_word` that mean X. With another value the
    /// revolutions are unknown.
    pub axis_values: Vec<f64>,
}

impl Default for SurfaceSpeedRule {
    fn default() -> Self {
        Self {
            mm: 1000.0,
            inch: 12.0,
            axis_word: Some('P'),
            axis_values: vec![0.0, 1.0],
        }
    }
}

impl Default for TurningCodes {
    fn default() -> Self {
        let g = Code::g;
        Self {
            cycles: [70.0, 71.0, 72.0, 73.0, 74.0, 75.0, 76.0, 90.0, 92.0, 94.0]
                .map(g)
                .to_vec(),
            contour_cycles: codes(&[g(71.0), g(72.0), g(73.0)]),
            contour_end: 'Q',
            threading: codes(&[g(32.0), g(34.0)]),
            preset: codes(&[g(50.0)]),
            surface_speed: SurfaceSpeedRule::default(),
        }
    }
}

impl TurningCodes {
    /// Every code, to register in a lathe's dialect.
    pub fn all_codes(&self) -> Vec<Code> {
        [
            &self.cycles,
            &self.contour_cycles,
            &self.threading,
            &self.preset,
        ]
        .into_iter()
        .flatten()
        .copied()
        .collect()
    }
}

/// Shifts of the work coordinates. They move every work system (`G54`...)
/// alike and stay when another is selected; no axis moves when one is set.
/// From FANUC's descriptions of the 0i-F (B-64602EN, 5.18.3 and 5.19) and
/// Haas's pages for `G52` and `G92`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ShiftCodes {
    /// Local shift (`G52 X10.`): each axis named gets the value as its shift,
    /// in `G91` too; the others keep theirs. `G52 X0` cancels it on X.
    pub local: Vec<Code>,
    /// Preset (`G92 X10.`): the tool, where it is, gets the position given,
    /// and the local shift of each axis named is cancelled; the others keep
    /// theirs. A block without axis words (`G92 S3000`, a speed limit) shifts
    /// nothing.
    pub preset: Vec<Code>,
    /// Preset of the work system (`G92.1 X0`): the axes named lose every
    /// shift, local and preset; the others are not touched.
    pub preset_cancel: Vec<Code>,
}

impl Default for ShiftCodes {
    fn default() -> Self {
        Self {
            local: codes(&[Code::g(52.0)]),
            preset: codes(&[Code::g(92.0)]),
            preset_cancel: codes(&[Code::g(92.1)]),
        }
    }
}

/// Subprogram calls that are expanded: the body of the called program is
/// read in place of the call, with the modal state of the call, as many
/// times as the repeat word says. From Haas's pages for `M97`, `M98` and
/// `M99`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SubprogramCodes {
    /// Call of a program by its number (`M98 P100`: the program `O100` in the
    /// same file). Each must also be in `subprogram_call`.
    pub call: Vec<Code>,
    /// Call of a block by its number in the same program (Haas `M97 P100`:
    /// from the block `N100`). Each must also be in `subprogram_call`.
    pub local_call: Vec<Code>,
    /// Return from a subprogram (`M99`). In the main program it is read as a
    /// program end if it is in `program_end`.
    #[serde(rename = "return")]
    pub return_: Vec<Code>,
    /// The word with the program or block number.
    pub number_word: char,
    /// The word with the repeat count (`L4`: four times); `null`: none.
    pub repeat_word: Option<char>,
    /// How a program number of more than four digits is read in a `call`.
    pub packed_repeat: PackedRepeat,
    /// Largest number of calls inside one another. A deeper call is not
    /// expanded (`TooDeep`). A limit of ncpath, not of a control.
    pub max_depth: usize,
    /// Largest number of lines read from called bodies, each repetition
    /// counted. A call that would go over it, with the calls inside it, is not
    /// expanded at all (`TooManyLines`). A limit of ncpath: a few levels of
    /// `L99` make billions of lines.
    pub max_lines: usize,
}

/// How `M98 P30100` is read. On a Fanuc-type control the digits before the
/// last four may be a repeat count (three times `O0100`); on a Haas the
/// number is the program (`O30100`). Which one a control does is not in the
/// program.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PackedRepeat {
    /// Read the number whole, but do not expand the call (`Ambiguous`) when
    /// its last four digits name a program in the file too.
    #[default]
    Refuse,
    /// The last four digits are the program, the digits before them the
    /// repeat count; with a repeat word as well the call is not expanded.
    Split,
    /// The number is the program.
    Whole,
}

impl Default for SubprogramCodes {
    fn default() -> Self {
        Self {
            call: codes(&[Code::m(98.0)]),
            local_call: codes(&[Code::m(97.0)]),
            return_: codes(&[Code::m(99.0)]),
            number_word: 'P',
            repeat_word: Some('L'),
            packed_repeat: PackedRepeat::Refuse,
            max_depth: 10,
            max_lines: 1_000_000,
        }
    }
}

/// Tool centre point control (TCP).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TcpCodes {
    /// TCP with the axis given by the rotary axis angles.
    pub angles: Vec<Code>,
    /// TCP with the axis given by a vector.
    pub vector: Vec<Code>,
    /// TCP cancel.
    pub cancel: Vec<Code>,
    /// Tool axis vector letters.
    pub vector_words: [char; 3],
}

/// Tilted working plane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TiltedPlaneCodes {
    /// Sets the plane in part coordinates.
    pub set: Vec<Code>,
    /// Sets the plane inside the current one.
    pub incremental: Vec<Code>,
    pub cancel: Vec<Code>,
    /// Turns the axes to the plane.
    pub tool_axis_control: Vec<Code>,
    /// Plane origin letters.
    pub origin_words: [char; 3],
    /// Euler angle letters.
    pub angle_words: [char; 3],
    /// Axes the angles rotate about, in order (Fanuc: Z X Z).
    pub euler_order: [char; 3],
    /// Definition method letter. A block where it is not 0 is not built: only
    /// Euler angles are supported.
    pub method_word: char,
}

/// Work coordinate systems.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct WorkOffsetCodes {
    pub codes: Vec<Code>,
    /// Additional systems numbered by the `number_word` word.
    pub extended: Vec<Code>,
    pub number_word: char,
    /// The axes of the control in its own order: the order of the work
    /// offset variables (with FANUC's, `#5221` is the first axis of `G54`,
    /// `#5222` the second, …) and of the axis words of `data`. Empty: X, Y,
    /// Z, then the machine's tilt and rotary axes.
    pub axes: Vec<char>,
    /// The macro variables that hold the work offsets, for a program that
    /// reads or writes them. `null`: none; offsets come from the settings
    /// alone.
    pub variables: Option<OffsetVariables>,
    /// The data setting that writes a work offset (`G10 L2 P2 X…`), or
    /// `null` to skip every data setting as `OffsetData`.
    pub data: Option<OffsetData>,
}

/// Where the work offsets are among the macro variables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OffsetVariables {
    /// Variables per system: axis `i` (from 0) of a system whose first
    /// variable is `v` is `v + i`.
    pub stride: u32,
    /// The first variable of the external offset, which adds to every
    /// system; `null` if there is none.
    pub external: Option<u32>,
    /// The first variable of the first of `codes`; the system after it
    /// begins `stride` later, and so on.
    pub first: u32,
    /// The first variables of the systems of the first `extended` code, by
    /// their number (`G54.1 P1` …).
    pub extended: Vec<NumberedVariables>,
    /// Older numbers of the same variables, or `null`.
    pub older: Option<OlderVariables>,
}

/// The systems `numbers[0]`..=`numbers[1]` of an extended code: system `n`
/// begins at `first + stride * (n - numbers[0])`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NumberedVariables {
    pub numbers: [u32; 2],
    pub first: u32,
}

/// Older variable numbers (FANUC `#2500`-`#2806`): axis `i` of system `s`
/// (0 the external offset, 1 the first of `codes`, …) is `first +
/// axis_stride * i + s`, for the first `axes` axes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OlderVariables {
    pub first: u32,
    pub axis_stride: u32,
    pub axes: u32,
}

/// A data setting that writes work offsets: `code`, with `type_word` equal
/// to `systems` for the external offset (`system_word` 0) and the systems
/// of `codes` (1, 2, …), or to `extended` for the numbered systems of the
/// first `extended` code. Axis words are the offset, set under `G90` and
/// added under `G91`. Read only under macros (`gcode.macros`), whose
/// variables hold the offsets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OffsetData {
    pub code: Code,
    pub type_word: char,
    pub system_word: char,
    pub systems: f64,
    pub extended: Option<f64>,
}

/// Numbers above any variable of a program, for systems that have none.
const PRIVATE: u32 = 3_000_000_000;

impl WorkOffsetCodes {
    /// Variables per system.
    pub(crate) fn stride(&self) -> u32 {
        self.variables.as_ref().map_or(20, |v| v.stride)
    }

    /// The first variable of the external offset.
    pub(crate) fn external(&self) -> Option<u32> {
        self.variables.as_ref()?.external
    }

    /// The first variable of system `s` of `codes` (from 0).
    fn system(&self, s: u32) -> u32 {
        match &self.variables {
            Some(v) => v.first + v.stride * s,
            None => PRIVATE + 20 * s,
        }
    }

    /// The first variable of system `n` of extended code `j` (from 0).
    fn numbered(&self, j: u32, n: u32) -> u32 {
        let v = self.variables.as_ref().filter(|_| j == 0);
        let range = v.and_then(|v| {
            v.extended
                .iter()
                .find(|r| (r.numbers[0]..=r.numbers[1]).contains(&n))
                .map(|r| r.first + v.stride * (n - r.numbers[0]))
        });
        range.unwrap_or(PRIVATE + 1_000_000 * (j + 1) + 20 * n)
    }

    /// The variable of the first axis of the work system `wcs`, a name as in
    /// `modal.wcs` (`G55`, `G54.1 P3`); systems without variables in
    /// `variables` are kept under numbers no program writes. `None` for a
    /// name that is not a system of these codes.
    pub(crate) fn variables(&self, wcs: &str) -> Option<u32> {
        for (i, code) in self.codes.iter().enumerate() {
            if code.to_string() == wcs {
                return Some(self.system(u32::try_from(i).ok()?));
            }
        }
        for (j, code) in self.extended.iter().enumerate() {
            let prefix = format!("{code} {}", self.number_word);
            let Some(n) = wcs
                .strip_prefix(&prefix)
                .and_then(|p| p.parse::<f64>().ok())
            else {
                continue;
            };
            if !(1.0..=100_000.0).contains(&n) || n.fract() != 0.0 {
                return None;
            }
            return Some(self.numbered(u32::try_from(j).ok()?, n as u32));
        }
        None
    }

    /// The first variable of the system a data setting names: `type` and
    /// `system` the values of its type and system words.
    pub(crate) fn data_system(&self, kind: f64, system: f64) -> Option<u32> {
        let data = self.data.as_ref()?;
        if system.fract() != 0.0 || !(0.0..=100_000.0).contains(&system) {
            return None;
        }
        let n = system as u32;
        if kind == data.systems {
            let count = u32::try_from(self.codes.len()).ok()?;
            match n {
                0 => self.external(),
                1.. if n <= count => Some(self.system(n - 1)),
                _ => None,
            }
        } else if Some(kind) == data.extended && !self.extended.is_empty() && n >= 1 {
            Some(self.numbered(0, n))
        } else {
            None
        }
    }

    /// The axis, from 0 in the control's order, whose offset variable `n`
    /// holds, in any system or the external offset; `None` for another
    /// variable. `n` is not an older number.
    pub(crate) fn axis_of(&self, n: u32) -> Option<u32> {
        let v = self.variables.as_ref()?;
        // Of `systems` systems from the variable `first` on.
        let within = |first: u32, systems: u64| {
            let i = n.checked_sub(first)?;
            (u64::from(i) < systems * u64::from(v.stride)).then(|| i % v.stride)
        };
        v.external
            .and_then(|e| within(e, 1))
            .or_else(|| within(v.first, self.codes.len() as u64))
            .or_else(|| {
                v.extended
                    .iter()
                    .filter(|_| !self.extended.is_empty())
                    .find_map(|r| within(r.first, u64::from(r.numbers[1] - r.numbers[0]) + 1))
            })
    }

    /// The older numbers of the offset variables and the numbers they stand
    /// for.
    pub(crate) fn aliases(&self) -> Vec<(u32, u32)> {
        let Some(v) = &self.variables else {
            return Vec::new();
        };
        let Some(o) = &v.older else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for axis in 0..o.axes {
            for s in 0..=self.codes.len() as u32 {
                let new = match s {
                    0 => v.external,
                    _ => Some(self.system(s - 1)),
                };
                if let Some(new) = new {
                    out.push((o.first + o.axis_stride * axis + s, new + axis));
                }
            }
        }
        out
    }
}

/// What is lost when a transform is set or cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum LostAxes {
    /// X Y Z.
    Linear,
    /// All axes, rotary ones too.
    All,
}

/// What to call blocks skipped under a transform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub enum ReportAs {
    #[default]
    Transform,
    Subprogram,
}

/// A coordinate transform: which codes set and cancel it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TransformRule {
    pub set: Vec<Code>,
    #[serde(default)]
    pub cancel: Vec<Code>,
    /// The axis words beside a `cancel` code belong to it (`G50.1 X0`: the
    /// axes whose mirror it cancels). `false`: they are a move in the same
    /// block (`G69 G0 Z50.`).
    #[serde(default)]
    pub cancel_takes_axes: bool,
    pub lost: LostAxes,
    /// Only a block with axis words sets it.
    #[serde(default)]
    pub needs_axes: bool,
    /// A block with no non-zero linear axis words cancels the transform.
    #[serde(default)]
    pub zero_cancels: bool,
    #[serde(default)]
    pub report_as: ReportAs,
}

impl Default for GCode {
    fn default() -> Self {
        let g = Code::g;
        let m = Code::m;
        let rule = |set: &[Code], cancel: &[Code], lost| TransformRule {
            set: codes(set),
            cancel: codes(cancel),
            lost,
            cancel_takes_axes: false,
            needs_axes: false,
            zero_cancels: false,
            report_as: ReportAs::Transform,
        };
        Self {
            linear_axes: ['X', 'Y', 'Z'],
            arc_centre: ['I', 'J', 'K'],
            arc_radius: 'R',
            arc_other_words: vec!['L', 'P', 'Q'],
            tcp: TcpCodes::default(),
            tilted_plane: TiltedPlaneCodes::default(),
            work_offsets: WorkOffsetCodes::default(),
            program_end: codes(&[m(30.0), m(2.0), m(99.0)]),
            subprogram_call: codes(&[m(97.0), m(98.0), m(198.0), g(65.0)]),
            subprograms: SubprogramCodes::default(),
            shifts: ShiftCodes::default(),
            dwell: codes(&[g(4.0)]),
            data_setting: codes(&[g(10.0), g(11.0)]),
            macros: None,
            // FANUC: #1000 and up.
            system_variables: vec![(1000, None)],
            unread_g_code: ModeGroup::ALL.to_vec(),
            machine_coordinates: codes(&[g(27.0), g(28.0), g(29.0), g(30.0), g(53.0)]),
            probe: codes(&[g(31.0)]),
            transforms: vec![
                rule(&[g(68.0)], &[g(69.0)], LostAxes::Linear),
                rule(&[g(51.0)], &[g(50.0)], LostAxes::Linear),
                TransformRule {
                    cancel_takes_axes: true,
                    ..rule(&[g(51.1)], &[g(50.1)], LostAxes::Linear)
                },
                rule(&[g(12.1)], &[g(13.1)], LostAxes::Linear),
                TransformRule {
                    report_as: ReportAs::Subprogram,
                    ..rule(&[g(66.0), g(66.1)], &[g(67.0)], LostAxes::All)
                },
            ],
            turning_axes: vec!['U', 'W'],
            turning: TurningCodes::default(),
            drilling: DrillingCodes::default(),
        }
    }
}

impl Default for TcpCodes {
    fn default() -> Self {
        Self {
            angles: codes(&[Code::g(43.4)]),
            vector: codes(&[Code::g(43.5)]),
            cancel: codes(&[Code::g(49.0), Code::g(43.0), Code::g(44.0)]),
            vector_words: ['I', 'J', 'K'],
        }
    }
}

impl Default for TiltedPlaneCodes {
    fn default() -> Self {
        Self {
            set: codes(&[Code::g(68.2)]),
            incremental: codes(&[Code::g(68.4)]),
            cancel: codes(&[Code::g(69.0)]),
            tool_axis_control: codes(&[Code::g(53.1)]),
            origin_words: ['X', 'Y', 'Z'],
            angle_words: ['I', 'J', 'K'],
            euler_order: ['Z', 'X', 'Z'],
            method_word: 'P',
        }
    }
}

impl Default for WorkOffsetCodes {
    fn default() -> Self {
        Self {
            codes: [54.0, 55.0, 56.0, 57.0, 58.0, 59.0].map(Code::g).to_vec(),
            extended: codes(&[Code::g(54.1)]),
            number_word: 'P',
            axes: Vec::new(),
            variables: Some(OffsetVariables {
                stride: 20,
                external: Some(5201),
                first: 5221,
                extended: vec![
                    NumberedVariables {
                        numbers: [1, 48],
                        first: 7001,
                    },
                    NumberedVariables {
                        numbers: [49, 300],
                        first: 14961,
                    },
                ],
                older: Some(OlderVariables {
                    first: 2500,
                    axis_stride: 100,
                    axes: 4,
                }),
            }),
            data: Some(OffsetData {
                code: Code::g(10.0),
                type_word: 'L',
                system_word: 'P',
                systems: 2.0,
                extended: Some(20.0),
            }),
        }
    }
}

/// Addresses that cannot be axes or parameters: they mean something of their
/// own in every program.
const RESERVED: [char; 8] = ['G', 'M', 'N', 'O', 'F', 'S', 'T', 'H'];

impl GCode {
    /// The codes of TCP and the tilted plane, which a lathe does not have.
    pub fn five_axis_codes(&self) -> Vec<Code> {
        let (t, p) = (&self.tcp, &self.tilted_plane);
        [
            &t.angles,
            &t.vector,
            &t.cancel,
            &p.set,
            &p.incremental,
            &p.cancel,
            &p.tool_axis_control,
        ]
        .into_iter()
        .flatten()
        .copied()
        .collect()
    }

    /// Every G code in the settings, to register in the dialect.
    pub fn all_codes(&self) -> Vec<Code> {
        let mut v: Vec<Code> = [
            &self.tcp.angles,
            &self.tcp.vector,
            &self.tcp.cancel,
            &self.tilted_plane.set,
            &self.tilted_plane.incremental,
            &self.tilted_plane.cancel,
            &self.tilted_plane.tool_axis_control,
            &self.work_offsets.codes,
            &self.work_offsets.extended,
            &self.program_end,
            &self.subprogram_call,
            &self.subprograms.return_,
            &self.dwell,
            &self.data_setting,
            &self.machine_coordinates,
            &self.probe,
            &self.shifts.local,
            &self.shifts.preset,
            &self.shifts.preset_cancel,
            &self.drilling.return_initial,
            &self.drilling.return_r,
        ]
        .into_iter()
        .flatten()
        .copied()
        .collect();
        for r in &self.transforms {
            v.extend(r.set.iter().chain(&r.cancel).copied());
        }
        v
    }

    /// Checks letters and codes; `rotary` are the machine's rotary axis letters.
    pub fn validate(&self, rotary: &[char]) -> Result<(), String> {
        let letter = |name: &str, c: char| {
            if c.is_ascii_uppercase() && !RESERVED.contains(&c) {
                Ok(())
            } else {
                Err(format!(
                    "{name}: '{c}' - must be an uppercase Latin letter other than {RESERVED:?}"
                ))
            }
        };
        let axes: Vec<char> = self.linear_axes.iter().chain(rotary).copied().collect();
        for (i, &a) in axes.iter().enumerate() {
            letter("axis", a)?;
            if axes[..i].contains(&a) {
                return Err(format!(
                    "axis letter '{a}' appears twice (linear and rotary axes)"
                ));
            }
        }
        let words: [(&str, &[char]); 6] = [
            ("arc_centre", &self.arc_centre),
            ("arc_radius", std::slice::from_ref(&self.arc_radius)),
            ("arc_other_words", &self.arc_other_words),
            ("tcp.vector_words", &self.tcp.vector_words),
            ("tilted_plane.angle_words", &self.tilted_plane.angle_words),
            (
                "tilted_plane.method_word",
                std::slice::from_ref(&self.tilted_plane.method_word),
            ),
        ];
        for (name, list) in words {
            for &c in list {
                letter(name, c)?;
                if axes.contains(&c) {
                    return Err(format!("{name}: '{c}' is an axis letter"));
                }
            }
        }
        for &c in &self.tilted_plane.origin_words {
            letter("tilted_plane.origin_words", c)?;
        }
        letter("work_offsets.number_word", self.work_offsets.number_word)?;
        for (i, &c) in self.work_offsets.axes.iter().enumerate() {
            letter("work_offsets.axes", c)?;
            if self.work_offsets.axes[..i].contains(&c) {
                return Err(format!("work_offsets.axes: '{c}' appears twice"));
            }
        }
        if let Some(v) = &self.work_offsets.variables {
            if v.stride == 0 {
                return Err("work_offsets.variables.stride: at least 1".into());
            }
            for r in &v.extended {
                if r.numbers[0] == 0 || r.numbers[0] > r.numbers[1] {
                    return Err(format!(
                        "work_offsets.variables.extended: numbers {:?} must be from 1 and in order",
                        r.numbers
                    ));
                }
            }
            if let Some(o) = &v.older
                && (o.axis_stride as usize) <= self.work_offsets.codes.len()
            {
                return Err(
                    "work_offsets.variables.older.axis_stride: must be more than the systems"
                        .into(),
                );
            }
        }
        for r in &self.system_variables {
            if r.1.is_some_and(|last| last < r.0) {
                return Err(format!("system_variables: {r:?} must be in order"));
            }
        }
        if let Some(d) = &self.work_offsets.data {
            letter("work_offsets.data.type_word", d.type_word)?;
            letter("work_offsets.data.system_word", d.system_word)?;
        }
        let surface = &self.turning.surface_speed;
        for (name, v) in [("mm", surface.mm), ("inch", surface.inch)] {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!(
                    "turning.surface_speed.{name}: expected a finite number greater than zero, \
                     got {v}"
                ));
            }
        }
        if let Some(c) = surface.axis_word {
            letter("turning.surface_speed.axis_word", c)?;
        }
        let sp = &self.subprograms;
        for (name, c) in [
            ("subprograms.number_word", Some(sp.number_word)),
            ("subprograms.repeat_word", sp.repeat_word),
        ] {
            if let Some(c) = c {
                letter(name, c)?;
                if axes.contains(&c) {
                    return Err(format!("{name}: '{c}' is an axis letter"));
                }
            }
        }
        if sp.repeat_word == Some(sp.number_word) {
            return Err("subprograms.repeat_word: the same letter as number_word".into());
        }
        for c in sp.call.iter().chain(&sp.local_call) {
            if !self.subprogram_call.iter().any(|s| s.same(*c)) {
                return Err(format!(
                    "subprograms: {c} is a call to expand but not in subprogram_call, \
                     so it would not be skipped where it cannot be expanded"
                ));
            }
        }
        let sh = &self.shifts;
        for c in sh.local.iter().chain(&sh.preset).chain(&sh.preset_cancel) {
            if self
                .transforms
                .iter()
                .flat_map(|r| r.set.iter().chain(&r.cancel))
                .any(|t| t.same(*c))
            {
                return Err(format!(
                    "shifts: {c} is also in transforms; a code is either followed or skipped"
                ));
            }
        }
        if sp.max_depth == 0 || sp.max_lines == 0 {
            return Err("subprograms.max_depth and max_lines: at least 1".into());
        }
        for &c in &self.turning_axes {
            letter("turning_axes", c)?;
            if axes.contains(&c) {
                return Err(format!(
                    "turning_axes: '{c}' is an axis of the machine in these settings"
                ));
            }
        }
        letter("turning.contour_end", self.turning.contour_end)?;
        for code in self.turning.all_codes() {
            if !(code.number.is_finite() && code.number >= 0.0) {
                return Err(format!("code {code}: the number must not be negative"));
            }
        }
        for &c in &self.tilted_plane.euler_order {
            if !['X', 'Y', 'Z'].contains(&c) {
                return Err(format!(
                    "tilted_plane.euler_order: '{c}' - must be X, Y or Z"
                ));
            }
        }
        for code in self.all_codes() {
            if !(code.number.is_finite() && code.number >= 0.0) {
                return Err(format!("code {code}: the number must not be negative"));
            }
        }
        for (i, r) in self.transforms.iter().enumerate() {
            if r.set.is_empty() {
                return Err(format!("transforms[{i}].set: needs at least one code"));
            }
        }
        let dr = &self.drilling;
        for code in dr.cycle_codes()? {
            if !(code.number.is_finite() && code.number >= 0.0 && code.number.fract() == 0.0) {
                return Err(format!(
                    "drilling.cycles: {code} - must be a whole, non-negative number"
                ));
            }
        }
        let words = [
            ("drilling.r_word", dr.r_word),
            ("drilling.peck_word", dr.peck_word),
            ("drilling.dwell_word", dr.dwell_word),
            ("drilling.repeat_word", dr.repeat_word),
        ];
        for (i, &(name, c)) in words.iter().enumerate() {
            letter(name, c)?;
            if axes.contains(&c) {
                return Err(format!("{name}: '{c}' is an axis letter"));
            }
            if let Some((other, _)) = words[..i].iter().find(|w| w.1 == c) {
                return Err(format!("{name}: the same letter as {other}"));
            }
        }
        for (name, v) in [
            ("drilling.peck_clearance", dr.peck_clearance),
            ("drilling.peck_retract", dr.peck_retract),
        ] {
            if let Some(v) = v
                && !(v.is_finite() && v > 0.0)
            {
                return Err(format!(
                    "{name}: expected a finite number greater than zero, got {v}"
                ));
            }
        }
        if let Some(c) = dr
            .return_initial
            .iter()
            .find(|c| dr.return_r.iter().any(|r| r.same(**c)))
        {
            return Err(format!(
                "drilling: {c} is in both return_initial and return_r"
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_parse_and_print() {
        assert_eq!("G43.4".parse::<Code>().unwrap(), Code::g(43.4));
        assert_eq!("m98".parse::<Code>().unwrap(), Code::m(98.0));
        assert_eq!(Code::g(65.0).to_string(), "G65");
        assert_eq!(Code::g(51.1).to_string(), "G51.1");
        for bad in ["", "X1", "G", "G-1", "G1e3", "G4 "] {
            assert!(bad.parse::<Code>().is_err(), "{bad}");
        }
    }

    #[test]
    fn defaults_validate_and_round_trip() {
        let g = GCode::default();
        g.validate(&['B', 'C']).unwrap();
        let text = serde_json::to_string(&g).unwrap();
        assert_eq!(serde_json::from_str::<GCode>(&text).unwrap(), g);
    }

    #[test]
    fn letter_conflicts_are_errors() {
        let g = GCode::default();
        assert!(g.validate(&['B', 'X']).is_err());
        assert!(g.validate(&['I', 'C']).is_err());
        assert!(g.validate(&['B', 'F']).is_err());
        let mut g2 = GCode::default();
        g2.tilted_plane.euler_order = ['Z', 'Q', 'Z'];
        assert!(g2.validate(&['B', 'C']).is_err());
        let mut g3 = GCode::default();
        g3.turning_axes = vec!['U', 'C'];
        assert!(
            g3.validate(&['B', 'C'])
                .unwrap_err()
                .starts_with("turning_axes")
        );
        g3.turning_axes = vec!['u'];
        assert!(
            g3.validate(&['B', 'C'])
                .unwrap_err()
                .starts_with("turning_axes")
        );
    }
}
