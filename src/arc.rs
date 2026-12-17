//! G2/G3 arcs: centre from I J K or R, chords, helical arcs.

use crate::geom::V3;
use crate::words::{Words, xyz};
use nclex::modal::Plane;
use std::f64::consts::TAU;

/// Why an arc cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArcError {
    /// Neither R nor the I/J/K of the arc plane.
    NoCentre,
    /// R is less than half the chord (or start equals end with R).
    RadiusTooSmall,
    /// At this tolerance more points than `max_points` are needed.
    TooManyPoints { needed: usize },
}

/// Arc words and thresholds from the settings.
pub(crate) struct ArcRules {
    /// Centre letters for axes X Y Z.
    pub centre: [char; 3],
    pub radius: char,
    pub absolute_centres: bool,
    /// Largest deviation of a chord from the arc.
    pub tol: f64,
    /// How much R may be less than half the chord.
    pub radius_tolerance: f64,
    /// Radius and chord below this count as zero.
    pub min_move: f64,
    pub max_points: usize,
}

pub(crate) struct ArcMove {
    pub plane: Plane,
    pub clockwise: bool,
    pub start: V3,
    pub end: V3,
    /// Added to centre words given absolutely: the work coordinate shift.
    pub centre_shift: V3,
}

impl ArcMove {
    /// Arc points in program coordinates, from start to end; chords deviate
    /// from the arc by at most `rules.tol`.
    pub fn points(&self, w: &Words, rules: &ArcRules) -> Result<Vec<V3>, ArcError> {
        let [u, v, n] = self.plane.axes().map(xyz);
        let centre_word = |axis: usize| rules.centre[axis];
        let (s, e) = (self.start, self.end);
        let (su, sv, eu, ev) = (s[u], s[v], e[u], e[v]);

        let (cu, cv) = if let Some(r) = w.get(rules.radius) {
            centre_from_radius((su, sv), (eu, ev), r, self.clockwise, rules)
                .ok_or(ArcError::RadiusTooSmall)?
        } else {
            let iu = w.get(centre_word(u));
            let iv = w.get(centre_word(v));
            if iu.is_none() && iv.is_none() {
                return Err(ArcError::NoCentre);
            }
            if rules.absolute_centres {
                let o = self.centre_shift;
                (iu.map_or(su, |c| c + o[u]), iv.map_or(sv, |c| c + o[v]))
            } else {
                (su + iu.unwrap_or(0.0), sv + iv.unwrap_or(0.0))
            }
        };

        let r = (su - cu).hypot(sv - cv);
        if r < rules.min_move {
            return Ok(vec![s, e]);
        }
        let a0 = (sv - cv).atan2(su - cu);
        let a1 = (ev - cv).atan2(eu - cu);
        let mut sweep = if self.clockwise { a0 - a1 } else { a1 - a0 }.rem_euclid(TAU);
        if sweep < 1e-12 {
            sweep = TAU; // start equals end: a full circle
        }
        let signed = if self.clockwise { -sweep } else { sweep };

        let step = 2.0 * (1.0 - rules.tol / r).clamp(-1.0, 1.0).acos();
        let needed = if step > 0.0 {
            (sweep / step).ceil().max(1.0)
        } else {
            f64::INFINITY
        };
        // One more point than pieces.
        if needed + 1.0 > rules.max_points as f64 {
            return Err(ArcError::TooManyPoints {
                needed: if needed.is_finite() {
                    needed as usize + 1
                } else {
                    usize::MAX
                },
            });
        }
        let count = needed as usize;

        let mut pts = Vec::with_capacity(count + 1);
        pts.push(s);
        for k in 1..count {
            let f = k as f64 / count as f64;
            let a = a0 + signed * f;
            let mut p = [0.0; 3];
            p[u] = cu + r * a.cos();
            p[v] = cv + r * a.sin();
            p[n] = s[n] + (e[n] - s[n]) * f; // helical arc
            pts.push(p);
        }
        pts.push(e);
        Ok(pts)
    }
}

/// Arc centre from the radius: `R > 0` gives an arc of at most 180 deg, `R < 0` more.
fn centre_from_radius(
    (su, sv): (f64, f64),
    (eu, ev): (f64, f64),
    r: f64,
    clockwise: bool,
    rules: &ArcRules,
) -> Option<(f64, f64)> {
    let (du, dv) = (eu - su, ev - sv);
    let d = du.hypot(dv);
    if d < rules.min_move || r.abs() * 2.0 < d - 2.0 * rules.radius_tolerance {
        return None;
    }
    let h = (r * r - d * d / 4.0).max(0.0).sqrt();
    let (nu, nv) = (-dv / d, du / d);
    let side = if clockwise { -1.0 } else { 1.0 } * r.signum();
    Some((su + du / 2.0 + side * h * nu, sv + dv / 2.0 + side * h * nv))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: ArcRules = ArcRules {
        centre: ['I', 'J', 'K'],
        radius: 'R',
        absolute_centres: false,
        tol: 0.01,
        radius_tolerance: 1e-3,
        min_move: 1e-9,
        max_points: 100_000,
    };

    #[test]
    fn radius_sign_picks_short_or_long_arc() {
        let c = |r| centre_from_radius((0.0, 0.0), (10.0, 0.0), r, false, &RULES);
        // From (0,0) to (10,0) with radius 5: the centre is midway for either sign.
        let mid = c(5.0).unwrap();
        assert!((mid.0 - 5.0).abs() < 1e-9 && mid.1.abs() < 1e-9);
        // Radius 10: the short and long arcs are on opposite sides of the chord.
        assert!(c(10.0).unwrap().1 * c(-10.0).unwrap().1 < 0.0);
        // Radius below half the chord: no centre; within the tolerance: a centre.
        assert!(c(4.0).is_none());
        assert!(c(4.9995).is_some());
        let strict = ArcRules {
            radius_tolerance: 0.0,
            ..RULES
        };
        assert!(centre_from_radius((0.0, 0.0), (10.0, 0.0), 4.9995, false, &strict).is_none());
    }

    #[test]
    fn absolute_centre_words_are_shifted_like_the_ends() {
        // Program G3 X0 Y10. I0 J0 from X10. Y0 under a shift of X10.: in the
        // work system from (20, 0) to (10, 10) about (10, 0).
        let p = nclex::program::Program::new("G3X0Y10.I0J0", nclex::dialect::Dialect::fanuc_mill())
            .unwrap();
        let w = Words::of(&p.line(0).unwrap());
        let arc = ArcMove {
            plane: nclex::modal::Plane::XY,
            clockwise: false,
            start: [20.0, 0.0, 0.0],
            end: [10.0, 10.0, 0.0],
            centre_shift: [10.0, 0.0, 0.0],
        };
        let rules = ArcRules {
            absolute_centres: true,
            ..RULES
        };
        let points = arc.points(&w, &rules).unwrap();
        for q in &points {
            assert!(((q[0] - 10.0).hypot(q[1]) - 10.0).abs() < 1e-9, "{q:?}");
        }
        assert_eq!(points.last(), Some(&[10.0, 10.0, 0.0]));
    }
}
