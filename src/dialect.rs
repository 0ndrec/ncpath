//! The G-code dialect from the settings.

use crate::settings::{DialectSource, Settings};
use nclex::dialect::{Code, Dialect};
use nclex::modal::Plane;

/// The nclex dialect named by [`Settings::dialect`], plus the codes from
/// [`Settings::gcode`] it lacks (for example the 5-axis `G43.4` and `G68.2`
/// in the built-in `fanuc-mill`). Codes with a fractional part cannot have
/// modal effects in nclex, so TCP and tilted plane modes are tracked by
/// [`toolpath`](crate::path::toolpath).
///
/// A turning dialect is refused: one whose default plane is ZX (nclex: "ZX on
/// a lathe, XY on a mill") and which makes a letter of
/// [`GCode::turning_axes`](crate::gcode::GCode::turning_axes) an axis.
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
    fn turning_dialect_is_refused_unless_the_check_is_off() {
        let mut s = Settings::default();
        s.dialect = DialectSource::Builtin("fanuc-turn".into());
        let e = dialect(&s).unwrap_err().to_string();
        assert!(e.starts_with("dialect:") && e.contains("turning"), "{e}");
        // ISO has U V W as further axes of a mill: not a lathe.
        s.dialect = DialectSource::Builtin("generic-iso".into());
        dialect(&s).unwrap();
        s.dialect = DialectSource::Builtin("fanuc-turn".into());
        s.gcode.turning_axes.clear();
        dialect(&s).unwrap();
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
