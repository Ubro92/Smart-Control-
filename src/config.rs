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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FanCfg {
    pub name: String,
    /// Smart Device channel, 1..=3.
    pub channel: u8,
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
    /// See `camlite modes`. Default "fixed".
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
}

fn fixed() -> String {
    "fixed".into()
}
fn normal() -> String {
    "normal".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Control loop period in milliseconds.
    pub poll_ms: u64,
    /// Duty used when a fan has no valid temperature (and when the program exits).
    pub failsafe_duty: f32,
    /// Re-send the current duties at least this often (seconds).
    pub keepalive_s: f32,
    /// Optional explicit path of the PawnIO AMDFamily17.bin module.
    pub pawnio_module: Option<String>,
    pub fans: Vec<FanCfg>,
    pub lighting: Vec<LedCfg>,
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
                source: Source::Sensor("cpu.tctl".into()),
                curve: curve.clone(),
                filter: FilterCfg::default(),
                min_duty: 0.0,
                max_duty: 100.0,
            })
            .collect();
        let lighting = vec![
            LedCfg { channel: 1, mode: "fixed".into(), colors: vec!["FF5000".into()], brightness: 1.0, speed: "normal".into() },
            LedCfg { channel: 2, mode: "fixed".into(), colors: vec!["FF5000".into()], brightness: 1.0, speed: "normal".into() },
        ];
        Config { poll_ms: 1000, failsafe_duty: 60.0, keepalive_s: 10.0, pawnio_module: None, fans, lighting }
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
    pub fn load(path: &Path) -> Result<Config> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        let cfg: Config = serde_json::from_str(&text).with_context(|| format!("invalid JSON in {}", path.display()))?;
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
            if !(1..=3).contains(&f.channel) {
                bail!("fan '{}': channel must be 1..3", f.name);
            }
            if !seen.insert(f.channel) {
                bail!("fan channel {} is configured twice", f.channel);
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
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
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
        assert!(text.contains("[20.0, 0.0]"), "{text}");
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(c, back);
        assert_eq!(compact_pairs("[1, [2, 3]]"), "[1, [2, 3]]");
    }

    #[test]
    fn first_run_creates_settings_file() {
        let dir = std::env::temp_dir().join(format!("camlite-first-{}", std::process::id()));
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
