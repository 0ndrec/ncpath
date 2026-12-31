//! The G-code dialect from the settings.

use crate::gcode::{self, GCode};
use crate::settings::{DialectSource, Settings};
use nclex::dialect::{Code, Dialect};
use nclex::modal::{Effect, Motion, Plane};

/// The nclex dialect named by [`Settings::dialect`], plus the codes from
/// [`Settings::gcode`] it lacks (for example the 5-axis `G43.4` and `G68.2`
/// in the built-in `fanuc-mill`). Codes with a fractional part cannot have
/// modal effects in nclex, so TCP and tilted plane modes are tracked by
/// [`toolpath`](crate::path::toolpath).
///
/// Refused, so that no move is lost or misread:
/// - on a milling machine, a dialect with incremental addresses (`U` for `X`,
///   as on a Fanuc lathe), and a turning dialect: default plane ZX (nclex:
///   "ZX on a lathe, XY on a mill") with a letter of [`GCode::turning_axes`]
///   as an axis;
/// - on a lathe, a dialect that is not a turning one (default plane other
///   than ZX): its feed modes and cycles would be misread;
/// - a code whose axis words the dialect says are not a move (a dwell, offset
///   data, a call, a position setting) but that the `gcode` settings do not
///   handle, see [`unhandled_axis_word_codes`].
pub fn dialect(settings: &Settings) -> Result<Dialect, crate::Error> {
    let mut d = match &settings.dialect {
        DialectSource::Builtin(name) => {
            Dialect::built_in(name).ok_or_else(|| format!("no built-in dialect {name:?}"))?
        }
        DialectSource::File(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("dialect {}: {e}", path.display()))?;
            serde_json::from_str(crate::strip_bom(&text))
                .map_err(|e| format!("dialect {}: {e}", path.display()))?
        }
    };
    let lathe = settings.machine.lathe().is_some();
    if lathe {
        if d.default_plane() != Plane::ZX {
            return Err(format!(
                "dialect: {:?} is not a turning dialect (default plane ZX), and the machine is \
                 a Lathe: its feed modes and cycles would be misread. Use one such as \
                 \"fanuc-turn\"",
                d.name()
            )
            .into());
        }
        if let Some(problem) = unhandled_axis_word_codes(&d, &settings.gcode, true).first() {
            return Err(format!("dialect: {problem}").into());
        }
        // T0303 is tool 3 with offset 3, not tool 303: the offset digits
        // are the machine's, the dialect's, or FANUC's default of 2.
        let digits = match settings.machine.lathe().and_then(|l| l.tool_offset_digits) {
            Some(0) => None,
            Some(n) => Some(n),
            None => Some(d.tool_offset_digits().unwrap_or(2)),
        };
        d = d.with_tool_offset_digits(digits)?;
        // Not the five-axis codes: one in a lathe program stays unknown to
        // nclex's lint.
        let g = &settings.gcode;
        let five_axis = g.five_axis_codes();
        let codes = g.all_codes().into_iter().chain(g.turning.all_codes());
        for code in codes.filter(|c| !five_axis.iter().any(|f| f.same(*c))) {
            d = register(d, code)?;
        }
        return settle_axis_words(d, g, true);
    }
    let turning: Vec<char> = settings
        .gcode
        .turning_axes
        .iter()
        .copied()
        .filter(|&c| d.is_axis(c))
        .collect();
    let incremental: Vec<String> = d
        .incremental_addresses()
        .map(|(axis, address)| format!("{address} for {axis}"))
        .collect();
    if !incremental.is_empty() {
        let lathe = if d.default_plane() == Plane::ZX {
            " It is a turning dialect: for a lathe, set machine.type to \"Lathe\"."
        } else {
            ""
        };
        return Err(format!(
            "dialect: {:?} has incremental addresses ({}), which ncpath does not read: \
             their moves would be lost.{lathe}",
            d.name(),
            incremental.join(", ")
        )
        .into());
    }
    if let Some(problem) = unhandled_axis_word_codes(&d, &settings.gcode, false).first() {
        return Err(format!("dialect: {problem}").into());
    }
    if d.default_plane() == Plane::ZX && !turning.is_empty() {
        return Err(format!(
            "dialect: {:?} is a turning dialect (default plane ZX, axes {turning:?}); \
             the machine is a mill (gcode.turning_axes); for a lathe, set machine.type to \
             \"Lathe\"",
            d.name()
        )
        .into());
    }
    let dr = &settings.gcode.drilling;
    if dr.expand {
        for code in dr.cycle_codes()? {
            let n = code.number as u16;
            let cycle = Effect::Motion(Motion::Cycle(n));
            if !d.effects('G', n).contains(cycle) {
                return Err(format!(
                    "drilling.cycles: {code} is not a canned cycle in dialect {:?}; remove it \
                     or use a dialect that has it",
                    d.name()
                )
                .into());
            }
        }
    }
    for code in settings.gcode.all_codes() {
        d = register(d, code)?;
    }
    settle_axis_words(d, &settings.gcode, false)
}

/// Tells the dialect what the settings say of the axis words of a `G` code
/// that it knows without an effect: that they are no move. Otherwise nclex
/// takes them as one, and its lint measures the arcs after them from there.
fn settle_axis_words(mut d: Dialect, g: &GCode, lathe: bool) -> Result<Dialect, crate::Error> {
    let mut lists: Vec<(Effect, &[gcode::Code])> = vec![
        (Effect::Call, &g.subprogram_call),
        (Effect::NoMove, &g.dwell),
        (Effect::NoMove, &g.data_setting),
        (Effect::ReferenceReturn, &g.machine_coordinates),
        (Effect::ReferenceReturn, &g.probe),
    ];
    if !lathe {
        // A lathe has presets of its own (`gcode.turning`) and no tilted plane.
        lists.extend([
            (Effect::NoMove, &g.shifts.local[..]),
            (Effect::NoMove, &g.shifts.preset_cancel),
            (Effect::SetPosition, &g.shifts.preset),
            (Effect::NoMove, &g.tilted_plane.set),
            (Effect::NoMove, &g.tilted_plane.incremental),
        ]);
    }
    for rule in &g.transforms {
        let set = match rule.report_as {
            gcode::ReportAs::Transform => Effect::NoMove,
            gcode::ReportAs::Subprogram => Effect::Call,
        };
        lists.push((set, &rule.set));
        if rule.cancel_takes_axes {
            lists.push((Effect::NoMove, &rule.cancel));
        }
    }
    for (effect, codes) in lists {
        for code in codes.iter().filter(|c| c.letter == 'G') {
            let number = format!("{code}")[1..].parse()?;
            let Some(entry) = d.code('G', number).filter(|e| e.effects().is_empty()) else {
                continue;
            };
            let entry = entry.clone().with_effect(effect)?;
            d = d.with_code('G', number, entry)?;
        }
    }
    Ok(d)
}

/// `d` with `code`, added without effects if it lacks it.
fn register(d: Dialect, code: gcode::Code) -> Result<Dialect, crate::Error> {
    let number = format!("{}", code)[1..].parse()?;
    if d.code(code.letter, number).is_some() {
        return Ok(d);
    }
    let text = format!("{code}: from ncpath settings");
    Ok(d.with_code(code.letter, number, Code::new().with_description(text)?)?)
}

/// The codes that the dialect says are a `call` (a macro call or a cycle
/// whose words are arguments and that may move any axis) and that no setting
/// names. They are calls that cannot be expanded, as those of
/// `gcode.subprogram_call`; a code there, a transform (the modal macro `G66`)
/// and, on a lathe (`lathe`), a turning cycle are handled as such.
pub fn dialect_calls(d: &Dialect, g: &GCode, lathe: bool) -> Vec<gcode::Code> {
    let t = &g.turning;
    let cycles = t.cycles.iter().chain(&t.contour_cycles);
    let named: Vec<gcode::Code> = g
        .subprogram_call
        .iter()
        .chain(
            g.transforms
                .iter()
                .flat_map(|r| r.set.iter().chain(&r.cancel)),
        )
        .chain(cycles.filter(|_| lathe))
        .copied()
        .collect();
    d.codes()
        .filter(|(_, _, code)| code.effects().contains(Effect::Call))
        .map(|(letter, number, _)| gcode::Code {
            letter: letter.to_ascii_uppercase(),
            number: number.to_f64(),
        })
        .filter(|c| !named.iter().any(|n| n.same(*c)))
        .collect()
}

/// The codes whose axis words the dialect says are not a move, with the
/// `gcode` settings that do not handle them. ncpath tracks positions from the
/// axis words itself, so it must skip such a block as the dialect reads it:
/// - `no-move` (a dwell time, offset data, a local coordinate system):
///   `dwell`, `data_setting`, or a transform in `transforms`;
/// - `set-position` (the words become the current position): a transform.
///
/// On a lathe (`lathe`) the codes of `gcode.turning` handle them too: cycles
/// a no-move, presets a set-position. A `call` needs no setting, see
/// [`dialect_calls`].
pub fn unhandled_axis_word_codes(d: &Dialect, g: &GCode, lathe: bool) -> Vec<String> {
    let t = &g.turning;
    let cycles: Vec<gcode::Code> = if lathe {
        t.cycles.iter().chain(&t.contour_cycles).copied().collect()
    } else {
        Vec::new()
    };
    let presets: &[gcode::Code] = if lathe { &t.preset } else { &[] };
    let transforms: Vec<gcode::Code> = g
        .transforms
        .iter()
        .flat_map(|r| r.set.iter().chain(&r.cancel).copied())
        .chain(g.shifts.local.iter().copied())
        .chain(g.shifts.preset.iter().copied())
        .chain(g.shifts.preset_cancel.iter().copied())
        .collect();
    let listed = |list: &[gcode::Code], c: gcode::Code| list.iter().any(|&l| l.same(c));
    let mut out = Vec::new();
    for (letter, number, code) in d.codes() {
        let c = gcode::Code {
            letter: letter.to_ascii_uppercase(),
            number: number.to_f64(),
        };
        let effects = code.effects();
        let (effect, handled, settings) = if effects.contains(Effect::NoMove) {
            let ok = listed(&g.dwell, c)
                || listed(&g.data_setting, c)
                || listed(&transforms, c)
                || listed(&cycles, c);
            (
                "no-move",
                ok,
                "gcode.dwell, gcode.data_setting, gcode.shifts or gcode.transforms",
            )
        } else if effects.contains(Effect::SetPosition) {
            (
                "set-position",
                listed(&transforms, c) || listed(presets, c),
                "gcode.shifts or gcode.transforms",
            )
        } else {
            continue;
        };
        if !handled {
            let turning = if lathe { " or gcode.turning" } else { "" };
            out.push(format!(
                "{c} is {effect} in {:?} (its axis words are not a move), but not in \
                 {settings}{turning}",
                d.name()
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gcode::Code as GCode;

    #[test]
    fn default_dialect_knows_five_axis_codes() {
        let d = dialect(&Settings::default()).unwrap();
        for c in ["43.4", "43.5", "68.2", "68.4", "53.1"] {
            assert!(d.code('G', c.parse().unwrap()).is_some(), "G{c}");
        }
    }

    #[test]
    fn configured_codes_are_registered_and_base_is_selectable() {
        let mut s = Settings::default();
        s.dialect = DialectSource::Builtin("generic-iso".into());
        s.gcode.probe = vec![GCode::g(31.5)];
        let d = dialect(&s).unwrap();
        assert!(d.code('G', "31.5".parse().unwrap()).is_some());
    }

    #[test]
    fn turning_dialect_is_refused_even_with_the_check_off() {
        let mut s = Settings::default();
        s.dialect = DialectSource::Builtin("fanuc-turn".into());
        let e = dialect(&s).unwrap_err().to_string();
        assert!(
            e.contains("incremental addresses (U for X") && e.contains("turning"),
            "{e}"
        );
        // Its U and W move X and Z: without the check they would still be lost.
        s.gcode.turning_axes.clear();
        assert!(dialect(&s).is_err());
        // ISO has U V W as further axes of a mill: not a lathe.
        s.dialect = DialectSource::Builtin("generic-iso".into());
        dialect(&s).unwrap();
    }

    #[test]
    fn a_lathe_needs_a_turning_dialect_and_takes_its_codes() {
        let mut s = Settings::default();
        s.machine = crate::kinematics::Machine::Lathe(Default::default());
        let e = dialect(&s).unwrap_err().to_string();
        assert!(e.contains("not a turning dialect"), "{e}");
        s.dialect = DialectSource::Builtin("fanuc-turn".into());
        let d = dialect(&s).unwrap();
        // G34 and G12.1 are not in fanuc-turn; the lathe's codes are
        // registered, the five-axis ones are not.
        assert!(d.code('G', "34".parse().unwrap()).is_some());
        assert!(d.code('G', "12.1".parse().unwrap()).is_some());
        assert!(d.code('G', "43.4".parse().unwrap()).is_none());
        assert!(d.code('G', "68.2".parse().unwrap()).is_none());
        // Without the turning cycles, their calls are not handled.
        s.gcode.turning.cycles.clear();
        s.gcode.turning.contour_cycles.clear();
        let e = dialect(&s).unwrap_err().to_string();
        assert!(
            e.starts_with("dialect: G70 is no-move") && e.ends_with("or gcode.turning"),
            "{e}"
        );
        // A mill with a turning dialect is told what to set.
        let mut s = Settings::default();
        s.dialect = DialectSource::Builtin("fanuc-turn".into());
        let e = dialect(&s).unwrap_err().to_string();
        assert!(e.contains("machine.type"), "{e}");
    }

    #[test]
    fn every_built_in_mill_dialect_is_accepted() {
        for name in Dialect::BUILT_IN.iter().filter(|&&n| n != "fanuc-turn") {
            let mut s = Settings::default();
            s.dialect = DialectSource::Builtin((*name).into());
            dialect(&s).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    #[test]
    fn codes_whose_axis_words_are_not_a_move_must_be_handled() {
        let d = Dialect::fanuc_mill();
        assert_eq!(
            unhandled_axis_word_codes(&d, &Settings::default().gcode, false),
            Vec::<String>::new()
        );
        let mut g = Settings::default().gcode;
        g.subprogram_call.retain(|c| !c.same(GCode::g(65.0)));
        g.dwell.clear();
        g.transforms.clear();
        g.shifts = crate::gcode::ShiftCodes {
            local: Vec::new(),
            preset: Vec::new(),
            preset_cancel: Vec::new(),
        };
        let problems = unhandled_axis_word_codes(&d, &g, false);
        // A call needs no setting: it is one that cannot be expanded.
        assert_eq!(
            dialect_calls(&d, &g, false),
            [GCode::g(65.0), GCode::g(66.0)]
        );
        assert_eq!(dialect_calls(&d, &Settings::default().gcode, false), []);
        for (code, effect) in [("G4", "no-move"), ("G92", "set-position")] {
            let p = format!("{code} is {effect} in");
            assert!(
                problems.iter().any(|e| e.starts_with(&p)),
                "{p}: {problems:?}"
            );
        }
        let mut s = Settings::default();
        s.gcode = g;
        let e = dialect(&s).unwrap_err().to_string();
        assert!(e.starts_with("dialect: G"), "{e}");
    }

    #[test]
    fn the_dialect_learns_from_the_settings_which_axis_words_are_no_move() {
        use nclex::program::Program;
        // A centre, a plane, a mirror's axes and arguments: the arc after
        // each begins at X5 Y0 all the same, and nclex must not measure it
        // from X0 Y0.
        let errors = |s: &Settings, line: &str| {
            let src = format!("G21G90G17G94G54G0X5.Y0Z5.\n{line}\nG3X0Y5.I-5.J0F100\nM30\n");
            let d = dialect(s).unwrap();
            let program = Program::new(&src, d).unwrap();
            crate::diagnostics::diagnostics(&program, &s.diagnostics, s.x_diameter())
                .iter()
                .filter(|x| x.code == "arc-radius-mismatch")
                .count()
        };
        for base in ["fanuc-mill", "haas-mill"] {
            let mut s = Settings::default();
            s.dialect = DialectSource::Builtin(base.into());
            for line in [
                "G68X0Y0R0",
                "G51X0Y0P1",
                "G51.1X0Y0",
                "G50.1X0Y0",
                "G92.1X0Y0",
                "G68.2X0Y0Z0I0J0K0",
                "G66P9000X0Y0",
                "G31X0Y0",
            ] {
                assert_eq!(errors(&s, line), 0, "{base}: {line}");
            }
            // These cancel, and the words beside them are a move.
            for line in ["G69X0Y0", "G50X0Y0"] {
                assert_eq!(errors(&s, line), 1, "{base}: {line}");
            }
        }
        // Another control's code, only by the settings.
        let mut s = Settings::default();
        assert_eq!(
            errors(&s, "G7X0Y0"),
            0,
            "unknown to the dialect: not a move"
        );
        s.gcode.data_setting.push(GCode::g(7.0));
        assert_eq!(errors(&s, "G7X0Y0"), 0);
        let d = dialect(&s).unwrap();
        assert!(d.effects('G', 7).contains(Effect::NoMove));
    }

    #[test]
    fn a_call_of_the_dialect_is_a_call_not_expanded() {
        use crate::path::SkipReason;
        // A machine's own cycle: its words are arguments, `U` too, and it may
        // move any axis.
        let dir = std::env::temp_dir().join(format!("ncpath-call-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("d.json");
        let rev = Dialect::built_in_revision("fanuc-mill").unwrap();
        let text = format!(
            r#"{{"format":2,"name":"shop","base":"fanuc-mill","base_revision":{rev},
               "add":{{"G":{{"801":{{"effects":["call"]}}}}}}}}"#
        );
        std::fs::write(&path, text).unwrap();
        let mut s = Settings::default();
        s.dialect = DialectSource::File(path);
        let src = "G90G0X0Y0Z0\nG1X5.F100\nG801X0Y0U3.\nG1X6.\nG1X7.Y0Z0\nG1X8.\nM30\n";
        let tp = crate::testutil::run_with(src, &s);
        std::fs::remove_dir_all(dir).ok();
        let skipped: Vec<_> = tp.skipped.iter().map(|s| (s.line, &s.reason)).collect();
        assert!(
            matches!(skipped[1], (2, SkipReason::Subprogram { code, .. }) if code == "G801"),
            "{skipped:?}"
        );
        assert!(matches!(
            skipped[2],
            (3, SkipReason::UnknownPosition { axes }) if *axes == ['X', 'Y', 'Z']
        ));
        let lines: Vec<usize> = tp.segments.iter().map(|s| s.line).collect();
        assert_eq!(lines, [1, 5]);
    }

    #[test]
    fn incremental_addresses_are_refused_on_a_mill_too() {
        let dir = std::env::temp_dir().join(format!("ncpath-incr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("d.json");
        let rev = Dialect::built_in_revision("fanuc-mill").unwrap();
        let text = format!(
            r#"{{"format":2,"name":"shop","base":"fanuc-mill","base_revision":{rev},
               "axes":["X","Y","Z","A","B","C"],"incremental_addresses":{{"X":"U"}}}}"#
        );
        std::fs::write(&path, text).unwrap();
        let mut s = Settings::default();
        s.dialect = DialectSource::File(path);
        let e = dialect(&s).unwrap_err().to_string();
        assert!(
            e.contains("incremental addresses (U for X)") && !e.contains("turning"),
            "{e}"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn dialect_file_is_read_as_json() {
        let dir = std::env::temp_dir().join(format!("ncpath-dialect-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("d.json");
        let rev = Dialect::built_in_revision("haas-mill").unwrap();
        let text =
            format!(r#"{{"format":2,"name":"shop","base":"haas-mill","base_revision":{rev}}}"#);
        std::fs::write(&path, text).unwrap();
        let mut s = Settings::default();
        s.dialect = DialectSource::File(path);
        let d = dialect(&s).unwrap();
        assert_eq!(d.name(), "shop");
        assert!(d.code('G', "68.2".parse().unwrap()).is_some());
        s.dialect = DialectSource::File(dir.join("missing.json"));
        assert!(dialect(&s).is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
