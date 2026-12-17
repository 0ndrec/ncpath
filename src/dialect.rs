//! The G-code dialect from the settings.

use crate::gcode::{self, GCode};
use crate::settings::{DialectSource, Settings};
use nclex::dialect::{Code, Dialect};
use nclex::modal::{Effect, Plane};

/// The nclex dialect named by [`Settings::dialect`], plus the codes from
/// [`Settings::gcode`] it lacks (for example the 5-axis `G43.4` and `G68.2`
/// in the built-in `fanuc-mill`). Codes with a fractional part cannot have
/// modal effects in nclex, so TCP and tilted plane modes are tracked by
/// [`toolpath`](crate::path::toolpath).
///
/// Refused, so that no move is lost or misread:
/// - a dialect with incremental addresses (`U` for `X`, as on a Fanuc lathe):
///   ncpath reads positions only from axis words;
/// - a turning dialect: default plane ZX (nclex: "ZX on a lathe, XY on a
///   mill") with a letter of [`GCode::turning_axes`] as an axis;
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
            serde_json::from_str(&text).map_err(|e| format!("dialect {}: {e}", path.display()))?
        }
    };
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
            " It is a turning dialect; ncpath models milling machines only."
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
    if let Some(problem) = unhandled_axis_word_codes(&d, &settings.gcode).first() {
        return Err(format!("dialect: {problem}").into());
    }
    if d.default_plane() == Plane::ZX && !turning.is_empty() {
        return Err(format!(
            "dialect: {:?} is a turning dialect (default plane ZX, axes {turning:?}); \
             ncpath models milling machines only (gcode.turning_axes)",
            d.name()
        )
        .into());
    }
    for code in settings.gcode.all_codes() {
        let number = format!("{}", code)[1..].parse()?;
        if d.code(code.letter, number).is_none() {
            let text = format!("{code}: from ncpath settings");
            d = d.with_code(code.letter, number, Code::new().with_description(text)?)?;
        }
    }
    Ok(d)
}

/// The codes whose axis words the dialect says are not a move, with the
/// `gcode` settings that do not handle them. ncpath tracks positions from the
/// axis words itself, so it must skip such a block as the dialect reads it:
/// - `call` (a macro call, whose words are arguments): `subprogram_call`;
/// - `no-move` (a dwell time, offset data, a local coordinate system):
///   `dwell`, `data_setting`, or a transform in `transforms`;
/// - `set-position` (the words become the current position): a transform.
pub fn unhandled_axis_word_codes(d: &Dialect, g: &GCode) -> Vec<String> {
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
        let (effect, handled, settings) = if effects.contains(Effect::Call) {
            (
                "call",
                listed(&g.subprogram_call, c),
                "gcode.subprogram_call",
            )
        } else if effects.contains(Effect::NoMove) {
            let ok = listed(&g.dwell, c) || listed(&g.data_setting, c) || listed(&transforms, c);
            (
                "no-move",
                ok,
                "gcode.dwell, gcode.data_setting, gcode.shifts or gcode.transforms",
            )
        } else if effects.contains(Effect::SetPosition) {
            (
                "set-position",
                listed(&transforms, c),
                "gcode.shifts or gcode.transforms",
            )
        } else {
            continue;
        };
        if !handled {
            out.push(format!(
                "{c} is {effect} in {:?} (its axis words are not a move), but not in {settings}",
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
            unhandled_axis_word_codes(&d, &Settings::default().gcode),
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
        let problems = unhandled_axis_word_codes(&d, &g);
        for (code, effect) in [("G65", "call"), ("G4", "no-move"), ("G92", "set-position")] {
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
