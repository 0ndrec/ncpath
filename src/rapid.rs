//! G0 as a dogleg: each machine axis moves at its own rapid rate.

/// Machine axis positions: [X, Y, Z, tilt, rotary].
pub(crate) type Joints = [f64; 5];

/// Nodes of the dogleg from `from` to `to`, both ends included: all axes
/// start together, each moves at `rates[k]` and stops when it arrives.
/// Between nodes all axes move linearly in time. The last node is exactly `to`.
/// The second value is the move time in minutes.
pub(crate) fn dogleg(from: Joints, to: Joints, rates: Joints) -> (Vec<Joints>, f64) {
    let times: Joints = std::array::from_fn(|k| (to[k] - from[k]).abs() / rates[k]);
    let total = times.iter().copied().fold(0.0, f64::max);
    if total.is_nan() || total <= 0.0 {
        return (vec![from, to], 0.0);
    }
    // An axis that moves by a rounding error only does not make a corner.
    let same = total * 1e-12;
    let mut stops: Vec<f64> = times.into_iter().filter(|&t| t > same).collect();
    stops.sort_by(f64::total_cmp);
    stops.dedup_by(|a, b| (*a - *b).abs() <= same);

    let at = |t: f64| -> Joints {
        std::array::from_fn(|k| {
            let d = to[k] - from[k];
            if t >= times[k] {
                to[k]
            } else {
                from[k] + d.signum() * rates[k] * t
            }
        })
    };
    let mut nodes = Vec::with_capacity(stops.len() + 1);
    nodes.push(from);
    for &t in &stops[..stops.len() - 1] {
        nodes.push(at(t));
    }
    nodes.push(to);
    (nodes, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_rates_give_45_degree_leg_then_straight() {
        let (n, t) = dogleg([0.0; 5], [10.0, 4.0, 0.0, 0.0, 0.0], [1000.0; 5]);
        assert_eq!(
            n,
            vec![
                [0.0; 5],
                [4.0, 4.0, 0.0, 0.0, 0.0],
                [10.0, 4.0, 0.0, 0.0, 0.0]
            ]
        );
        assert!((t - 0.01).abs() < 1e-15);
    }

    #[test]
    fn proportional_move_is_a_single_leg() {
        let (n, _) = dogleg(
            [0.0; 5],
            [10.0, 5.0, 0.0, 0.0, 0.0],
            [2000.0, 1000.0, 1.0, 1.0, 1.0],
        );
        assert_eq!(n.len(), 2);
    }

    #[test]
    fn negative_directions_and_rotary_axes() {
        let to = [-6.0, 0.0, -3.0, 0.0, 90.0];
        let (n, t) = dogleg([0.0; 5], to, [600.0, 600.0, 600.0, 600.0, 3600.0]);
        assert_eq!(*n.last().unwrap(), to);
        // C takes longest: 90 deg at 3600 deg/min.
        assert!((t - 0.025).abs() < 1e-15);
        // The nodes are monotonic on every axis.
        for k in 0..5 {
            for w in n.windows(2) {
                assert!((w[1][k] - w[0][k]) * to[k] >= 0.0);
            }
        }
    }

    #[test]
    fn a_rounding_error_is_not_a_leg() {
        // A move along a tilted plane's Z is one of the machine's Z alone,
        // give or take a rounding error of the rotation along X.
        let to = [50.0 + 1e-14, 0.0, 2.0, 0.0, 0.0];
        let (n, t) = dogleg([50.0, 0.0, 0.0, 0.0, 0.0], to, [1000.0; 5]);
        assert_eq!(n, vec![[50.0, 0.0, 0.0, 0.0, 0.0], to]);
        assert!((t - 0.002).abs() < 1e-15);
    }

    #[test]
    fn standing_still_gives_two_equal_nodes() {
        let (n, t) = dogleg([1.0; 5], [1.0; 5], [1.0; 5]);
        assert_eq!((n.len(), t), (2, 0.0));
    }
}
