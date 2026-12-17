//! Table-table machine: a rotary table sits on a tilting axis; the spindle is
//! fixed and always points along machine +Z.

use super::{Kinematics, Limits};
use crate::geom::{V3, Z, add, cross, dot, normalize, reject, rodrigues, sub};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A table rotary axis: direction (right-hand rule for a positive angle) and
/// a point on the axis, in machine coordinates at zero angles.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RotaryAxis {
    pub letter: char,
    pub dir: V3,
    pub centre: V3,
}

impl RotaryAxis {
    fn rotate_vec(&self, v: V3, degrees: f64) -> V3 {
        rodrigues(v, normalize(self.dir), degrees.to_radians())
    }

    fn rotate_point(&self, p: V3, degrees: f64) -> V3 {
        add(self.centre, self.rotate_vec(sub(p, self.centre), degrees))
    }
}

/// Table-table machine: the rotary table `rotary` sits on the tilt axis `tilt`.
///
/// Closed-form inverse kinematics needs the rotary axis at zero tilt to be
/// parallel to the spindle (Z) and the tilt axis to be perpendicular to it;
/// [`validate`](Kinematics::validate) checks this.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TableTable {
    pub tilt: RotaryAxis,
    pub rotary: RotaryAxis,
    /// Tilt axis limits, degrees.
    pub tilt_range: (f64, f64),
    /// Rotary axis limits, degrees; `None` means unlimited.
    #[serde(default)]
    pub rotary_range: Option<(f64, f64)>,
    /// X Y Z travel in machine coordinates.
    pub travel: [(f64, f64); 3],
}

impl Default for TableTable {
    fn default() -> Self {
        Self::DOOSAN_DVF_5000
    }
}

impl TableTable {
    /// Doosan DVF 5000, after the SolidCAM file `Doosan_DVF_5000.vmid`: B about
    /// -Y (centre Z=50), C about -Z. The centres matter only for blocks without
    /// TCP; with TCP only the axis directions matter.
    pub const DOOSAN_DVF_5000: Self = Self {
        tilt: RotaryAxis {
            letter: 'B',
            dir: [0.0, -1.0, 0.0],
            centre: [0.0, 0.0, 50.0],
        },
        rotary: RotaryAxis {
            letter: 'C',
            dir: [0.0, 0.0, -1.0],
            centre: [0.0, 0.0, 0.0],
        },
        tilt_range: (-30.0, 110.0),
        rotary_range: None,
        travel: [(-350.0, 275.0), (-225.0, 225.0), (-400.0, 0.0)],
    };
}

impl Kinematics for TableTable {
    fn letters(&self) -> [Option<char>; 2] {
        [Some(self.tilt.letter), Some(self.rotary.letter)]
    }

    fn limits(&self) -> Limits {
        Limits {
            tilt: self.tilt_range,
            rotary: self.rotary_range,
            travel: self.travel,
        }
    }

    /// The part rotates, the spindle does not: the axis is machine +Z rotated
    /// back into part coordinates.
    fn tool_axis(&self, [tilt, rotary]: [f64; 2]) -> V3 {
        let v = self.tilt.rotate_vec(Z, -tilt);
        self.rotary.rotate_vec(v, -rotary)
    }

    fn part_to_machine(&self, p: V3, [tilt, rotary]: [f64; 2]) -> V3 {
        let q = self.rotary.rotate_point(p, rotary);
        self.tilt.rotate_point(q, tilt)
    }

    fn machine_to_part(&self, p: V3, [tilt, rotary]: [f64; 2]) -> V3 {
        let q = self.tilt.rotate_point(p, -tilt);
        self.rotary.rotate_point(q, -rotary)
    }

    /// Of the two solutions (B, C) and (-B, C+-180 deg) the one within the limits
    /// and nearest to `near` is taken; C is chosen without a jump through 360.
    /// At the pole (axis along the rotary axis) C stays as in `near`.
    fn angles(&self, axis: V3, near: [f64; 2]) -> Option<[f64; 2]> {
        let k = normalize(self.rotary.dir);
        let zk = dot(Z, k);
        if zk.abs() < 1e-9 || !axis.iter().all(|v| v.is_finite()) {
            return None;
        }
        let axis = normalize(axis);
        let b = (dot(axis, k) / zk).clamp(-1.0, 1.0).acos().to_degrees();
        let mut best: Option<([f64; 2], f64)> = None;
        for tilt in [b, -b] {
            if tilt < self.tilt_range.0 - 1e-9 || tilt > self.tilt_range.1 + 1e-9 {
                continue;
            }
            let (u, w) = (reject(self.tool_axis([tilt, 0.0]), k), reject(axis, k));
            let c = if dot(u, u) < 1e-18 || dot(w, w) < 1e-18 {
                near[1]
            } else {
                // tool_axis([t, c]) rotates the axis by -c about k
                -dot(k, cross(u, w)).atan2(dot(u, w)).to_degrees()
            };
            let c = c + 360.0 * ((near[1] - c) / 360.0).round();
            if let Some((lo, hi)) = self.rotary_range
                && (c < lo || c > hi)
            {
                continue;
            }
            let cost = (tilt - near[0]).abs() + (c - near[1]).abs();
            if best.is_none_or(|(_, bc)| cost < bc) {
                best = Some(([tilt, c], cost));
            }
        }
        best.map(|(a, _)| a)
    }

    fn validate(&self) -> Result<(), String> {
        let finite = |v: &[f64]| v.iter().all(|x| x.is_finite());
        for (name, ax) in [("tilt", &self.tilt), ("rotary", &self.rotary)] {
            // Clashes with other program words are checked by
            // `GCode::validate`: syntax letters are not known here.
            if !ax.letter.is_ascii_uppercase() {
                return Err(format!(
                    "{name}.letter: '{}' - must be an uppercase Latin letter",
                    ax.letter
                ));
            }
            if !finite(&ax.dir) || !finite(&ax.centre) {
                return Err(format!("{name}: numbers must be finite"));
            }
            if dot(ax.dir, ax.dir) < 1e-12 {
                return Err(format!("{name}.dir: zero vector"));
            }
        }
        if self.tilt.letter == self.rotary.letter {
            return Err("tilt and rotary: same axis letters".into());
        }
        let (t, k) = (normalize(self.tilt.dir), normalize(self.rotary.dir));
        if dot(k, Z).abs() < 1.0 - 1e-9 {
            return Err("rotary.dir: the rotary axis must be parallel to Z".into());
        }
        if dot(t, Z).abs() > 1e-9 {
            return Err("tilt.dir: the tilt axis must be perpendicular to Z".into());
        }
        let range = |name: &str, (lo, hi): (f64, f64)| {
            if lo.is_finite() && hi.is_finite() && lo < hi {
                Ok(())
            } else {
                Err(format!("{name}: expected [min, max] with min < max"))
            }
        };
        range("tilt_range", self.tilt_range)?;
        if let Some(r) = self.rotary_range {
            range("rotary_range", r)?;
        }
        for (k, axis) in ['X', 'Y', 'Z'].into_iter().enumerate() {
            range(&format!("travel[{axis}]"), self.travel[k])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Frame;
    use crate::kinematics::check;
    use crate::testutil::close;

    const M: TableTable = TableTable::DOOSAN_DVF_5000;

    /// Table-table with axes A (about X) and C (about Z): another common layout.
    const AC: TableTable = TableTable {
        tilt: RotaryAxis {
            letter: 'A',
            dir: [1.0, 0.0, 0.0],
            centre: [0.0, 0.0, 80.0],
        },
        rotary: RotaryAxis {
            letter: 'C',
            dir: [0.0, 0.0, 1.0],
            centre: [10.0, -5.0, 0.0],
        },
        tilt_range: (-120.0, 30.0),
        rotary_range: Some((-360.0, 360.0)),
        travel: [(-500.0, 500.0), (-400.0, 400.0), (-500.0, 0.0)],
    };

    #[test]
    fn both_configurations_pass_the_common_checks() {
        check(&M).unwrap();
        check(&AC).unwrap();
    }

    #[test]
    fn tool_axis_of_dvf5000() {
        assert!(close(M.tool_axis([0.0, 0.0]), [0.0, 0.0, 1.0]));
        assert!(close(M.tool_axis([90.0, 0.0]), [1.0, 0.0, 0.0]));
        assert!(close(M.tool_axis([90.0, 90.0]), [0.0, 1.0, 0.0]));
        let (b, c) = (35f64, 120f64);
        let expected = [
            b.to_radians().sin() * c.to_radians().cos(),
            b.to_radians().sin() * c.to_radians().sin(),
            b.to_radians().cos(),
        ];
        assert!(close(M.tool_axis([b, c]), expected));
    }

    #[test]
    fn g68_2_frame_matches_rotary_position() {
        // B45 C90 and G68.2 I180 J45 K0 give the same tool axis.
        let frame = Frame::euler_zxz([0.0; 3], 180.0, 45.0, 0.0);
        assert!(close(frame.vector(Z), M.tool_axis([45.0, 90.0])));
    }

    #[test]
    fn inverse_kinematics_round_trip_and_branches() {
        for (b, c) in [(30.0, 45.0), (80.0, -170.0), (10.0, 725.0)] {
            let r = M.angles(M.tool_axis([b, c]), [b - 1.0, c + 2.0]).unwrap();
            assert!((r[0] - b).abs() < 1e-9 && (r[1] - c).abs() < 1e-9, "{r:?}");
        }
        // Near a negative tilt the B<0 branch without a C flip is chosen.
        let r = M.angles(M.tool_axis([-10.0, 0.0]), [-5.0, 0.0]).unwrap();
        assert!((r[0] + 10.0).abs() < 1e-9 && r[1].abs() < 1e-9, "{r:?}");
        // B-50 is outside -30..110: B+50 with C turned by 180 deg remains.
        let r = M.angles(M.tool_axis([-50.0, 0.0]), [-45.0, 0.0]).unwrap();
        assert!(
            (r[0] - 50.0).abs() < 1e-9 && (r[1].abs() - 180.0).abs() < 1e-9,
            "{r:?}"
        );
        // Pole: C stays as it was.
        let r = M.angles([0.0, 0.0, 1.0], [3.0, 77.0]).unwrap();
        assert!(r[0].abs() < 1e-9 && (r[1] - 77.0).abs() < 1e-9, "{r:?}");
        // An unreachable axis and a non-numeric axis have no solution.
        assert!(M.angles([0.0, 0.0, -1.0], [0.0, 0.0]).is_none());
        assert!(M.angles([f64::NAN, 0.0, 1.0], [0.0, 0.0]).is_none());
    }

    #[test]
    fn validation_rejects_shapes_the_formulas_do_not_cover() {
        let bad = |f: fn(&mut TableTable)| {
            let mut m = M;
            f(&mut m);
            m.validate().unwrap_err()
        };
        bad(|m| m.rotary.dir = [0.0, 1.0, 1.0]);
        bad(|m| m.tilt.dir = [0.0, 0.0, 1.0]);
        bad(|m| m.tilt.dir = [0.0; 3]);
        bad(|m| m.tilt.letter = 'x');
        bad(|m| m.rotary.letter = 'B');
        bad(|m| m.tilt_range = (110.0, -30.0));
        bad(|m| m.travel[1] = (f64::NAN, 1.0));
        bad(|m| m.rotary_range = Some((0.0, 0.0)));
        M.validate().unwrap();
    }

    #[test]
    fn machine_round_trips_through_json() {
        let text = serde_json::to_string(&M).unwrap();
        assert_eq!(serde_json::from_str::<TableTable>(&text).unwrap(), M);
    }
}
