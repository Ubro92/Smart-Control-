//! Signal conditioning that keeps fans calm: EMA smoothing of the temperature
//! and asymmetric slew-rate limiting of the duty (fast up, slow down).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FilterCfg {
    /// Time constant of the temperature EMA in seconds (0 = no smoothing).
    pub smooth_s: f32,
    /// Max duty increase, percentage points per second.
    pub rise_pct_s: f32,
    /// Max duty decrease, percentage points per second.
    pub fall_pct_s: f32,
    /// Don't send a new duty unless it differs from the last sent by this much.
    pub min_step: f32,
}

impl Default for FilterCfg {
    fn default() -> Self {
        Self { smooth_s: 8.0, rise_pct_s: 10.0, fall_pct_s: 1.5, min_step: 2.0 }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Filter {
    ema: Option<f32>,
    duty: Option<f32>,
    last_sent: Option<u8>,
}

impl Filter {
    pub fn smoothed_temp(&self) -> Option<f32> {
        self.ema
    }

    /// Update the temperature EMA and return its new value.
    pub fn smooth(&mut self, cfg: &FilterCfg, temp: f32, dt: f32) -> f32 {
        let v = match self.ema {
            None => temp,
            Some(prev) if cfg.smooth_s > 0.0 => {
                let a = 1.0 - (-dt / cfg.smooth_s).exp();
                prev + (temp - prev) * a
            }
            Some(_) => temp,
        };
        self.ema = Some(v);
        v
    }

    /// Move the internal duty toward `target` respecting the slew limits.
    pub fn slew(&mut self, cfg: &FilterCfg, target: f32, dt: f32) -> f32 {
        let cur = self.duty.unwrap_or(target);
        let next = if target > cur {
            (cur + cfg.rise_pct_s.max(0.0) * dt).min(target)
        } else {
            (cur - cfg.fall_pct_s.max(0.0) * dt).max(target)
        };
        self.duty = Some(next);
        next
    }

    /// Jump straight to a duty (used by the failsafe), bypassing slew limits.
    pub fn force(&mut self, duty: f32) {
        self.duty = Some(duty);
    }

    /// Decide whether `duty` should be sent to the device. Returns the integer
    /// duty to send, or None if the change is below `min_step`. Edge values
    /// (0 and 100) are always honoured.
    pub fn quantize(&mut self, cfg: &FilterCfg, duty: f32) -> Option<u8> {
        let d = duty.round().clamp(0.0, 100.0) as u8;
        match self.last_sent {
            Some(prev) => {
                let diff = (d as f32 - prev as f32).abs();
                let edge = (d == 0 || d == 100) && d != prev;
                if diff >= cfg.min_step || edge {
                    self.last_sent = Some(d);
                    Some(d)
                } else {
                    None
                }
            }
            None => {
                self.last_sent = Some(d);
                Some(d)
            }
        }
    }

    pub fn last_sent(&self) -> Option<u8> {
        self.last_sent
    }

    /// Forget what the device has (after reconnect) so the next duty is sent.
    pub fn invalidate_sent(&mut self) {
        self.last_sent = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ema_converges_and_first_sample_is_exact() {
        let cfg = FilterCfg::default();
        let mut f = Filter::default();
        assert_eq!(f.smooth(&cfg, 40.0, 1.0), 40.0);
        let mut v = 0.0;
        for _ in 0..60 {
            v = f.smooth(&cfg, 80.0, 1.0);
        }
        assert!((v - 80.0).abs() < 0.5);
    }

    #[test]
    fn short_spike_is_attenuated() {
        let cfg = FilterCfg { smooth_s: 10.0, ..Default::default() };
        let mut f = Filter::default();
        f.smooth(&cfg, 40.0, 1.0);
        let mut peak = 0.0f32;
        for _ in 0..3 {
            peak = peak.max(f.smooth(&cfg, 80.0, 1.0)); // 3 s boost spike
        }
        assert!(peak < 55.0, "peak {peak}");
    }

    #[test]
    fn slew_is_asymmetric() {
        let cfg = FilterCfg { rise_pct_s: 10.0, fall_pct_s: 1.0, ..Default::default() };
        let mut f = Filter::default();
        f.force(20.0);
        assert_eq!(f.slew(&cfg, 100.0, 1.0), 30.0);
        assert_eq!(f.slew(&cfg, 0.0, 1.0), 29.0);
        let mut f = Filter::default();
        f.force(20.0);
        assert_eq!(f.slew(&cfg, 22.0, 1.0), 22.0); // doesn't overshoot
    }

    #[test]
    fn quantize_deadband_and_edges() {
        let cfg = FilterCfg { min_step: 2.0, ..Default::default() };
        let mut f = Filter::default();
        assert_eq!(f.quantize(&cfg, 30.0), Some(30));
        assert_eq!(f.quantize(&cfg, 31.0), None);
        assert_eq!(f.quantize(&cfg, 32.4), Some(32));
        assert_eq!(f.quantize(&cfg, 1.0), Some(1));
        assert_eq!(f.quantize(&cfg, 0.0), Some(0)); // edge honoured even if step < 2
        f.invalidate_sent();
        assert_eq!(f.quantize(&cfg, 0.0), Some(0));
    }
}
