//! Two-axis lathe: the part turns about Z, the tool moves in X (radius) and Z.
//! There are no rotary axes to position: the spindle turns, and the path is
//! the profile the tool tip follows in the XZ half-plane.

use super::{Kinematics, Limits};
use crate::geom::{V3, dist, dot, normalize};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Two-axis lathe (X and Z). Part coordinates: Z along the spindle, X the
/// radius; the tool tip is at `[radius, 0, z]`. Machine coordinates are the
/// same point: no rotary axis moves the part.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Lathe {
    /// X words (and their incremental address, `U`) give the diameter, as
    /// usual on a lathe (FANUC: diameter programming). Arc centres (`I`)
    /// and radii (`R`) are radii either way. False: X gives the radius.
    pub diameter: bool,
    /// Unit vector from the tool tip towards the tool holder, in part
    /// coordinates: what the output gives as the tool axis.
    pub tool_direction: V3,
    /// X (radius) and Z travel; `null` means not checked.
    pub travel: Option<[(f64, f64); 2]>,
}

impl Default for Lathe {
    fn default() -> Self {
        Self {
            diameter: true,
            tool_direction: [1.0, 0.0, 0.0],
            travel: None,
        }
    }
}

impl Kinematics for Lathe {
    fn letters(&self) -> [Option<char>; 2] {
        [None, None]
    }

    fn limits(&self) -> Limits {
        let open = (-f64::MAX, f64::MAX);
        let [x, z] = self.travel.unwrap_or([open, open]);
        Limits {
            tilt: (0.0, 0.0),
            rotary: Some((0.0, 0.0)),
            travel: [x, (0.0, 0.0), z],
        }
    }

    fn tool_axis(&self, _angles: [f64; 2]) -> V3 {
        normalize(self.tool_direction)
    }

    fn part_to_machine(&self, p: V3, _angles: [f64; 2]) -> V3 {
        p
    }

    fn machine_to_part(&self, p: V3, _angles: [f64; 2]) -> V3 {
        p
    }

    /// The tool axis never changes: only its own direction has angles.
    fn angles(&self, axis: V3, _near: [f64; 2]) -> Option<[f64; 2]> {
        if !axis.iter().all(|v| v.is_finite()) || dot(axis, axis) < 1e-18 {
            return None;
        }
        (dist(normalize(axis), self.tool_axis([0.0; 2])) < 1e-9).then_some([0.0, 0.0])
    }

    fn validate(&self) -> Result<(), String> {
        let d = self.tool_direction;
        if !d.iter().all(|v| v.is_finite()) || dot(d, d) < 1e-12 {
            return Err("tool_direction: must be a non-zero vector".into());
        }
        if let Some(travel) = self.travel {
            for (name, (lo, hi)) in ["X", "Z"].into_iter().zip(travel) {
                if !(lo.is_finite() && hi.is_finite() && lo < hi) {
                    return Err(format!("travel {name}: needs finite limits, low < high"));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinematics::check;

    #[test]
    fn a_lathe_passes_the_common_checks() {
        check(&Lathe::default()).unwrap();
        let bad = Lathe {
            tool_direction: [0.0; 3],
            ..Lathe::default()
        };
        assert!(bad.validate().is_err());
        let bad = Lathe {
            travel: Some([(0.0, 100.0), (5.0, -5.0)]),
            ..Lathe::default()
        };
        assert!(bad.validate().unwrap_err().contains("travel Z"));
    }
}
