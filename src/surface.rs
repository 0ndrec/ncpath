//! Constant surface speed on a lathe (`G96`): the revolutions follow the
//! diameter, up to a limit.
//!
//! The control turns the spindle at `V / (pi D)`, with `V` the surface speed
//! `S` and `D` the diameter in its coordinates of the programmed point, and
//! at no more than the limit (`G50 S`). Under feed per revolution the feed
//! follows the revolutions, so a facing cut speeds up towards the centre
//! until the limit. Its time is an integral, computed exactly here for each
//! straight step.

use crate::geom::{V3, dist};

/// The revolutions as a function of X, where the limit is known.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceLaw {
    /// Revolutions per minute times the radius: `V / (2 pi)`, in path units
    /// per minute; greater than zero.
    pub reach: f64,
    /// The most revolutions per minute; greater than zero.
    pub limit: f64,
    /// Where the control's X0 is on the path's X axis.
    pub zero: f64,
}

impl SurfaceLaw {
    /// The radius in and below which the limit holds.
    fn corner(&self) -> f64 {
        self.reach / self.limit
    }

    /// The revolutions per minute at path X `x`. `None` beyond the centre
    /// (X below 0) where the limit does not hold: what controls do there
    /// is not assumed. Within the limit both sides turn at it.
    pub fn rpm(&self, x: f64) -> Option<f64> {
        let r = x - self.zero;
        if r.abs() <= self.corner() {
            Some(self.limit)
        } else if r > 0.0 {
            Some(self.reach / r)
        } else {
            None
        }
    }

    /// The most revolutions in the straight step between two X.
    pub fn peak(&self, a: f64, b: f64) -> Option<f64> {
        let (a, b) = (self.rpm(a)?, self.rpm(b)?);
        // Both ends are known: a step past the centre has the limit at the
        // far end, and otherwise the revolutions only grow or only fall.
        Some(a.max(b))
    }

    /// The minutes the straight step from `a` to `b` takes at `per_rev`
    /// (greater than zero): the integral of `ds / (per_rev * rpm)`.
    pub fn minutes(&self, a: V3, b: V3, per_rev: f64) -> Option<f64> {
        let (x0, x1) = (a[0] - self.zero, b[0] - self.zero);
        self.rpm(a[0])?;
        self.rpm(b[0])?;
        let length = dist(a, b);
        let (lo, hi) = (x0.min(x1), x0.max(x1));
        let corner = self.corner();
        // Minutes per revolution, averaged over X: 1/limit up to the corner,
        // and r/reach, linear in r, beyond it.
        let capped = 1.0 / self.limit;
        let mean = if hi <= corner {
            capped
        } else if lo >= corner {
            (lo + hi) / 2.0 / self.reach
        } else {
            let (inside, outside) = (corner - lo, hi - corner);
            (inside * capped + outside * (corner + hi) / 2.0 / self.reach) / (hi - lo)
        };
        Some(length * mean / per_rev)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// 100 m/min, 2000 rpm at most: the limit holds up to a radius of
    /// 100000 / (2 pi 2000) = 7.957747 mm.
    const LAW: SurfaceLaw = SurfaceLaw {
        reach: 100_000.0 / (2.0 * PI),
        limit: 2000.0,
        zero: 0.0,
    };

    fn near(a: Option<f64>, b: f64) {
        let a = a.unwrap();
        assert!((a - b).abs() <= 1e-9 * b.abs().max(1e-9), "{a} is not {b}");
    }

    #[test]
    fn the_revolutions_follow_the_diameter_up_to_the_limit() {
        // D100: 100000 / (pi 100) = 318.309886 rpm.
        near(LAW.rpm(50.0), 318.309_886_183_790_7);
        near(LAW.rpm(25.0), 636.619_772_367_581_4);
        near(LAW.rpm(5.0), 2000.0);
        near(LAW.rpm(0.0), 2000.0);
        near(LAW.rpm(-0.8), 2000.0);
        assert_eq!(LAW.rpm(-20.0), None);
        // The control's X0 elsewhere on the path.
        near(
            SurfaceLaw { zero: 10.0, ..LAW }.rpm(60.0),
            318.309_886_183_790_7,
        );
    }

    #[test]
    fn the_time_of_a_step_is_the_integral() {
        let at = |x: f64, z: f64| [x, 0.0, z];
        // Along Z: length / (f n).
        near(
            LAW.minutes(at(50.0, 0.0), at(50.0, -30.0), 0.2),
            30.0 / (0.2 * 318.309_886_183_790_7),
        );
        // Facing from r50 to r25, no limit reached: the integral of
        // 2 pi r / (V f) is pi (50^2 - 25^2) / (V f).
        let t = PI * (2500.0 - 625.0) / (100_000.0 * 0.2);
        near(LAW.minutes(at(50.0, 0.0), at(25.0, 0.0), 0.2), t);
        // To the centre: up to r7.957747 at the limit.
        let c: f64 = 100_000.0 / (2.0 * PI * 2000.0);
        let t = PI * (2500.0 - c * c) / (100_000.0 * 0.2) + c / (2000.0 * 0.2);
        near(LAW.minutes(at(50.0, 0.0), at(0.0, 0.0), 0.2), t);
        // And 0.8 past it.
        near(
            LAW.minutes(at(50.0, 0.0), at(-0.8, 0.0), 0.2),
            t + 0.8 / (2000.0 * 0.2),
        );
        assert_eq!(LAW.minutes(at(50.0, 0.0), at(-20.0, 0.0), 0.2), None);
    }

    proptest::proptest! {
        /// Against a sum of many short steps, in any direction.
        #[test]
        fn the_time_equals_a_sum_of_short_steps(
            x0 in -7.9f64..100.0, x1 in -7.9f64..100.0, z in -50.0f64..50.0,
        ) {
            const N: usize = 2000;
            let (a, b) = ([x0, 0.0, 0.0], [x1, 0.0, z]);
            let length = dist(a, b);
            let sum: f64 = (0..N)
                .map(|i| x0 + (x1 - x0) * (i as f64 + 0.5) / N as f64)
                .map(|x| length / N as f64 / (0.2 * LAW.rpm(x).unwrap()))
                .sum();
            let t = LAW.minutes(a, b, 0.2).unwrap();
            proptest::prop_assert!((t - sum).abs() <= 1e-6 * t.max(1e-9), "{t} {sum}");
            let back = LAW.minutes(b, a, 0.2).unwrap();
            proptest::prop_assert!((t - back).abs() <= 1e-12 * t.max(1e-9));
        }
    }
}
