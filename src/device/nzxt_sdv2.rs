//! NZXT Smart Device V2 (also sold as RGB & Fan Controller) over USB HID.
//!
//! Protocol taken from liquidctl's `SmartDevice2` driver (GPL-3.0, Jonas Malaco et al.);
//! packets are verified byte-for-byte against liquidctl in the test-suite.
//!
//! All reports are 64 bytes; byte 0 is the report id / command.
//!   fan duty : 62 01 <1<<ch> 00 00 00 ...   duty % at byte 3+ch (ch = 0..2)
//!   colors   : 28 03 <cid> 00 <mode> <speed> <moving> <backward> <b9> <b10> + G R B ...
//!   init     : 60 02 01 e8 <int> 01 e8 <int> / 60 03 / 10 01 / 20 03
//!   status   : 67 02 ...  (mode@16+i, rpm@24+2i LE, duty@40+i, noise@56)

use super::HidTransport;
use anyhow::{bail, Result};

pub const VID: u16 = 0x1e71;
/// Smart Device V2 (0x2006), its F103 variant (0x200d) and F401 variant (0x200f).
pub const PIDS: &[u16] = &[0x2006, 0x200d, 0x200f];
pub const REPORT_LEN: usize = 64;
pub const FAN_CHANNELS: u8 = 3;
pub const LED_CHANNELS: u8 = 2;

pub type Packet = [u8; REPORT_LEN];

fn pkt(bytes: &[u8]) -> Packet {
    let mut p = [0u8; REPORT_LEN];
    p[..bytes.len()].copy_from_slice(bytes);
    p
}

/// Packets sent at start-up: enable status reporting and request firmware/lighting info.
pub fn init_packets() -> Vec<Packet> {
    let update_interval: u8 = 1; // status report every 0.5 s (liquidctl: 1 + round((secs - .5) / .25))
    vec![
        pkt(&[0x60, 0x02, 0x01, 0xe8, update_interval, 0x01, 0xe8, update_interval]),
        pkt(&[0x60, 0x03]),
        pkt(&[0x10, 0x01]),
        pkt(&[0x20, 0x03]),
    ]
}

/// Fixed duty for fan channel `ch` (0-based, 0..=2). Duty is clamped to 0..=100.
pub fn duty_packet(ch: u8, duty: u8) -> Result<Packet> {
    if ch >= FAN_CHANNELS {
        bail!("fan channel index {ch} out of range");
    }
    let mut b = [0x62, 0x01, 1u8 << ch, 0x00, 0x00, 0x00];
    b[3 + ch as usize] = duty.min(100);
    Ok(pkt(&b))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Speed {
    Slowest = 0,
    Slower = 1,
    Normal = 2,
    Faster = 3,
    Fastest = 4,
}

impl Speed {
    pub fn parse(s: &str) -> Result<Speed> {
        Ok(match s.to_ascii_lowercase().as_str() {
            "slowest" => Speed::Slowest,
            "slower" => Speed::Slower,
            "normal" => Speed::Normal,
            "faster" => Speed::Faster,
            "fastest" => Speed::Fastest,
            other => bail!("unknown speed '{other}' (slowest|slower|normal|faster|fastest)"),
        })
    }
}

pub struct ModeDef {
    pub name: &'static str,
    mval: u8,
    mod3: u8,
    mod4: u8,
    pub min_colors: usize,
    pub max_colors: usize,
}

const fn m(name: &'static str, mval: u8, mod3: u8, mod4: u8, min_colors: usize, max_colors: usize) -> ModeDef {
    ModeDef { name, mval, mod3, mod4, min_colors, max_colors }
}

/// Lighting modes (same table as liquidctl; "super-*"/"wings" modes are not exposed yet).
pub const MODES: &[ModeDef] = &[
    m("off", 0x00, 0x00, 0x00, 0, 0),
    m("fixed", 0x00, 0x00, 0x00, 1, 1),
    m("fading", 0x01, 0x00, 0x00, 1, 8),
    m("spectrum-wave", 0x02, 0x00, 0x00, 0, 0),
    m("marquee-3", 0x03, 0x00, 0x00, 1, 1),
    m("marquee-4", 0x03, 0x01, 0x00, 1, 1),
    m("marquee-5", 0x03, 0x02, 0x00, 1, 1),
    m("marquee-6", 0x03, 0x03, 0x00, 1, 1),
    m("covering-marquee", 0x04, 0x00, 0x00, 1, 8),
    m("alternating-3", 0x05, 0x00, 0x00, 2, 2),
    m("alternating-4", 0x05, 0x01, 0x00, 2, 2),
    m("alternating-5", 0x05, 0x02, 0x00, 2, 2),
    m("alternating-6", 0x05, 0x03, 0x00, 2, 2),
    m("moving-alternating-3", 0x05, 0x00, 0x10, 2, 2),
    m("moving-alternating-4", 0x05, 0x01, 0x10, 2, 2),
    m("moving-alternating-5", 0x05, 0x02, 0x10, 2, 2),
    m("moving-alternating-6", 0x05, 0x03, 0x10, 2, 2),
    m("pulse", 0x06, 0x00, 0x00, 1, 8),
    m("breathing", 0x07, 0x00, 0x00, 1, 8),
    m("candle", 0x08, 0x00, 0x00, 1, 1),
    m("starry-night", 0x09, 0x00, 0x00, 1, 1),
    m("rainbow-flow", 0x0b, 0x00, 0x00, 0, 0),
    m("super-rainbow", 0x0c, 0x00, 0x00, 0, 0),
    m("rainbow-pulse", 0x0d, 0x00, 0x00, 0, 0),
];

pub fn find_mode(name: &str) -> Option<&'static ModeDef> {
    MODES.iter().find(|m| m.name == name)
}

/// Bit mask for an LED channel: 1 -> 0x01, 2 -> 0x02, 0 (sync) -> 0x03 (both).
pub fn led_cid(channel: u8) -> Result<u8> {
    match channel {
        0 => Ok((1 << LED_CHANNELS) - 1),
        c if c <= LED_CHANNELS => Ok(1 << (c - 1)),
        c => bail!("LED channel {c} out of range (1..={LED_CHANNELS}, 0 = both)"),
    }
}

pub fn scale_color(c: (u8, u8, u8), brightness: f32) -> (u8, u8, u8) {
    let b = brightness.clamp(0.0, 1.0);
    let f = |v: u8| (v as f32 * b).round() as u8;
    (f(c.0), f(c.1), f(c.2))
}

/// Build the lighting packet for a mode. `colors` are (R, G, B).
pub fn color_packet(cid: u8, mode: &str, colors: &[(u8, u8, u8)], speed: Speed) -> Result<Packet> {
    let def = find_mode(mode).ok_or_else(|| anyhow::anyhow!("unknown lighting mode '{mode}' (see `camlite modes`)"))?;
    let mut cols: Vec<(u8, u8, u8)> = colors.to_vec();
    if cols.len() < def.min_colors {
        bail!("mode '{mode}' needs at least {} color(s)", def.min_colors);
    }
    if def.max_colors == 0 {
        cols = vec![(0, 0, 0)];
    } else if cols.len() > def.max_colors {
        cols.truncate(def.max_colors);
    }
    let byte7 = (def.mod4 & 0x10) >> 4; // "moving" flag
    let byte8 = 0; // forward
    let byte9 = if def.mval == 0x03 { def.mod3 } else { cols.len() as u8 };
    let byte10 = if def.mval == 0x05 { def.mod3 } else { 0 };
    let mut b = vec![0x28, 0x03, cid, 0x00, def.mval, speed as u8, byte7, byte8, byte9, byte10];
    for (r, g, bl) in &cols {
        b.extend_from_slice(&[*g, *r, *bl]); // device order is G, R, B
    }
    Ok(pkt(&b))
}

/// Per-LED ("super") modes: each LED gets its own colour, up to 40 per channel.
pub const MAX_LEDS_PER_CHANNEL: usize = 40;

/// (mode, mod3) bytes for the independent-LED modes.
fn super_mode(name: &str) -> Option<(u8, u8)> {
    match name {
        "super-fixed" => Some((0x01, 0x00)),
        "super-breathing" => Some((0x03, 0x19)),
        _ => None,
    }
}

pub fn is_per_led_mode(name: &str) -> bool {
    super_mode(name).is_some()
}

/// Packets for an independent-LED mode: first 20 colours, remaining 20 colours, then the
/// "apply" report. `colors` are (R, G, B) in LED order along the channel; missing LEDs are off.
pub fn per_led_packets(cid: u8, mode: &str, colors: &[(u8, u8, u8)]) -> Result<Vec<Packet>> {
    let (mval, mod3) = super_mode(mode).ok_or_else(|| anyhow::anyhow!("'{mode}' is not a per-LED mode (super-fixed | super-breathing)"))?;
    if colors.is_empty() {
        bail!("per-LED mode needs at least one colour");
    }
    let mut leds: Vec<u8> = Vec::with_capacity(MAX_LEDS_PER_CHANNEL * 3);
    for (r, g, b) in colors.iter().take(MAX_LEDS_PER_CHANNEL) {
        leds.extend_from_slice(&[*g, *r, *b]); // device order is G, R, B
    }
    leds.resize(MAX_LEDS_PER_CHANNEL * 3, 0);
    let mut first = vec![0x22, 0x10, cid, 0x00];
    first.extend_from_slice(&leds[..60]);
    let mut second = vec![0x22, 0x11, cid, 0x00];
    second.extend_from_slice(&leds[60..]);
    let apply = [0x22, 0xa0, cid, 0x00, mval, mod3, 0x00, 0x00, 0x00, 0x00, 0x64, 0x00, 0x32, 0x00, 0x00, 0x01];
    Ok(vec![pkt(&first), pkt(&second), pkt(&apply)])
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FanStatus {
    /// 0 = not connected, 1 = DC, 2 = PWM
    pub mode: u8,
    pub rpm: u16,
    pub duty: u8,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub fans: [FanStatus; FAN_CHANNELS as usize],
    pub noise_db: u8,
}

pub fn parse_status(msg: &[u8]) -> Option<Status> {
    if msg.len() < 57 || msg[0] != 0x67 || msg[1] != 0x02 {
        return None;
    }
    let mut s = Status { noise_db: msg[56], ..Default::default() };
    for i in 0..FAN_CHANNELS as usize {
        s.fans[i] = FanStatus {
            mode: msg[16 + i],
            rpm: (msg[25 + 2 * i] as u16) << 8 | msg[24 + 2 * i] as u16,
            duty: msg[40 + i],
        };
    }
    Some(s)
}

#[derive(Debug, Clone, Default)]
pub struct DeviceInfo {
    pub firmware: Option<String>,
    /// (led channel 1-based, accessory name)
    pub accessories: Vec<(u8, String)>,
}

fn accessory_name(id: u8) -> String {
    match id {
        0x01 => "HUE+ LED Strip".into(),
        0x02 => "AER RGB 1".into(),
        0x04 => "HUE 2 LED Strip 300 mm".into(),
        0x05 => "HUE 2 LED Strip 250 mm".into(),
        0x06 => "HUE 2 LED Strip 200 mm".into(),
        0x07 => "HUE 2 Cable Comb".into(),
        0x09 => "HUE 2 Underglow 300 mm".into(),
        0x0a => "HUE 2 Underglow 200 mm".into(),
        0x0b => "AER RGB 2 120 mm".into(),
        0x0c => "AER RGB 2 140 mm".into(),
        0x13 => "F120 RGB".into(),
        0x14 => "F140 RGB".into(),
        0x17 => "F140 RGB Core".into(),
        0x1b => "F240 RGB Core".into(),
        0x1d => "F360 RGB Core".into(),
        other => format!("unknown accessory 0x{other:02x}"),
    }
}

const MAX_ACCESSORIES_PER_CHANNEL: usize = 6;

pub struct SmartDevice2<T: HidTransport> {
    t: T,
}

impl<T: HidTransport> SmartDevice2<T> {
    pub fn new(t: T) -> Self {
        Self { t }
    }

    pub fn transport(&mut self) -> &mut T {
        &mut self.t
    }

    /// Start status reporting and read firmware / accessory information.
    /// Call after every (re)connect and after resume from sleep.
    pub fn initialize(&mut self) -> Result<DeviceInfo> {
        // drain stale reports
        let mut buf = [0u8; REPORT_LEN];
        for _ in 0..64 {
            if self.t.read(&mut buf, 0)? == 0 {
                break;
            }
        }
        for p in init_packets() {
            self.t.write(&p)?;
        }
        let mut info = DeviceInfo::default();
        let (mut got_fw, mut got_led) = (false, false);
        for _ in 0..12 {
            let n = self.t.read(&mut buf, 500)?;
            if n < 2 {
                continue;
            }
            match (buf[0], buf[1]) {
                (0x11, 0x01) if n > 0x13 => {
                    info.firmware = Some(format!("{}.{}.{}", buf[0x11], buf[0x12], buf[0x13]));
                    got_fw = true;
                }
                (0x21, 0x03) if n > 14 => {
                    let channels = buf[14] as usize;
                    for c in 0..channels {
                        for a in 0..MAX_ACCESSORIES_PER_CHANNEL {
                            let idx = 15 + c * MAX_ACCESSORIES_PER_CHANNEL + a;
                            if idx >= n {
                                break;
                            }
                            let id = buf[idx];
                            if id == 0 {
                                break;
                            }
                            info.accessories.push((c as u8 + 1, accessory_name(id)));
                        }
                    }
                    got_led = true;
                }
                _ => {}
            }
            if got_fw && got_led {
                return Ok(info);
            }
        }
        if !got_fw && !got_led {
            bail!("device did not answer the initialisation request");
        }
        Ok(info)
    }

    /// Set a fixed duty (0..=100) on fan channel `channel` (1-based, 1..=3).
    pub fn set_duty(&mut self, channel: u8, duty: u8) -> Result<()> {
        if channel == 0 {
            bail!("fan channels are 1..=3");
        }
        let p = duty_packet(channel - 1, duty)?;
        self.t.write(&p)
    }

    pub fn set_color(&mut self, channel: u8, mode: &str, colors: &[(u8, u8, u8)], speed: Speed) -> Result<()> {
        let p = color_packet(led_cid(channel)?, mode, colors, speed)?;
        self.t.write(&p)
    }

    /// Independent LEDs (`super-fixed` / `super-breathing`): one colour per LED along the channel.
    pub fn set_leds(&mut self, channel: u8, mode: &str, colors: &[(u8, u8, u8)]) -> Result<()> {
        for p in per_led_packets(led_cid(channel)?, mode, colors)? {
            self.t.write(&p)?;
        }
        Ok(())
    }

    /// Wait up to `timeout_ms` for a status report (fan RPM / duty).
    pub fn read_status(&mut self, timeout_ms: i32) -> Result<Option<Status>> {
        let mut buf = [0u8; REPORT_LEN];
        let mut latest = None;
        let mut wait = timeout_ms;
        for _ in 0..32 {
            let n = self.t.read(&mut buf, wait)?;
            if n == 0 {
                break;
            }
            if let Some(s) = parse_status(&buf[..n]) {
                latest = Some(s);
                wait = 0; // drain whatever else is queued, keep the newest
            }
        }
        Ok(latest)
    }
}

#[cfg(test)]
pub mod mock {
    use super::*;
    use std::collections::VecDeque;

    #[derive(Default)]
    pub struct MockHid {
        pub writes: Vec<Vec<u8>>,
        pub reads: VecDeque<Vec<u8>>,
        /// Reports that only become readable once something has been written
        /// (models the device answering requests).
        pub after_write: VecDeque<Vec<u8>>,
        pub fail_writes: bool,
    }

    impl HidTransport for MockHid {
        fn write(&mut self, data: &[u8]) -> Result<()> {
            if self.fail_writes {
                bail!("mock write failure");
            }
            self.writes.push(data.to_vec());
            while let Some(r) = self.after_write.pop_front() {
                self.reads.push_back(r);
            }
            Ok(())
        }
        fn read(&mut self, buf: &mut [u8], _timeout_ms: i32) -> Result<usize> {
            match self.reads.pop_front() {
                Some(v) => {
                    let n = v.len().min(buf.len());
                    buf[..n].copy_from_slice(&v[..n]);
                    Ok(n)
                }
                None => Ok(0),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mock::MockHid;
    use super::*;

    fn golden() -> serde_json::Value {
        serde_json::from_str(include_str!("../../tests/fixtures/golden_packets.json")).unwrap()
    }

    fn g(key: &str) -> Vec<Vec<u8>> {
        golden()[key]
            .as_array()
            .unwrap_or_else(|| panic!("missing golden {key}"))
            .iter()
            .map(|w| w.as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect())
            .collect()
    }

    #[test]
    fn duty_packets_match_liquidctl() {
        for ch in 1..=3u8 {
            assert_eq!(duty_packet(ch - 1, 37).unwrap().to_vec(), g(&format!("duty_fan{ch}_37"))[0]);
        }
        assert_eq!(duty_packet(0, 100).unwrap().to_vec(), g("duty_fan1_100")[0]);
        assert_eq!(duty_packet(2, 0).unwrap().to_vec(), g("duty_fan3_0")[0]);
        assert_eq!(duty_packet(0, 250).unwrap()[3], 100); // clamped
        assert!(duty_packet(3, 10).is_err());
    }

    #[test]
    fn color_packets_match_liquidctl() {
        let sp = Speed::Normal;
        assert_eq!(color_packet(led_cid(1).unwrap(), "fixed", &[(0xFF, 0x50, 0x00)], sp).unwrap().to_vec(), g("fixed_led1_ff5000")[0]);
        assert_eq!(color_packet(led_cid(2).unwrap(), "fixed", &[(0x08, 0x02, 0x00)], sp).unwrap().to_vec(), g("fixed_led2_dim")[0]);
        assert_eq!(color_packet(led_cid(0).unwrap(), "off", &[], sp).unwrap().to_vec(), g("off_sync")[0]);
        assert_eq!(color_packet(1, "spectrum-wave", &[], sp).unwrap().to_vec(), g("spectrum_led1")[0]);
        assert_eq!(color_packet(1, "breathing", &[(255, 0, 0), (0, 0, 255)], Speed::Faster).unwrap().to_vec(), g("breathing_led1_faster")[0]);
        assert_eq!(color_packet(1, "candle", &[(1, 2, 3)], sp).unwrap().to_vec(), g("candle_led1")[0]);
        assert_eq!(color_packet(1, "marquee-5", &[(10, 20, 30)], sp).unwrap().to_vec(), g("marquee5_led1")[0]);
    }

    #[test]
    fn per_led_packets_match_liquidctl() {
        let cols: Vec<(u8, u8, u8)> = (0..26u32).map(|i| ((i * 6) as u8, (255 - i * 5) as u8, ((i * 13) % 256) as u8)).collect();
        let ours: Vec<Vec<u8>> = per_led_packets(1, "super-fixed", &cols).unwrap().iter().map(|p| p.to_vec()).collect();
        assert_eq!(ours, g("super_fixed_led1_26"));
        let ours: Vec<Vec<u8>> = per_led_packets(2, "super-breathing", &cols[..5]).unwrap().iter().map(|p| p.to_vec()).collect();
        assert_eq!(ours, g("super_breathing_led2_5"));
        assert!(per_led_packets(1, "fixed", &cols).is_err());
    }

    #[test]
    fn init_packets_match_liquidctl() {
        let expected = g("init");
        let ours: Vec<Vec<u8>> = init_packets().iter().map(|p| p.to_vec()).collect();
        assert_eq!(ours, expected);
    }

    #[test]
    fn color_errors() {
        assert!(color_packet(1, "nope", &[], Speed::Normal).is_err());
        assert!(color_packet(1, "fixed", &[], Speed::Normal).is_err());
        assert!(led_cid(3).is_err());
    }

    #[test]
    fn brightness_scaling() {
        assert_eq!(scale_color((255, 80, 0), 1.0), (255, 80, 0));
        assert_eq!(scale_color((255, 80, 0), 0.03), (8, 2, 0));
        assert_eq!(scale_color((255, 80, 0), 0.0), (0, 0, 0));
        assert_eq!(scale_color((255, 80, 0), 5.0), (255, 80, 0));
    }

    fn status_report() -> Vec<u8> {
        let mut m = vec![0u8; 64];
        m[0] = 0x67;
        m[1] = 0x02;
        m[16] = 2; // fan1 PWM
        m[17] = 2;
        m[18] = 0; // fan3 not connected
        m[24] = 0x3b; // 0x023b = 571 rpm
        m[25] = 0x02;
        m[26] = 0x73;
        m[27] = 0x02; // 627
        m[40] = 12;
        m[41] = 10;
        m[42] = 0;
        m[56] = 33;
        m
    }

    #[test]
    fn parses_status() {
        let s = parse_status(&status_report()).unwrap();
        assert_eq!(s.fans[0], FanStatus { mode: 2, rpm: 571, duty: 12 });
        assert_eq!(s.fans[1], FanStatus { mode: 2, rpm: 627, duty: 10 });
        assert_eq!(s.fans[2].mode, 0);
        assert_eq!(s.noise_db, 33);
        assert!(parse_status(&[0x68, 0x02]).is_none());
        assert!(parse_status(&[0x67, 0x02, 0, 0]).is_none());
    }

    #[test]
    fn initialize_reads_firmware_and_accessories() {
        let mut fw = vec![0u8; 64];
        fw[0] = 0x11;
        fw[1] = 0x01;
        fw[0x11] = 1;
        fw[0x12] = 13;
        fw[0x13] = 0;
        let mut led = vec![0u8; 64];
        led[0] = 0x21;
        led[1] = 0x03;
        led[14] = 2; // two channels
        for a in 0..4 {
            led[15 + a] = 0x0b; // 4x AER RGB 2 120mm on channel 1
        }
        led[15 + 6] = 0x04; // strip on channel 2
        let mut dev = MockHid::default();
        dev.reads.push_back(status_report()); // stale report, must be drained
        dev.after_write.push_back(status_report()); // unrelated report first
        dev.after_write.push_back(fw);
        dev.after_write.push_back(led);
        let mut sd = SmartDevice2::new(dev);
        let info = sd.initialize().unwrap();
        assert_eq!(info.firmware.as_deref(), Some("1.13.0"));
        assert_eq!(info.accessories.len(), 5);
        assert_eq!(info.accessories[0], (1, "AER RGB 2 120 mm".to_string()));
        assert_eq!(info.accessories[4], (2, "HUE 2 LED Strip 300 mm".to_string()));
        assert_eq!(sd.transport().writes.len(), 4);
    }

    #[test]
    fn initialize_fails_when_device_silent() {
        let mut sd = SmartDevice2::new(MockHid::default());
        assert!(sd.initialize().is_err());
    }

    #[test]
    fn set_duty_writes_packet_and_propagates_errors() {
        let mut sd = SmartDevice2::new(MockHid::default());
        sd.set_duty(2, 55).unwrap();
        assert_eq!(sd.transport().writes[0][..6], [0x62, 0x01, 0x02, 0x00, 55, 0x00]);
        assert!(sd.set_duty(0, 10).is_err());
        sd.transport().fail_writes = true;
        assert!(sd.set_duty(1, 10).is_err());
    }

    #[test]
    fn read_status_returns_newest() {
        let mut a = status_report();
        let mut b = status_report();
        a[40] = 5;
        b[40] = 77;
        let mut dev = MockHid::default();
        dev.reads.push_back(a);
        dev.reads.push_back(b);
        let mut sd = SmartDevice2::new(dev);
        assert_eq!(sd.read_status(100).unwrap().unwrap().fans[0].duty, 77);
        assert!(sd.read_status(100).unwrap().is_none());
    }
}
