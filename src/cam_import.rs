//! Import fan curves and lighting from NZXT CAM's own JSON stores
//! (`%APPDATA%\NZXT CAM\DataStorage\latest\user\coolingController.json` and
//! `lightingController.json`).

use crate::config::{Config, FanCfg, LedCfg, Source};
use crate::curve::Curve;
use crate::filter::FilterCfg;
use anyhow::{anyhow, Context, Result};
use serde_json::Value;

fn channel_number(name: &str) -> Option<u8> {
    name.trim().strip_prefix("channel")?.trim().parse().ok()
}

fn source_for(opt: &str) -> (Source, Option<String>) {
    match opt.to_ascii_uppercase().as_str() {
        "CPU" => (Source::Sensor("cpu.tctl".into()), None),
        "GPU" => (Source::Sensor("gpu.0.temp".into()), None),
        other => (
            Source::Sensor("cpu.tctl".into()),
            Some(format!("temperature source '{other}' is not supported, using cpu.tctl")),
        ),
    }
}

pub fn import_cooling(v: &Value, warnings: &mut Vec<String>) -> Result<Vec<FanCfg>> {
    let active = v["activeProfileId"].as_str().ok_or_else(|| anyhow!("no activeProfileId in cooling file"))?;
    let profile = v["profiles"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["id"].as_str() == Some(active)))
        .ok_or_else(|| anyhow!("active cooling profile '{active}' not found"))?;
    let nicknames: std::collections::HashMap<u8, String> = v["channelSettings"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| Some((channel_number(c["channelName"].as_str()?)?, c["nickname"].as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();

    let mut fans = Vec::new();
    for ch in profile["channelSettings"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        let Some(n) = ch["channelName"].as_str().and_then(channel_number) else { continue };
        if !(1..=3).contains(&n) {
            continue;
        }
        let mode = &ch["mode"];
        let kind = mode["type"].as_str().unwrap_or("");
        let thresholds: Vec<(f32, f32)> = mode["customThresholds"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|t| Some((t["temperature"].as_f64()? as f32, t["fanPercentage"].as_f64()? as f32)))
                    .collect()
            })
            .unwrap_or_default();
        let name = nicknames.get(&n).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Fan {n}"));
        let curve = if kind == "Fixed" {
            let d = mode["fixedFanPercentage"].as_f64().unwrap_or(40.0) as f32;
            Curve::new(vec![(20.0, d), (100.0, d)])
        } else if thresholds.len() >= 2 {
            Curve::new(thresholds)
        } else {
            warnings.push(format!("{name}: CAM profile '{kind}' has no custom curve; using the default curve"));
            Config::default().fans[0].curve.clone()
        };
        let (source, warn) = source_for(mode["temperatureOption"].as_str().unwrap_or("CPU"));
        if let Some(w) = warn {
            warnings.push(format!("{name}: {w}"));
        }
        fans.push(FanCfg { name, channel: n, kind: crate::config::FanKind::Nzxt, enabled: true, source, curve, filter: FilterCfg::default(), min_duty: 0.0, max_duty: 100.0 });
    }
    if fans.is_empty() {
        return Err(anyhow!("no fan channels found in active profile '{active}'"));
    }
    fans.sort_by_key(|f| f.channel);
    Ok(fans)
}

pub fn import_lighting(v: &Value, warnings: &mut Vec<String>) -> Result<Vec<LedCfg>> {
    let active = v["activeProfileId"].as_str().ok_or_else(|| anyhow!("no activeProfileId in lighting file"))?;
    let profile = v["profiles"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["id"].as_str() == Some(active)))
        .ok_or_else(|| anyhow!("active lighting profile '{active}' not found"))?;
    let mut out = Vec::new();
    for ch in profile["channelSettings"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        let Some(n) = ch["channelName"].as_str().and_then(channel_number) else { continue };
        if !(1..=2).contains(&n) {
            continue;
        }
        let mode = &ch["mode"];
        let colors: Vec<String> = mode["ledRgbs"]
            .as_array()
            .map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.trim_start_matches('#').to_uppercase())).collect())
            .unwrap_or_default();
        let mode_name = mode["modeName"].as_str().unwrap_or("Fixed");
        if mode_name != "Fixed" {
            warnings.push(format!("LED channel {n}: CAM mode '{mode_name}' is not imported, using fixed color"));
        }
        out.push(LedCfg {
            channel: n,
            mode: "fixed".into(),
            colors: if colors.is_empty() { vec!["FFFFFF".into()] } else { vec![colors[0].clone()] },
            brightness: ch["brightness"].as_f64().unwrap_or(1.0).clamp(0.0, 1.0) as f32,
            speed: "normal".into(),
            segments: Vec::new(),
            test_led: None,
        });
    }
    out.sort_by_key(|l| l.channel);
    Ok(out)
}

pub fn read_json(path: &std::path::Path) -> Result<Value> {
    let t = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    serde_json::from_str(&t).with_context(|| format!("invalid JSON in {}", path.display()))
}

/// `dir` is the folder containing coolingController.json / lightingController.json.
pub fn import_dir(dir: &std::path::Path) -> Result<(Config, Vec<String>)> {
    let mut warnings = Vec::new();
    let mut cfg = Config::default();
    let cooling = dir.join("coolingController.json");
    if cooling.is_file() {
        cfg.fans = import_cooling(&read_json(&cooling)?, &mut warnings)?;
    } else {
        warnings.push("coolingController.json not found; keeping default fan curves".into());
    }
    let lighting = dir.join("lightingController.json");
    if lighting.is_file() {
        cfg.lighting = import_lighting(&read_json(&lighting)?, &mut warnings)?;
    } else {
        warnings.push("lightingController.json not found; keeping default lighting".into());
    }
    // the imported fans are the user's own profile, not one of the built-in presets
    cfg.active_profile.clear();
    cfg.profiles.clear();
    cfg.normalize();
    cfg.validate()?;
    Ok((cfg, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn fixture_dir() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cam"))
    }

    #[test]
    fn imports_real_cam_profile() {
        let (cfg, warnings) = import_dir(fixture_dir()).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(cfg.fans.len(), 3);
        assert_eq!(cfg.fans[0].name, "Front");
        assert_eq!(cfg.fans[1].name, "Top");
        assert_eq!(cfg.fans[2].name, "Retro");
        // "Silent" profile, Front: 0% until 55 C, 19% @ 60, 86% @ 80
        assert_eq!(cfg.fans[0].curve.eval(50.0), 0.0);
        assert_eq!(cfg.fans[0].curve.eval(60.0), 19.0);
        assert_eq!(cfg.fans[0].curve.eval(80.0), 86.0);
        // Top: 10% floor, 100% at 80 C
        assert_eq!(cfg.fans[1].curve.eval(30.0), 10.0);
        assert_eq!(cfg.fans[1].curve.eval(80.0), 100.0);
        assert_eq!(cfg.fans[0].source, Source::Sensor("cpu.tctl".into()));
        assert_eq!(cfg.lighting.len(), 2);
        assert_eq!(cfg.lighting[0].colors, vec!["FF5000".to_string()]);
        assert_eq!(cfg.lighting[0].brightness, 1.0);
        assert!((cfg.lighting[1].brightness - 0.03).abs() < 1e-6);
    }

    #[test]
    fn missing_files_keep_defaults() {
        let dir = std::env::temp_dir().join(format!("camlite-imp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (cfg, warnings) = import_dir(&dir).unwrap();
        assert_eq!(warnings.len(), 2);
        assert_eq!(cfg.fans, Config::default().fans);
        assert_eq!(cfg.lighting, Config::default().lighting);
        std::fs::remove_dir_all(&dir).ok();
    }
}
