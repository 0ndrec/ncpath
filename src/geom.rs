//! Vectors, rotation matrices and coordinate frames.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub type V3 = [f64; 3];
/// A 3x3 matrix, by rows.
pub type M3 = [[f64; 3]; 3];

pub(crate) const Z: V3 = [0.0, 0.0, 1.0];

/// A coordinate frame: origin and rotation matrix (columns are the frame axes).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Frame {
    pub origin: V3,
    pub rot: M3,
}

impl Frame {
    pub const IDENTITY: Self = Self {
        origin: [0.0; 3],
        rot: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    /// A frame from Euler angles in degrees: `order` names the rotation axes in
    /// turn (`'X'`, `'Y'` or `'Z'`), R = R1(a0)·R2(a1)·R3(a2).
    pub fn euler(origin: V3, order: [char; 3], angles: [f64; 3]) -> Self {
        let rot = (0..3).fold(Frame::IDENTITY.rot, |r, k| {
            let m = match order[k] {
                'X' => rot_x(angles[k]),
                'Y' => rot_y(angles[k]),
                _ => rot_z(angles[k]),
            };
            mat_mul(r, m)
        });
        Self { origin, rot }
    }

    /// The Fanuc frame `G68.2 X Y Z I J K`: Euler angles Z-X-Z,
    /// R = Rz(I)·Rx(J)·Rz(K).
    #[cfg(test)]
    pub fn euler_zxz(origin: V3, i: f64, j: f64, k: f64) -> Self {
        Self::euler(origin, ['Z', 'X', 'Z'], [i, j, k])
    }

    /// Frame point -> point in the parent frame.
    pub fn point(&self, p: V3) -> V3 {
        add(self.origin, self.vector(p))
    }

    /// Direction in the frame -> direction in the parent frame.
    pub fn vector(&self, v: V3) -> V3 {
        mat_vec(self.rot, v)
    }

    /// The frame `local`, given inside this one (this is how G68.4 works).
    pub fn then(&self, local: &Frame) -> Frame {
        Frame {
            origin: self.point(local.origin),
            rot: mat_mul(self.rot, local.rot),
        }
    }
}

pub(crate) fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn scale(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

pub(crate) fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The component of `v` perpendicular to the unit vector `k`.
pub(crate) fn reject(v: V3, k: V3) -> V3 {
    sub(v, scale(k, dot(k, v)))
}

pub(crate) fn dist(a: V3, b: V3) -> f64 {
    dot(sub(a, b), sub(a, b)).sqrt()
}

pub(crate) fn normalize(a: V3) -> V3 {
    let n = dot(a, a).sqrt();
    if n > 0.0 { scale(a, 1.0 / n) } else { Z }
}

pub(crate) fn lerp3(a: V3, b: V3, f: f64) -> V3 {
    add(a, scale(sub(b, a), f))
}

/// Spherical interpolation of unit vectors.
pub(crate) fn slerp(a: V3, b: V3, f: f64) -> V3 {
    let theta = dot(a, b).clamp(-1.0, 1.0).acos();
    if theta < 1e-9 || (std::f64::consts::PI - theta) < 1e-9 {
        return normalize(lerp3(a, b, f));
    }
    let s = theta.sin();
    add(
        scale(a, ((1.0 - f) * theta).sin() / s),
        scale(b, (f * theta).sin() / s),
    )
}

/// Rotates `v` about the unit axis `k` by angle `a` (radians).
pub(crate) fn rodrigues(v: V3, k: V3, a: f64) -> V3 {
    let (s, c) = a.sin_cos();
    add(
        add(scale(v, c), scale(cross(k, v), s)),
        scale(k, dot(k, v) * (1.0 - c)),
    )
}

fn rot_z(deg: f64) -> M3 {
    let (s, c) = deg.to_radians().sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

fn rot_x(deg: f64) -> M3 {
    let (s, c) = deg.to_radians().sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}

fn rot_y(deg: f64) -> M3 {
    let (s, c) = deg.to_radians().sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}

fn mat_mul(a: M3, b: M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

fn mat_vec(m: M3, v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::close;

    #[test]
    fn then_with_identity_keeps_frame() {
        let f = Frame::euler_zxz([1.0, 2.0, 3.0], 30.0, 60.0, 10.0);
        let g = Frame::IDENTITY.then(&f);
        assert!(close(g.origin, f.origin));
        assert!(close(g.vector(Z), f.vector(Z)));
    }

    #[test]
    fn euler_orders_compose_elementary_rotations() {
        // Rz(90) takes X to Y; Ry(90) takes Z to X; Rx(90) takes Y to Z.
        let f = Frame::euler([0.0; 3], ['Z', 'Y', 'X'], [90.0, 0.0, 0.0]);
        assert!(close(f.vector([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));
        let f = Frame::euler([0.0; 3], ['Z', 'Y', 'X'], [0.0, 90.0, 0.0]);
        assert!(close(f.vector(Z), [1.0, 0.0, 0.0]));
        let f = Frame::euler([0.0; 3], ['Z', 'Y', 'X'], [0.0, 0.0, 90.0]);
        assert!(close(f.vector([0.0, 1.0, 0.0]), Z));
    }

    #[test]
    fn slerp_stays_unit_and_hits_ends() {
        let (a, b) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        assert!(close(slerp(a, b, 0.0), a));
        assert!(close(slerp(a, b, 1.0), b));
        assert!((dot(slerp(a, b, 0.3), slerp(a, b, 0.3)) - 1.0).abs() < 1e-12);
    }
}
