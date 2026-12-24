//! Arbitrary settings text, run on one of a few programs: settings that
//! parse and pass their checks must never make the build panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use ncpath::settings::Settings;

mod common;

const PROGRAMS: [&str; 4] = [
    include_str!("../../tests/data/sample.nc"),
    include_str!("../../demo/programs/manifold.nc"),
    include_str!("../../demo/programs/fixture.nc"),
    include_str!("../../demo/programs/shaft.nc"),
];

fuzz_target!(|data: &[u8]| {
    let Some((&which, rest)) = data.split_first() else {
        return;
    };
    let Ok(text) = std::str::from_utf8(rest) else {
        return;
    };
    let Ok(settings) = serde_json::from_str::<Settings>(text) else {
        return;
    };
    // A dialect file would be read from disk: not what this target tests.
    if matches!(settings.dialect, ncpath::settings::DialectSource::File(_)) {
        return;
    }
    common::run(
        PROGRAMS[usize::from(which) % PROGRAMS.len()],
        &settings,
        Some(4),
    );
});
