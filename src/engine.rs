//! The control loop's brain: sensors -> source -> smoothing -> curve -> slew -> duty.
//! Pure logic (no I/O) so it is fully unit-tested.

use crate::config::{Config, FanCfg, FanKind};
use crate::filter::{Filter, FilterCfg};
use std::collections::HashMap;

pub struct FanRuntime {
    pub cfg: FanCfg,
    filter: Filter,
    failsafe: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FanOutcome {
    pub kind: FanKind,
    pub channel: u8,
    pub name: String,
    pub raw_temp: Option<f32>,
    pub smoothed_temp: Option<f32>,
    pub target_duty: f32,
    /// Current (rate-limited) duty, rounded.
    pub duty: u8,
    /// Some(duty) when a new value should be sent to the device now.
    pub send: Option<u8>,
    pub failsafe: bool,
}

pub struct Engine {
    kind: FanKind,
    fans: Vec<FanRuntime>,
    failsafe_duty: f32,
}

impl Engine {
    /// Engine for the NZXT Smart Device fans.
    pub fn new(cfg: &Config) -> Self {
        Self::for_kind(cfg, FanKind::Nzxt)
    }

    /// Engine for the fans of one controller kind.
    pub fn for_kind(cfg: &Config, kind: FanKind) -> Self {
        let fans = cfg
            .fans
            .iter()
            .filter(|f| f.kind == kind && f.enabled)
            .map(|f| FanRuntime { cfg: f.clone(), filter: Filter::default(), failsafe: false })
            .collect();
        Engine { kind, fans, failsafe_duty: cfg.failsafe_duty }
    }

    pub fn tick(&mut self, readings: &HashMap<String, f32>, dt: f32) -> Vec<FanOutcome> {
        let failsafe_duty = self.failsafe_duty;
        self.fans
            .iter_mut()
            .map(|fan| {
                let raw = fan.cfg.source.eval(readings).filter(|t| t.is_finite());
                let (target, duty_f, smoothed, send_cfg) = match raw {
                    Some(t) => {
                        fan.failsafe = false;
                        let sm = fan.filter.smooth(&fan.cfg.filter, t, dt);
                        let target = fan.cfg.curve.eval(sm).clamp(fan.cfg.effective_min(), fan.cfg.max_duty.max(fan.cfg.effective_min()));
                        let d = fan.filter.slew(&fan.cfg.filter, target, dt);
                        (target, d, Some(sm), fan.cfg.filter.clone())
                    }
                    None => {
                        fan.failsafe = true;
                        let target = failsafe_duty.clamp(fan.cfg.effective_min(), fan.cfg.max_duty.max(failsafe_duty).max(fan.cfg.effective_min()));
                        fan.filter.force(target);
                        // always honour failsafe changes immediately
                        (target, target, fan.filter.smoothed_temp(), FilterCfg { min_step: 1.0, ..fan.cfg.filter.clone() })
                    }
                };
                let send = fan.filter.quantize(&send_cfg, duty_f);
                FanOutcome {
                    kind: fan.cfg.kind,
                    channel: fan.cfg.channel,
                    name: fan.cfg.name.clone(),
                    raw_temp: raw,
                    smoothed_temp: smoothed,
                    target_duty: target,
                    duty: duty_f.round().clamp(0.0, 100.0) as u8,
                    send,
                    failsafe: fan.failsafe,
                }
            })
            .collect()
    }

    /// Apply a new configuration while running. Fans on the same channel keep their
    /// smoothing/slew state, so editing a curve does not make the speed jump.
    pub fn reload(&mut self, cfg: &Config) {
        let mut old: Vec<FanRuntime> = std::mem::take(&mut self.fans);
        let kind = self.kind;
        self.fans = cfg
            .fans
            .iter()
            .filter(|f| f.kind == kind && f.enabled)
            .map(|f| {
                let filter = old
                    .iter()
                    .position(|o| o.cfg.channel == f.channel)
                    .map(|i| old.swap_remove(i).filter)
                    .unwrap_or_default();
                FanRuntime { cfg: f.clone(), filter, failsafe: false }
            })
            .collect();
        self.failsafe_duty = cfg.failsafe_duty;
    }

    /// After a reconnect / resume: make the next tick send every duty again.
    pub fn invalidate_sent(&mut self) {
        for f in &mut self.fans {
            f.filter.invalidate_sent();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Source;
    use crate::curve::Curve;

    fn cfg_with(filter: FilterCfg) -> Config {
        let mut c = Config::default();
        c.fans.truncate(1);
        c.fans[0].source = Source::Sensor("cpu.tctl".into());
        c.fans[0].curve = Curve::new(vec![(30., 0.), (50., 0.), (60., 20.), (80., 100.), (100., 100.)]);
        c.fans[0].filter = filter;
        c
    }

    fn r(t: f32) -> HashMap<String, f32> {
        [("cpu.tctl".to_string(), t)].into_iter().collect()
    }

    #[test]
    fn idle_stays_silent_and_sends_once() {
        let mut e = Engine::new(&cfg_with(FilterCfg::default()));
        let o = e.tick(&r(40.0), 1.0);
        assert_eq!(o[0].duty, 0);
        assert_eq!(o[0].send, Some(0));
        let o = e.tick(&r(41.0), 1.0);
        assert_eq!(o[0].send, None);
    }

    #[test]
    fn boost_spike_does_not_slam_fans_to_full() {
        // the CAM complaint: Ryzen boosts to 80 C for a few seconds on light work
        let mut e = Engine::new(&cfg_with(FilterCfg::default()));
        e.tick(&r(40.0), 1.0);
        let mut max_duty = 0;
        for t in [82.0, 84.0, 80.0, 78.0, 45.0, 42.0, 41.0, 40.0] {
            max_duty = max_duty.max(e.tick(&r(t), 1.0)[0].duty);
        }
        assert!(max_duty <= 30, "fan reached {max_duty}% on a short spike");
    }

    #[test]
    fn sustained_load_reaches_full_speed() {
        let mut e = Engine::new(&cfg_with(FilterCfg::default()));
        e.tick(&r(40.0), 1.0);
        let mut duty = 0;
        for _ in 0..90 {
            duty = e.tick(&r(85.0), 1.0)[0].duty;
        }
        assert_eq!(duty, 100);
    }

    #[test]
    fn slow_ramp_down_after_load() {
        let mut e = Engine::new(&cfg_with(FilterCfg::default()));
        for _ in 0..90 {
            e.tick(&r(85.0), 1.0);
        }
        let after_10s: u8 = (0..10).map(|_| e.tick(&r(35.0), 1.0)[0].duty).last().unwrap();
        assert!(after_10s >= 80, "duty fell too fast: {after_10s}");
    }

    #[test]
    fn missing_sensor_triggers_failsafe_then_recovers() {
        let mut cfg = cfg_with(FilterCfg::default());
        cfg.failsafe_duty = 60.0;
        let mut e = Engine::new(&cfg);
        e.tick(&r(40.0), 1.0);
        let o = e.tick(&HashMap::new(), 1.0);
        assert!(o[0].failsafe);
        assert_eq!(o[0].duty, 60);
        assert_eq!(o[0].send, Some(60));
        let o = e.tick(&r(40.0), 1.0);
        assert!(!o[0].failsafe);
        // recovery is rate-limited downward, not an instant drop
        assert!(o[0].duty > 50);
    }

    #[test]
    fn invalidate_resends() {
        let mut e = Engine::new(&cfg_with(FilterCfg::default()));
        e.tick(&r(40.0), 1.0);
        assert_eq!(e.tick(&r(40.0), 1.0)[0].send, None);
        e.invalidate_sent();
        assert_eq!(e.tick(&r(40.0), 1.0)[0].send, Some(0));
    }

    #[test]
    fn min_and_max_duty_are_applied() {
        let mut cfg = cfg_with(FilterCfg::default());
        cfg.fans[0].min_duty = 10.0;
        cfg.fans[0].max_duty = 70.0;
        let mut e = Engine::new(&cfg);
        assert_eq!(e.tick(&r(35.0), 1.0)[0].duty, 10);
        for _ in 0..200 {
            e.tick(&r(95.0), 1.0);
        }
        assert_eq!(e.tick(&r(95.0), 1.0)[0].duty, 70);
    }

    #[test]
    fn mixed_source_follows_the_hotter_component() {
        let mut cfg = cfg_with(FilterCfg { smooth_s: 0.0, rise_pct_s: 100.0, fall_pct_s: 100.0, min_step: 1.0 });
        cfg.fans[0].source = serde_json::from_str(r#"{"max":["cpu.tctl",{"sensor":"gpu.0.temp","scale":1.0}]}"#).unwrap();
        let mut e = Engine::new(&cfg);
        let mut m = r(45.0);
        m.insert("gpu.0.temp".into(), 80.0);
        assert_eq!(e.tick(&m, 1.0)[0].duty, 100);
    }
}

#[cfg(test)]
mod mobo_tests {
    use super::*;
    use crate::config::Config;
    use std::collections::HashMap;

    #[test]
    fn mobo_fans_are_separate_and_floored() {
        let mut cfg = Config::default();
        cfg.add_mobo_fans();
        assert_eq!(cfg.fans.iter().filter(|f| f.kind == FanKind::Mobo).count(), 7);
        cfg.validate().unwrap();
        assert_eq!(Engine::for_kind(&cfg, FanKind::Mobo).fans.len(), 0, "headers start under BIOS control");
        for f in cfg.fans.iter_mut().filter(|f| f.kind == FanKind::Mobo) {
            f.enabled = true;
        }
        let nz = Engine::new(&cfg);
        let mb = Engine::for_kind(&cfg, FanKind::Mobo);
        assert_eq!(nz.fans.len(), 3);
        assert_eq!(mb.fans.len(), 7);
        let mut mb = mb;
        let mut r = HashMap::new();
        r.insert("cpu.tctl".to_string(), 20.0f32);
        let out = mb.tick(&r, 1.0);
        let pump = out.iter().find(|o| o.channel == 7).unwrap();
        assert!(pump.target_duty >= 50.0, "pump floor, got {}", pump.target_duty);
        let cpu = out.iter().find(|o| o.channel == 2).unwrap();
        assert!(cpu.target_duty >= 20.0);
        // round trip through JSON keeps the kind
        let s = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&s).unwrap();
        assert_eq!(back.fans.iter().filter(|f| f.kind == FanKind::Mobo).count(), 7);
    }
}
