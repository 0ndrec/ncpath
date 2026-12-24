//! The pre-built JSON in `demo/data` matches what the binary prints for the
//! demo programs, so the demo never shows stale output. A program runs with
//! `demo/programs/<name>.settings.json` if there is one, else with
//! `demo/settings.json`.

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
        // An example with settings of its own (a lathe) runs with them.
        let own = program.with_extension("settings.json");
        let settings = if own.exists() {
            own
        } else {
            Path::new(ROOT).join("demo/settings.json")
        };
        let out = Command::new(env!("CARGO_BIN_EXE_ncpath"))
            .arg("-s")
            .arg(settings)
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

/// Each machine the demo offers (`demo/machines.json`) is accepted by ncpath
/// the way the page puts it into the settings: its `machine` (and `dialect`)
/// over `demo/settings.json`, one without `machine` being the default. The
/// A table and the lathe are those of the camshaft and shaft examples.
#[test]
fn demo_machines_are_accepted() {
    use serde_json::Value;
    let read = |p: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(Path::new(ROOT).join(p)).unwrap()).unwrap()
    };
    let machines = read("demo/machines.json");
    let machines = machines.as_array().unwrap();
    assert!(machines.len() >= 2);
    let example = |id: &str| match id {
        "a-table" => Some("camshaft"),
        "lathe" => Some("shaft"),
        _ => None,
    };
    let dir = std::env::temp_dir().join(format!("ncpath-demo-machines-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for m in machines {
        let id = m["id"].as_str().unwrap();
        assert!(m["label"].is_string() && m["short"].is_string(), "{id}");
        let mut settings = read("demo/settings.json");
        if let Some(machine) = m.get("machine") {
            settings["machine"] = machine.clone();
        }
        if let Some(dialect) = m.get("dialect") {
            settings["dialect"] = dialect.clone();
        }
        let path = dir.join(format!("{id}.json"));
        std::fs::write(&path, settings.to_string()).unwrap();
        let program = example(id).unwrap_or("manifold");
        if let Some(name) = example(id) {
            let own = read(&format!("demo/programs/{name}.settings.json"));
            assert_eq!(
                own["machine"], m["machine"],
                "{id} and the {name} example differ"
            );
        }
        let out = Command::new(env!("CARGO_BIN_EXE_ncpath"))
            .arg("-s")
            .arg(&path)
            .arg(Path::new(ROOT).join(format!("demo/programs/{program}.nc")))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{id}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
        let kind = m["machine"]["type"].as_str().unwrap_or("TableTable");
        assert_eq!(doc["settings"]["machine"]["type"], kind, "{id}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
