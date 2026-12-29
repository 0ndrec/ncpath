//! What ncpath cannot read never changes the path without a word: a random
//! program with one value hidden, against the same program with the value
//! written.
//!
//! The hidden value is what the control would find there, so the path of the
//! whole program is the truth. Of the program with the value hidden:
//! - every block it draws is drawn as in the truth, and every mode it states
//!   is the true one, unless the output says the place is not known: a work
//!   offset that is `null`, or a preset that began a system of its own;
//! - every block it does not draw, and the truth does, is in `skipped`.
//!
//! A whole block is hidden too, behind a condition that is not known: then the
//! path must be right whether the control runs the block or not.

use ncpath::analysis::Issue;
use ncpath::json::{Document, SegmentOut};
use ncpath::settings::Settings;
use proptest::prelude::*;

/// Blocks of a mill program, words separated by spaces.
const MILL: &[&str] = &[
    "G0 X10. Y5. Z20.",
    "G0 X0 Y0",
    "X4. Y-3.",
    "X7.",
    "Y2. Z3.",
    "Z8.",
    "B10. C20.",
    "X3. B0 C0",
    "G1 X12. F300.",
    "G1 Z2. Y1.",
    "G2 X10. Y0 I5. J0",
    "G3 I-4.",
    "G3 X5. Z5. R20.",
    "I2. K3.",
    "G17",
    "G18",
    "G19",
    "G90",
    "G91",
    "G20",
    "G21",
    "G54",
    "G55",
    "G55 X5. Y5.",
    "G54.1 P2",
    "G52 X10. Y5.",
    "G52 X0 Y0",
    "G92 X1. Y2. Z3.",
    "G92.1 X0 Y0 Z0",
    "G43 H2 Z15.",
    "G43.4 H1",
    "G43.5 H1",
    "X5. Y5. Z5. I0 J1. K1.",
    "I1. J0 K2.",
    "G49",
    "G68.2 X1. Y2. Z3. I10. J20. K30.",
    "G68.4 X1. Y0 Z0 I0 J5. K0",
    "G53.1",
    "G69",
    "G68 X0 Y0 R30.",
    "G51 X0 Y0 Z0 P2.",
    "G50",
    "G51.1 X0",
    "G50.1 X0",
    "G66 P9 X1.",
    "G67",
    "G81 X5. Y5. Z-5. R2. F100.",
    "G83 X6. Y5. Z-9. R3. Q2. F100.",
    "R1.",
    "G98",
    "G99",
    "G80",
    "G4 X1.",
    "G10 L2 P2 X5. Y6. Z7.",
    "G10 L2 P1 X1. Y0 Z0",
    "G28 Z0",
    "G53 X0 Y0",
    "G31 Z-5. F50.",
    "F500.",
    "S1000 M3",
    "M5",
    "M8",
    "M9",
    "T3 M6",
    "T4",
    "G41 D1",
    "G40",
    "G94",
    "G95",
    "G96 S100",
    "G97 S900",
    "#1= 5.",
    "#5241= 40.",
    "X #1",
    "Z #1 F #1",
    "M98 P9",
    "M98 P9 L2",
];

/// Blocks of a lathe program.
const LATHE: &[&str] = &[
    "G0 X50. Z5.",
    "X40. Z2.",
    "Z-3.",
    "U-2. W-1.",
    "G1 X30. Z-10. F0.2",
    "G2 X40. Z-15. R5.",
    "G3 U4. W-2. I0 K-2.",
    "G90 X38. Z-20. F0.2",
    "X36.",
    "G92 X30. Z-10. F1.",
    "G32 Z-20. F1.5",
    "W-3.",
    "G71 U2. R1.",
    "G71 P10 Q20 U0.4 W0.1 F0.3",
    "N10 G0 X20.",
    "N20 X45.",
    "G50 X60. Z10.",
    "G50 S2000",
    "G98",
    "G99",
    "G96 S200 M3",
    "G97 S1000 M3",
    "G20",
    "G21",
    "T0101",
    "T0202",
    "G28 U0 W0",
    "M8",
    "M5",
    "#1= 5.",
    "X #1",
    "M98 P9",
];

/// Codes that give every mode again, after which blocks are drawn once more.
const AGAIN: &[&str] = &[
    "G80 G69 G50 G50.1 X0",
    "G13.1",
    "G67",
    "G49 G40 G17 G21 G90 G94 G97 G54",
    "G92.1 X0 Y0 Z0 B0 C0",
    "G0 X1. Y2. Z30. B0 C0",
    "G1 X9. F100.",
    "G2 I3.",
];
const AGAIN_LATHE: &[&str] = &[
    "G97 G99 G21 G54",
    "G69",
    "G50",
    "G50.1 X0",
    "G13.1",
    "G67",
    "G0 X10. Z20.",
    "G1 X9. F0.1",
    "G96 S100",
    "X30. Z8.",
    "Z7.",
];

/// How a value is hidden: a variable the program never writes, a name the
/// dialect does not give, or text after it that is no word.
#[derive(Debug, Clone, Copy)]
enum Hide {
    Variable,
    Name,
    Text,
    /// The whole block stands after `IF [...] THEN` with a condition not
    /// known, after `ELSE` or after an assignment. The control runs it or
    /// does not, so the path is checked against both.
    Statement,
}

/// What stands before a block hidden by `Hide::Statement`.
const BEFORE: &[&str] = &["IF [#500 EQ 0] THEN ", "ELSE ", "#501= 1 ", "IF #500 THEN "];

/// The program and the same with the value of one word hidden.
fn programs(blocks: &[&str], lathe: bool, at: usize, word: usize, hide: Hide) -> (String, String) {
    let body = if lathe {
        "O9\nX33.\nW-1.\nM99\n"
    } else {
        "O9\nX3.\nZ7.\nM99\n"
    };
    let join = |blocks: &[String]| {
        let start = if lathe {
            "O1\nG21 G97 G99 S500\nG0 X100. Z100.\n"
        } else {
            "O1\nG21 G17 G90 G94 G54\nG0 X1. Y1. Z30. B0 C0\n"
        };
        format!("{start}{}\nM30\n{body}", blocks.join("\n"))
    };
    let blocks: Vec<String> = blocks.iter().map(|b| (*b).to_string()).collect();
    let mut hidden = blocks.clone();
    let mut words: Vec<String> = blocks[at].split(' ').map(String::from).collect();
    // `X #1` is a word of two parts; `#1= 5.` hides the value.
    let k = word % words.len();
    words[k] = match (hide, words[k].as_str()) {
        (Hide::Statement, w) => w.into(),
        (_, w) if w.ends_with('=') => return (join(&blocks), join(&blocks)),
        (Hide::Text, w) => format!("{w} ?"),
        (Hide::Variable, w) if w.starts_with(|c: char| c.is_ascii_alphabetic()) => {
            format!("{}#500", &w[..1])
        }
        (Hide::Variable, _) => "#500".into(),
        (Hide::Name, w) if w.starts_with(|c: char| c.is_ascii_alphabetic()) => {
            format!("{}#_NAME", &w[..1])
        }
        (Hide::Name, _) => "#_NAME".into(),
    };
    hidden[at] = words.join(" ");
    if let Hide::Statement = hide {
        hidden[at] = format!("{}{}", BEFORE[word % BEFORE.len()], blocks[at]);
    }
    (join(&blocks), join(&hidden))
}

/// The program without block `at`, its line left empty.
fn without(truth: &str, at: usize) -> String {
    let mut lines: Vec<&str> = truth.lines().collect();
    // After the program number and two lines that begin.
    lines[at + 3] = "";
    lines.join("\n")
}

/// What differs between a block drawn and the true one; a value given as not
/// known (`null`) is right.
fn difference(hidden: &SegmentOut, truth: &SegmentOut, placed: bool) -> Option<String> {
    let same = |a: &[f64], b: &[f64]| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
    };
    let (h, t) = (&hidden.modal, &truth.modal);
    let checks = [
        ("kind", !placed || hidden.kind == truth.kind),
        ("mode", hidden.mode == truth.mode),
        ("tip", !placed || same(&hidden.tip, &truth.tip)),
        ("axis", !placed || same(&hidden.axis, &truth.axis)),
        ("rotary", !placed || same(&hidden.rotary, &truth.rotary)),
        ("feed", hidden.feed.is_none() || hidden.feed == truth.feed),
        ("units", h.units == t.units),
        ("wcs", !placed || h.wcs == t.wcs),
        ("tool", h.tool.is_none() || h.tool == t.tool),
        (
            "length offset",
            h.length_offset.is_none() || h.length_offset == t.length_offset,
        ),
        ("speed", h.speed.is_none() || h.speed == t.speed),
        (
            "speeds",
            hidden.speeds.is_none() || hidden.speeds == truth.speeds,
        ),
        (
            "feeds",
            hidden.feeds.is_none() || hidden.feeds == truth.feeds,
        ),
        (
            "surface speed",
            h.surface_speed.is_none_or(|h| {
                t.surface_speed.is_some_and(|t| {
                    (h.speed.is_none() || h.speed == t.speed)
                        && (h.limit.is_none() || h.limit == t.limit)
                })
            }),
        ),
        ("spindle", h.spindle.is_none() || h.spindle == t.spindle),
        ("coolant", h.coolant.is_none() || h.coolant == t.coolant),
        (
            "cutter comp",
            h.cutter_comp.is_none() || h.cutter_comp == t.cutter_comp,
        ),
    ];
    let wrong: Vec<&str> = checks.iter().filter(|c| !c.1).map(|c| c.0).collect();
    (!wrong.is_empty()).then(|| wrong.join(", "))
}

fn document(src: &str, settings: &Settings) -> Document {
    ncpath::with_parts(src, settings, None, |p| p.document()).unwrap()
}

fn check(truth: &str, hidden: &str, settings: &Settings) -> Result<(), TestCaseError> {
    let (t, h) = (document(truth, settings), document(hidden, settings));
    let of = |d: &Document, line: usize| -> Vec<SegmentOut> {
        d.segments
            .iter()
            .filter(|s| s.line == line)
            .cloned()
            .collect()
    };
    for line in 0..truth.lines().count() {
        let (drawn, real) = (of(&h, line), of(&t, line));
        let block = hidden.lines().nth(line).unwrap_or_default();
        let own_system = h
            .findings
            .iter()
            .any(|f| f.line <= line && matches!(f.issue, Issue::NewSystem { .. }));
        // A block after one in a system whose offset is not known starts
        // where that one ended, in its own system.
        let apart = own_system
            || h.segments
                .iter()
                .filter(|s| s.line <= line)
                .any(|s| s.modal.offset.is_some_and(|o| o.contains(&None)));
        let mut left = real.iter();
        for s in &drawn {
            if apart {
                // Only its modes can be compared.
                let found =
                    real.is_empty() || real.iter().any(|r| difference(s, r, false).is_none());
                prop_assert!(found, "line {line} {block:?}: other modes\n{hidden}");
                continue;
            }
            let mut why = None;
            let found = left.any(|r| match difference(s, r, true) {
                None => true,
                some => {
                    why = some;
                    false
                }
            });
            prop_assert!(
                found,
                "line {line} {block:?} is drawn otherwise: {why:?}\n{hidden}"
            );
        }
        // A block of a called body is reported by its call.
        let reported = h
            .skipped
            .iter()
            .any(|k| k.line == line || real.iter().any(|r| r.calls.contains(&k.line)));
        // Without its work offset the move may end where the tool is in the
        // other system: nothing to draw.
        let by_offset = real.iter().all(|s| s.modal.offset.is_some());
        prop_assert!(
            drawn.len() >= real.len() || reported || by_offset || own_system,
            "line {line} {block:?} is lost without a report\n{hidden}"
        );
    }
    Ok(())
}

fn hide() -> impl Strategy<Value = Hide> {
    prop::sample::select(vec![
        Hide::Variable,
        Hide::Name,
        Hide::Text,
        Hide::Statement,
    ])
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn a_hidden_value_changes_no_block_of_a_mill_without_a_word(
        blocks in prop::collection::vec(prop::sample::select(MILL), 1..12),
        at in any::<prop::sample::Index>(),
        word in 0usize..8,
        hide in hide(),
    ) {
        let mut all = blocks.clone();
        all.extend(AGAIN);
        let at = at.index(blocks.len());
        let (truth, hidden) = programs(&all, false, at, word, hide);
        let settings: Settings = serde_json::from_value(serde_json::json!({
            "gcode": {"drilling": {"expand": true, "peck_clearance": 0.5}},
            "initial": {
                "position": [0, 0, 50, 0, 0],
                "work_offsets": {"G54": [0, 0, 0, 0, 0], "G55": [100, 50, 0, 0, 0]}
            }
        }))
        .unwrap();
        check(&truth, &hidden, &settings)?;
        if let Hide::Statement = hide {
            check(&without(&truth, at), &hidden, &settings)?;
        }
    }

    #[test]
    fn a_hidden_value_changes_no_block_of_a_lathe_without_a_word(
        blocks in prop::collection::vec(prop::sample::select(LATHE), 1..12),
        at in any::<prop::sample::Index>(),
        word in 0usize..8,
        hide in hide(),
    ) {
        let mut all = blocks.clone();
        all.extend(AGAIN_LATHE);
        let at = at.index(blocks.len());
        let (truth, hidden) = programs(&all, true, at, word, hide);
        let settings: Settings = serde_json::from_value(serde_json::json!({
            "dialect": {"builtin": "fanuc-turn"},
            "machine": {"type": "Lathe"},
            "initial": {"position": [200, 0, 200, 0, 0]}
        }))
        .unwrap();
        check(&truth, &hidden, &settings)?;
        if let Hide::Statement = hide {
            check(&without(&truth, at), &hidden, &settings)?;
        }
    }
}
