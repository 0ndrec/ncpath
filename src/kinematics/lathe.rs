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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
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
    /// The most revolutions per minute the spindle turns at under constant
    /// surface speed (`G96`), whatever the program allows; `null`: not
    /// given, and only the program's own limit (`G50 S3000`) counts. With
    /// neither, the revolutions under `G96` are unknown: near the centre
    /// nothing says where they stop.
    pub max_spindle_speed: Option<f64>,
    /// How many of the lowest digits of a `T` word are the offset number
    /// (FANUC parameter 5002#0: 2, or 1), as `T0303` is tool 3 with offset
    /// 3. `null`: the dialect's, and 2 if it has none; 0: the whole word is
    /// the tool number.
    pub tool_offset_digits: Option<u8>,
    /// The tools by offset number, as the control's offset table gives
    /// them: what a simulator needs to draw the insert. Empty: not given,
    /// and not checked.
    pub tools: Vec<LatheTool>,
}

/// A turning tool, by the offset number its `T` word selects (`T0303`:
/// offset 3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LatheTool {
    /// The offset number.
    pub offset: u32,
    /// Imaginary tool tip number (FANUC tool nose direction), where the
    /// programmed point lies from the nose centre: 1 (+X +Z), 2 (+X -Z),
    /// 3 (-X -Z), 4 (-X +Z), the corner of the square around the nose, one
    /// nose radius along each axis; 5 (+Z), 6 (+X), 7 (-Z), 8 (-X), one
    /// nose radius along the axis; 0 and 9 the centre itself.
    pub tip: u8,
    /// Nose radius.
    pub nose_radius: f64,
    /// Included angle of the cutting corner, degrees (80, 55, 35 for
    /// rhombic inserts, 60 for a triangle, 90 for a square); `null` for a
    /// round insert or unknown. For drawing only.
    #[serde(default)]
    pub insert_angle: Option<f64>,
}

impl Default for Lathe {
    fn default() -> Self {
        Self {
            diameter: true,
            tool_direction: [1.0, 0.0, 0.0],
            travel: None,
            max_spindle_speed: None,
            tool_offset_digits: None,
            tools: Vec::new(),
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
        if let Some(n) = self.max_spindle_speed
            && !(n.is_finite() && n > 0.0)
        {
            return Err(format!(
                "max_spindle_speed: expected a finite number greater than zero, got {n}"
            ));
        }
        if let Some(n @ 4..) = self.tool_offset_digits {
            return Err(format!("tool_offset_digits: {n}, must be 0 to 3"));
        }
        for (i, t) in self.tools.iter().enumerate() {
            let at = format!("tools[{i}] (offset {})", t.offset);
            if t.tip > 9 {
                return Err(format!("{at}: tip {}, must be 0 to 9", t.tip));
            }
            if !(t.nose_radius.is_finite() && t.nose_radius >= 0.0) {
                return Err(format!("{at}: nose_radius must be finite and not negative"));
            }
            if t.insert_angle.is_some_and(|a| !(a > 0.0 && a <= 180.0)) {
                return Err(format!(
                    "{at}: insert_angle must be above 0 and at most 180"
                ));
            }
            if self.tools[..i].iter().any(|o| o.offset == t.offset) {
                return Err(format!("{at}: offset given twice"));
            }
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
        let bad = Lathe {
            max_spindle_speed: Some(0.0),
            ..Lathe::default()
        };
        assert!(bad.validate().unwrap_err().contains("max_spindle_speed"));
        let tool = |offset, tip| LatheTool {
            offset,
            tip,
            nose_radius: 0.4,
            insert_angle: Some(55.0),
        };
        let mut l = Lathe {
            tools: vec![tool(1, 3), tool(2, 2)],
            ..Lathe::default()
        };
        l.validate().unwrap();
        l.tools.push(tool(1, 3));
        assert!(l.validate().unwrap_err().contains("offset given twice"));
        l.tools = vec![tool(1, 10)];
        assert!(l.validate().unwrap_err().contains("tip 10"));
        l.tools = vec![LatheTool {
            nose_radius: -0.1,
            ..tool(1, 3)
        }];
        assert!(l.validate().unwrap_err().contains("nose_radius"));
    }
}
