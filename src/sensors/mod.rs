//! Temperature sensors. Each provider fills a map `sensor id -> °C`.
//!
//! Ids: `cpu.tctl` (AMD Ryzen Tctl/Tdie via PawnIO), `gpu.N.temp` (NVIDIA via NVML).
//! More providers (motherboard Super I/O, CCDs, ...) plug in through `SensorProvider`.

pub mod nvml;
pub mod pawnio;
pub mod smbus;
pub mod superio;
pub mod winmutex;

use anyhow::Result;
use std::collections::HashMap;

pub trait SensorProvider {
    fn name(&self) -> &'static str;
    fn read(&mut self, out: &mut HashMap<String, f32>) -> Result<()>;
}

pub struct SensorHub {
    sio: Option<superio::SharedSio>,
    providers: Vec<Box<dyn SensorProvider>>,
    last_err: HashMap<&'static str, String>,
}

impl SensorHub {
    pub fn new(providers: Vec<Box<dyn SensorProvider>>) -> Self {
        Self { sio: None, providers, last_err: HashMap::new() }
    }

    /// Try every known provider; unavailable ones are logged and skipped.
    pub fn detect(pawnio_module: Option<&str>, mobo: bool) -> Self {
        let mut p: Vec<Box<dyn SensorProvider>> = Vec::new();
        match pawnio::AmdCpu::new(pawnio_module) {
            Ok(s) => {
                crate::info!("sensor provider active: AMD CPU temperatures (PawnIO)");
                p.push(Box::new(s));
            }
            Err(e) => crate::warn!("AMD CPU sensor unavailable: {e:#}"),
        }
        match nvml::Nvml::new() {
            Ok(s) => {
                crate::info!("sensor provider active: NVIDIA NVML ({} GPU)", s.count());
                p.push(Box::new(s));
            }
            Err(e) => crate::warn!("NVIDIA GPU sensor unavailable: {e:#}"),
        }
        let mut hub = Self::new(p);
        if mobo {
            hub.enable_mobo();
        }
        hub
    }

    /// Detect the motherboard Super I/O chip (fan speeds, temperatures, fan control).
    pub fn enable_mobo(&mut self) {
        if self.sio.is_some() {
            return;
        }
        match superio::open(None) {
            Ok(s) => {
                crate::info!("sensor provider active: motherboard {} (Super I/O)", s.borrow().chip);
                self.providers.push(Box::new(superio::SioSensors(s.clone())));
                self.sio = Some(s);
            }
            Err(e) => crate::warn!("motherboard Super I/O unavailable: {e:#}"),
        }
    }

    pub fn sio(&self) -> Option<superio::SharedSio> {
        self.sio.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }

    /// Read everything. A failing provider never aborts the others; its error is
    /// logged once per distinct message.
    pub fn read_all(&mut self) -> HashMap<String, f32> {
        let mut out = HashMap::new();
        for p in self.providers.iter_mut() {
            match p.read(&mut out) {
                Ok(()) => {
                    self.last_err.remove(p.name());
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    if self.last_err.get(p.name()) != Some(&msg) {
                        crate::warn!("sensor provider {} failed: {msg}", p.name());
                        self.last_err.insert(p.name(), msg);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
pub mod testutil {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    pub struct Fake {
        pub values: Rc<RefCell<Vec<(String, f32)>>>,
        pub fail: Rc<RefCell<bool>>,
    }
    impl SensorProvider for Fake {
        fn name(&self) -> &'static str {
            "fake"
        }
        fn read(&mut self, out: &mut HashMap<String, f32>) -> Result<()> {
            if *self.fail.borrow() {
                anyhow::bail!("boom");
            }
            for (k, v) in self.values.borrow().iter() {
                out.insert(k.clone(), *v);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::Fake;
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn failing_provider_does_not_hide_others() {
        let v = Rc::new(RefCell::new(vec![("a".to_string(), 1.0)]));
        let f1 = Rc::new(RefCell::new(true));
        let f2 = Rc::new(RefCell::new(false));
        let v2 = Rc::new(RefCell::new(vec![("b".to_string(), 2.0)]));
        let mut hub = SensorHub::new(vec![
            Box::new(Fake { values: v, fail: f1.clone() }),
            Box::new(Fake { values: v2, fail: f2 }),
        ]);
        let r = hub.read_all();
        assert_eq!(r.get("b"), Some(&2.0));
        assert!(!r.contains_key("a"));
        *f1.borrow_mut() = false;
        let r = hub.read_all();
        assert_eq!(r.len(), 2);
    }
}
