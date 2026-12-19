//! Runs every settings example in `examples/settings` on its program and
//! checks the effect its README describes, against a run without it.

use serde_json::Value;
use std::path::Path;
use std::process::Command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// The document for `program`, with `settings` from `examples/settings` if
/// given; paths relative to the repository.
fn run(settings: Option<&str>, program: &str) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ncpath"));
    if let Some(s) = settings {
        cmd.arg("-s")
            .arg(Path::new(ROOT).join("examples/settings").join(s));
    }
    let out = cmd.arg(Path::new(ROOT).join(program)).output().unwrap();
    assert!(
        out.status.success(),
        "{settings:?} on {program}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn count(doc: &Value, list: &str, key: &str, value: &str) -> usize {
    doc[list]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r[key] == value)
        .count()
}

fn segments(doc: &Value) -> &Vec<Value> {
    doc["segments"].as_array().unwrap()
}

/// Poses of a segment: its tips, three numbers each.
fn poses(segment: &Value) -> usize {
    segment["tip"].as_array().unwrap().len() / 3
}

/// Each example, its program and the check of what it changes.
type Check = fn(&Value, &Value);
const EXAMPLES: &[(&str, &str, Check)] = &[
    (
        "known-start.json",
        "tests/data/sample.nc",
        |with, without| {
            let unknown = |d: &Value| count(d, "skipped", "reason", "UnknownPosition");
            assert_eq!(unknown(with), unknown(without) - 1);
            assert_eq!(with["summary"]["segments"], 15);
        },
    ),
    (
        "dogleg-rapid.json",
        "tests/data/sample.nc",
        |with, without| {
            let rapid_poses = |d: &Value| -> Vec<(u64, usize)> {
                segments(d)
                    .iter()
                    .filter(|s| s["kind"] == "Rapid")
                    .map(|s| (s["line"].as_u64().unwrap(), poses(s)))
                    .collect()
            };
            let (w, wo) = (rapid_poses(with), rapid_poses(without));
            // Lines 22 and 25 in an editor: a corner each.
            for line in [21, 24] {
                let p = |v: &[(u64, usize)]| v.iter().find(|r| r.0 == line).unwrap().1;
                assert_eq!((p(&wo), p(&w)), (2, 3), "line {line}");
            }
        },
    ),
    (
        "speed-and-travel-checks.json",
        "demo/programs/five-axis-ring.nc",
        |with, without| {
            assert_eq!(count(without, "findings", "kind", "Speed"), 0);
            assert!(count(with, "findings", "kind", "Speed") > 0);
            assert!(
                with["findings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|f| f["kind"] == "Speed" && f["axis"] == "C")
            );
        },
    ),
    ("fine-arcs.json", "tests/data/sample.nc", |with, without| {
        let (w, wo) = (
            with["summary"]["poses"].as_f64().unwrap(),
            without["summary"]["poses"].as_f64().unwrap(),
        );
        assert!((3.0..5.0).contains(&(w / wo)), "{wo} -> {w} poses");
        let len = |d: &Value| d["summary"]["cutting_length"].as_f64().unwrap();
        assert!(len(with) > len(without));
    }),
    (
        "haas-trunnion.json",
        "examples/settings/haas-trunnion.nc",
        |with, _| {
            assert_eq!(with["summary"]["skipped"], 0);
            assert_eq!(with["summary"]["diagnostics"]["warnings"], 0);
            assert!(segments(with).iter().any(|s| s["mode"] == "Tcp"));
            assert_eq!(
                with["summary"]["tilt_used"],
                serde_json::json!([-30.0, 0.0])
            );
        },
    ),
    (
        "shop-m-codes.json",
        "examples/settings/shop-m-codes.nc",
        |with, without| {
            assert_eq!(count(without, "diagnostics", "code", "unknown-code"), 2);
            assert_eq!(count(with, "diagnostics", "code", "unknown-code"), 0);
            assert_eq!(with["segments"], without["segments"]);
        },
    ),
    (
        "drilling.json",
        "tests/reference/drilling.nc",
        |with, without| {
            assert_eq!(count(without, "skipped", "why", "Disabled"), 6);
            assert_eq!(count(with, "skipped", "reason", "CannedCycle"), 0);
            // Every hole drawn, and the move after G80 known again.
            assert_eq!(with["summary"]["skipped"], 1);
            let cycle = segments(with).iter().filter(|s| s["cycle"].is_string());
            assert_eq!(cycle.count(), 38);
            let bottom = with["summary"]["bounds"]["min"][2].as_f64().unwrap();
            assert_eq!(bottom, -8.0);
        },
    ),
    (
        "fanuc-subprograms.json",
        "examples/settings/fanuc-subprograms.nc",
        |with, without| {
            assert_eq!(count(without, "skipped", "why", "Ambiguous"), 1);
            assert_eq!(count(with, "skipped", "reason", "Subprogram"), 0);
            assert_eq!(with["summary"]["subprograms"]["calls"], 3);
            let end = segments(with).last().unwrap()["tip"].as_array().unwrap();
            assert_eq!(end[end.len() - 3], 30.0);
        },
    ),
    ("lathe.json", "demo/programs/shaft.nc", |with, _| {
        assert!(segments(with).iter().all(|s| {
            let tip = s["tip"].as_array().unwrap();
            tip.chunks(3).all(|p| p[1] == 0.0)
        }));
        assert_eq!(count(with, "findings", "kind", "ToolNotInTable"), 0);
    }),
    ("inch.json", "tests/reference/inch.nc", |with, _| {
        assert!(segments(with).iter().all(|s| s["modal"]["units"] == "Inch"));
        assert_eq!(with["settings"]["tol"], 0.0004);
    }),
    (
        "quiet-lint.json",
        "tests/reference/inch.nc",
        |with, without| {
            let quiet = |d: &Value| count(d, "diagnostics", "code", "cutting-without-spindle");
            assert_eq!((quiet(without), quiet(with)), (1, 0));
            assert_eq!(with["segments"], without["segments"]);
        },
    ),
];

#[test]
fn every_example_does_what_its_readme_says() {
    for (settings, program, check) in EXAMPLES {
        // The lathe program is refused without lathe settings.
        let without = if settings.starts_with("lathe") {
            Value::Null
        } else {
            run(None, program)
        };
        check(&run(Some(settings), program), &without);
    }
}

#[test]
fn every_example_file_is_tested_and_described() {
    let dir = Path::new(ROOT).join("examples/settings");
    let readme = std::fs::read_to_string(dir.join("README.md")).unwrap();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".dialect.json") || !name.ends_with(".json") {
            continue;
        }
        assert!(
            EXAMPLES.iter().any(|e| e.0 == name),
            "{name} has no check in tests/examples.rs"
        );
        assert!(
            readme.contains(&format!("### `{name}`")),
            "{name} has no section in examples/settings/README.md"
        );
    }
}
