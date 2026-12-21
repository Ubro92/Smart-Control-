//! Fan profiles: three built-in presets (quiet / balanced / performance) plus any number of
//! user profiles stored in `settings.json`. `Config::fans` is always the working copy the
//! control loop uses; selecting a profile copies it there.

use crate::config::{Config, FanCfg};
use crate::curve::Curve;
use crate::filter::FilterCfg;
use serde::{Deserialize, Serialize};

pub const QUIET: &str = "Silenzioso";
pub const BALANCED: &str = "Bilanciato";
pub const PERFORMANCE: &str = "Prestazioni";
pub const BUILTIN: [&str; 3] = [QUIET, BALANCED, PERFORMANCE];
/// Name given to the profile created from the settings that existed before profiles did.
pub const FIRST_USER_PROFILE: &str = "Personalizzato";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub name: String,
    pub fans: Vec<FanCfg>,
}

pub fn is_builtin(name: &str) -> bool {
    BUILTIN.contains(&name)
}

/// The preset applied on top of `base`: curve, limits and filter change, while each fan keeps
/// its name, channel and temperature source.
pub fn preset_fans(name: &str, base: &[FanCfg]) -> Option<Vec<FanCfg>> {
    // (curve points, min duty, filter)
    let (pts, min_duty, filter): (&[(f32, f32)], f32, FilterCfg) = match name {
        QUIET => (
            &[(20.0, 0.0), (55.0, 0.0), (60.0, 15.0), (70.0, 28.0), (78.0, 45.0), (85.0, 75.0), (90.0, 100.0), (100.0, 100.0)],
            0.0,
            FilterCfg { smooth_s: 10.0, rise_pct_s: 8.0, fall_pct_s: 1.0, min_step: 2.0 },
        ),
        BALANCED => (
            &[(20.0, 15.0), (45.0, 15.0), (55.0, 25.0), (65.0, 40.0), (75.0, 65.0), (82.0, 90.0), (88.0, 100.0), (100.0, 100.0)],
            0.0,
            FilterCfg { smooth_s: 8.0, rise_pct_s: 10.0, fall_pct_s: 1.5, min_step: 2.0 },
        ),
        PERFORMANCE => (
            &[(20.0, 30.0), (40.0, 30.0), (50.0, 45.0), (60.0, 65.0), (70.0, 85.0), (78.0, 100.0), (100.0, 100.0)],
            0.0,
            FilterCfg { smooth_s: 5.0, rise_pct_s: 20.0, fall_pct_s: 2.5, min_step: 2.0 },
        ),
        _ => return None,
    };
    Some(
        base.iter()
            .map(|f| FanCfg { curve: Curve::new(pts.to_vec()), min_duty, max_duty: 100.0, filter: filter.clone(), ..f.clone() })
            .collect(),
    )
}

impl Config {
    /// Bring a config written by an older version up to date: the settings that were in use
    /// become the user profile "Personalizzato".
    pub fn normalize(&mut self) {
        // 0.4.0/0.4.1 configs had all 7 motherboard headers active: keep only the CPU fan.
        let mobo: Vec<_> = self.fans.iter().filter(|f| f.kind == crate::config::FanKind::Mobo).collect();
        if mobo.len() == 7 && mobo.iter().all(|f| f.enabled) {
            for f in self.fans.iter_mut().filter(|f| f.kind == crate::config::FanKind::Mobo && f.channel != 2) {
                f.enabled = false;
            }
        }
        if self.profiles.is_empty() && self.active_profile.is_empty() {
            self.profiles.push(Profile { name: FIRST_USER_PROFILE.into(), fans: self.fans.clone() });
            self.active_profile = FIRST_USER_PROFILE.into();
        }
        if self.active_profile.is_empty() || !(is_builtin(&self.active_profile) || self.user_profile(&self.active_profile).is_some()) {
            self.active_profile = self.profiles.first().map_or_else(|| BALANCED.to_string(), |p| p.name.clone());
        }
    }

    pub fn user_profile(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    /// Names to show in a selector: built-in presets first, then the user's.
    pub fn profile_names(&self) -> Vec<String> {
        BUILTIN.iter().map(|s| s.to_string()).chain(self.profiles.iter().map(|p| p.name.clone())).collect()
    }

    /// Make `name` the active profile and copy it into the working fans.
    pub fn select_profile(&mut self, name: &str) -> bool {
        let fans = if let Some(f) = preset_fans(name, &self.fans) {
            f
        } else if let Some(p) = self.user_profile(name) {
            // keep the working fans' channels/names if the saved profile lacks one
            p.fans.clone()
        } else {
            return false;
        };
        let mut fans = fans;
        // Motherboard headers are part of every profile: keep the ones the target lacks.
        for f in self.fans.iter().filter(|f| f.kind == crate::config::FanKind::Mobo) {
            if !fans.iter().any(|g| g.kind == f.kind && g.channel == f.channel) {
                fans.push(f.clone());
            }
        }
        self.fans = fans;
        self.active_profile = name.to_string();
        true
    }

    /// True when a built-in preset is active but its curves were edited since.
    pub fn preset_modified(&self) -> bool {
        is_builtin(&self.active_profile) && preset_fans(&self.active_profile, &self.fans).is_some_and(|p| p != self.fans)
    }

    /// Edits made while one of the user's profiles is active are stored in that profile.
    pub fn sync_active_profile(&mut self) {
        let fans = self.fans.clone();
        let active = self.active_profile.clone();
        if let Some(p) = self.profiles.iter_mut().find(|p| p.name == active) {
            p.fans = fans;
        }
    }

    /// Store the working fans as a new (or replaced) user profile and make it active.
    pub fn save_profile_as(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Il nome non può essere vuoto".into());
        }
        if is_builtin(name) {
            return Err("Questo nome è riservato a un profilo predefinito".into());
        }
        let fans = self.fans.clone();
        match self.profiles.iter_mut().find(|p| p.name == name) {
            Some(p) => p.fans = fans,
            None => self.profiles.push(Profile { name: name.into(), fans }),
        }
        self.active_profile = name.into();
        Ok(())
    }

    /// Delete a user profile; the active one falls back to "Bilanciato".
    pub fn delete_profile(&mut self, name: &str) -> bool {
        let before = self.profiles.len();
        self.profiles.retain(|p| p.name != name);
        let removed = self.profiles.len() != before;
        if removed && self.active_profile == name {
            self.select_profile(BALANCED);
        }
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Source;

    fn base() -> Config {
        Config::default()
    }

    #[test]
    fn presets_are_valid_and_ordered_by_aggressiveness() {
        let b = base();
        let at = |n: &str, t: f32| preset_fans(n, &b.fans).unwrap()[0].curve.eval(t);
        for n in BUILTIN {
            for f in preset_fans(n, &b.fans).unwrap() {
                assert!(f.curve.validate().is_ok(), "{n}");
            }
        }
        for t in [30.0, 50.0, 60.0, 70.0, 80.0] {
            assert!(at(QUIET, t) <= at(BALANCED, t) && at(BALANCED, t) <= at(PERFORMANCE, t), "at {t}");
        }
        assert_eq!(at(QUIET, 50.0), 0.0, "quiet is silent while idle");
        assert_eq!(at(PERFORMANCE, 90.0), 100.0);
    }

    #[test]
    fn presets_keep_name_channel_and_source() {
        let mut b = base();
        b.fans[1].source = Source::Sensor("gpu.0.temp".into());
        let p = preset_fans(QUIET, &b.fans).unwrap();
        assert_eq!(p[1].name, "Top");
        assert_eq!(p[1].channel, 2);
        assert_eq!(p[1].source, Source::Sensor("gpu.0.temp".into()));
    }

    #[test]
    fn legacy_config_becomes_personal_profile() {
        let mut c = base();
        c.active_profile.clear();
        c.profiles.clear();
        c.fans[0].curve = Curve::new(vec![(30.0, 5.0), (60.0, 50.0)]);
        c.normalize();
        assert_eq!(c.active_profile, FIRST_USER_PROFILE);
        assert_eq!(c.profiles.len(), 1);
        assert_eq!(c.profiles[0].fans[0].curve, c.fans[0].curve);
    }

    #[test]
    fn select_edit_save_delete_flow() {
        let mut c = base();
        c.normalize();
        assert!(c.select_profile(QUIET));
        assert!(!c.preset_modified());
        c.fans[0].curve = Curve::new(vec![(30.0, 5.0), (60.0, 50.0)]);
        assert!(c.preset_modified());
        c.save_profile_as("Notte").unwrap();
        assert_eq!(c.active_profile, "Notte");
        // edits now go into the user profile
        c.fans[0].max_duty = 40.0;
        c.sync_active_profile();
        assert_eq!(c.user_profile("Notte").unwrap().fans[0].max_duty, 40.0);
        // switching away and back restores them
        c.select_profile(PERFORMANCE);
        assert!(c.select_profile("Notte"));
        assert_eq!(c.fans[0].max_duty, 40.0);
        assert!(c.save_profile_as(BALANCED).is_err());
        assert!(c.delete_profile("Notte"));
        assert_eq!(c.active_profile, BALANCED);
    }
}
