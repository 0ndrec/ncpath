//! Kinematic analysis of the path: axis limits, pole, angle jumps, G68.2
//! agreement with B/C, dither, time and speeds.

use crate::geom::{dist, dot, sub};
use crate::kinematics::Kinematics;
use crate::path::{Kind, Mode, Segment, Toolpath};
use crate::settings::{Checks, Settings};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;

/// A problem found in the path. In JSON, an object with a `kind` field and
/// the variant's fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind")]
pub enum Issue {
    /// A rotary axis goes outside its limits.
    RotaryLimit {
        axis: char,
        value: f64,
        min: f64,
        max: f64,
    },
    /// A machine linear axis goes outside its travel (only with `work_offset` set).
    TravelLimit {
        axis: char,
        value: f64,
        min: f64,
        max: f64,
    },
    /// Pass near the pole: at |tilt| `tilt` the table turns by `swing`
    /// degrees in one block. `alternative`: the tilt may go negative, so this
    /// axis has a second solution without turning the table around.
    Pole {
        tilt: f64,
        swing: f64,
        alternative: bool,
    },
    /// Axis rotation in one block above `angle_change_limit`.
    AngleJump { axis: char, delta: f64 },
    /// The G68.2 tilted plane axis differs from the axis given by B/C.
    FrameMismatch { degrees: f64 },
    /// Axis speed above its limit.
    Speed { axis: char, speed: f64, max: f64 },
    /// Dither: the axis changes direction `reversals` times in a row by less
    /// than `amplitude` degrees (rounding noise in CAM or the post), up to and
    /// including line `until`.
    Dither {
        axis: char,
        reversals: usize,
        amplitude: f64,
        until: usize,
    },
    /// A preset (`G92`, `G50` on a lathe) given where the position of `axes`
    /// was unknown (after `G28`) begins a coordinate system of its own: the
    /// path after it is not placed relative to the path before.
    NewSystem { code: String, axes: Vec<char> },
    /// A lathe's tool table (`machine.tools`) is given and has no tool of
    /// this offset number: a simulator cannot draw the insert.
    ToolNotInTable { offset: i64 },
}

impl Issue {
    /// Short name for filters (same as the `kind` field in JSON).
    #[cfg(test)]
    pub fn code(&self) -> &'static str {
        match self {
            Issue::RotaryLimit { .. } => "RotaryLimit",
            Issue::TravelLimit { .. } => "TravelLimit",
            Issue::Pole { .. } => "Pole",
            Issue::AngleJump { .. } => "AngleJump",
            Issue::FrameMismatch { .. } => "FrameMismatch",
            Issue::Speed { .. } => "Speed",
            Issue::Dither { .. } => "Dither",
            Issue::NewSystem { .. } => "NewSystem",
            Issue::ToolNotInTable { .. } => "ToolNotInTable",
        }
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Issue::NewSystem { ref code, ref axes } => {
                let axes: String = axes.iter().collect();
                write!(
                    f,
                    "{code} where the position of {axes} is unknown begins a coordinate system \
                     of its own: the path after it is not placed relative to the path before"
                )
            }
            Issue::ToolNotInTable { offset } => {
                write!(
                    f,
                    "offset {offset} is not in the tool table (machine.tools)"
                )
            }
            Issue::RotaryLimit {
                axis,
                value,
                min,
                max,
            } => {
                write!(f, "{axis}{value:.3}° outside limits {min}..{max}°")
            }
            Issue::TravelLimit {
                axis,
                value,
                min,
                max,
            } => {
                write!(f, "machine {axis} {value:.3} outside travel {min}..{max}")
            }
            Issue::Pole {
                tilt,
                swing,
                alternative,
            } => {
                write!(
                    f,
                    "pole: at tilt {tilt:.2}° the table turns by {swing:.1}° in one block"
                )?;
                if alternative {
                    write!(f, "; a negative-tilt solution without the turn exists")?;
                }
                Ok(())
            }
            Issue::AngleJump { axis, delta } => {
                write!(f, "{axis} turns by {delta:.1}° in one block")
            }
            Issue::FrameMismatch { degrees } => {
                write!(
                    f,
                    "the G68.2 axis differs from the axis by machine angles by {degrees:.3}°"
                )
            }
            Issue::Speed { axis, speed, max } => {
                write!(f, "{axis}: {speed:.0} per minute, limit {max:.0}")
            }
            Issue::Dither {
                axis,
                reversals,
                amplitude,
                until,
            } => write!(
                f,
                "{axis} dithers: {reversals} direction changes smaller than {amplitude}°, until line {}",
                until + 1
            ),
        }
    }
}

/// A problem and the program line where it was found.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub line: usize,
    pub issue: Issue,
}

/// Time and speeds of one block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmentStats {
    /// Tool tip path length in part coordinates.
    pub length: f64,
    /// Block time from the feed, minutes, without acceleration and
    /// deceleration; `None` for G0 and an unknown feed.
    pub time: Option<f64>,
    /// Highest [tilt, rotary] speeds in the block, degrees per minute.
    pub rotary_speed: [f64; 2],
    /// Highest machine X Y Z speeds in the block, units per minute.
    pub linear_speed: [f64; 3],
}

/// Result of the path analysis.
#[derive(Debug, Clone)]
pub struct Analysis {
    /// One per block, in the order of `segments`.
    pub stats: Vec<SegmentStats>,
    pub findings: Vec<Finding>,
    pub cutting_length: f64,
    pub rapid_length: f64,
    /// Total time of cutting blocks, minutes.
    pub cutting_time: f64,
    /// Cutting blocks without a time, as their feed is unknown.
    pub untimed: usize,
    /// Tilt range the program uses, degrees.
    pub tilt_used: (f64, f64),
    /// Total table rotation, degrees.
    pub rotary_travel: f64,
    /// Highest [tilt, rotary] speeds and the line indices where they occur.
    pub max_rotary_speed: [(f64, usize); 2],
    /// Highest machine X Y Z speeds and line indices.
    pub max_linear_speed: [(f64, usize); 3],
}

/// Kinematic analysis: axis limits, pole, angle jumps, G68.2 agreement with
/// B/C, block times and axis speeds.
///
/// Time is computed like Fanuc under G94: with TCP the feed is the tip speed
/// (degrees per minute for a pure rotation); without TCP it is the combined
/// speed of all axes, with one degree counted as one millimetre.
pub fn analyze(tp: &Toolpath, settings: &Settings) -> Analysis {
    let mut a = analyze_segments(&tp.segments, settings);
    // First: they say how the path is to be read.
    let systems = tp.new_systems.iter().map(|n| Finding {
        line: n.line,
        issue: Issue::NewSystem {
            code: n.code.clone(),
            axes: n.axes.clone(),
        },
    });
    a.findings.splice(0..0, systems);
    // Each offset missing from a lathe's tool table, where it is first used.
    // Offset 0 cancels the offset: no tool is drawn from it.
    if let Some(l) = settings.machine.lathe()
        && !l.tools.is_empty()
    {
        let mut seen = Vec::new();
        for s in &tp.segments {
            if let Some(offset) = s.modal.length_offset
                && offset != 0
                && !seen.contains(&offset)
            {
                seen.push(offset);
                if !l.tools.iter().any(|t| i64::from(t.offset) == offset) {
                    a.findings.push(Finding {
                        line: s.line,
                        issue: Issue::ToolNotInTable { offset },
                    });
                }
            }
        }
    }
    a
}

/// [`analyze`] of the blocks alone.
fn analyze_segments(segments: &[Segment], settings: &Settings) -> Analysis {
    let m: &dyn Kinematics = &settings.machine;
    let lim = m.limits();
    let ch = &settings.checks;
    // A machine without rotary axes never turns them: no finding names one.
    let names = m.letters().map(|l| l.unwrap_or('-'));
    let mut a = Analysis {
        stats: Vec::with_capacity(segments.len()),
        findings: Vec::new(),
        cutting_length: 0.0,
        rapid_length: 0.0,
        cutting_time: 0.0,
        untimed: 0,
        tilt_used: (f64::INFINITY, f64::NEG_INFINITY),
        rotary_travel: 0.0,
        max_rotary_speed: [(0.0, 0); 2],
        max_linear_speed: [(0.0, 0); 3],
    };

    let eps = settings.min_move;
    let tol = ch.limit_tolerance;
    let linear = settings.gcode.linear_axes;
    a.findings.extend(dither(segments, ch, names, eps));

    for s in segments {
        let mut found = Vec::new();
        let (first, last) = (s.poses[0], s.poses[s.poses.len() - 1]);

        // Block steps: tip path, combined machine axis path, rotation.
        let steps: Vec<(f64, f64, f64)> = s
            .poses
            .windows(2)
            .map(|w| {
                let d = sub(w[1].machine, w[0].machine);
                let (db, dc) = (
                    w[1].rotary[0] - w[0].rotary[0],
                    w[1].rotary[1] - w[0].rotary[1],
                );
                (
                    dist(w[0].tip, w[1].tip),
                    (dot(d, d) + db * db + dc * dc).sqrt(),
                    db.abs().max(dc.abs()),
                )
            })
            .collect();
        let length: f64 = steps.iter().map(|x| x.0).sum();
        let weight = |x: &(f64, f64, f64)| match s.mode {
            Mode::Plain => x.1,
            _ if length > eps => x.0,
            _ => x.2,
        };
        let total: f64 = steps.iter().map(weight).sum();
        // Where the feed changes along the block, the minutes of each step.
        let varying: Option<Vec<f64>> = s.surface.and_then(|v| {
            let per_rev = v.per_rev.filter(|&f| f > 0.0)?;
            let steps = s.poses.windows(2);
            steps
                .map(|w| v.law.minutes(w[0].tip, w[1].tip, per_rev))
                .collect()
        });
        let time = match (s.kind, s.feed) {
            (Kind::Rapid, _) => None,
            (_, Some(_)) if varying.is_some() => varying.as_ref().map(|v| v.iter().sum()),
            (_, Some(f)) if f > 0.0 && total > 0.0 => Some(total / f),
            _ => None,
        };

        let mut stats = SegmentStats {
            length,
            time,
            rotary_speed: [0.0; 2],
            linear_speed: [0.0; 3],
        };
        if let Some(t) = time {
            for (w, x) in s.poses.windows(2).zip(&steps) {
                let dt = match s.surface.zip(varying.as_ref()) {
                    // The shortest time per length: the highest speed.
                    Some((v, _)) => {
                        let peak = v.law.peak(w[0].tip[0], w[1].tip[0]).unwrap_or(0.0);
                        weight(x) / (peak * v.per_rev.unwrap_or(0.0))
                    }
                    None => t * weight(x) / total,
                };
                if dt.is_nan() || dt <= 0.0 {
                    continue;
                }
                for k in 0..2 {
                    let v = (w[1].rotary[k] - w[0].rotary[k]).abs() / dt;
                    stats.rotary_speed[k] = stats.rotary_speed[k].max(v);
                }
                for k in 0..3 {
                    let v = (w[1].machine[k] - w[0].machine[k]).abs() / dt;
                    stats.linear_speed[k] = stats.linear_speed[k].max(v);
                }
            }
        }

        // Rotary axis limits.
        let range = |k: usize| {
            s.poses
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                    (lo.min(p.rotary[k]), hi.max(p.rotary[k]))
                })
        };
        let limits = [Some(lim.tilt), lim.rotary];
        for k in 0..2 {
            let (lo, hi) = range(k);
            if let Some((min, max)) = limits[k] {
                for value in [lo, hi] {
                    if value < min - tol || value > max + tol {
                        found.push(Issue::RotaryLimit {
                            axis: names[k],
                            value,
                            min,
                            max,
                        });
                        break;
                    }
                }
            }
        }
        let (tlo, thi) = range(0);
        a.tilt_used = (a.tilt_used.0.min(tlo), a.tilt_used.1.max(thi));

        // X Y Z travel, if the G54 position on the machine is known.
        if let Some(offset) = ch.work_offset {
            for (k, axis) in linear.into_iter().enumerate() {
                let (min, max) = lim.travel[k];
                let worst = s
                    .poses
                    .iter()
                    .map(|p| offset[k] + p.machine[k] + if k == 2 { ch.tool_length } else { 0.0 })
                    .find(|v| *v < min - tol || *v > max + tol);
                if let Some(value) = worst {
                    found.push(Issue::TravelLimit {
                        axis,
                        value,
                        min,
                        max,
                    });
                }
            }
        }

        // Pole and angle jumps per block.
        let delta = [
            last.rotary[0] - first.rotary[0],
            last.rotary[1] - first.rotary[1],
        ];
        let near_pole = s
            .poses
            .iter()
            .map(|p| p.rotary[0].abs())
            .fold(f64::INFINITY, f64::min);
        if near_pole <= ch.pole_zone && delta[1].abs() >= ch.pole_swing {
            found.push(Issue::Pole {
                tilt: near_pole,
                swing: delta[1].abs(),
                alternative: lim.tilt.0 < 0.0,
            });
        }
        for k in 0..2 {
            if delta[k].abs() > ch.angle_change_limit {
                found.push(Issue::AngleJump {
                    axis: names[k],
                    delta: delta[k].abs(),
                });
            }
        }

        // 3+2: the frame axis must match the axis given by the machine angles.
        if s.mode == Mode::Tilted {
            let by_angles = m.tool_axis(first.rotary);
            let degrees = dot(first.axis, by_angles)
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            if degrees > ch.frame_tolerance {
                found.push(Issue::FrameMismatch { degrees });
            }
        }

        // Speed limits.
        if let Some(max) = ch.max_rotary_speed {
            for k in 0..2 {
                if stats.rotary_speed[k] > max[k] {
                    found.push(Issue::Speed {
                        axis: names[k],
                        speed: stats.rotary_speed[k],
                        max: max[k],
                    });
                }
            }
        }
        if let Some(max) = ch.max_linear_speed {
            for (k, axis) in linear.into_iter().enumerate() {
                if stats.linear_speed[k] > max {
                    found.push(Issue::Speed {
                        axis,
                        speed: stats.linear_speed[k],
                        max,
                    });
                }
            }
        }

        // Totals.
        if s.kind == Kind::Rapid {
            a.rapid_length += length;
        } else {
            a.cutting_length += length;
            a.untimed += usize::from(time.is_none());
        }
        a.cutting_time += time.unwrap_or(0.0);
        a.rotary_travel += s
            .poses
            .windows(2)
            .map(|w| (w[1].rotary[1] - w[0].rotary[1]).abs())
            .sum::<f64>();
        for k in 0..2 {
            if faster(stats.rotary_speed[k], a.max_rotary_speed[k].0) {
                a.max_rotary_speed[k] = (stats.rotary_speed[k], s.line);
            }
        }
        for k in 0..3 {
            if faster(stats.linear_speed[k], a.max_linear_speed[k].0) {
                a.max_linear_speed[k] = (stats.linear_speed[k], s.line);
            }
        }
        a.findings.extend(found.into_iter().map(|issue| Finding {
            line: s.line,
            issue,
        }));
        a.stats.push(stats);
    }
    if !a.tilt_used.0.is_finite() {
        a.tilt_used = (0.0, 0.0);
    }
    a
}

/// Runs of small direction changes of the rotary axes. One finding per run:
/// on the first line of the run, with the number of changes and the last line.
fn dither(segments: &[Segment], ch: &Checks, names: [char; 2], eps: f64) -> Vec<Finding> {
    let mut out = Vec::new();
    for (k, &axis) in names.iter().enumerate() {
        // (start line, number of changes, last line), last non-zero change
        let mut run: Option<(usize, usize, usize)> = None;
        let mut prev: Option<f64> = None;
        let mut flush = |run: &mut Option<(usize, usize, usize)>| {
            if let Some((line, n, until)) = run.take()
                && n >= ch.dither_count
            {
                out.push(Finding {
                    line,
                    issue: Issue::Dither {
                        axis,
                        reversals: n,
                        amplitude: ch.dither_amplitude,
                        until,
                    },
                });
            }
        };
        for s in segments.iter().filter(|s| s.kind != Kind::Rapid) {
            let d = s.poses[s.poses.len() - 1].rotary[k] - s.poses[0].rotary[k];
            if d.abs() < eps {
                continue;
            }
            match prev {
                Some(p) if p * d < 0.0 && p.abs().max(d.abs()) < ch.dither_amplitude => {
                    let r = run.get_or_insert((s.line, 0, s.line));
                    r.1 += 1;
                    r.2 = s.line;
                }
                Some(_) if d.abs() >= ch.dither_amplitude => flush(&mut run),
                _ => {}
            }
            prev = Some(d);
        }
        flush(&mut run);
    }
    out.sort_by_key(|f| f.line);
    out
}

/// Whether `v` is over the greatest speed so far by more than a rounding
/// error: of blocks equally fast the first is named, on every platform.
fn faster(v: f64, max: f64) -> bool {
    v > max * (1.0 + 1e-12)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::run;

    #[test]
    fn a_rounding_error_is_not_faster() {
        assert!(!faster(700.000_000_000_000_1, 700.0));
        assert!(!faster(700.0, 700.0) && !faster(0.0, 0.0));
        assert!(faster(700.001, 700.0) && faster(1e-3, 0.0));
    }

    #[test]
    fn tools_missing_from_a_lathe_table_are_found_once() {
        use crate::kinematics::{Lathe, Machine, lathe::LatheTool};
        let mut s = Settings::default();
        s.dialect = crate::settings::DialectSource::Builtin("fanuc-turn".into());
        s.initial.position = [Some(100.0), None, Some(50.0), None, None];
        let tool = |offset| LatheTool {
            offset,
            tip: 3,
            nose_radius: 0.8,
            insert_angle: Some(80.0),
        };
        s.machine = Machine::Lathe(Lathe {
            tools: vec![tool(1)],
            ..Lathe::default()
        });
        let src = "T0101\nG0X20.Z2.\nT0505\nG0X30.\nX40.\nT0300\nG0X50.\nM30\n";
        let tp = crate::testutil::run_with(src, &s);
        let found: Vec<_> = analyze(&tp, &s)
            .findings
            .into_iter()
            .filter(|f| matches!(f.issue, Issue::ToolNotInTable { .. }))
            .collect();
        assert_eq!(
            found,
            [Finding {
                line: 3,
                issue: Issue::ToolNotInTable { offset: 5 }
            }]
        );
        // Without a table nothing is checked.
        s.machine = Machine::Lathe(Lathe::default());
        let tp = crate::testutil::run_with(src, &s);
        assert!(analyze(&tp, &s).findings.is_empty());
    }

    #[test]
    fn analysis_finds_pole_jump_limit_and_frame_mismatch() {
        let src = "G90G0G17\nG54\nG0X0Y0Z50.B0C0\nG43.4H1\n\
                   G1X-3.Y0Z30.B3.C180.F500\nX0Z30.B0C180.\nX3.Z30.B3.C0\n\
                   X3.Z30.B120.C0\nG49\nG69\nG0B45.C90.\nG68.2X0Y0Z0I0J45.K0\n\
                   G0X0Y0Z10.\nG1Z0F100\nG1X5.\nM30\n";
        let segs = run(src);
        let a = analyze_segments(&segs, &Settings::default());
        let has = |line: usize, f: fn(&Issue) -> bool| {
            a.findings.iter().any(|x| x.line == line && f(&x.issue))
        };
        assert!(has(6, |i| matches!(
            i,
            Issue::Pole {
                alternative: true,
                ..
            }
        )));
        assert!(has(6, |i| matches!(i, Issue::AngleJump { axis: 'C', .. })));
        assert!(has(7, |i| matches!(
            i,
            Issue::RotaryLimit { axis: 'B', .. }
        )));
        assert!(a.findings.iter().any(|x| matches!(
            x.issue,
            Issue::FrameMismatch { degrees } if (degrees - 90.0).abs() < 1e-6
        )));
    }

    #[test]
    fn time_and_speeds_follow_feed() {
        let segs = run("G90G0G17\nG54\nG0X0Y0Z0B20.C0\nG43.4H1\nG1X10.C10.F100\nM30\n");
        let a = analyze_segments(&segs, &Settings::default());
        let st = a.stats.last().unwrap();
        assert!((st.time.unwrap() - 0.1).abs() < 1e-12);
        assert!((st.rotary_speed[1] - 100.0).abs() < 1e-9);
        assert!((a.cutting_time - 0.1).abs() < 1e-12);
        // Without TCP one degree counts as one millimetre: sqrt(10^2 + 10^2) / 100.
        let segs = run("G90G0G17\nG54\nG0X0Y0Z0B0C0\nG1X10.C10.F100\nM30\n");
        let st = analyze_segments(&segs, &Settings::default()).stats[0];
        assert!((st.time.unwrap() - 200f64.sqrt() / 100.0).abs() < 1e-9);
    }

    #[test]
    fn dither_of_rotary_axis_is_reported_once_per_run() {
        let mut src = String::from("G90G0G17\nG54\nG0X0Y0Z0B45.C0\nG43.4H1\nG1F800\n");
        for i in 1..=12 {
            let b = if i % 2 == 0 { "45." } else { "44.998" };
            src += &format!("X{i}.C{}.B{b}\n", i * 2);
        }
        src += "X20.C30.B60.\nM30\n";
        let a = analyze_segments(&run(&src), &Settings::default());
        let d: Vec<_> = a
            .findings
            .iter()
            .filter(|f| matches!(f.issue, Issue::Dither { .. }))
            .collect();
        assert_eq!(d.len(), 1, "{:?}", a.findings);
        assert!(
            matches!(
                d[0].issue,
                Issue::Dither {
                    axis: 'B',
                    reversals: 11,
                    ..
                }
            ),
            "{:?}",
            d[0]
        );
    }
}
