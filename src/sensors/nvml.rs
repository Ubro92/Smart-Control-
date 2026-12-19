//! NVIDIA GPU temperature through NVML (nvml.dll ships with the driver).

use super::SensorProvider;
use anyhow::{anyhow, bail, Result};
use libloading::Library;
use std::collections::HashMap;
use std::os::raw::{c_int, c_uint, c_void};

type InitFn = unsafe extern "C" fn() -> c_int;
type CountFn = unsafe extern "C" fn(*mut c_uint) -> c_int;
type HandleFn = unsafe extern "C" fn(c_uint, *mut *mut c_void) -> c_int;
type TempFn = unsafe extern "C" fn(*mut c_void, c_int, *mut c_uint) -> c_int;

const NVML_TEMPERATURE_GPU: c_int = 0;

pub struct Nvml {
    _lib: Library, // keeps the function pointers below valid
    temp: TempFn,
    devices: Vec<*mut c_void>,
}

impl Nvml {
    pub fn new() -> Result<Self> {
        let candidates = [
            "nvml.dll",
            "C:\\Windows\\System32\\nvml.dll",
            "C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvml.dll",
            "libnvidia-ml.so.1",
        ];
        let mut lib = None;
        for c in candidates {
            if let Ok(l) = unsafe { Library::new(c) } {
                lib = Some(l);
                break;
            }
        }
        let lib = lib.ok_or_else(|| anyhow!("NVML library not found (NVIDIA driver not installed?)"))?;
        unsafe {
            let init: InitFn = *lib.get::<InitFn>(b"nvmlInit_v2\0")?;
            let count: CountFn = *lib.get::<CountFn>(b"nvmlDeviceGetCount_v2\0")?;
            let handle: HandleFn = *lib.get::<HandleFn>(b"nvmlDeviceGetHandleByIndex_v2\0")?;
            let temp: TempFn = *lib.get::<TempFn>(b"nvmlDeviceGetTemperature\0")?;
            let rc = init();
            if rc != 0 {
                bail!("nvmlInit failed (code {rc})");
            }
            let mut n: c_uint = 0;
            let rc = count(&mut n);
            if rc != 0 || n == 0 {
                bail!("no NVIDIA GPU found (code {rc}, count {n})");
            }
            let mut devices = Vec::new();
            for i in 0..n {
                let mut h: *mut c_void = std::ptr::null_mut();
                if handle(i, &mut h) == 0 && !h.is_null() {
                    devices.push(h);
                }
            }
            if devices.is_empty() {
                bail!("could not get a handle for any NVIDIA GPU");
            }
            Ok(Nvml { _lib: lib, temp, devices })
        }
    }

    pub fn count(&self) -> usize {
        self.devices.len()
    }
}

impl SensorProvider for Nvml {
    fn name(&self) -> &'static str {
        "nvml"
    }

    fn read(&mut self, out: &mut HashMap<String, f32>) -> Result<()> {
        for (i, h) in self.devices.iter().enumerate() {
            let mut t: c_uint = 0;
            let rc = unsafe { (self.temp)(*h, NVML_TEMPERATURE_GPU, &mut t) };
            if rc != 0 {
                bail!("nvmlDeviceGetTemperature failed (code {rc})");
            }
            out.insert(format!("gpu.{i}.temp"), t as f32);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_library_is_a_clean_error() {
        // CI machines have no NVIDIA driver; this must be an Err, not a panic.
        if let Err(e) = super::Nvml::new() {
            assert!(!format!("{e:#}").is_empty());
        }
    }
}
