//! JSON configuration: fans (curve + sensor source + filter) and lighting.

use crate::curve::Curve;
use crate::filter::FilterCfg;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// Where a fan channel takes its temperature from.
///
/// JSON forms:
///   "cpu.tctl"
///   { "max": ["cpu.tctl", { "sensor": "gpu.0.temp", "scale": 0.8 }] }
///   { "avg": ["cpu.tctl", "gpu.0.temp"] }
///   { "weighted": [[0.7, "cpu.tctl"], [0.3, "gpu.0.temp"]] }
///   { "sensor": "gpu.0.temp", "scale": 0.8, "offset": -5 }
///
/// Sensors that are temporarily unavailable are skipped (weights are
/// renormalised); if none is available the fan falls back to `failsafe_duty`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Source {
    Sensor(String),
    Max { max: Vec<Source> },
    Avg { avg: Vec<Source> },
    Weighted { weighted: Vec<(f32, Source)> },
    Scaled {
        sensor: String,
        #[serde(default = "one")]
        scale: f32,
        #[serde(default)]
        offset: f32,
    },
}

fn one() -> f32 {
    1.0
}

impl Source {
    pub fn eval(&self, r: &HashMap<String, f32>) -> Option<f32> {
        match self {
            Source::Sensor(id) => r.get(id).copied(),
            Source::Scaled { sensor, scale, offset } => r.get(sensor).map(|v| v * scale + offset),
            Source::Max { max } => max.iter().filter_map(|s| s.eval(r)).fold(None, |a, v| {
                Some(a.map_or(v, |x: f32| x.max(v)))
            }),
            Source::Avg { avg } => {
                let v: Vec<f32> = avg.iter().filter_map(|s| s.eval(r)).collect();
                if v.is_empty() {
                    None
                } else {
                    Some(v.iter().sum::<f32>() / v.len() as f32)
                }
            }
            Source::Weighted { weighted } => {
                let mut num = 0.0;
                let mut den = 0.0;
                for (w, s) in weighted {
                    if let Some(v) = s.eval(r) {
                        num += w * v;
                        den += w;
                    }
                }
                if den > 0.0 {
                    Some(num / den)
                } else {
                    None
                }
            }
        }
    }

    /// All sensor ids referenced (for validation / diagnostics).
    pub fn sensor_ids(&self, out: &mut Vec<String>) {
        match self {
            Source::Sensor(id) => out.push(id.clone()),
            Source::Scaled { sensor, .. } => out.push(sensor.clone()),
            Source::Max { max } => max.iter().for_each(|s| s.sensor_ids(out)),
            Source::Avg { avg } => avg.iter().for_each(|s| s.sensor_ids(out)),
            Source::Weighted { weighted } => weighted.iter().for_each(|(_, s)| s.sensor_ids(out)),
        }
    }
}

fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}

/// Which controller a fan output belongs to.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "lowercase")]
pub enum FanKind {
    /// NZXT Smart Device V2, channels 1..=3.
    #[default]
    Nzxt,
    /// Motherboard header driven through the Super I/O chip, channels 1..=7.
    Mobo,
}

impl FanCfg {
    /// Lowest duty ever sent: the configured minimum, but never below the safety floor of
    /// headers that must keep moving (CPU fan, CPU OPT, AIO pump).
    pub fn effective_min(&self) -> f32 {
        let floor = match (self.kind, self.channel) {
            (FanKind::Mobo, 2) | (FanKind::Mobo, 5) => 20.0,
            (FanKind::Mobo, 7) => 50.0,
            _ => 0.0,
        };
        self.min_duty.max(floor)
    }
}

impl Config {
    /// Make sure all 7 motherboard headers exist in the working fans, copying curve and
    /// filter of an existing fan so they start with something sensible.
    pub fn add_mobo_fans(&mut self) {
        let tmpl = self.fans.first().cloned();
        for (i, name) in crate::sensors::superio::HEADER_NAMES.iter().enumerate() {
            let ch = i as u8 + 1;
            if self.fans.iter().any(|f| f.kind == FanKind::Mobo && f.channel == ch) {
                continue;
            }
            let mut f = tmpl.clone().unwrap_or_else(|| FanCfg {
                name: String::new(),
                channel: ch,
                kind: FanKind::Mobo,
                enabled: false,
                source: Source::Sensor("cpu.tctl".into()),
                curve: crate::curve::Curve::new(vec![(20.0, 25.0), (60.0, 40.0), (85.0, 100.0)]),
                filter: Default::default(),
                min_duty: 0.0,
                max_duty: 100.0,
            });
            f.name = name.to_string();
            f.channel = ch;
            f.kind = FanKind::Mobo;
            f.enabled = false; // BIOS keeps control until the user opts in per header
            self.fans.push(f);
        }
        self.sync_active_profile();
    }
}

impl FanKind {
    pub fn is_nzxt(&self) -> bool {
        *self == FanKind::Nzxt
    }
    pub fn max_channel(self) -> u8 {
        match self {
            FanKind::Nzxt => 3,
            FanKind::Mobo => 7,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FanCfg {
    pub name: String,
    /// Output channel: Smart Device 1..=3, or motherboard header 1..=7 (see `kind`).
    pub channel: u8,
    #[serde(default, skip_serializing_if = "FanKind::is_nzxt")]
    pub kind: FanKind,
    /// false = leave this output alone (a motherboard header then keeps its BIOS curve).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    pub source: Source,
    pub curve: Curve,
    #[serde(default)]
    pub filter: FilterCfg,
    #[serde(default)]
    pub min_duty: f32,
    #[serde(default = "hundred")]
    pub max_duty: f32,
}

fn hundred() -> f32 {
    100.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LedCfg {
    /// LED channel on the Smart Device: 1 or 2.
    pub channel: u8,
    /// See `tabula modes`. Default "fixed".
    #[serde(default = "fixed")]
    pub mode: String,
    /// Hex colors "RRGGBB" (as many as the mode needs).
    #[serde(default)]
    pub colors: Vec<String>,
    /// 0.0..=1.0, applied by scaling the colors in software (like CAM does).
    #[serde(default = "one")]
    pub brightness: f32,
    /// slowest | slower | normal | faster | fastest
    #[serde(default = "normal")]
    pub speed: String,
    /// Used by the per-LED modes (`super-fixed`, `super-breathing`): one entry per device
    /// on the channel, in daisy-chain order, each with its own LED colours.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<Segment>,
    /// Calibration helper: while the settings window is open, light only this LED (0-based).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_led: Option<usize>,
}

/// One device (fan or strip) on an LED channel.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Segment {
    pub name: String,
    /// Number of LEDs of this device.
    pub leds: usize,
    /// Hex colours: 1 = the whole device, `leds` = one per LED, anything in between repeats.
    pub colors: Vec<String>,
}

impl Segment {
    /// Colour of LED `i` of this segment.
    pub fn color_at(&self, i: usize) -> String {
        if self.colors.is_empty() {
            "000000".into()
        } else {
            self.colors[i % self.colors.len()].clone()
        }
    }
}

impl LedCfg {
    pub fn fixed(channel: u8, color: &str, brightness: f32) -> LedCfg {
        LedCfg { channel, mode: "fixed".into(), colors: vec![color.into()], brightness, speed: "normal".into(), segments: Vec::new(), test_led: None }
    }

    /// Per-LED colours (R,G,B) for the independent-LED modes, brightness applied.
    /// `Err` only if a colour string is invalid.
    pub fn per_led_colors(&self) -> Result<Vec<(u8, u8, u8)>> {
        let mut out = Vec::new();
        for seg in &self.segments {
            for i in 0..seg.leds {
                let rgb = parse_hex_color(&seg.color_at(i))?;
                out.push(crate::device::nzxt_sdv2::scale_color(rgb, self.brightness));
            }
        }
        Ok(out)
    }
}

/// Typical LED count of an accessory (what NZXT's own list suggests). Only a starting point:
/// the settings window has a calibration helper because some counts are not documented.
pub fn default_led_count(accessory: &str) -> usize {
    match accessory {
        "AER RGB 2 120 mm" | "AER RGB 2 140 mm" | "AER RGB 1" => 8,
        "F120 RGB" | "F140 RGB" | "F140 RGB Core" => 16,
        "HUE 2 LED Strip 300 mm" => 12,
        "HUE 2 LED Strip 250 mm" => 10,
        "HUE 2 LED Strip 200 mm" => 8,
        "HUE 2 Underglow 300 mm" => 15,
        "HUE 2 Underglow 200 mm" => 10,
        "HUE 2 Cable Comb" => 14,
        _ => 10,
    }
}

fn fixed() -> String {
    "fixed".into()
}
fn normal() -> String {
    "normal".into()
}

/// Motherboard LEDs (ASUS Aura USB controller): on-board/12 V RGB and the addressable header.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BoardLedCfg {
    pub enabled: bool,
    /// Colour of the on-board LEDs and 12 V RGB headers ("RRGGBB").
    pub rgb_color: String,
    /// Colour of the addressable (ARGB) header strip.
    pub argb_color: String,
    pub brightness: f32,
    /// Number of LEDs on the addressable header (a higher number than the real one is harmless).
    pub argb_leds: u8,
    /// Which addressable header(s) carry LEDs: 1..=3.
    pub argb_headers: u8,
    /// All LEDs off (overrides the colours).
    pub off: bool,
    /// "static", "breathing", "cycle", "rainbow" or "wave" (animated by Tabula).
    pub mode: String,
    /// Animation speed, 0.1 ..= 5.
    pub speed: f32,
}

impl Default for BoardLedCfg {
    fn default() -> Self {
        BoardLedCfg { enabled: false, rgb_color: "FF5000".into(), argb_color: "FF5000".into(), brightness: 1.0, argb_leds: 30, argb_headers: 1, off: false, mode: "static".into(), speed: 1.0 }
    }
}

/// RAM LEDs (ENE controllers on the DIMMs, over SMBus).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RamLedCfg {
    pub enabled: bool,
    pub color: String,
    pub brightness: f32,
    pub off: bool,
    /// Optional colour per module (in address order); empty/missing entries use `color`.
    pub module_colors: Vec<String>,
    /// Optional colour per LED of each module (static mode); empty entries use the module colour.
    pub module_leds: Vec<Vec<String>>,
    /// "static", "breathing", "flashing", "spectrum" or "rainbow" (hardware effects of the ENE chip).
    pub mode: String,
    /// Effect speed 0 (slow) ..= 4 (fast).
    pub speed: u8,
}

impl Default for RamLedCfg {
    fn default() -> Self {
        RamLedCfg { enabled: false, color: "FF5000".into(), brightness: 1.0, off: false, module_colors: vec![], module_leds: vec![], mode: "static".into(), speed: 2 }
    }
}

/// What a device must be sent so that pure red, green and blue look right on it: row 0 is the
/// colour to send for pure red, row 1 for pure green, row 2 for pure blue. Any other colour is
/// the same mix of these rows, so the correction holds for every colour and effect.
pub type Matrix = [[u8; 3]; 3];
pub const IDENTITY: Matrix = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];

/// Per-device colour correction: LEDs of different controllers render the same colour a bit
/// differently, so every device gets its own red, green and blue.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct CalCfg {
    /// Keys: hub1, hub2, board, argb, ram1, ram2. Missing = no correction.
    pub matrix: std::collections::BTreeMap<String, Matrix>,
    /// Settings of 0.15.x (percent gain per channel); still read, never written.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub gains: std::collections::BTreeMap<String, [u8; 3]>,
    /// Test colour shown on every device while the calibration page is open.
    pub test: Option<[u8; 3]>,
}

impl CalCfg {
    pub fn matrix(&self, key: &str) -> Matrix {
        if let Some(m) = self.matrix.get(key) {
            return *m;
        }
        match self.gains.get(key) {
            Some(g) => std::array::from_fn(|i| std::array::from_fn(|j| if i == j { ((255 * g[i].min(100) as u32 + 50) / 100) as u8 } else { 0 })),
            None => IDENTITY,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.matrix.is_empty() && self.gains.is_empty()
    }
}

fn hex_to_rgb(h: &str) -> Option<[u8; 3]> {
    let h = h.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// Send `c` through a device matrix.
pub fn apply_matrix(c: [u8; 3], m: &Matrix) -> [u8; 3] {
    std::array::from_fn(|j| {
        let sum: u32 = (0..3).map(|i| c[i] as u32 * m[i][j] as u32).sum();
        ((sum + 127) / 255).min(255) as u8
    })
}

/// Same for a "RRGGBB" colour; anything that is not a colour is returned unchanged.
pub fn calibrate_hex(h: &str, m: &Matrix) -> String {
    match hex_to_rgb(h) {
        Some(c) if *m != IDENTITY => {
            let o = apply_matrix(c, m);
            format!("{:02X}{:02X}{:02X}", o[0], o[1], o[2])
        }
        _ => h.to_string(),
    }
}

/// Let the lights follow the Windows accent colour (which can follow the wallpaper).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FollowCfg {
    pub enabled: bool,
    pub hub: bool,
    pub board: bool,
    pub ram: bool,
    /// 0 = use the accent as Windows gives it; 1..=100 = push it towards a pure, bright colour.
    pub vivid: u8,
    /// Fade from the old accent to the new one instead of jumping.
    pub smooth: bool,
    /// Fade length in seconds.
    pub fade_s: f32,
    /// Fade round the colour wheel (through the in-between hues) instead of a plain cross-fade.
    pub fade_hue: bool,
    /// Tone priority: -100 (cooler) ..= 100 (warmer); 0 = as Windows says.
    pub tone: i8,
}

impl FollowCfg {
    /// The accent as the lights should use it: tone priority first, then the vivid push.
    pub fn adjust(&self, rgb: (u8, u8, u8)) -> (u8, u8, u8) {
        crate::accent::vivid(crate::accent::tone(rgb, self.tone), self.vivid)
    }
}

impl Default for FollowCfg {
    fn default() -> Self {
        FollowCfg { enabled: false, hub: true, board: true, ram: true, vivid: 0, smooth: false, fade_s: 2.0, fade_hue: false, tone: 0 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub follow_windows: FollowCfg,
    pub calibration: CalCfg,
    pub ram_led: RamLedCfg,
    pub board_led: BoardLedCfg,
    /// Control loop period in milliseconds.
    pub poll_ms: u64,
    /// Duty used when a fan has no valid temperature (and when the program exits).
    pub failsafe_duty: f32,
    /// Re-send the current duties at least this often (seconds).
    pub keepalive_s: f32,
    /// Optional explicit path of the PawnIO AMDFamily17.bin module.
    pub pawnio_module: Option<String>,
    /// Drive the motherboard fan headers (Super I/O). Off by default: opt-in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mobo_fans: bool,
    /// Working copy of the fans: what the control loop uses right now.
    pub fans: Vec<FanCfg>,
    pub lighting: Vec<LedCfg>,
    /// Fan profiles saved by the user (the built-in presets are not stored here).
    pub profiles: Vec<crate::profiles::Profile>,
    /// Name of the active profile (a built-in preset or one of `profiles`).
    pub active_profile: String,
}

impl Default for Config {
    fn default() -> Self {
        let curve = Curve::new(vec![
            (20.0, 0.0),
            (50.0, 0.0),
            (55.0, 10.0),
            (65.0, 30.0),
            (75.0, 55.0),
            (85.0, 100.0),
            (100.0, 100.0),
        ]);
        let fans = [(1u8, "Front"), (2, "Top"), (3, "Retro")]
            .iter()
            .map(|(c, n)| FanCfg {
                name: (*n).into(),
                channel: *c,
                kind: FanKind::Nzxt,
                enabled: true,
                source: Source::Sensor("cpu.tctl".into()),
                curve: curve.clone(),
                filter: FilterCfg::default(),
                min_duty: 0.0,
                max_duty: 100.0,
            })
            .collect();
        let lighting = vec![
            LedCfg::fixed(1, "FF5000", 1.0),
            LedCfg::fixed(2, "FF5000", 1.0),
        ];
        let mut cfg = Config { follow_windows: FollowCfg::default(), calibration: CalCfg::default(), poll_ms: 1000, failsafe_duty: 60.0, keepalive_s: 10.0, pawnio_module: None, mobo_fans: false, board_led: BoardLedCfg::default(), ram_led: RamLedCfg::default(), fans, lighting, profiles: Vec::new(), active_profile: String::new() };
        cfg.active_profile = crate::profiles::BALANCED.into();
        cfg.fans = crate::profiles::preset_fans(crate::profiles::BALANCED, &cfg.fans).unwrap_or_default();
        cfg
    }
}

/// Collapse the pretty-printer's multi-line `[ a, b ]` number pairs (curve points)
/// onto one line so config files stay readable.
pub fn compact_pairs(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == '[' {
            if let Some((a, c, end)) = parse_pair(&b, i) {
                out.push_str(&format!("[{a}, {c}]"));
                i = end;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn parse_pair(b: &[char], start: usize) -> Option<(String, String, usize)> {
    let mut i = start + 1;
    let skip = |i: &mut usize| {
        while *i < b.len() && b[*i].is_whitespace() {
            *i += 1;
        }
    };
    let num = |i: &mut usize| -> Option<String> {
        let s = *i;
        while *i < b.len() && (b[*i].is_ascii_digit() || matches!(b[*i], '.' | '-' | '+' | 'e' | 'E')) {
            *i += 1;
        }
        (*i > s).then(|| b[s..*i].iter().collect())
    };
    skip(&mut i);
    let a = num(&mut i)?;
    skip(&mut i);
    if b.get(i) != Some(&',') {
        return None;
    }
    i += 1;
    skip(&mut i);
    let c = num(&mut i)?;
    skip(&mut i);
    if b.get(i) != Some(&']') {
        return None;
    }
    Some((a, c, i + 1))
}

pub fn parse_hex_color(s: &str) -> Result<(u8, u8, u8)> {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("invalid color '{s}', expected RRGGBB");
    }
    let v = u32::from_str_radix(t, 16)?;
    Ok(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

impl Config {
    /// Copy of the settings with the colours replaced by `rgb` on the devices that follow
    /// Windows. Modes and brightness are kept; per-LED colour layouts are left alone.
    pub fn with_accent(&self, rgb: (u8, u8, u8)) -> Config {
        let mut c = self.clone();
        let f = &self.follow_windows;
        if !f.enabled {
            return c;
        }
        let rgb = f.adjust(rgb);
        let hex = format!("{:02X}{:02X}{:02X}", rgb.0, rgb.1, rgb.2);
        if f.hub {
            for l in c.lighting.iter_mut() {
                if crate::device::nzxt_sdv2::is_per_led_mode(&l.mode) {
                    continue;
                }
                if let Some(def) = crate::device::nzxt_sdv2::find_mode(&l.mode) {
                    if def.max_colors >= 1 {
                        l.colors = vec![hex.clone(); def.min_colors.max(1)];
                    }
                }
            }
        }
        if f.board {
            c.board_led.rgb_color = hex.clone();
            c.board_led.argb_color = hex.clone();
        }
        if f.ram {
            c.ram_led.color = hex;
            c.ram_led.module_colors.clear();
            c.ram_led.module_leds.clear();
        }
        c
    }

    /// The configuration as it must be sent to the hardware: the calibration test colour (only
    /// while `allow_test`, i.e. the window is open) and the per-device colour correction applied.
    pub fn calibrated(&self, allow_test: bool) -> Config {
        let mut c = self.clone();
        let cal = &self.calibration;
        if allow_test {
            if let Some(t) = cal.test {
                let hex = format!("{:02X}{:02X}{:02X}", t[0], t[1], t[2]);
                for l in c.lighting.iter_mut() {
                    l.mode = "fixed".into();
                    l.colors = vec![hex.clone()];
                    l.segments.clear();
                    l.brightness = 1.0;
                }
                c.board_led.mode = "static".into();
                c.board_led.off = false;
                c.board_led.rgb_color = hex.clone();
                c.board_led.argb_color = hex.clone();
                c.ram_led.mode = "static".into();
                c.ram_led.off = false;
                c.ram_led.color = hex;
                c.ram_led.module_colors.clear();
                c.ram_led.module_leds.clear();
            }
        }
        if cal.is_empty() {
            return c;
        }
        for l in c.lighting.iter_mut() {
            let g = cal.matrix(&format!("hub{}", l.channel));
            for col in l.colors.iter_mut() {
                *col = calibrate_hex(col, &g);
            }
            for seg in l.segments.iter_mut() {
                for col in seg.colors.iter_mut() {
                    *col = calibrate_hex(col, &g);
                }
            }
        }
        c.board_led.rgb_color = calibrate_hex(&c.board_led.rgb_color, &cal.matrix("board"));
        c.board_led.argb_color = calibrate_hex(&c.board_led.argb_color, &cal.matrix("argb"));
        let n = c.ram_led.module_colors.len().max(c.ram_led.module_leds.len()).max(2);
        let base = c.ram_led.color.clone();
        c.ram_led.module_colors.resize(n, String::new());
        for (i, col) in c.ram_led.module_colors.iter_mut().enumerate() {
            let src = if col.is_empty() { base.clone() } else { col.clone() };
            *col = calibrate_hex(&src, &cal.matrix(&format!("ram{}", i + 1)));
        }
        for (i, leds) in c.ram_led.module_leds.iter_mut().enumerate() {
            for col in leds.iter_mut().filter(|c| !c.is_empty()) {
                *col = calibrate_hex(col, &cal.matrix(&format!("ram{}", i + 1)));
            }
        }
        c
    }

    pub fn load(path: &Path) -> Result<Config> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        let mut cfg: Config = serde_json::from_str(&text).with_context(|| format!("invalid JSON in {}", path.display()))?;
        cfg.normalize();
        cfg.validate()?;
        Ok(cfg)
    }

    /// Portable first run: if the settings file does not exist yet, write the defaults.
    pub fn load_or_create(path: &Path) -> Result<(Config, bool)> {
        if path.is_file() {
            return Ok((Config::load(path)?, false));
        }
        let cfg = Config::default();
        cfg.save(path)?;
        Ok((cfg, true))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = compact_pairs(&serde_json::to_string_pretty(self)?);
        // write + rename so the running process never reads a half-written file
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text + "\n").with_context(|| format!("cannot write {}", tmp.display()))?;
        std::fs::rename(&tmp, path).with_context(|| format!("cannot replace {}", path.display()))
    }

    pub fn validate(&self) -> Result<()> {
        if self.poll_ms < 100 {
            bail!("poll_ms must be >= 100");
        }
        if !(0.0..=100.0).contains(&self.failsafe_duty) {
            bail!("failsafe_duty must be within 0..100");
        }
        let mut seen = std::collections::HashSet::new();
        for f in &self.fans {
            if !(1..=f.kind.max_channel()).contains(&f.channel) {
                bail!("fan '{}': channel must be 1..{}", f.name, f.kind.max_channel());
            }
            if !seen.insert((f.kind, f.channel)) {
                bail!("fan channel {} ({:?}) is configured twice", f.channel, f.kind);
            }
            f.curve.validate().map_err(|e| anyhow::anyhow!("fan '{}': {e}", f.name))?;
            if f.min_duty > f.max_duty || f.min_duty < 0.0 || f.max_duty > 100.0 {
                bail!("fan '{}': min_duty/max_duty invalid", f.name);
            }
        }
        for l in &self.lighting {
            if !(1..=2).contains(&l.channel) {
                bail!("lighting: channel must be 1 or 2");
            }
            if !(0.0..=1.0).contains(&l.brightness) {
                bail!("lighting channel {}: brightness must be 0..1", l.channel);
            }
            for c in &l.colors {
                parse_hex_color(c)?;
            }
            let total: usize = l.segments.iter().map(|s| s.leds).sum();
            // more than the controller can drive is not an error: the extra LEDs are ignored
            // (the engine logs a warning and the settings window shows one)
            let _ = total;
            for seg in &l.segments {
                for c in &seg.colors {
                    parse_hex_color(c)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn calibration_scales_per_device_and_test_colour_overrides() {
        let mut c = Config::default();
        c.lighting[0].mode = "fixed".into();
        c.lighting[0].colors = vec!["FF0000".into()];
        c.board_led.rgb_color = "FF8000".into();
        c.calibration.gains.insert("hub1".into(), [100, 50, 100]); // old format still works
        c.calibration.matrix.insert("board".into(), [[128, 0, 0], [0, 255, 0], [0, 0, 255]]);
        c.calibration.matrix.insert("ram2".into(), [[255, 0, 0], [0, 255, 0], [0, 0, 128]]);
        c.ram_led.color = "0000FF".into();
        let k = c.calibrated(false);
        assert_eq!(k.lighting[0].colors, vec!["FF0000".to_string()]);
        assert_eq!(k.board_led.rgb_color, "808000");
        assert_eq!(k.ram_led.module_colors, vec!["0000FF".to_string(), "000080".to_string()]);
        // the saved settings are untouched
        assert_eq!(c.board_led.rgb_color, "FF8000");
        // the test colour is shown only while the window is open
        c.calibration.test = Some([0, 255, 0]);
        assert_eq!(c.calibrated(false).lighting[0].colors, vec!["FF0000".to_string()]);
        let t = c.calibrated(true);
        assert_eq!(t.lighting[0].colors, vec!["008000".to_string()]); // test colour is calibrated too
        assert_eq!(t.board_led.rgb_color, "00FF00".to_string());
    }

    #[test]
    fn matrix_corrects_each_primary_separately() {
        // device whose red looks orange: send a little blue with red, and tone green down
        let m: Matrix = [[255, 0, 20], [0, 200, 0], [0, 0, 255]];
        assert_eq!(apply_matrix([255, 0, 0], &m), [255, 0, 20]);
        assert_eq!(apply_matrix([0, 255, 0], &m), [0, 200, 0]);
        assert_eq!(apply_matrix([0, 0, 255], &m), [0, 0, 255]);
        // mixes follow: white = sum of the rows, clamped
        assert_eq!(apply_matrix([255, 255, 255], &m), [255, 200, 255]);
        assert_eq!(apply_matrix([128, 0, 0], &IDENTITY), [128, 0, 0]);
        assert_eq!(calibrate_hex("FF0000", &m), "FF0014");
        assert_eq!(calibrate_hex("nope", &m), "nope");
        let mut cal = CalCfg::default();
        assert!(cal.is_empty());
        cal.gains.insert("x".into(), [50, 100, 100]);
        assert_eq!(cal.matrix("x")[0], [128, 0, 0]);
        assert_eq!(cal.matrix("y"), IDENTITY);
    }

    #[test]
    fn vivid_accent_is_applied_when_following_windows() {
        let mut c = Config::default();
        c.follow_windows.enabled = true;
        let pastel = (200, 150, 150);
        assert_eq!(c.with_accent(pastel).board_led.argb_color, "C89696");
        c.follow_windows.vivid = 100;
        assert_eq!(c.with_accent(pastel).board_led.argb_color, "FF0000");
    }

    #[test]
    fn follow_windows_replaces_only_colours() {
        let mut c = Config::default();
        assert_eq!(c.with_accent((1, 2, 3)), c, "off by default");
        c.follow_windows.enabled = true;
        c.board_led.mode = "rainbow".into();
        let a = c.with_accent((0, 128, 255));
        assert_eq!(a.lighting[0].colors, vec!["0080FF".to_string()]);
        assert_eq!(a.board_led.argb_color, "0080FF");
        assert_eq!(a.board_led.mode, "rainbow");
        assert_eq!(a.ram_led.color, "0080FF");
        c.follow_windows.board = false;
        assert_ne!(c.with_accent((0, 128, 255)).board_led.argb_color, "0080FF");
    }

    use super::*;

    fn readings() -> HashMap<String, f32> {
        [("cpu.tctl".to_string(), 60.0), ("gpu.0.temp".to_string(), 50.0)].into_iter().collect()
    }

    #[test]
    fn source_forms_parse_and_eval() {
        let r = readings();
        let s: Source = serde_json::from_str(r#""cpu.tctl""#).unwrap();
        assert_eq!(s.eval(&r), Some(60.0));
        let s: Source = serde_json::from_str(r#"{"max":["cpu.tctl",{"sensor":"gpu.0.temp","scale":2.0}]}"#).unwrap();
        assert_eq!(s.eval(&r), Some(100.0));
        let s: Source = serde_json::from_str(r#"{"avg":["cpu.tctl","gpu.0.temp"]}"#).unwrap();
        assert_eq!(s.eval(&r), Some(55.0));
        let s: Source = serde_json::from_str(r#"{"weighted":[[0.75,"cpu.tctl"],[0.25,"gpu.0.temp"]]}"#).unwrap();
        assert_eq!(s.eval(&r), Some(57.5));
        let s: Source = serde_json::from_str(r#"{"sensor":"gpu.0.temp","offset":-5}"#).unwrap();
        assert_eq!(s.eval(&r), Some(45.0));
    }

    #[test]
    fn missing_sensors_are_skipped() {
        let r: HashMap<String, f32> = [("cpu.tctl".to_string(), 60.0)].into_iter().collect();
        let s: Source = serde_json::from_str(r#"{"max":["cpu.tctl","gpu.0.temp"]}"#).unwrap();
        assert_eq!(s.eval(&r), Some(60.0));
        let s: Source = serde_json::from_str(r#"{"weighted":[[0.5,"cpu.tctl"],[0.5,"gpu.0.temp"]]}"#).unwrap();
        assert_eq!(s.eval(&r), Some(60.0));
        let s: Source = serde_json::from_str(r#""gpu.0.temp""#).unwrap();
        assert_eq!(s.eval(&r), None);
        let s: Source = serde_json::from_str(r#"{"max":["x","y"]}"#).unwrap();
        assert_eq!(s.eval(&r), None);
    }

    #[test]
    fn default_config_is_valid_and_roundtrips() {
        let c = Config::default();
        c.validate().unwrap();
        let t = serde_json::to_string_pretty(&c).unwrap();
        let back: Config = serde_json::from_str(&t).unwrap();
        assert_eq!(c, back);
    }

    #[test]
    fn saved_config_has_compact_curve_points_and_reloads() {
        let c = Config::default();
        let text = compact_pairs(&serde_json::to_string_pretty(&c).unwrap());
        assert!(text.contains("[20.0, 15.0]"), "{text}");
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(c, back);
        assert_eq!(compact_pairs("[1, [2, 3]]"), "[1, [2, 3]]");
    }

    #[test]
    fn first_run_creates_settings_file() {
        let dir = std::env::temp_dir().join(format!("tabula-first-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("settings.json");
        let (c, created) = Config::load_or_create(&f).unwrap();
        assert!(created && f.is_file());
        let (c2, created2) = Config::load_or_create(&f).unwrap();
        assert!(!created2);
        assert_eq!(c, c2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn partial_config_uses_defaults() {
        let c: Config = serde_json::from_str(r#"{"poll_ms": 500}"#).unwrap();
        assert_eq!(c.poll_ms, 500);
        assert_eq!(c.failsafe_duty, 60.0);
    }

    #[test]
    fn validation_catches_errors() {
        let mut c = Config::default();
        c.fans[1].channel = 1;
        assert!(c.validate().is_err());
        let mut c = Config::default();
        c.lighting[0].colors = vec!["zz0000".into()];
        assert!(c.validate().is_err());
        assert_eq!(parse_hex_color("#FF5000").unwrap(), (255, 80, 0));
    }
}
