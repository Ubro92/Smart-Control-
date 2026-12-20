//! Editing a fan's temperature source in the window: pick sensors, choose how to combine them.

use crate::config::Source;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Combine {
    Single,
    Max,
    Avg,
    Weighted,
}

impl Combine {
    pub const ALL: [Combine; 4] = [Combine::Single, Combine::Max, Combine::Avg, Combine::Weighted];
    pub fn label(self) -> &'static str {
        match self {
            Combine::Single => "Un solo sensore",
            Combine::Max => "Il più caldo",
            Combine::Avg => "Media",
            Combine::Weighted => "Media pesata",
        }
    }
}

/// Editable form of a [`Source`]. `None` from [`SrcUi::from_source`] means the source is too
/// complex for the window (nested / scaled): it is then shown read-only and left untouched.
#[derive(Clone, Debug, PartialEq)]
pub struct SrcUi {
    pub combine: Combine,
    /// Selected sensors with their weight (the weight only matters for `Weighted`).
    pub picks: Vec<(String, f32)>,
}

impl SrcUi {
    pub fn from_source(s: &Source) -> Option<SrcUi> {
        let plain = |s: &Source| match s {
            Source::Sensor(id) => Some(id.clone()),
            _ => None,
        };
        Some(match s {
            Source::Sensor(id) => SrcUi { combine: Combine::Single, picks: vec![(id.clone(), 1.0)] },
            Source::Max { max } => SrcUi {
                combine: Combine::Max,
                picks: max.iter().map(|s| plain(s).map(|id| (id, 1.0))).collect::<Option<_>>()?,
            },
            Source::Avg { avg } => SrcUi {
                combine: Combine::Avg,
                picks: avg.iter().map(|s| plain(s).map(|id| (id, 1.0))).collect::<Option<_>>()?,
            },
            Source::Weighted { weighted } => SrcUi {
                combine: Combine::Weighted,
                picks: weighted.iter().map(|(w, s)| plain(s).map(|id| (id, *w))).collect::<Option<_>>()?,
            },
            Source::Scaled { .. } => return None,
        })
    }

    /// None when nothing is selected (the caller keeps the previous source).
    pub fn to_source(&self) -> Option<Source> {
        let first = self.picks.first()?;
        Some(match self.combine {
            Combine::Single => Source::Sensor(first.0.clone()),
            Combine::Max => Source::Max { max: self.picks.iter().map(|p| Source::Sensor(p.0.clone())).collect() },
            Combine::Avg => Source::Avg { avg: self.picks.iter().map(|p| Source::Sensor(p.0.clone())).collect() },
            Combine::Weighted => Source::Weighted {
                weighted: self.picks.iter().map(|p| (p.1.max(0.01), Source::Sensor(p.0.clone()))).collect(),
            },
        })
    }

    pub fn is_picked(&self, id: &str) -> bool {
        self.picks.iter().any(|p| p.0 == id)
    }

    /// Toggle a sensor. In `Single` mode selecting one replaces the previous choice.
    pub fn toggle(&mut self, id: &str) {
        if self.combine == Combine::Single {
            self.picks = vec![(id.to_string(), 1.0)];
        } else if let Some(i) = self.picks.iter().position(|p| p.0 == id) {
            self.picks.remove(i);
        } else {
            self.picks.push((id.to_string(), 1.0));
        }
    }

    pub fn set_combine(&mut self, c: Combine) {
        self.combine = c;
        if c == Combine::Single {
            self.picks.truncate(1);
        }
    }
}

/// Human name for a sensor id.
pub fn sensor_label(id: &str) -> String {
    if id == "cpu.tctl" {
        return "CPU - Tctl/Tdie (consigliato)".into();
    }
    if id == "cpu.ccds.max" {
        return "CPU - CCD più caldo (core interni)".into();
    }
    if let Some(n) = id.strip_prefix("cpu.ccd") {
        return format!("CPU - CCD {n} (core interni)");
    }
    if let Some(rest) = id.strip_prefix("gpu.") {
        let n = rest.split('.').next().unwrap_or("0");
        return format!("GPU {n} - temperatura");
    }
    id.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_forms() {
        for s in [
            Source::Sensor("cpu.tctl".into()),
            Source::Max { max: vec![Source::Sensor("cpu.tctl".into()), Source::Sensor("gpu.0.temp".into())] },
            Source::Avg { avg: vec![Source::Sensor("a".into()), Source::Sensor("b".into())] },
            Source::Weighted { weighted: vec![(0.7, Source::Sensor("a".into())), (0.3, Source::Sensor("b".into()))] },
        ] {
            assert_eq!(SrcUi::from_source(&s).unwrap().to_source().unwrap(), s);
        }
    }

    #[test]
    fn complex_sources_are_left_alone() {
        let s = Source::Scaled { sensor: "gpu.0.temp".into(), scale: 0.8, offset: 0.0 };
        assert!(SrcUi::from_source(&s).is_none());
        let nested = Source::Max { max: vec![Source::Scaled { sensor: "x".into(), scale: 1.0, offset: 0.0 }] };
        assert!(SrcUi::from_source(&nested).is_none());
    }

    #[test]
    fn single_mode_replaces_and_multi_toggles() {
        let mut u = SrcUi { combine: Combine::Single, picks: vec![("a".into(), 1.0)] };
        u.toggle("b");
        assert_eq!(u.picks, vec![("b".to_string(), 1.0)]);
        u.set_combine(Combine::Max);
        u.toggle("a");
        assert!(u.is_picked("a") && u.is_picked("b"));
        u.toggle("a");
        assert!(!u.is_picked("a"));
    }
}
