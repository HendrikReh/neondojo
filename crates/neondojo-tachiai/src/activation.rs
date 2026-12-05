//! The activation function TachiAI uses for both layers: a logistic sigmoid
//! replaced by a piecewise-linear table, exactly as BGBlitz builds it
//! (`DiscreteSigmoidActivation(15.0, 1501)`). Reproducing the table rather
//! than calling `exp`, and building it with fdlibm's `exp` as Java does, is
//! what makes the outputs match BGBlitz bit for bit.

/// Piecewise-linear sigmoid over `[-limit, limit]` with `points` knots.
#[derive(Debug, Clone)]
pub struct SigmoidTable {
    low: f64,
    scale: f64,
    points: usize,
    slope: Vec<f64>,
    intercept: Vec<f64>,
}

impl SigmoidTable {
    /// The table TachiAI uses.
    pub fn tachiai() -> Self {
        Self::new(15.0, 1501)
    }

    pub fn new(limit: f64, points: usize) -> Self {
        assert!(points >= 2, "a sigmoid table needs at least two points");
        let low = -limit;
        let high = limit;
        let step = (high - low) / (points - 1) as f64;
        let scale = 1.0 / step;
        let sigmoid = |x: f64| 1.0 / (1.0 + crate::fdlibm::exp(-x));
        let mut knots = vec![0.0; points];
        let mut values = vec![0.0; points];
        let mut slope = vec![0.0; points];
        let mut intercept = vec![0.0; points];
        knots[0] = low;
        values[0] = sigmoid(low);
        for i in 1..points {
            knots[i] = low + i as f64 * step;
            values[i] = sigmoid(knots[i]);
            slope[i - 1] = (values[i] - values[i - 1]) * scale;
            intercept[i - 1] = values[i - 1] - slope[i - 1] * knots[i - 1];
        }
        Self {
            low,
            scale,
            points,
            slope,
            intercept,
        }
    }

    /// Below the first segment the value is 0, beyond the last it is 1.
    #[inline]
    pub fn eval(&self, x: f64) -> f64 {
        // Java's `(int)` cast and Rust's `as i32` both truncate toward zero,
        // saturate, and map NaN to 0.
        let index = ((x - self.low) * self.scale) as i32;
        if index <= 0 {
            return 0.0;
        }
        let index = index as usize;
        if index >= self.points - 1 {
            return 1.0;
        }
        x * self.slope[index] + self.intercept[index]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_logistic_curve_inside_the_table() {
        let table = SigmoidTable::tachiai();
        for x in [-14.9, -3.0, -0.5, 0.0, 0.37, 2.0, 7.5, 14.9] {
            let exact = 1.0 / (1.0 + f64::exp(-x));
            assert!((table.eval(x) - exact).abs() < 1e-4, "x = {x}");
        }
    }

    #[test]
    fn clamps_to_zero_and_one_outside_the_table() {
        let table = SigmoidTable::tachiai();
        // The first segment counts as "below": BGBlitz returns 0 there.
        assert_eq!(table.eval(-14.99), 0.0);
        assert_eq!(table.eval(-40.0), 0.0);
        assert_eq!(table.eval(15.0), 1.0);
        assert_eq!(table.eval(40.0), 1.0);
        assert_eq!(table.eval(f64::NAN), 0.0);
    }
}
