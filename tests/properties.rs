//! Property tests of the geometry, through the whole pipeline: random arcs
//! and rapids written as G-code, the output checked against what the block
//! means. Values are whole thousandths, so the G-code is exact.

use ncpath::json::{Document, SegmentOut};
use ncpath::settings::Settings;
use proptest::prelude::*;
use std::f64::consts::{PI, TAU};

fn document(src: &str, settings: &Settings) -> Document {
    ncpath::with_parts(src, settings, None, |p| p.document()).unwrap()
}

fn poses(v: &[f64]) -> Vec<[f64; 3]> {
    v.chunks(3).map(|c| [c[0], c[1], c[2]]).collect()
}

/// A number with three decimals, written as G-code.
fn n(milli: i32) -> String {
    format!("{:.3}", f64::from(milli) / 1000.0)
}

/// The plane code and the indices of its (u, v, normal) axes, FANUC's way:
/// G17 XY, G18 ZX, G19 YZ.
const PLANES: [(&str, [usize; 3]); 3] =
    [("G17", [0, 1, 2]), ("G18", [2, 0, 1]), ("G19", [1, 2, 0])];

/// The angle from `a` to `b`, in (-PI, PI].
fn turn(a: f64, b: f64) -> f64 {
    let d = (b - a).rem_euclid(TAU);
    if d > PI { d - TAU } else { d }
}

/// Checks the poses of one arc about `centre` (in the plane's u, v), given
/// its start, end, radius, direction and tolerance. Returns the sweep.
fn check_arc(
    tips: &[[f64; 3]],
    axes: [usize; 3],
    centre: (f64, f64),
    start: [f64; 3],
    end: [f64; 3],
    clockwise: bool,
    tol: f64,
) -> f64 {
    let [u, v, nrm] = axes;
    // Within rounding: the tip comes back from machine coordinates.
    let same = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() <= 1e-9);
    assert!(
        same(tips[0], start),
        "first pose {:?} is not the start {start:?}",
        tips[0]
    );
    let last = *tips.last().unwrap();
    assert!(same(last, end), "last pose {last:?} is not the end {end:?}");
    let r = (start[u] - centre.0).hypot(start[v] - centre.1);
    let angle = |p: &[f64; 3]| (p[v] - centre.1).atan2(p[u] - centre.0);
    // Every pose between the ends lies on the circle.
    for p in &tips[1..tips.len() - 1] {
        let d = (p[u] - centre.0).hypot(p[v] - centre.1);
        assert!(
            (d - r).abs() <= 1e-9 * r.max(1.0),
            "off the circle: {d} vs {r}"
        );
    }
    let mut sweep = 0.0;
    for w in tips.windows(2) {
        let step = turn(angle(&w[0]), angle(&w[1]));
        // The way the code says: G2 clockwise seen from the normal's +.
        assert!(
            if clockwise {
                step < 1e-12
            } else {
                step > -1e-12
            },
            "step {step}"
        );
        // Enough poses to show the way it goes.
        assert!(step.abs() <= PI / 2.0 + 1e-6, "step {step}");
        // The chord stays within `tol` of the arc.
        let sagitta = r * (1.0 - (step / 2.0).cos());
        assert!(sagitta <= tol + 1e-9, "chord {sagitta} beyond {tol}");
        sweep += step.abs();
    }
    // A helix rises evenly with the angle.
    let rise = end[nrm] - start[nrm];
    let mut turned = 0.0;
    for w in tips.windows(2) {
        turned += turn(angle(&w[0]), angle(&w[1])).abs();
        let expected = start[nrm] + rise * turned / sweep;
        assert!((w[1][nrm] - expected).abs() <= 1e-9 * rise.abs().max(1.0));
    }
    sweep
}

proptest! {
    // 256 cases by default; PROPTEST_CASES sets more.

    /// G2/G3 with a centre: from the start to the end, the way the code says,
    /// on the circle, chords within `tol`, a helix even.
    #[test]
    fn arcs_with_a_centre(
        plane in 0usize..3,
        clockwise: bool,
        start in prop::array::uniform3(-100_000i32..100_000),
        offset in (-50_000i32..50_000, -50_000i32..50_000),
        end_angle in 0u32..360_000,
        rise in -20_000i32..20_000,
        tol in prop::sample::select(vec![0.001, 0.01, 0.1]),
    ) {
        let (code, axes) = PLANES[plane];
        let [u, v, nrm] = axes;
        prop_assume!(offset.0.abs() + offset.1.abs() > 20);
        let s = start.map(|m| f64::from(m) / 1000.0);
        let (iu, iv) = (f64::from(offset.0) / 1000.0, f64::from(offset.1) / 1000.0);
        let centre = (s[u] + iu, s[v] + iv);
        let r = iu.hypot(iv);
        // The end on the circle, rounded to thousandths: within 1e-3 of it.
        let a = f64::from(end_angle) / 1000.0 * PI / 180.0;
        let mut e = s;
        e[u] = ((centre.0 + r * a.cos()) * 1000.0).round() / 1000.0;
        e[v] = ((centre.1 + r * a.sin()) * 1000.0).round() / 1000.0;
        e[nrm] = s[nrm] + f64::from(rise) / 1000.0;
        // Ends that differ by less than the rounding make a full circle or
        // nothing: not this test.
        prop_assume!((e[u] - s[u]).hypot(e[v] - s[v]) > 0.01);
        let letters = ['X', 'Y', 'Z'];
        let centre_letters = ['I', 'J', 'K'];
        let word = |k: usize, m: f64| format!("{}{}", letters[k], n((m * 1000.0).round() as i32));
        let src = format!(
            "G90 G21 G94 {code}\nG1 {} {} {} F1000\n{} {} {} {} {}{} {}{}\nM30\n",
            word(0, s[0]), word(1, s[1]), word(2, s[2]),
            if clockwise { "G2" } else { "G3" },
            word(0, e[0]), word(1, e[1]), word(2, e[2]),
            centre_letters[u], n(offset.0), centre_letters[v], n(offset.1),
        );
        let mut settings = Settings::default();
        settings.initial.position = [Some(s[0]), Some(s[1]), Some(s[2]), Some(0.0), Some(0.0)];
        settings.tol = tol;
        settings.max_poses_per_segment = 1_000_000;
        let doc = document(&src, &settings);
        let arc: Vec<&SegmentOut> = doc.segments.iter().filter(|g| g.line == 2).collect();
        prop_assert_eq!(arc.len(), 1, "{:?}", doc.skipped);
        let tips = poses(&arc[0].tip);
        check_arc(&tips, axes, centre, s, e, clockwise, tol);
    }

    /// G2/G3 with R: R > 0 the short way (at most half a turn), R < 0 the
    /// long way, every pose at |R| from a centre on the bisector of the chord.
    #[test]
    fn arcs_with_a_radius(
        clockwise: bool,
        long: bool,
        chord in 1_000i32..80_000,
        extra in 0i32..50_000,
        start in (-50_000i32..50_000, -50_000i32..50_000),
        direction in 0u32..360,
    ) {
        let s = [f64::from(start.0) / 1000.0, f64::from(start.1) / 1000.0, 0.0];
        let a = f64::from(direction).to_radians();
        let d = f64::from(chord) / 1000.0;
        let e = [
            ((s[0] + d * a.cos()) * 1000.0).round() / 1000.0,
            ((s[1] + d * a.sin()) * 1000.0).round() / 1000.0,
            0.0,
        ];
        let d = (e[0] - s[0]).hypot(e[1] - s[1]);
        // Half the chord, rounded up to thousandths, plus some.
        let r_milli = ((d / 2.0) * 1000.0).ceil() as i32 + extra;
        let r = f64::from(r_milli) / 1000.0;
        let src = format!(
            "G90 G21 G94 G17\nG1 X{} Y{} Z0 F1000\n{} X{} Y{} R{}\nM30\n",
            n(start.0), n(start.1),
            if clockwise { "G2" } else { "G3" },
            n((e[0] * 1000.0).round() as i32), n((e[1] * 1000.0).round() as i32),
            n(if long { -r_milli } else { r_milli }),
        );
        let mut settings = Settings::default();
        settings.initial.position = [Some(s[0]), Some(s[1]), Some(0.0), Some(0.0), Some(0.0)];
        let doc = document(&src, &settings);
        let arc: Vec<&SegmentOut> = doc.segments.iter().filter(|g| g.line == 2).collect();
        prop_assert_eq!(arc.len(), 1, "{:?}", doc.skipped);
        let tips = poses(&arc[0].tip);
        // The centre: on the bisector, at sqrt(r² - d²/4) from the middle,
        // on the side the direction and the sign of R give.
        let h = (r * r - d * d / 4.0).max(0.0).sqrt();
        let (nu, nv) = (-(e[1] - s[1]) / d, (e[0] - s[0]) / d);
        let side = if clockwise { -1.0 } else { 1.0 } * if long { -1.0 } else { 1.0 };
        let centre = ((s[0] + e[0]) / 2.0 + side * h * nu, (s[1] + e[1]) / 2.0 + side * h * nv);
        let sweep = check_arc(&tips, [0, 1, 2], centre, s, e, clockwise, settings.tol);
        let slack = 1e-6;
        if long {
            prop_assert!(sweep >= PI - slack, "R<0 gave {sweep}");
        } else {
            prop_assert!(sweep <= PI + slack, "R>0 gave {sweep}");
        }
    }

    /// G0 as a dogleg: every axis starts at once, moves one way at its own
    /// rate and stops for good when it arrives; the move ends where it says.
    #[test]
    fn dogleg_rapids(
        from in prop::array::uniform3(-200_000i32..200_000),
        to in prop::array::uniform3(-200_000i32..200_000),
        rates in prop::array::uniform3(1_000u32..50_000),
    ) {
        let f = from.map(|m| f64::from(m) / 1000.0);
        let t = to.map(|m| f64::from(m) / 1000.0);
        let rate = rates.map(f64::from);
        let mut settings: Settings = serde_json::from_value(serde_json::json!({
            "rapid": {
                "type": "Dogleg",
                "rates": [rate[0], rate[1], rate[2], 1000, 1000],
                "tcp": false
            }
        }))
        .unwrap();
        settings.initial.position = [Some(f[0]), Some(f[1]), Some(f[2]), Some(0.0), Some(0.0)];
        let src = format!(
            "G90 G21\nG0 X{} Y{} Z{}\nM30\n",
            n(to[0]), n(to[1]), n(to[2])
        );
        let doc = document(&src, &settings);
        let moved = (0..3).any(|k| (t[k] - f[k]).abs() > settings.min_move);
        let segs: Vec<&SegmentOut> = doc.segments.iter().filter(|g| g.line == 1).collect();
        prop_assert_eq!(segs.len(), usize::from(moved));
        if !moved {
            return Ok(());
        }
        let m = poses(&segs[0].machine);
        let same = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() <= 1e-9);
        prop_assert!(same(m[0], f) && same(*m.last().unwrap(), t), "{:?}", m);
        let mut stopped = [false; 3];
        let mut elapsed = 0.0;
        for w in m.windows(2) {
            // The time of this piece, from any axis that moves in it.
            let mut dt = None;
            for k in 0..3 {
                let step = w[1][k] - w[0][k];
                if step.abs() <= 1e-9 {
                    // Not moving: it has arrived, or it never had to move.
                    let arrived = (w[0][k] - t[k]).abs() <= 1e-9;
                    prop_assert!(arrived, "axis {k} paused on the way");
                    stopped[k] = true;
                    continue;
                }
                prop_assert!(!stopped[k], "axis {k} moved again after it stopped");
                prop_assert!(step.signum() == (t[k] - f[k]).signum(), "axis {k} turned back");
                let piece = step.abs() / rate[k];
                match dt {
                    None => dt = Some(piece),
                    Some(d) => prop_assert!(
                        (piece - d).abs() <= 1e-9 * d.max(1e-6),
                        "axis {k} not at its rate: {piece} vs {d}"
                    ),
                }
            }
            elapsed += dt.unwrap_or(0.0);
        }
        // The move takes as long as the slowest axis needs: time-optimal.
        let slowest = (0..3).map(|k| (t[k] - f[k]).abs() / rate[k]).fold(0.0, f64::max);
        prop_assert!((elapsed - slowest).abs() <= 1e-9 * slowest.max(1e-6));
    }
}
