//! Fan curve: piecewise-linear interpolation of (temperature °C, duty %).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(transparent)]
pub struct Curve(pub Vec<(f32, f32)>);

impl Curve {
    pub fn new(mut pts: Vec<(f32, f32)>) -> Self {
        pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        Curve(pts)
    }

    /// Duty (0..=100) for a temperature. Flat outside the defined range.
    pub fn eval(&self, temp: f32) -> f32 {
        let p = &self.0;
        if p.is_empty() {
            return 100.0; // no curve defined: fail loud, not silent
        }
        if temp <= p[0].0 {
            return p[0].1.clamp(0.0, 100.0);
        }
        let last = p[p.len() - 1];
        if temp >= last.0 {
            return last.1.clamp(0.0, 100.0);
        }
        for w in p.windows(2) {
            let (t0, d0) = w[0];
            let (t1, d1) = w[1];
            if temp >= t0 && temp <= t1 {
                if (t1 - t0).abs() < f32::EPSILON {
                    return d1.clamp(0.0, 100.0);
                }
                let k = (temp - t0) / (t1 - t0);
                return (d0 + (d1 - d0) * k).clamp(0.0, 100.0);
            }
        }
        last.1.clamp(0.0, 100.0)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.0.is_empty() {
            return Err("curve has no points".into());
        }
        for (t, d) in &self.0 {
            if !t.is_finite() || !d.is_finite() {
                return Err("curve contains a non-finite value".into());
            }
            if !(0.0..=100.0).contains(d) {
                return Err(format!("duty {d} out of range 0..100"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn silent_front() -> Curve {
        Curve::new(vec![(20., 0.), (55., 0.), (60., 19.), (65., 30.), (80., 86.), (85., 100.), (100., 100.)])
    }

    #[test]
    fn flat_below_and_above() {
        let c = silent_front();
        assert_eq!(c.eval(0.0), 0.0);
        assert_eq!(c.eval(45.0), 0.0);
        assert_eq!(c.eval(120.0), 100.0);
    }

    #[test]
    fn interpolates() {
        let c = silent_front();
        assert!((c.eval(62.5) - 24.5).abs() < 1e-4);
        assert!((c.eval(60.0) - 19.0).abs() < 1e-4);
    }

    #[test]
    fn unsorted_input_is_sorted() {
        let c = Curve::new(vec![(80., 100.), (20., 0.)]);
        assert_eq!(c.0[0].0, 20.0);
        assert!((c.eval(50.0) - 50.0).abs() < 1e-4);
    }

    #[test]
    fn empty_curve_is_full_speed() {
        assert_eq!(Curve(vec![]).eval(30.0), 100.0);
        assert!(Curve(vec![]).validate().is_err());
    }
}
