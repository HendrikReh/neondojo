//! Pure cube decision evaluation helpers shared by backend and desktop clients.

/// The three standard doubling-cube outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CubeOutcome {
    NoDouble,
    DoubleTake,
    DoublePass,
}

/// True when the opponent would pass a double, yet playing on is worth more
/// than cashing.
///
/// When `response` is `true`, values are from the responder's perspective
/// (negated relative to the doubler).
pub fn too_good_to_double(
    no_double: f64,
    double_take: f64,
    double_pass: f64,
    response: bool,
) -> bool {
    let sign = if response { -1.0 } else { 1.0 };
    let no_double = sign * no_double;
    let take = sign * double_take;
    let pass = sign * double_pass;
    pass <= take && no_double > pass
}

/// Optimal cube outcome when both sides act correctly, from either player's
/// perspective.
///
/// When `response` is `true`, values are from the responder's perspective
/// (negated relative to the doubler).
pub fn proper_cube_outcome(
    no_double: f64,
    double_take: f64,
    double_pass: f64,
    response: bool,
) -> CubeOutcome {
    let sign = if response { -1.0 } else { 1.0 };
    let no_double = sign * no_double;
    let take = sign * double_take;
    let pass = sign * double_pass;
    let takes = take <= pass;
    if take.min(pass) <= no_double {
        CubeOutcome::NoDouble
    } else if takes {
        CubeOutcome::DoubleTake
    } else {
        CubeOutcome::DoublePass
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn too_good_and_proper_outcome_for_doubler_and_responder() {
        // Too good to double: opponent would drop (pass <= take), and playing on beats cashing.
        assert!(too_good_to_double(1.15, 1.25, 1.0, false));
        assert_eq!(
            proper_cube_outcome(1.15, 1.25, 1.0, false),
            CubeOutcome::NoDouble
        );

        // Clear double / take.
        assert!(!too_good_to_double(0.45, 0.62, 1.0, false));
        assert_eq!(
            proper_cube_outcome(0.45, 0.62, 1.0, false),
            CubeOutcome::DoubleTake
        );

        // Clear double / pass.
        assert!(!too_good_to_double(0.85, 1.18, 1.0, false));
        assert_eq!(
            proper_cube_outcome(0.85, 1.18, 1.0, false),
            CubeOutcome::DoublePass
        );

        // Clear no-double (not strong enough to double, not too good).
        assert!(!too_good_to_double(0.10, 0.05, 1.0, false));
        assert_eq!(
            proper_cube_outcome(0.10, 0.05, 1.0, false),
            CubeOutcome::NoDouble
        );

        // Responder perspective negates all three values.
        assert!(too_good_to_double(-1.15, -1.25, -1.0, true));
        assert_eq!(
            proper_cube_outcome(-1.15, -1.25, -1.0, true),
            CubeOutcome::NoDouble
        );
        assert!(!too_good_to_double(-0.45, -0.62, -1.0, true));
        assert_eq!(
            proper_cube_outcome(-0.45, -0.62, -1.0, true),
            CubeOutcome::DoubleTake
        );
        assert!(!too_good_to_double(-0.85, -1.18, -1.0, true));
        assert_eq!(
            proper_cube_outcome(-0.85, -1.18, -1.0, true),
            CubeOutcome::DoublePass
        );
    }

    #[test]
    fn boundary_ties_prefer_no_double_and_take() {
        // Exact tie between no-double and double-take -> NoDouble.
        assert!(!too_good_to_double(0.50, 0.50, 1.0, false));
        assert_eq!(
            proper_cube_outcome(0.50, 0.50, 1.0, false),
            CubeOutcome::NoDouble
        );
        // Exact tie between double-take and double-pass (with double better than no-double) -> DoubleTake.
        assert!(!too_good_to_double(0.80, 1.0, 1.0, false));
        assert_eq!(
            proper_cube_outcome(0.80, 1.0, 1.0, false),
            CubeOutcome::DoubleTake
        );
        // Exact tie between no-double and double-pass (cash) is not strictly too good.
        assert!(!too_good_to_double(1.0, 1.2, 1.0, false));
        assert_eq!(
            proper_cube_outcome(1.0, 1.2, 1.0, false),
            CubeOutcome::NoDouble
        );
    }
}
