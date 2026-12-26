//! The run loop's state machine (connect / reconnect / resume / keepalive / failsafe),
//! written against a virtual clock and a generic transport so it can be tested
//! without hardware.

use crate::config::{parse_hex_color, Config};
use crate::device::nzxt_sdv2::{scale_color, SmartDevice2, Speed};
use crate::device::HidTransport;
use crate::config::FanKind;
use crate::engine::{Engine, FanOutcome};
use crate::sensors::superio::FanSink;
use crate::{info, warn};
use anyhow::Result;
use std::collections::HashMap;

pub type Connector<T> = Box<dyn FnMut() -> Result<SmartDevice2<T>>>;

pub struct Runner<T: HidTransport> {
    cfg: Config,
    engine: Engine,
    mobo_engine: Engine,
    mobo: Option<Box<dyn FanSink>>,
    connect: Connector<T>,
    dev: Option<SmartDevice2<T>>,
    last_connect_try: Option<f64>,
    last_send: f64,
    last_t: Option<f64>,
    /// Times (virtual clock) at which the lighting is sent again after a connect: the
    /// controller can still be initialising right after it appears and drop the first writes.
    lighting_resend: Vec<f64>,
    /// Last fan speeds reported by the hub (channels 1-3) and when they were last polled.
    nzxt_rpm: [u16; 3],
    last_rpm_poll: f64,
}

/// Seconds after a (re)connect at which the lighting is re-sent.
const LIGHTING_SETTLE_S: [f64; 2] = [3.0, 10.0];

pub struct StepReport {
    pub nzxt_rpm: [u16; 3],
    pub outcomes: Vec<FanOutcome>,
    pub connected: bool,
}

pub fn apply_lighting<T: HidTransport>(dev: &mut SmartDevice2<T>, cfg: &Config) -> Result<()> {
    for l in &cfg.lighting {
        if crate::device::nzxt_sdv2::is_per_led_mode(&l.mode) {
            apply_per_led(dev, l)?;
            continue;
        }
        let colors: Vec<_> = l
            .colors
            .iter()
            .map(|c| parse_hex_color(c).map(|rgb| scale_color(rgb, l.brightness)))
            .collect::<Result<_>>()?;
        dev.set_color(l.channel, &l.mode, &colors, Speed::parse(&l.speed)?)?;
        info!("LED channel {}: {} {:?} @ {:.0}%", l.channel, l.mode, l.colors, l.brightness * 100.0);
    }
    Ok(())
}

/// Independent-LED lighting: each device (segment) on the channel gets its own colours.
fn apply_per_led<T: HidTransport>(dev: &mut SmartDevice2<T>, l: &crate::config::LedCfg) -> Result<()> {
    // Calibration helper: with the settings window open, light a single LED so the user can
    // see which device it belongs to.
    let test = l.test_led.filter(|_| crate::status::gui_open());
    let colors = match test {
        Some(k) => {
            let mut v = vec![(0, 0, 0); k.min(crate::device::nzxt_sdv2::MAX_LEDS_PER_CHANNEL - 1)];
            v.push((255, 255, 255));
            v
        }
        None => l.per_led_colors()?,
    };
    if colors.is_empty() {
        warn!("LED channel {}: no devices configured for {}, leaving it as is", l.channel, l.mode);
        return Ok(());
    }
    if colors.len() > crate::device::nzxt_sdv2::MAX_LEDS_PER_CHANNEL {
        warn!("LED channel {}: {} LEDs configured, only the first {} are driven", l.channel, colors.len(), crate::device::nzxt_sdv2::MAX_LEDS_PER_CHANNEL);
    }
    dev.set_leds(l.channel, &l.mode, &colors)?;
    info!("LED channel {}: {} on {} device(s){}", l.channel, l.mode, l.segments.len(), if test.is_some() { " [calibration]" } else { "" });
    Ok(())
}

const RECONNECT_EVERY_S: f64 = 5.0;

impl<T: HidTransport> Runner<T> {
    pub fn new(cfg: Config, connect: Connector<T>) -> Self {
        let engine = Engine::new(&cfg);
        let mobo_engine = Engine::for_kind(&cfg, FanKind::Mobo);
        Runner { cfg, engine, mobo_engine, mobo: None, connect, dev: None, last_connect_try: None, last_send: f64::MIN / 2.0, last_t: None, lighting_resend: vec![], nzxt_rpm: [0; 3], last_rpm_poll: f64::MIN / 2.0 }
    }

    /// Apply edited settings without restarting: lighting is re-sent, curves take effect
    /// on the next tick (fan state is kept so the speed does not jump).
    /// Attach (or detach, handing the headers back to the BIOS) the motherboard fan output.
    pub fn set_mobo_sink(&mut self, sink: Option<Box<dyn FanSink>>) {
        match (sink, self.mobo.is_some()) {
            (Some(s), false) => {
                self.mobo = Some(s);
                self.mobo_engine.invalidate_sent();
            }
            (None, true) => {
                if let Some(mut m) = self.mobo.take() {
                    m.restore();
                }
            }
            _ => {}
        }
    }

    /// Forget what the devices were told and connect again (after standby or on request): the
    /// lighting and every fan duty are sent anew.
    pub fn resync(&mut self) {
        self.dev = None;
        self.last_connect_try = None;
        self.engine.invalidate_sent();
        self.mobo_engine.invalidate_sent();
    }

    pub fn reload(&mut self, cfg: Config) {
        self.engine.reload(&cfg);
        self.mobo_engine.reload(&cfg);
        if let Some(m) = self.mobo.as_mut() {
            for f in cfg.fans.iter().filter(|f| f.kind == FanKind::Mobo && !f.enabled) {
                m.release(f.channel);
            }
        }
        let fans_changed = self.cfg.fans != cfg.fans || self.cfg.failsafe_duty != cfg.failsafe_duty;
        let lighting_changed = self.cfg.lighting != cfg.lighting;
        if fans_changed {
            self.mobo_engine.invalidate_sent();
        }
        if lighting_changed {
            if let Some(d) = self.dev.as_mut() {
                if let Err(e) = apply_lighting(d, &cfg) {
                    warn!("could not apply the new lighting: {e:#}");
                    self.lighting_resend.insert(0, f64::MIN); // retry on the next tick
                }
            }
        }
        self.cfg = cfg;
        if fans_changed {
            self.engine.invalidate_sent();
        }
        info!("settings reloaded (fans: {}, lighting: {})", if fans_changed { "changed" } else { "same" }, if lighting_changed { "changed" } else { "same" });
    }

    fn try_connect(&mut self, t: f64) {
        if let Some(last) = self.last_connect_try {
            if t - last < RECONNECT_EVERY_S {
                return;
            }
        }
        self.last_connect_try = Some(t);
        let result = (self.connect)().and_then(|mut d| apply_lighting(&mut d, &self.cfg).map(|_| d));
        match result {
            Ok(d) => {
                self.dev = Some(d);
                self.engine.invalidate_sent();
                self.lighting_resend = LIGHTING_SETTLE_S.iter().map(|s| t + s).collect();
            }
            Err(e) => warn!("controller not available: {e:#}"),
        }
    }

    /// One iteration of the loop at virtual time `t` (seconds).
    pub fn step(&mut self, t: f64, readings: &HashMap<String, f32>) -> StepReport {
        let dt = self.last_t.map_or(self.cfg.poll_ms as f64 / 1000.0, |l| (t - l).max(0.001));
        self.last_t = Some(t);
        let poll_s = self.cfg.poll_ms as f64 / 1000.0;

        // A long gap means the PC was suspended: the controller lost its state.
        if self.dev.is_some() && dt > (poll_s * 5.0).max(5.0) {
            info!("resume detected ({dt:.0}s gap), re-initialising the controller");
            self.dev = None;
            self.last_connect_try = None;
        }
        if self.dev.is_none() {
            self.try_connect(t);
        }

        if self.lighting_resend.first().is_some_and(|due| t >= *due) {
            self.lighting_resend.remove(0);
            if let Some(d) = self.dev.as_mut() {
                info!("re-sending the lighting after the controller settled");
                if let Err(e) = apply_lighting(d, &self.cfg) {
                    warn!("could not re-apply the lighting: {e:#}");
                }
            }
        }

        let outcomes = self.engine.tick(readings, dt as f32);
        let keepalive_due = t - self.last_send >= self.cfg.keepalive_s.max(1.0) as f64;

        if let Some(d) = self.dev.as_mut() {
            let mut failed = false;
            for o in &outcomes {
                if o.send.is_some() || keepalive_due {
                    if let Err(e) = d.set_duty(o.channel, o.duty) {
                        warn!("write failed ({e:#}), will reconnect");
                        failed = true;
                        break;
                    }
                    if o.send.is_some() {
                        info!(
                            "{} -> {}%{}",
                            o.name,
                            o.duty,
                            o.smoothed_temp.map(|v| format!(" (temp {v:.1} C)")).unwrap_or_default()
                        );
                    }
                }
            }
            if failed {
                self.dev = None;
                self.last_connect_try = Some(t); // wait before retrying
            } else if keepalive_due {
                self.last_send = t;
            }
        }
        if t - self.last_rpm_poll >= 2.0 {
            self.last_rpm_poll = t;
            if let Some(d) = self.dev.as_mut() {
                if let Ok(Some(st)) = d.read_status(0) {
                    for (i, f) in st.fans.iter().take(3).enumerate() {
                        self.nzxt_rpm[i] = f.rpm;
                    }
                }
            }
        }
        let mut outcomes = outcomes;
        if let Some(m) = self.mobo.as_mut() {
            let mo = self.mobo_engine.tick(readings, dt as f32);
            for o in &mo {
                if o.send.is_some() || keepalive_due {
                    if let Err(e) = m.set_duty(o.channel, o.duty) {
                        warn!("motherboard fan write failed: {e:#}");
                    } else if o.send.is_some() {
                        info!("{} -> {}%", o.name, o.duty);
                    }
                }
            }
            outcomes.extend(mo);
        }
        StepReport { outcomes, connected: self.dev.is_some(), nzxt_rpm: self.nzxt_rpm }
    }

    /// Called on exit: motherboard headers go back to the BIOS; the NZXT hub is left alone
    /// (it keeps the last duty), so quitting is instant.
    pub fn shutdown(&mut self) {
        if let Some(mut m) = self.mobo.take() {
            m.restore();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::nzxt_sdv2::mock::MockHid;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone)]
    struct Shared(Rc<RefCell<MockHid>>);
    impl HidTransport for Shared {
        fn write(&mut self, d: &[u8]) -> Result<()> {
            self.0.borrow_mut().write(d)
        }
        fn read(&mut self, b: &mut [u8], t: i32) -> Result<usize> {
            self.0.borrow_mut().read(b, t)
        }
    }

    fn fw_and_led() -> Vec<Vec<u8>> {
        let mut fw = vec![0u8; 64];
        fw[0] = 0x11;
        fw[1] = 0x01;
        fw[0x11] = 1;
        fw[0x12] = 13;
        let mut led = vec![0u8; 64];
        led[0] = 0x21;
        led[1] = 0x03;
        vec![fw, led]
    }

    struct Rig {
        hid: Rc<RefCell<MockHid>>,
        connects: Rc<RefCell<u32>>,
        fail_connect: Rc<RefCell<bool>>,
        runner: Runner<Shared>,
    }

    fn rig() -> Rig {
        let hid = Rc::new(RefCell::new(MockHid::default()));
        let connects = Rc::new(RefCell::new(0u32));
        let fail_connect = Rc::new(RefCell::new(false));
        let (h, c, f) = (hid.clone(), connects.clone(), fail_connect.clone());
        let connect: Connector<Shared> = Box::new(move || {
            if *f.borrow() {
                anyhow::bail!("no device");
            }
            *c.borrow_mut() += 1;
            h.borrow_mut().after_write.extend(fw_and_led());
            let mut d = SmartDevice2::new(Shared(h.clone()));
            d.initialize()?;
            Ok(d)
        });
        let mut cfg = Config::default();
        cfg.fans.truncate(1); // channel 1 only, "cpu.tctl"
        cfg.fans[0].curve = crate::curve::Curve(vec![(20.0, 0.0), (50.0, 0.0), (55.0, 10.0), (65.0, 30.0), (75.0, 55.0), (85.0, 100.0), (100.0, 100.0)]);
        cfg.lighting.truncate(1);
        Rig { hid, connects, fail_connect, runner: Runner::new(cfg, connect) }
    }

    fn temp(t: f32) -> HashMap<String, f32> {
        [("cpu.tctl".to_string(), t)].into_iter().collect()
    }

    fn duty_writes(hid: &Rc<RefCell<MockHid>>) -> Vec<u8> {
        hid.borrow().writes.iter().filter(|w| w[0] == 0x62).map(|w| w[3]).collect()
    }

    fn color_writes(hid: &Rc<RefCell<MockHid>>) -> usize {
        hid.borrow().writes.iter().filter(|w| w[0] == 0x28).count()
    }

    #[test]
    fn connects_applies_lighting_then_sends_only_changes() {
        let mut r = rig();
        let rep = r.runner.step(0.0, &temp(40.0));
        assert!(rep.connected);
        assert_eq!(color_writes(&r.hid), 1);
        assert_eq!(duty_writes(&r.hid), vec![0]);
        r.runner.step(1.0, &temp(41.0));
        r.runner.step(2.0, &temp(41.0));
        assert_eq!(duty_writes(&r.hid), vec![0], "no change, no write");
    }

    #[test]
    fn keepalive_resends_current_duty() {
        let mut r = rig();
        r.runner.step(0.0, &temp(40.0));
        for t in 1..=11 {
            r.runner.step(t as f64, &temp(40.0));
        }
        assert_eq!(duty_writes(&r.hid), vec![0, 0], "initial + one keepalive after 10 s");
    }

    #[test]
    fn write_failure_triggers_reconnect_and_full_resend() {
        let mut r = rig();
        r.runner.step(0.0, &temp(40.0));
        r.hid.borrow_mut().fail_writes = true;
        for t in 1..=11 {
            r.runner.step(t as f64, &temp(40.0)); // keepalive at t=10 fails
        }
        assert!(!r.runner.step(12.0, &temp(40.0)).connected);
        r.hid.borrow_mut().fail_writes = false;
        let rep = r.runner.step(20.0, &temp(40.0)); // retry window elapsed
        assert!(rep.connected);
        assert_eq!(*r.connects.borrow(), 2);
        assert_eq!(color_writes(&r.hid), 2, "lighting re-applied after reconnect");
        assert!(duty_writes(&r.hid).len() >= 2, "duties re-sent after reconnect");
    }

    #[test]
    fn resume_from_sleep_reinitialises() {
        let mut r = rig();
        r.runner.step(0.0, &temp(40.0));
        r.runner.step(1.0, &temp(40.0));
        r.runner.step(3600.0, &temp(40.0)); // PC slept for an hour
        assert_eq!(*r.connects.borrow(), 2);
        assert_eq!(color_writes(&r.hid), 2);
    }

    #[test]
    fn resync_sends_lighting_again() {
        let mut r = rig();
        r.runner.step(0.0, &temp(40.0));
        r.runner.step(1.0, &temp(40.0));
        assert_eq!(*r.connects.borrow(), 1);
        r.runner.resync();
        r.runner.step(2.0, &temp(40.0));
        assert_eq!(*r.connects.borrow(), 2, "reconnects");
        assert_eq!(color_writes(&r.hid), 2, "lighting sent again");
    }

    #[test]
    fn device_absent_is_retried_not_fatal() {
        let mut r = rig();
        *r.fail_connect.borrow_mut() = true;
        assert!(!r.runner.step(0.0, &temp(40.0)).connected);
        assert!(!r.runner.step(2.0, &temp(40.0)).connected);
        *r.fail_connect.borrow_mut() = false;
        assert!(!r.runner.step(3.0, &temp(40.0)).connected, "retry only every 5 s");
        assert!(r.runner.step(6.0, &temp(40.0)).connected);
    }

    #[test]
    fn no_sensor_means_failsafe_duty_on_the_wire() {
        let mut r = rig();
        let rep = r.runner.step(0.0, &HashMap::new());
        assert!(rep.outcomes[0].failsafe);
        assert_eq!(duty_writes(&r.hid), vec![60]);
    }

    #[test]
    fn reload_changes_curve_and_lighting_without_reconnecting() {
        let mut r = rig();
        r.runner.step(0.0, &temp(40.0));
        let before = color_writes(&r.hid);
        let mut cfg = r.runner.cfg.clone();
        cfg.fans[0].curve = crate::curve::Curve(vec![(0.0, 50.0), (100.0, 50.0)]);
        cfg.lighting[0].colors = vec!["00FF00".into()];
        r.runner.reload(cfg);
        assert_eq!(color_writes(&r.hid), before + 1);
        r.runner.step(1.0, &temp(40.0));
        assert_eq!(*r.connects.borrow(), 1);
        assert!(duty_writes(&r.hid).iter().any(|d| *d > 0), "new curve is used");
    }

    #[test]
    fn lighting_is_sent_again_after_connect() {
        let mut r = rig();
        r.runner.step(0.0, &temp(40.0));
        let first = color_writes(&r.hid);
        assert!(first >= 1);
        r.runner.step(1.0, &temp(40.0));
        assert_eq!(color_writes(&r.hid), first, "not yet");
        r.runner.step(3.5, &temp(40.0));
        assert_eq!(color_writes(&r.hid), first * 2, "re-sent once after 3 s");
        r.runner.step(11.0, &temp(40.0));
        assert_eq!(color_writes(&r.hid), first * 3, "and once more after 10 s");
        r.runner.step(12.0, &temp(40.0));
        assert_eq!(color_writes(&r.hid), first * 3, "then never again");
    }

    #[test]
    fn per_led_lighting_sends_one_colour_per_led() {
        use crate::config::Segment;
        let mut r = rig();
        let mut cfg = r.runner.cfg.clone();
        cfg.lighting[0].mode = "super-fixed".into();
        cfg.lighting[0].segments = vec![
            Segment { name: "A".into(), leds: 2, colors: vec!["FF0000".into()] },
            Segment { name: "B".into(), leds: 3, colors: vec!["00FF00".into(), "0000FF".into()] },
        ];
        r.runner.step(0.0, &temp(40.0));
        r.runner.reload(cfg);
        let w = r.hid.borrow().writes.iter().rev().find(|w| w[0] == 0x22 && w[1] == 0x10).cloned().expect("per-LED packet");
        // device order is G, R, B; LEDs 0-1 red, 2 green, 3 blue, 4 green
        assert_eq!(&w[4..4 + 15], &[0, 255, 0, 0, 255, 0, 255, 0, 0, 0, 0, 255, 255, 0, 0][..]);
    }

    #[test]
    fn shutdown_leaves_nzxt_fans_alone() {
        let mut r = rig();
        r.runner.step(0.0, &temp(40.0));
        let before = duty_writes(&r.hid).len();
        r.runner.shutdown();
        assert_eq!(duty_writes(&r.hid).len(), before);
    }
}
