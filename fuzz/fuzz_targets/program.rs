//! Arbitrary program text, run on one of a few machines with arbitrary
//! thresholds.
#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use ncpath::settings::Settings;

mod common;

#[derive(Debug, Arbitrary)]
struct Input {
    machine: u8,
    tol: u8,
    angle_step: u8,
    max_poses: u16,
    dogleg: bool,
    tcp: bool,
    start_known: bool,
    drilling: bool,
    digits: Option<u8>,
    program: String,
}

fuzz_target!(|input: Input| {
    let mut json = serde_json::json!({});
    match input.machine % 6 {
        0 => {}
        1 => json["dialect"] = serde_json::json!({"builtin": "haas-mill"}),
        2 => json["dialect"] = serde_json::json!({"builtin": "generic-iso"}),
        3 => json["dialect"] = serde_json::json!({"builtin": "siemens-iso"}),
        4 => {
            json["dialect"] = serde_json::json!({"builtin": "fanuc-turn"});
            json["machine"] = serde_json::json!({
                "type": "Lathe",
                "travel": [[-5, 160], [-400, 110]],
                "tools": [{"offset": 1, "tip": 3, "nose_radius": 0.4, "insert_angle": 80}]
            });
        }
        _ => {
            json["dialect"] = serde_json::json!({"builtin": "fanuc-turn"});
            json["machine"] = serde_json::json!({"type": "Lathe", "diameter": false});
        }
    }
    if input.dogleg {
        json["rapid"] = serde_json::json!({
            "type": "Dogleg", "rates": [36000, 36000, 24000, 3000, 3000], "tcp": input.tcp
        });
    }
    // Drilling cycles, in the dialects that have all of them.
    if input.drilling && matches!(input.machine % 6, 0 | 1 | 3) {
        json["gcode"] = serde_json::json!({"drilling": {
            "expand": true, "peck_clearance": 0.5, "peck_retract": 0.25
        }});
    }
    let Ok(mut settings) = serde_json::from_value::<Settings>(json) else {
        panic!("a fixed settings file is refused");
    };
    settings.tol = [0.001, 0.01, 0.1, 1.0][usize::from(input.tol % 4)];
    settings.angle_step = [0.1, 1.0, 10.0][usize::from(input.angle_step % 3)];
    // Small limits too, so that the TooManyPoses path runs.
    settings.max_poses_per_segment = usize::from(input.max_poses % 1000) + 2;
    // Expansion is bounded so that a run fits in libFuzzer's memory limit
    // with the schema checks; TooManyLines still runs.
    settings.gcode.subprograms.max_lines = 20_000;
    if input.start_known {
        settings.initial.position = [Some(10.0), Some(-5.0), Some(50.0), Some(0.0), Some(0.0)];
    }
    let digits = input.digits.map(|d| u32::from(d % 13));
    common::run(&input.program, &settings, digits);
});
