//! The pipeline behind the `ncpath` command: G-code in, the tool path and
//! all the metadata a simulator needs out. A library so that the command,
//! the tests and the fuzz targets run the same code; it is not published,
//! and its interface may change at any time.
//!
//! Modules:
//!
//! | module       | what it does                                              |
//! |--------------|-----------------------------------------------------------|
//! | `settings`   | every parameter: machine, syntax, thresholds (from JSON)  |
//! | `gcode`      | program codes and letters as settings (Fanuc by default)  |
//! | `dialect`    | the nclex dialect built from the settings                 |
//! | `kinematics` | machine kinematics trait; table-table                     |
//! | `geom`       | vectors, matrices, frames                                 |
//! | `path`       | G-code -> blocks of poses, and skipped blocks with reasons |
//! | `macros`     | FANUC macro expressions, evaluated exactly or not at all  |
//! | `arc`        | G2/G3 arcs                                                |
//! | `rapid`      | G0 as a dogleg along machine axes                         |
//! | `analysis`   | limits, pole, jumps, dither, time, speeds                 |
//! | `json`       | document, NDJSON and JSON Schema                          |
//!
//! Reliability over completeness: a block that cannot be built exactly is not
//! built; it goes to `skipped` with a reason.

#![cfg_attr(test, allow(clippy::field_reassign_with_default))]

pub mod analysis;
mod arc;
pub mod diagnostics;
pub mod dialect;
pub mod gcode;
mod geom;
pub mod json;
pub mod kinematics;
pub(crate) mod macros;
pub mod path;
mod rapid;
pub mod settings;
mod states;
mod subprogram;
mod surface;
mod words;

use analysis::analyze;
use dialect::dialect;
use json::Parts;
use path::{Toolpath, toolpath, turning_word};
use settings::Settings;

/// An error in the settings, the program or the output.
pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// The tool path of `program`; a turning program on a milling machine is an
/// error, not a path built with milling kinematics.
pub fn build(program: &nclex::program::Program, settings: &Settings) -> Result<Toolpath, Error> {
    if settings.machine.lathe().is_none()
        && let Some((line, letter, block)) = turning_word(program, &settings.gcode)
    {
        return Err(format!(
            "line {} ({block:?}): {letter} is a lathe axis (gcode.turning_axes): this looks like \
             a turning program, and the machine is a mill; for a lathe, set machine.type to \
             \"Lathe\"",
            line + 1
        )
        .into());
    }
    Ok(toolpath(program, settings)?)
}

/// `text` without a UTF-8 byte order mark at its start. Editors such as
/// Notepad write one; it is not part of the program, the settings or the
/// dialect, and would otherwise be read as a stray character.
pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

/// Runs the whole pipeline on `source` and gives `f` the result to write:
/// settings checked, program parsed with their dialect (a byte order mark at
/// the start removed first, see [`strip_bom`]), path built and analysed,
/// diagnostics. `digits` rounds the output (`None`: full
/// precision).
pub fn with_parts<R>(
    source: &str,
    settings: &Settings,
    digits: Option<u32>,
    f: impl FnOnce(&Parts) -> R,
) -> Result<R, Error> {
    settings.validate()?;
    let program = nclex::program::Program::new(strip_bom(source), dialect(settings)?)?;
    let tp = build(&program, settings)?;
    let analysis = analyze(&tp, settings);
    let diagnostics =
        diagnostics::diagnostics(&program, &settings.diagnostics, settings.x_diameter());
    Ok(f(&Parts {
        program: &program,
        toolpath: &tp,
        analysis: &analysis,
        diagnostics: &diagnostics,
        settings,
        digits,
    }))
}

#[cfg(test)]
pub(crate) mod testutil {
    use crate::Error;
    use crate::dialect::dialect;
    use crate::geom::{V3, dist};
    use crate::json::Document;
    use crate::path::{Segment, Toolpath, toolpath};
    use crate::settings::Settings;
    use nclex::program::Program;

    pub fn close(a: V3, b: V3) -> bool {
        dist(a, b) < 1e-9
    }

    pub fn run(src: &str) -> Vec<Segment> {
        run_with(src, &Settings::default()).segments
    }

    pub fn run_with(src: &str, settings: &Settings) -> Toolpath {
        settings.validate().unwrap();
        let program = Program::new(src, dialect(settings).unwrap()).unwrap();
        toolpath(&program, settings).unwrap()
    }

    /// Everything at once, like the CLI without writing: for output tests.
    pub fn process(
        source: &str,
        settings: &Settings,
        digits: Option<u32>,
    ) -> Result<Document, Error> {
        crate::with_parts(source, settings, digits, |p| p.document())
    }
}
