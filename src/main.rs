//! `ncpath` is a command-line pipeline tool: G-code in, JSON with the tool
//! path and all the metadata a simulator needs out.
//! Builds for Windows, Linux and WASI (`wasm32-wasip1`).
//!
//! Only JSON goes to stdout (or to the `-o` file); errors go to stderr. The
//! `-o` file is written to a temporary file next to it and renamed only after
//! a successful write, so a truncated file under the target name never exists.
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
//! | `arc`        | G2/G3 arcs                                                |
//! | `rapid`      | G0 as a dogleg along machine axes                         |
//! | `analysis`   | limits, pole, jumps, dither, time, speeds                 |
//! | `json`       | document, NDJSON and JSON Schema                          |
//!
//! Reliability over completeness: a block that cannot be built exactly is not
//! built; it goes to `skipped` with a reason.

#![cfg_attr(test, allow(clippy::field_reassign_with_default))]

mod analysis;
mod arc;
mod diagnostics;
mod dialect;
mod gcode;
mod geom;
mod json;
mod kinematics;
mod path;
mod rapid;
mod settings;
mod subprogram;
mod words;

use analysis::analyze;
use dialect::dialect;
use json::{Parts, SchemaKind, schema};
use path::{Toolpath, toolpath, turning_word};
use settings::{DialectSource, Settings};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// An error in the settings, the program or the output.
type Error = Box<dyn std::error::Error + Send + Sync>;

const HELP: &str = "\
ncpath - tool path and metadata from G-code, as JSON

Usage:
  ncpath [options] <program.nc | ->

Options:
  -o, --output <file>       where to write (default: stdout)
  -s, --settings <file>     machine and thresholds in JSON; missing fields use defaults
      --ndjson              one record per line: header, diagnostic, finding, skipped,
                            segment, end
      --digits <n>          digits after the decimal point, 0-12 (default 4)
      --full-precision      no rounding
      --pretty              indented document (not with --ndjson)
      --print-settings      print the settings (defaults or from -s) and exit
      --print-schema <kind> JSON Schema: document, record (one NDJSON line) or settings
  -h, --help                this help
  -V, --version             version

Exit codes: 0 - done, 1 - error, 2 - bad arguments.";

#[derive(Default)]
struct Args {
    input: Option<String>,
    output: Option<String>,
    settings: Option<String>,
    digits: Option<u32>,
    full_precision: bool,
    ndjson: bool,
    pretty: bool,
    print_settings: bool,
    print_schema: Option<SchemaKind>,
}

enum Parsed {
    Run(Args),
    Exit(&'static str),
}

fn parse(mut it: impl Iterator<Item = String>) -> Result<Parsed, String> {
    let mut a = Args::default();
    let value = |flag: &str, it: &mut dyn Iterator<Item = String>| {
        it.next().ok_or_else(|| format!("{flag}: needs a value"))
    };
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Parsed::Exit(HELP)),
            "-V" | "--version" => {
                return Ok(Parsed::Exit(concat!("ncpath ", env!("CARGO_PKG_VERSION"))));
            }
            "-o" | "--output" => a.output = Some(value(&arg, &mut it)?),
            "-s" | "--settings" => a.settings = Some(value(&arg, &mut it)?),
            "--digits" => {
                let v = value(&arg, &mut it)?;
                match v.parse::<u32>() {
                    Ok(d) if d <= 12 => a.digits = Some(d),
                    _ => return Err(format!("--digits: expected an integer 0-12, got {v}")),
                }
            }
            "--full-precision" => a.full_precision = true,
            "--ndjson" => a.ndjson = true,
            "--pretty" => a.pretty = true,
            "--print-settings" => a.print_settings = true,
            "--print-schema" => {
                let v = value(&arg, &mut it)?;
                a.print_schema = Some(SchemaKind::parse(&v).ok_or_else(|| {
                    format!("--print-schema: expected document, record or settings, got {v}")
                })?);
            }
            s if s.starts_with('-') && s != "-" => return Err(format!("unknown option {s}")),
            _ if a.input.is_some() => return Err(format!("unexpected argument {arg}")),
            _ => a.input = Some(arg),
        }
    }
    if a.full_precision && a.digits.is_some() {
        return Err("--digits and --full-precision make no sense together".into());
    }
    if a.ndjson && a.pretty {
        return Err("--pretty does not work with --ndjson".into());
    }
    if a.print_settings && a.print_schema.is_some() {
        return Err("--print-settings and --print-schema: one at a time".into());
    }
    let printing = a.print_settings || a.print_schema.is_some();
    if printing && a.input.is_some() {
        return Err("--print-settings / --print-schema take no program".into());
    }
    if !printing && a.input.is_none() {
        return Err("no program given (or `-` for stdin)".into());
    }
    if !a.full_precision && a.digits.is_none() {
        a.digits = Some(4);
    }
    Ok(Parsed::Run(a))
}

fn load_settings(path: Option<&str>) -> Result<Settings, String> {
    let mut settings: Settings = match path {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?
        }
        None => Settings::default(),
    };
    // A dialect file path in the settings is relative to the settings file.
    if let (Some(path), DialectSource::File(file)) = (path, &mut settings.dialect)
        && file.is_relative()
    {
        let dir = Path::new(path).parent().unwrap_or(Path::new(""));
        *file = dir.join(&*file);
    }
    settings
        .validate()
        .map_err(|e| format!("{}: {e}", path.unwrap_or("settings")))?;
    Ok(settings)
}

/// The tool path of `program`; a turning program on a milling machine is an
/// error, not a path built with milling kinematics.
fn build(program: &nclex::program::Program, settings: &Settings) -> Result<Toolpath, Error> {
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

fn run(a: &Args, out: &mut dyn Write) -> Result<(), Error> {
    if let Some(kind) = a.print_schema {
        serde_json::to_writer_pretty(&mut *out, &schema(kind))?;
        out.write_all(b"\n")?;
        return Ok(());
    }
    let settings = load_settings(a.settings.as_deref())?;
    if a.print_settings {
        serde_json::to_writer_pretty(&mut *out, &settings)?;
        out.write_all(b"\n")?;
        return Ok(());
    }

    let src = match a.input.as_deref() {
        Some("-") | None => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s)?;
            s
        }
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?,
    };
    let program = nclex::program::Program::new(src, dialect(&settings)?)?;
    let tp = build(&program, &settings)?;
    let analysis = analyze(&tp.segments, &settings);
    let diagnostics =
        diagnostics::diagnostics(&program, &settings.diagnostics, settings.x_diameter());
    let parts = Parts {
        program: &program,
        toolpath: &tp,
        analysis: &analysis,
        diagnostics: &diagnostics,
        settings: &settings,
        digits: a.digits,
    };
    if a.ndjson {
        parts.write_ndjson(&mut *out)?;
    } else {
        let doc = parts.document();
        if a.pretty {
            serde_json::to_writer_pretty(&mut *out, &doc)?;
        } else {
            serde_json::to_writer(&mut *out, &doc)?;
        }
        out.write_all(b"\n")?;
    }
    Ok(())
}

/// Creates a new temporary file next to `path` (a rename within one directory
/// is atomic). Never overwrites someone else's file: names are tried until
/// `create_new` succeeds. No process id in the name: WASI has none.
fn temp_file(path: &Path) -> Result<(PathBuf, std::fs::File), Error> {
    let base = path.file_name().unwrap_or_default().to_os_string();
    for n in 0..1000u32 {
        let mut name = std::ffi::OsString::from(".");
        name.push(&base);
        name.push(format!(".{n}.tmp"));
        let tmp = path.with_file_name(name);
        match std::fs::File::create_new(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", tmp.display()).into()),
        }
    }
    Err(format!("{}: could not create a temporary file", path.display()).into())
}

fn run_to_output(a: &Args) -> Result<(), Error> {
    match &a.output {
        None => {
            let mut out = BufWriter::new(std::io::stdout().lock());
            run(a, &mut out)?;
            out.flush()?;
            Ok(())
        }
        Some(path) => {
            let path = Path::new(path);
            let (tmp, file) = temp_file(path)?;
            let result = (|| -> Result<(), Error> {
                let mut out = BufWriter::new(file);
                run(a, &mut out)?;
                let file = out.into_inner().map_err(|e| e.into_error())?;
                file.sync_all()?;
                drop(file);
                std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(())
            })();
            if result.is_err() {
                std::fs::remove_file(&tmp).ok();
            }
            result
        }
    }
}

fn main() -> ExitCode {
    match parse(std::env::args().skip(1)) {
        Ok(Parsed::Exit(text)) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Ok(Parsed::Run(args)) => match run_to_output(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("ncpath: {e}");
                ExitCode::from(1)
            }
        },
        Err(e) => {
            eprintln!("ncpath: {e}\n\n{HELP}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use crate::dialect::dialect;
    use crate::geom::{V3, dist};
    use crate::json::{Document, Parts};
    use crate::path::{Segment, Toolpath, toolpath};
    use crate::settings::Settings;
    use crate::{Error, analysis::analyze};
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
        settings.validate()?;
        let program = Program::new(source, dialect(settings)?)?;
        let tp = crate::build(&program, settings)?;
        let analysis = analyze(&tp.segments, settings);
        let diagnostics =
            crate::diagnostics::diagnostics(&program, &settings.diagnostics, settings.x_diameter());
        Ok(Parts {
            program: &program,
            toolpath: &tp,
            analysis: &analysis,
            diagnostics: &diagnostics,
            settings,
            digits,
        }
        .document())
    }
}
