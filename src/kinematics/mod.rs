//! Machine kinematics: how the rotary axis angles relate part coordinates,
//! machine coordinates and the tool axis.
//!
//! Path building and analysis know the machine only through the
//! [`Kinematics`] trait. A new machine type (head-head, head-table) is a new
//! file implementing the trait plus a variant of [`Machine`]; the rest of the
//! code does not change. Every implementation must pass `check`, a common set
//! of properties (invertible transforms, inverse kinematics, unit axis).
//!
//! Conventions for all implementations:
//! - part coordinates are G54, fixed to the part;
//! - machine coordinates are the tool tip position along the machine X Y Z
//!   axes relative to the G54 origin at zero angles;
//! - angles `[tilt, rotary]` are in degrees; rotary is not wrapped to 0-360.

pub(crate) mod lathe;
mod table_table;

pub use lathe::Lathe;
pub use table_table::TableTable;

use crate::geom::V3;
#[cfg(test)]
use crate::geom::{dist, dot};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Machine axis limits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Tilt axis, degrees.
    pub tilt: (f64, f64),
    /// Rotary axis, degrees; `None` means unlimited.
    pub rotary: Option<(f64, f64)>,
    /// X Y Z travel in machine coordinates.
    pub travel: [(f64, f64); 3],
}

/// Kinematics of a machine with up to two rotary axes.
pub trait Kinematics {
    /// Axis letters in the program: [tilt, rotary]; `None` for an axis the
    /// machine does not have (a lathe has neither). An axis it lacks stays
    /// at angle 0.
    fn letters(&self) -> [Option<char>; 2];

    fn limits(&self) -> Limits;

    /// Unit tool axis (from the tip towards the spindle) in part coordinates.
    fn tool_axis(&self, angles: [f64; 2]) -> V3;

    /// Part point -> tool tip in machine coordinates.
    fn part_to_machine(&self, p: V3, angles: [f64; 2]) -> V3;

    /// Tool tip in machine coordinates -> part point. Inverse of
    /// [`part_to_machine`](Self::part_to_machine).
    fn machine_to_part(&self, p: V3, angles: [f64; 2]) -> V3;

    /// Inverse kinematics: angles within the axis limits that give `axis`,
    /// nearest to `near`. `None` if there are none.
    fn angles(&self, axis: V3, near: [f64; 2]) -> Option<[f64; 2]>;

    /// Checks the parameters: a description of the first error if the machine
    /// is set up so that the implementation's formulas do not apply.
    fn validate(&self) -> Result<(), String>;
}

/// The machine from the settings. In JSON, an object with a `type` field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type")]
pub enum Machine {
    /// Table-table: a rotary table on a tilting axis, fixed spindle.
    TableTable(TableTable),
    /// Two-axis lathe (X and Z): needs a turning dialect such as
    /// `fanuc-turn`.
    Lathe(Lathe),
}

impl Default for Machine {
    fn default() -> Self {
        Machine::TableTable(TableTable::DOOSAN_DVF_5000)
    }
}

impl Machine {
    fn inner(&self) -> &dyn Kinematics {
        match self {
            Machine::TableTable(m) => m,
            Machine::Lathe(m) => m,
        }
    }

    /// The lathe, if the machine is one.
    pub fn lathe(&self) -> Option<&Lathe> {
        match self {
            Machine::Lathe(l) => Some(l),
            _ => None,
        }
    }
}

impl Kinematics for Machine {
    fn letters(&self) -> [Option<char>; 2] {
        self.inner().letters()
    }
    fn limits(&self) -> Limits {
        self.inner().limits()
    }
    fn tool_axis(&self, angles: [f64; 2]) -> V3 {
        self.inner().tool_axis(angles)
    }
    fn part_to_machine(&self, p: V3, angles: [f64; 2]) -> V3 {
        self.inner().part_to_machine(p, angles)
    }
    fn machine_to_part(&self, p: V3, angles: [f64; 2]) -> V3 {
        self.inner().machine_to_part(p, angles)
    }
    fn angles(&self, axis: V3, near: [f64; 2]) -> Option<[f64; 2]> {
        self.inner().angles(axis, near)
    }
    fn validate(&self) -> Result<(), String> {
        self.inner().validate()
    }
}

/// Checks the properties every [`Kinematics`] implementation must have:
/// invertible point transforms, a unit tool axis, inverse kinematics that
/// agrees with forward kinematics within the axis limits. Returns a
/// description of the first violation.
#[cfg(test)]
pub fn check(k: &dyn Kinematics) -> Result<(), String> {
    k.validate()?;
    let lim = k.limits();
    let (lo, hi) = lim.tilt;
    let (rlo, rhi) = lim.rotary.unwrap_or((-720.0, 720.0));
    let points = [[0.0; 3], [12.0, -7.0, 3.0], [-150.0, 80.0, -40.0]];
    for i in 0..=8 {
        let tilt = lo + (hi - lo) * i as f64 / 8.0;
        for j in 0..=6 {
            let rot = rlo + (rhi - rlo) * j as f64 / 6.0;
            let a = [tilt, rot];
            let axis = k.tool_axis(a);
            if (dot(axis, axis) - 1.0).abs() > 1e-9 {
                return Err(format!("tool axis at {a:?} is not a unit vector: {axis:?}"));
            }
            for p in points {
                let back = k.machine_to_part(k.part_to_machine(p, a), a);
                if dist(back, p) > 1e-9 {
                    return Err(format!(
                        "machine_to_part is not the inverse of part_to_machine at {a:?}"
                    ));
                }
            }
            let near = [tilt + 0.5, rot - 0.5];
            let Some(r) = k.angles(axis, near) else {
                return Err(format!("no inverse kinematics for the axis at {a:?}"));
            };
            if dist(k.tool_axis(r), axis) > 1e-9 {
                return Err(format!(
                    "inverse kinematics at {a:?} gave {r:?} with a different axis"
                ));
            }
            if r[0] < lo - 1e-9 || r[0] > hi + 1e-9 {
                return Err(format!(
                    "inverse kinematics at {a:?} went outside the tilt limits"
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_machine_passes_the_common_checks() {
        check(&Machine::default()).unwrap();
    }

    #[test]
    fn machine_json_names_its_type() {
        let v = serde_json::to_value(Machine::default()).unwrap();
        assert_eq!(v["type"], "TableTable");
        let back: Machine = serde_json::from_value(v).unwrap();
        assert_eq!(back, Machine::default());
    }

    #[test]
    fn unknown_machine_type_is_an_error() {
        let mut v = serde_json::to_value(Machine::default()).unwrap();
        v["type"] = "HeadHead".into();
        assert!(serde_json::from_value::<Machine>(v).is_err());
    }
}
