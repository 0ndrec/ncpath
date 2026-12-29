//! Build parameters and check thresholds. Read from JSON: missing fields take
//! their defaults, unknown ones are errors (so a typo cannot pass silently).
//! Settings are checked by [`Settings::validate`] before building.

use crate::diagnostics::DiagnosticSettings;
use crate::gcode::GCode;
use crate::geom::V3;
use crate::kinematics::{Kinematics, Machine};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Build parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// The nclex dialect the program is parsed with.
    pub dialect: DialectSource,
    /// Which codes mean what, and which letters carry which words.
    pub gcode: GCode,
    /// Machine state before the first line.
    pub initial: Initial,
    /// Largest deviation of a chord from an arc, in program units.
    pub tol: f64,
    /// Angle step of the rotary axes, degrees: a block that turns the axes
    /// gets one pose per step.
    pub angle_step: f64,
    /// How much R may be less than half the chord before the arc counts as
    /// impossible, in program units.
    pub arc_radius_tolerance: f64,
    /// A block in which neither the tip, nor the axis, nor the angles moved by
    /// more than this is not output.
    pub min_move: f64,
    /// Largest number of poses in a block. A block that needs more at these
    /// `tol` and `angle_step` is not built (reason `TooManyPoses`).
    pub max_poses_per_segment: usize,
    /// How G0 is built.
    pub rapid: Rapid,
    pub machine: Machine,
    /// Check thresholds for [`analyze`](crate::analysis::analyze).
    pub checks: Checks,
    /// Which of nclex's lint diagnostics to report.
    pub diagnostics: DiagnosticSettings,
}

impl Settings {
    /// The machine is a lathe that reads X as a diameter.
    pub fn x_diameter(&self) -> bool {
        self.machine.lathe().is_some_and(|l| l.diameter)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dialect: DialectSource::default(),
            gcode: GCode::default(),
            initial: Initial::default(),
            tol: 0.01,
            angle_step: 1.0,
            arc_radius_tolerance: 5e-4,
            min_move: 1e-9,
            max_poses_per_segment: 100_000,
            rapid: Rapid::Linear {},
            machine: Machine::default(),
            checks: Checks::default(),
            diagnostics: DiagnosticSettings::default(),
        }
    }
}

/// Where to take the nclex dialect from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DialectSource {
    /// Built-in: `fanuc-mill`, `fanuc-turn`, `haas-mill`, `siemens-iso`,
    /// `generic-iso`.
    Builtin(String),
    /// An nclex dialect file in JSON. A relative path in a settings file is
    /// resolved against that file's directory.
    File(PathBuf),
}

impl Default for DialectSource {
    fn default() -> Self {
        DialectSource::Builtin("fanuc-mill".into())
    }
}

/// Machine state before the first program line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Initial {
    /// Work coordinate system.
    pub wcs: String,
    /// Axis positions [X, Y, Z, tilt, rotary] in program coordinates;
    /// `null` means unknown (the first move along such an axis is not built).
    pub position: [Option<f64>; 5],
    /// Axes the program never mentions stand at 0 (typical for three-axis
    /// programs). If false, they are unknown.
    pub unused_axes_zero: bool,
    /// Work offsets as set on the control, by system (`"G54"`, `"G55"`,
    /// `"G54.1 P3"`): `[X, Y, Z, tilt, rotary]` in machine coordinates, in
    /// the units of the path; `null` is unknown. A block in a system is
    /// drawn in `G54`'s coordinates where the difference to `G54` is known.
    pub work_offsets: std::collections::BTreeMap<String, [Option<f64>; 5]>,
}

impl Default for Initial {
    fn default() -> Self {
        Self {
            wcs: "G54".into(),
            position: [None; 5],
            unused_axes_zero: true,
            work_offsets: std::collections::BTreeMap::new(),
        }
    }
}

/// The G0 path. In JSON, an object with a `type` field.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum Rapid {
    /// A straight line in program coordinates (like G1).
    Linear {},
    /// Dogleg: each machine axis moves at its own rapid rate and stops when it
    /// arrives (Fanuc: non-linear positioning). No acceleration or
    /// deceleration.
    Dogleg {
        /// Rapid rates [X, Y, Z, tilt, rotary]: units and degrees per minute,
        /// all greater than zero.
        rates: [f64; 5],
        /// Use the dogleg under TCP too (G43.4/G43.5). Off by default: many
        /// controls move G0 along a straight tip line under TCP.
        #[serde(default)]
        tcp: bool,
    },
}

/// Check thresholds. Defaults come from `Doosan_DVF_5000.vmid` where it has
/// them; it does not give speed limits or where G54 is on the machine, so
/// those checks are off until filled in.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Checks {
    /// Pole zone: |tilt| at most this, degrees.
    pub pole_zone: f64,
    /// Rotation per block within the pole zone that is a problem, degrees.
    pub pole_swing: f64,
    /// Largest axis rotation per block (`AngleChangeLimit` in .vmid), degrees.
    pub angle_change_limit: f64,
    /// Tolerance between the tilted plane axis and the axis from the angles, degrees.
    pub frame_tolerance: f64,
    /// Swing below which a rotary axis direction change counts as dither,
    /// degrees.
    pub dither_amplitude: f64,
    /// How many such changes in a row are a problem.
    pub dither_count: usize,
    /// Speed limits [tilt, rotary], degrees per minute.
    pub max_rotary_speed: Option<[f64; 2]>,
    /// Speed limit of the machine linear axes, units per minute.
    pub max_linear_speed: Option<f64>,
    /// G54 origin in machine coordinates: needed to check X Y Z travel.
    pub work_offset: Option<V3>,
    /// Tool length: added to machine Z when checking travel.
    pub tool_length: f64,
    /// How far an axis may go past its limit before it is a problem
    /// (degrees for rotary axes, units for linear ones).
    pub limit_tolerance: f64,
}

impl Default for Checks {
    fn default() -> Self {
        Self {
            pole_zone: 5.0,
            pole_swing: 20.0,
            angle_change_limit: 130.0,
            frame_tolerance: 0.01,
            dither_amplitude: 0.01,
            dither_count: 5,
            max_rotary_speed: None,
            max_linear_speed: None,
            work_offset: None,
            tool_length: 0.0,
            limit_tolerance: 1e-6,
        }
    }
}

/// Every number in the settings is 0 or at least this large in magnitude.
/// With [`MAX_MAGNITUDE`] and nclex's limit of 18 digits on program numbers,
/// every length, time and speed computed stays finite.
pub const MIN_MAGNITUDE: f64 = 1e-9;
/// Every number in the settings is at most this large in magnitude.
pub const MAX_MAGNITUDE: f64 = 1e9;

/// Finds a number outside [`MIN_MAGNITUDE`]..=[`MAX_MAGNITUDE`] (other than
/// 0), and names where it is.
fn out_of_range(v: &serde_json::Value, path: &str) -> Option<String> {
    use serde_json::Value;
    match v {
        Value::Number(n) => {
            let x = n.as_f64()?.abs();
            (x != 0.0 && !(MIN_MAGNITUDE..=MAX_MAGNITUDE).contains(&x)).then(|| {
                format!(
                    "{path}: {n} is out of range: numbers in the settings are 0 or \
                     between {MIN_MAGNITUDE:e} and {MAX_MAGNITUDE:e} in magnitude"
                )
            })
        }
        Value::Array(a) => a
            .iter()
            .enumerate()
            .find_map(|(k, x)| out_of_range(x, &format!("{path}[{k}]"))),
        Value::Object(o) => o.iter().find_map(|(k, x)| {
            let path = if path.is_empty() {
                k.clone()
            } else {
                format!("{path}.{k}")
            };
            out_of_range(x, &path)
        }),
        _ => None,
    }
}

impl Settings {
    /// Whether macro statements and macro values are followed: as
    /// `gcode.macros` says, or when it is `null`, under the built-in dialects
    /// of controls with FANUC Custom Macro B. Another dialect's macro
    /// language differs, and so may a dialect file's.
    pub fn follows_macros(&self) -> bool {
        self.gcode.macros.unwrap_or_else(|| {
            matches!(&self.dialect, DialectSource::Builtin(name)
                if ["fanuc-mill", "fanuc-turn", "haas-mill"].contains(&name.as_str()))
        })
    }

    /// Checks that building with these settings gives a meaningful result.
    /// The error names the field.
    pub fn validate(&self) -> Result<(), String> {
        fn positive(name: &str, v: f64) -> Result<(), String> {
            if v.is_finite() && v > 0.0 {
                Ok(())
            } else {
                Err(format!(
                    "{name}: expected a finite number greater than zero, got {v}"
                ))
            }
        }
        fn non_negative(name: &str, v: f64) -> Result<(), String> {
            if v.is_finite() && v >= 0.0 {
                Ok(())
            } else {
                Err(format!(
                    "{name}: expected a finite number not less than zero, got {v}"
                ))
            }
        }
        match &self.dialect {
            DialectSource::Builtin(name) if nclex::dialect::Dialect::built_in(name).is_none() => {
                return Err(format!("dialect.builtin: no built-in dialect {name:?}"));
            }
            DialectSource::File(path) if path.as_os_str().is_empty() => {
                return Err("dialect.file: empty path".into());
            }
            _ => {}
        }
        self.machine
            .validate()
            .map_err(|e| format!("machine: {e}"))?;
        self.gcode
            .validate(
                &self
                    .machine
                    .letters()
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>(),
            )
            .map_err(|e| format!("gcode: {e}"))?;
        if self.initial.wcs.trim().is_empty() {
            return Err("initial.wcs: empty string".into());
        }
        for (k, v) in self.initial.position.iter().enumerate() {
            if let Some(v) = v
                && !v.is_finite()
            {
                return Err(format!("initial.position[{k}]: the number must be finite"));
            }
        }
        for (wcs, values) in &self.initial.work_offsets {
            if self.gcode.work_offsets.variables(wcs).is_none() {
                return Err(format!(
                    "initial.work_offsets: {wcs:?} is not a work system of gcode.work_offsets \
                     (\"G55\", \"G54.1 P3\")"
                ));
            }
            for (k, v) in values.iter().enumerate() {
                if v.is_some_and(|v| !v.is_finite()) {
                    return Err(format!(
                        "initial.work_offsets.{wcs}[{k}]: the number must be finite"
                    ));
                }
            }
        }
        positive("tol", self.tol)?;
        positive("angle_step", self.angle_step)?;
        non_negative("arc_radius_tolerance", self.arc_radius_tolerance)?;
        non_negative("min_move", self.min_move)?;
        if self.max_poses_per_segment < 2 {
            return Err("max_poses_per_segment: at least 2".into());
        }
        if let Rapid::Dogleg { rates, .. } = self.rapid {
            for (k, v) in rates.into_iter().enumerate() {
                positive(&format!("rapid.rates[{k}]"), v)?;
            }
        }

        let c = &self.checks;
        non_negative("checks.pole_zone", c.pole_zone)?;
        positive("checks.pole_swing", c.pole_swing)?;
        positive("checks.angle_change_limit", c.angle_change_limit)?;
        positive("checks.frame_tolerance", c.frame_tolerance)?;
        positive("checks.dither_amplitude", c.dither_amplitude)?;
        if c.dither_count == 0 {
            return Err("checks.dither_count: at least 1".into());
        }
        if let Some([t, r]) = c.max_rotary_speed {
            positive("checks.max_rotary_speed[0]", t)?;
            positive("checks.max_rotary_speed[1]", r)?;
        }
        if let Some(v) = c.max_linear_speed {
            positive("checks.max_linear_speed", v)?;
        }
        if let Some(o) = c.work_offset
            && !o.iter().all(|v| v.is_finite())
        {
            return Err("checks.work_offset: numbers must be finite".into());
        }
        non_negative("checks.tool_length", c.tool_length)?;
        non_negative("checks.limit_tolerance", c.limit_tolerance)?;
        self.diagnostics.validate()?;
        // Last, so that the checks above name what is wrong first. A number
        // that is not finite serializes as null and was refused above.
        let value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        if let Some(e) = out_of_range(&value, "") {
            return Err(e);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_json_keeps_defaults() {
        let s: Settings =
            serde_json::from_str(r#"{"tol":0.005,"checks":{"max_linear_speed":36000}}"#).unwrap();
        assert_eq!(s.tol, 0.005);
        assert_eq!(s.angle_step, 1.0);
        assert_eq!(s.rapid, Rapid::Linear {});
        assert_eq!(s.checks.max_linear_speed, Some(36000.0));
        assert_eq!(s.checks.pole_zone, 5.0);
        assert_eq!(s.machine, Machine::default());
        s.validate().unwrap();
    }

    #[test]
    fn numbers_are_bounded() {
        let check = |json: &str| {
            serde_json::from_str::<Settings>(json)
                .unwrap()
                .validate()
                .err()
        };
        // Found by fuzzing: a start this far away made the lengths infinite.
        let e = check(r#"{"initial":{"position":[7e287,0,100,0,0]}}"#).unwrap();
        assert!(e.starts_with("initial.position[0]: "), "{e}");
        let e = check(r#"{"rapid":{"type":"Dogleg","rates":[1e-300,1,1,1,1]}}"#).unwrap();
        assert!(e.starts_with("rapid.rates[0]: "), "{e}");
        let e = check(
            r#"{"machine":{"type":"Lathe","tools":[{"offset":1,"tip":3,"nose_radius":2e9}]}}"#,
        )
        .unwrap();
        assert!(e.starts_with("machine.tools[0].nose_radius: "), "{e}");
        assert_eq!(
            check(r#"{"initial":{"position":[1e9,-1e9,0,1e-9,0]}}"#),
            None
        );
    }

    #[test]
    fn typo_is_an_error() {
        assert!(serde_json::from_str::<Settings>(r#"{"tolerance":0.005}"#).is_err());
        assert!(serde_json::from_str::<Settings>(r#"{"rapid":{"type":"Dogleg"}}"#).is_err());
        assert!(serde_json::from_str::<Settings>(r#"{"rapid":{"type":"Linear","x":1}}"#).is_err());
        let mut machine = serde_json::to_value(Machine::default()).unwrap();
        machine["extra"] = 1.into();
        let v = serde_json::json!({ "machine": machine });
        assert!(serde_json::from_value::<Settings>(v).is_err());
    }

    #[test]
    fn dogleg_reads_from_json() {
        let s: Settings = serde_json::from_str(
            r#"{"rapid":{"type":"Dogleg","rates":[36000,36000,36000,9000,10800]}}"#,
        )
        .unwrap();
        assert!(matches!(s.rapid, Rapid::Dogleg { tcp: false, .. }));
        s.validate().unwrap();
    }

    #[test]
    fn validation_names_the_field() {
        let mut s = Settings::default();
        s.angle_step = 0.0;
        assert!(s.validate().unwrap_err().starts_with("angle_step"));
        let mut s = Settings::default();
        s.tol = f64::NAN;
        assert!(s.validate().unwrap_err().starts_with("tol"));
        let mut s = Settings::default();
        s.rapid = Rapid::Dogleg {
            rates: [1.0, 1.0, 0.0, 1.0, 1.0],
            tcp: false,
        };
        assert!(s.validate().unwrap_err().starts_with("rapid.rates[2]"));
        let mut s = Settings::default();
        s.checks.dither_count = 0;
        assert!(s.validate().is_err());
        let mut s = Settings::default();
        let Machine::TableTable(m) = &mut s.machine else {
            unreachable!()
        };
        m.tilt.letter = 'Y';
        assert!(s.validate().unwrap_err().starts_with("gcode:"));
        let mut s = Settings::default();
        let Machine::TableTable(m) = &mut s.machine else {
            unreachable!()
        };
        m.tilt.letter = '1';
        assert!(s.validate().unwrap_err().starts_with("machine:"));
        let mut s = Settings::default();
        s.dialect = DialectSource::Builtin("nope".into());
        assert!(s.validate().unwrap_err().starts_with("dialect"));
    }
}
