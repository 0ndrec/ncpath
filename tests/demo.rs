//! The pre-built JSON in `demo/data` matches what the binary prints for the
//! demo programs, so the demo never shows stale output.

use std::path::Path;
use std::process::Command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn demo_data_is_fresh() {
    let programs = Path::new(ROOT).join("demo/programs");
    let mut names: Vec<_> = std::fs::read_dir(&programs)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "nc"))
        .collect();
    names.sort();
    assert!(!names.is_empty());
    for program in names {
        let out = Command::new(env!("CARGO_BIN_EXE_ncpath"))
            .arg("-s")
            .arg(Path::new(ROOT).join("demo/settings.json"))
            .arg(&program)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stem = program.file_stem().unwrap().to_str().unwrap();
        let data = Path::new(ROOT).join(format!("demo/data/{stem}.json"));
        let committed = std::fs::read(&data).unwrap_or_default();
        assert!(
            committed == out.stdout,
            "{} is out of date: run demo/build.sh or demo/build.ps1",
            data.display()
        );
    }
}
