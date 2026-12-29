//! Reference programs with expected output worked out by hand.
//!
//! Each `tests/reference/<name>.nc` has a `<name>.expect.json` whose numbers
//! come from the program and geometry, not from ncpath: segment ends, arc
//! centres, radii and points the arc must pass through in order (which fixes
//! its direction), lengths, feeds, skipped blocks and the summary. The
//! binary's output must match them:
//!
//! - every segment is listed, in order, with its line, kind, mode, units,
//!   the calls it runs inside, and its end;
//! - each segment starts where the one before ended, unless a skipped block
//!   lies between;
//! - every pose of an arc lies on its circle, no chord strays from it by
//!   more than the chord tolerance, and the `via` points are passed in order;
//! - a line's length is exact; an arc's, made of chords, is at most the true
//!   length and short by no more than the chords allow (an arc of angle t
//!   under a chord is longer by about t^2/24 of it); times follow as length
//!   over feed;
//! - the bounds may fall inside the true ones by the chord tolerance, where
//!   an arc's extreme lies between two poses.
//!
//! Output is asked for with 9 digits, so rounding stays far below these
//! tolerances.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
/// Rounding of 9 digits and float error, well inside every check.
const EPS: f64 = 1e-6;

fn dir() -> PathBuf {
    Path::new(ROOT).join("tests/reference")
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn point(v: &Value) -> [f64; 3] {
    let a = v.as_array().unwrap_or_else(|| panic!("not a point: {v}"));
    assert_eq!(a.len(), 3, "not a point: {v}");
    [num(&a[0]), num(&a[1]), num(&a[2])]
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The two in-plane coordinates of a plane: XY, ZX (G18) or YZ (G19).
fn axes(plane: &str) -> (usize, usize) {
    match plane {
        "XY" => (0, 1),
        "ZX" => (2, 0),
        "YZ" => (1, 2),
        _ => panic!("unknown plane {plane}"),
    }
}

fn in_plane(p: [f64; 3], c: [f64; 3], (u, v): (usize, usize)) -> f64 {
    ((p[u] - c[u]).powi(2) + (p[v] - c[v]).powi(2)).sqrt()
}

/// Distance from `p` to the chord `a`-`b`.
fn to_chord(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = if len2 > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    dist(p, [a[0] + t * ab[0], a[1] + t * ab[1], a[2] + t * ab[2]])
}

/// How much shorter than the true arc its chords may be, as a fraction: the
/// largest chord angle the tolerance allows is t = 2 acos(1 - tol / r), and
/// a chord is shorter than its arc by about t^2 / 24 of it.
fn chord_deficit(radius: f64, tol: f64) -> f64 {
    let t = 2.0 * (1.0 - (tol / radius).min(1.0)).acos();
    t * t / 24.0 * 1.01
}

fn poses(seg: &Value) -> Vec<[f64; 3]> {
    let flat: Vec<f64> = seg["tip"].as_array().unwrap().iter().map(num).collect();
    flat.chunks(3).map(|c| [c[0], c[1], c[2]]).collect()
}

fn run(name: &str, expect: &Value) -> Value {
    let program = dir().join(format!("{name}.nc"));
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ncpath"));
    cmd.args(["--digits", "9"]);
    if let Some(s) = expect["settings"].as_str() {
        cmd.arg("-s").arg(dir().join(s));
    }
    let out = cmd.arg(&program).output().unwrap();
    assert!(
        out.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

/// Checks one program; returns what failed, empty if nothing.
fn check(name: &str) -> Vec<String> {
    let path = dir().join(format!("{name}.expect.json"));
    let expect: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let doc = run(name, &expect);
    let tol = num(&expect["chord_tol"]);
    let mut bad = Vec::new();
    let mut fail = |what: String| bad.push(format!("{name}: {what}"));

    // Skipped blocks: exactly these.
    let skipped: Vec<(u64, String)> = doc["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["line"].as_u64().unwrap(),
                s["reason"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let want_skipped: Vec<(u64, String)> = expect["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["line"].as_u64().unwrap(),
                s["reason"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    if skipped != want_skipped {
        fail(format!("skipped {skipped:?}, expected {want_skipped:?}"));
    }

    let segs = doc["segments"].as_array().unwrap();
    let want = expect["segments"].as_array().unwrap();
    let lines: Vec<u64> = segs.iter().map(|s| s["line"].as_u64().unwrap()).collect();
    let want_lines: Vec<u64> = want.iter().map(|s| s["line"].as_u64().unwrap()).collect();
    if lines != want_lines {
        fail(format!("segment lines {lines:?}, expected {want_lines:?}"));
        return bad;
    }

    // Allowances that add up into the summary.
    let (mut cut_short, mut time_short) = (0.0, 0.0);
    let mut prev: Option<(u64, [f64; 3])> = None;
    for (seg, w) in segs.iter().zip(want) {
        let line = w["line"].as_u64().unwrap();
        let at = |what: &str| format!("line {line}: {what}");
        let kind = seg["kind"].as_str().unwrap();
        if kind != w["kind"].as_str().unwrap() {
            fail(at(&format!("kind {kind}, expected {}", w["kind"])));
        }
        let units = seg["modal"]["units"].as_str().unwrap();
        let want_units = expect["units"].as_str().unwrap_or("Mm");
        if units != want_units {
            fail(at(&format!("units {units}, expected {want_units}")));
        }
        let calls = seg.get("calls").cloned().unwrap_or(Value::Array(vec![]));
        let want_calls = w.get("calls").cloned().unwrap_or(Value::Array(vec![]));
        if calls != want_calls {
            fail(at(&format!("calls {calls}, expected {want_calls}")));
        }
        let cycle = seg.get("cycle").cloned().unwrap_or(Value::Null);
        let want_cycle = w.get("cycle").cloned().unwrap_or(Value::Null);
        if cycle != want_cycle {
            fail(at(&format!("cycle {cycle}, expected {want_cycle}")));
        }
        let mode = seg["mode"].as_str().unwrap();
        let want_mode = w["mode"].as_str().unwrap_or("Plain");
        if mode != want_mode {
            fail(at(&format!("mode {mode}, expected {want_mode}")));
        }
        let p = poses(seg);
        let (first, last) = (p[0], p[p.len() - 1]);
        let end = point(&w["end"]);
        if dist(last, end) > EPS {
            fail(at(&format!("ends at {last:?}, expected {end:?}")));
        }
        if let Some((prev_line, prev_end)) = prev {
            let gap = skipped.iter().any(|(l, _)| *l > prev_line && *l < line);
            if !gap && dist(first, prev_end) > EPS {
                fail(at(&format!(
                    "starts at {first:?}, the line before ended at {prev_end:?}"
                )));
            }
        }
        prev = Some((line, last));

        // Length: exact for a line, bounded by the chords for an arc.
        let length = num(&seg["length"]);
        let want_len = num(&w["length"]);
        let deficit = match w.get("arc") {
            Some(arc) => chord_deficit(num(&arc["radius"]), tol),
            None => 0.0,
        };
        let short = want_len * deficit;
        if length > want_len + EPS || length < want_len - short - EPS {
            fail(at(&format!(
                "length {length}, expected {want_len} (down to {})",
                want_len - short
            )));
        }

        // Feed and time.
        match w.get("feed").map(num) {
            Some(feed) => {
                let f = seg["feed"].as_f64();
                if f.is_none_or(|f| (f - feed).abs() > EPS) {
                    fail(at(&format!("feed {:?}, expected {feed}", seg["feed"])));
                }
                let time = seg["time"].as_f64().unwrap_or(f64::NAN);
                let want_time = want_len / feed;
                let time_tol = short / feed;
                if !(time <= want_time + EPS && time >= want_time - time_tol - EPS) {
                    fail(at(&format!("time {time}, expected {want_time}")));
                }
                cut_short += short;
                time_short += time_tol;
            }
            None => {
                if !seg["feed"].is_null() || !seg["time"].is_null() {
                    fail(at("a rapid with a feed or a time"));
                }
            }
        }

        // The revolutions: one value, or one for each pose.
        if seg["modal"]["surface_speed"].is_null() != w.get("surface_speed").is_none() {
            fail(at("surface_speed"));
        }
        if let Some(want) = w.get("surface_speed") {
            for field in ["speed", "limit"] {
                let got = &seg["modal"]["surface_speed"][field];
                if got.as_f64() != want[field].as_f64() {
                    fail(at(&format!("surface_speed.{field} {got}")));
                }
            }
            let speed = (&seg["modal"]["speed"], w.get("speed"));
            for (got, want) in [
                speed,
                (&seg["speeds"], w.get("speeds")),
                (&seg["feeds"], w.get("feeds")),
            ] {
                let list = |v: &Value| match v {
                    Value::Array(a) => a.iter().map(num).collect(),
                    Value::Null => Vec::new(),
                    v => vec![num(v)],
                };
                let (got, want) = (list(got), want.map_or_else(Vec::new, list));
                if got.len() != want.len()
                    || got.iter().zip(&want).any(|(a, b)| (a - b).abs() > EPS)
                {
                    fail(at(&format!(
                        "revolutions or feeds {got:?}, expected {want:?}"
                    )));
                }
            }
        }

        // The arc's geometry.
        if let Some(arc) = w.get("arc") {
            let plane = axes(arc["plane"].as_str().unwrap());
            let c = point(&arc["centre"]);
            let r = num(&arc["radius"]);
            for q in &p {
                let d = in_plane(*q, c, plane);
                if (d - r).abs() > EPS {
                    fail(at(&format!(
                        "pose {q:?} is {d} from the centre, radius {r}"
                    )));
                    break;
                }
            }
            for pair in p.windows(2) {
                let m = [
                    (pair[0][0] + pair[1][0]) / 2.0,
                    (pair[0][1] + pair[1][1]) / 2.0,
                    (pair[0][2] + pair[1][2]) / 2.0,
                ];
                let sag = r - in_plane(m, c, plane);
                if sag > tol + EPS {
                    fail(at(&format!(
                        "a chord strays {sag} from the arc, tolerance {tol}"
                    )));
                    break;
                }
            }
            // The via points, in order along the chords.
            let mut from = 0;
            for v in arc["via"].as_array().unwrap() {
                let v = point(v);
                match (from..p.len() - 1).find(|&i| to_chord(v, p[i], p[i + 1]) <= tol + EPS) {
                    Some(i) => from = i,
                    None => {
                        fail(at(&format!("does not pass {v:?} (in this order)")));
                        break;
                    }
                }
            }
        }
    }

    // Summary.
    let s = &doc["summary"];
    let w = &expect["summary"];
    let mut near = |field: &str, short: f64| {
        let (got, want) = (num(&s[field]), num(&w[field]));
        if got > want + EPS || got < want - short - EPS {
            fail(format!(
                "summary.{field} {got}, expected {want} (down to {})",
                want - short
            ));
        }
    };
    near("cutting_length", cut_short);
    near("cutting_time", time_short);
    near("rapid_length", 0.0);
    for (k, sign) in [("min", -1.0), ("max", 1.0)] {
        let got = point(&s["bounds"][k]);
        let want = point(&w["bounds"][k]);
        for i in 0..3 {
            // Positive when the bound is inside the true one.
            let inside = sign * (want[i] - got[i]);
            if !(-EPS..=tol + EPS).contains(&inside) {
                bad.push(format!(
                    "{name}: summary.bounds.{k}[{i}] {}, expected {}",
                    got[i], want[i]
                ));
            }
        }
    }
    if let Some(end) = w.get("program_end")
        && &s["program_end"] != end
    {
        bad.push(format!(
            "{name}: summary.program_end {}, expected {end}",
            s["program_end"]
        ));
    }
    bad
}

#[test]
fn reference_programs_match_their_hand_worked_output() {
    let mut names: Vec<String> = std::fs::read_dir(dir())
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".expect.json").map(str::to_owned)
        })
        .collect();
    names.sort();
    assert!(!names.is_empty());
    let bad: Vec<String> = names.iter().flat_map(|n| check(n)).collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}
