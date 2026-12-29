//! Runs the binary as a pipeline: only JSON of the right shape on stdout,
//! errors on stderr and in the exit code.

use serde_json::Value;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/sample.nc");

fn ncpath(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ncpath"))
        .args(args)
        .output()
        .expect("ncpath runs")
}

fn ncpath_stdin(args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ncpath"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("ncpath runs");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn ok(out: &Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON")
}

/// A directory per test: tests run in parallel.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ncpath-cli-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn sample_gives_json_with_all_modes() {
    let doc = ok(&ncpath(&[SAMPLE]));
    assert_eq!(doc["format"], "ncpath");
    let segs = doc["segments"].as_array().unwrap();
    for m in ["Plain", "Tilted", "Tcp"] {
        assert!(segs.iter().any(|s| s["mode"] == m), "{m} missing");
    }
    assert!(segs.iter().any(|s| s["kind"] == "Arc"));
    assert!(segs.iter().all(|s| s["modal"]["tool"] == 1));
    assert!(doc["summary"]["cutting_time"].as_f64().unwrap() > 0.0);
}

#[test]
fn stdin_works_like_a_file() {
    let src = std::fs::read_to_string(SAMPLE).unwrap();
    assert_eq!(ok(&ncpath_stdin(&["-"], &src)), ok(&ncpath(&[SAMPLE])));
}

#[test]
fn ndjson_starts_with_header_and_ends_with_matching_end() {
    let out = ncpath(&["--ndjson", SAMPLE]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let records: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).expect("each line is JSON"))
        .collect();
    assert_eq!(records.first().unwrap()["type"], "header");
    let end = records.last().unwrap();
    assert_eq!(end["type"], "end");
    let count = |t: &str| records.iter().filter(|r| r["type"] == t).count() as u64;
    assert_eq!(end["segments"], count("segment"));
    assert_eq!(end["skipped"], count("skipped"));
    assert_eq!(end["findings"], count("finding"));
}

#[test]
fn settings_file_is_applied() {
    let dir = temp_dir("settings");
    let path = dir.join("settings.json");
    std::fs::write(&path, r#"{"angle_step":5.0}"#).unwrap();
    let doc = ok(&ncpath(&["-s", path.to_str().unwrap(), SAMPLE]));
    assert_eq!(doc["settings"]["angle_step"], 5.0);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn byte_order_marks_change_nothing() {
    // Notepad starts UTF-8 files with a byte order mark: the program, the
    // settings and the dialect must read as if it were not there.
    let dir = temp_dir("bom");
    let program = std::fs::read_to_string(SAMPLE).unwrap();
    let rev = nclex::dialect::Dialect::built_in_revision("fanuc-mill").unwrap();
    let dialect =
        format!(r#"{{"format":2,"name":"shop","base":"fanuc-mill","base_revision":{rev}}}"#);
    let settings = r#"{"angle_step":5.0,"dialect":{"file":"d.json"}}"#;
    let mut runs = Vec::new();
    for bom in ["", "\u{FEFF}"] {
        std::fs::write(dir.join("p.nc"), format!("{bom}{program}")).unwrap();
        std::fs::write(dir.join("d.json"), format!("{bom}{dialect}")).unwrap();
        std::fs::write(dir.join("s.json"), format!("{bom}{settings}")).unwrap();
        let s = dir.join("s.json");
        let p = dir.join("p.nc");
        runs.push(ok(&ncpath(&[
            "-s",
            s.to_str().unwrap(),
            p.to_str().unwrap(),
        ])));
    }
    assert_eq!(runs[1]["settings"]["angle_step"], 5.0);
    assert!(!runs[1].to_string().contains('\u{FEFF}'));
    assert_eq!(runs[0], runs[1]);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn variable_names_of_a_dialect_file_are_read() {
    // Only a control that knows `_SHOPX` reads `X#_SHOPXY5.` as X and Y5.
    let dir = temp_dir("names");
    let rev = nclex::dialect::Dialect::built_in_revision("fanuc-mill").unwrap();
    let dialect = format!(
        r#"{{"format":2,"name":"shop","base":"fanuc-mill","base_revision":{rev},
           "variable_names":["_SHOPX"]}}"#
    );
    std::fs::write(dir.join("d.json"), dialect).unwrap();
    let program = "G21G90G17G0X0Y0Z5.\n#1=2.\nX#1\nX#_SHOPXY5.\nX3.\nX4.Y0\n#_SHOPX=1.\nX#1\nM30\n";
    std::fs::write(dir.join("p.nc"), program).unwrap();
    for (macros, first) in [("true", None), ("false", Some((2, "ValueNotRead")))] {
        let settings = format!(
            r#"{{"dialect":{{"file":"d.json"}},"gcode":{{"macros":{macros}}},
               "initial":{{"position":[0,0,5,0,0]}}}}"#
        );
        std::fs::write(dir.join("s.json"), settings).unwrap();
        let doc = ok(&ncpath(&[
            "-s",
            dir.join("s.json").to_str().unwrap(),
            dir.join("p.nc").to_str().unwrap(),
        ]));
        let skipped: Vec<_> = doc["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| (k["line"].as_u64().unwrap(), k["reason"].as_str().unwrap()))
            .collect();
        let mut expected = Vec::from_iter(first);
        // Where line 3 ends is not known on X; `Y5.` is a word of its own.
        expected.extend([
            (3, "ValueNotRead"),
            (4, "UnknownPosition"),
            (5, "UnknownPosition"),
            (7, "ValueNotRead"),
        ]);
        assert_eq!(skipped, expected, "macros {macros}");
        assert!(!doc["diagnostics"].to_string().contains("bad-macro"));
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn dialect_file_path_is_relative_to_settings() {
    let dir = temp_dir("dialect");
    // A broken dialect file: the error must name its full path, which shows
    // the path was resolved against the settings file's directory.
    std::fs::write(dir.join("d.json"), "{").unwrap();
    std::fs::write(dir.join("s.json"), r#"{"dialect":{"file":"d.json"}}"#).unwrap();
    let out = ncpath(&["-s", dir.join("s.json").to_str().unwrap(), SAMPLE]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("d.json"), "{err}");
    assert!(out.stdout.is_empty());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn turning_programs_and_dialects_exit_with_1() {
    let dir = temp_dir("turning");
    let program = dir.join("lathe.nc");
    std::fs::write(&program, "G28 U0\nG0 X50. Z2.\nG1 Z-10. F0.2\nM30\n").unwrap();
    let out = ncpath(&[program.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("line 1") && err.contains("turning program"),
        "{err}"
    );

    let settings = dir.join("turn.json");
    std::fs::write(&settings, r#"{"dialect":{"builtin":"fanuc-turn"}}"#).unwrap();
    let out = ncpath(&["-s", settings.to_str().unwrap(), SAMPLE]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("turning dialect") && err.contains("machine.type"),
        "{err}"
    );

    // On a lathe the same program is built: X as a diameter.
    let lathe = dir.join("lathe.json");
    std::fs::write(
        &lathe,
        r#"{"dialect":{"builtin":"fanuc-turn"},"machine":{"type":"Lathe"}}"#,
    )
    .unwrap();
    let v = ok(&ncpath(&[
        "-s",
        lathe.to_str().unwrap(),
        program.to_str().unwrap(),
    ]));
    let segments = v["segments"].as_array().unwrap();
    assert_eq!(segments.len(), 1);
    let tip: Vec<f64> = segments[0]["tip"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect();
    assert_eq!(tip, [25.0, 0.0, 2.0, 25.0, 0.0, -10.0]);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn invalid_settings_exit_with_1() {
    let dir = temp_dir("invalid");
    for (name, text) in [
        ("typo.json", r#"{"angle_stp":5.0}"#),
        ("value.json", r#"{"tol":0}"#),
        ("letters.json", r#"{"gcode":{"arc_radius":"X"}}"#),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        let out = ncpath(&["-s", path.to_str().unwrap(), SAMPLE]);
        assert_eq!(out.status.code(), Some(1), "{name}");
        assert!(out.stdout.is_empty(), "{name}");
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn output_file_is_written_whole_and_no_temp_is_left() {
    let dir = temp_dir("output");
    let target = dir.join("out.json");
    let out = ncpath(&["-o", target.to_str().unwrap(), SAMPLE]);
    assert!(out.status.success());
    assert!(out.stdout.is_empty());
    let doc: Value = serde_json::from_slice(&std::fs::read(&target).unwrap()).unwrap();
    assert_eq!(doc["format"], "ncpath");
    let names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["out.json"]);

    // On error the old file stays as it was.
    let out = ncpath(&["-o", target.to_str().unwrap(), "no-such-file.nc"]);
    assert_eq!(out.status.code(), Some(1));
    let again: Value = serde_json::from_slice(&std::fs::read(&target).unwrap()).unwrap();
    assert_eq!(again, doc);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn print_schema_and_settings_give_json() {
    for kind in ["document", "record", "settings"] {
        let s = ok(&ncpath(&["--print-schema", kind]));
        assert!(s["$schema"].is_string(), "{kind}");
    }
    let s = ok(&ncpath(&["--print-settings"]));
    assert_eq!(s["dialect"]["builtin"], "fanuc-mill");
}

#[test]
fn bad_arguments_exit_with_2_and_nothing_on_stdout() {
    for args in [
        &["--nope"][..],
        &["--print-schema", "x"],
        &["--ndjson", "--pretty", SAMPLE],
        &[],
    ] {
        let out = ncpath(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn missing_file_exits_with_1() {
    let out = ncpath(&["no-such-file.nc"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
}
