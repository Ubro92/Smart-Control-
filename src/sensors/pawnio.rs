//! AMD Ryzen CPU temperature (Tctl/Tdie) through the PawnIO driver.
//!
//! PawnIO (https://pawnio.eu) is a signed kernel driver that runs small
//! sandboxed modules. We load its `AMDFamily17` module (Zen / Zen+ / Zen 2 / 3 / 4 / 5)
//! and call `ioctl_read_smn` to read the THM_TCON_CUR_TMP register - the same
//! source HWiNFO and LibreHardwareMonitor use for "CPU (Tctl/Tdie)".
//!
//! The module blob (`AMDFamily17.bin`, from the PawnIO.Modules releases) is looked
//! up next to the executable, in `modules\`, in the PawnIO install folder, or at
//! the path given by `pawnio_module` in the config.

use super::winmutex::NamedMutex;
use super::SensorProvider;
use anyhow::{anyhow, bail, Context, Result};
use libloading::Library;
use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};

const MODULE_NAME: &str = "AMDFamily17.bin";
const SMN_THM_TCON_CUR_TMP: u64 = 0x0005_9800;
const TEMP_OFFSET_FLAG: u64 = 0x80000; // value is in the -49..+206 range
const PCI_MUTEX: &str = "Global\\Access_PCI";

type OpenFn = unsafe extern "system" fn(*mut *mut c_void) -> i32;
type LoadFn = unsafe extern "system" fn(*mut c_void, *const u8, usize) -> i32;
type ExecFn = unsafe extern "system" fn(*mut c_void, *const c_char, *const u64, usize, *mut u64, usize, *mut usize) -> i32;
type CloseFn = unsafe extern "system" fn(*mut c_void) -> i32;

/// Decode THM_TCON_CUR_TMP into degrees Celsius.
pub fn decode_tctl(raw: u64) -> Option<f32> {
    let raw32 = raw & 0xFFFF_FFFF;
    let mut t = ((raw32 >> 21) & 0x7FF) as f32 / 8.0;
    if raw32 & TEMP_OFFSET_FLAG != 0 {
        t -= 49.0;
    }
    if (-20.0..=150.0).contains(&t) {
        Some(t)
    } else {
        None
    }
}

pub fn find_module(explicit: Option<&str>) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Some(p) = explicit {
        cands.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            cands.push(dir.join(MODULE_NAME));
            cands.push(dir.join("modules").join(MODULE_NAME));
        }
    }
    cands.push(PathBuf::from(MODULE_NAME));
    for var in ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"] {
        if let Ok(base) = std::env::var(var) {
            cands.push(Path::new(&base).join("PawnIO").join("modules").join(MODULE_NAME));
            cands.push(Path::new(&base).join("PawnIO").join(MODULE_NAME));
        }
    }
    cands.into_iter().find(|p| p.is_file())
}

pub struct AmdTctl {
    _lib: Library,
    handle: *mut c_void,
    exec: ExecFn,
    close: CloseFn,
    pci: Option<NamedMutex>,
}

impl AmdTctl {
    pub fn new(explicit_module: Option<&str>) -> Result<Self> {
        let blob_path = find_module(explicit_module).ok_or_else(|| {
            anyhow!("{MODULE_NAME} not found (put it next to camlite.exe or in a 'modules' folder)")
        })?;
        let blob = std::fs::read(&blob_path).with_context(|| format!("cannot read {}", blob_path.display()))?;

        let candidates = ["PawnIOLib.dll", "C:\\Program Files\\PawnIO\\PawnIOLib.dll"];
        let mut lib = None;
        for c in candidates {
            if let Ok(l) = unsafe { Library::new(c) } {
                lib = Some(l);
                break;
            }
        }
        let lib = lib.ok_or_else(|| anyhow!("PawnIOLib.dll not found - is the PawnIO driver installed?"))?;

        unsafe {
            let open: OpenFn = *lib.get::<OpenFn>(b"pawnio_open\0")?;
            let load: LoadFn = *lib.get::<LoadFn>(b"pawnio_load\0")?;
            let exec: ExecFn = *lib.get::<ExecFn>(b"pawnio_execute\0")?;
            let close: CloseFn = *lib.get::<CloseFn>(b"pawnio_close\0")?;

            let mut handle: *mut c_void = std::ptr::null_mut();
            let hr = open(&mut handle);
            if hr < 0 || handle.is_null() {
                bail!("pawnio_open failed (HRESULT 0x{hr:08X}); run as Administrator and check the PawnIO driver is installed");
            }
            let hr = load(handle, blob.as_ptr(), blob.len());
            if hr < 0 {
                close(handle);
                bail!("pawnio_load({}) failed (HRESULT 0x{hr:08X}); not a Ryzen CPU or wrong module?", blob_path.display());
            }
            let mut me = AmdTctl { _lib: lib, handle, exec, close, pci: NamedMutex::open(PCI_MUTEX) };
            // Make sure it really works before declaring the provider active.
            me.read_tctl().context("test read of Tctl failed")?;
            Ok(me)
        }
    }

    fn read_smn(&mut self, addr: u64) -> Result<u64> {
        let name = b"ioctl_read_smn\0";
        let input = [addr];
        let mut out = [0u64; 1];
        let mut ret: usize = 0;
        // Serialise with other tools touching the PCI config space.
        let _guard = self.pci.as_ref().and_then(|m| m.lock(500));
        let hr = unsafe {
            (self.exec)(self.handle, name.as_ptr() as *const c_char, input.as_ptr(), 1, out.as_mut_ptr(), 1, &mut ret)
        };
        if hr < 0 {
            bail!("ioctl_read_smn failed (HRESULT 0x{hr:08X})");
        }
        Ok(out[0])
    }

    pub fn read_tctl(&mut self) -> Result<f32> {
        let raw = self.read_smn(SMN_THM_TCON_CUR_TMP)?;
        decode_tctl(raw).ok_or_else(|| anyhow!("implausible Tctl register value 0x{raw:08X}"))
    }
}

impl SensorProvider for AmdTctl {
    fn name(&self) -> &'static str {
        "amd-tctl"
    }

    fn read(&mut self, out: &mut HashMap<String, f32>) -> Result<()> {
        out.insert("cpu.tctl".into(), self.read_tctl()?);
        Ok(())
    }
}

impl Drop for AmdTctl {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(deg: f32, offset: bool) -> u64 {
        (((deg * 8.0) as u64) << 21) | if offset { TEMP_OFFSET_FLAG } else { 0 }
    }

    #[test]
    fn decodes_register() {
        assert_eq!(decode_tctl(raw(55.5, false)), Some(55.5));
        assert_eq!(decode_tctl(raw(45.0, false)), Some(45.0));
        // range-select flag: reported value is shifted by +49
        assert_eq!(decode_tctl(raw(120.0, true)), Some(71.0));
        assert_eq!(decode_tctl(0), Some(0.0));
        assert_eq!(decode_tctl(0xFFFF_FFFF), None); // garbage
    }

    #[test]
    fn module_lookup_prefers_explicit_path() {
        let dir = std::env::temp_dir().join(format!("camlite-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("custom.bin");
        std::fs::write(&f, b"x").unwrap();
        assert_eq!(find_module(Some(f.to_str().unwrap())), Some(f.clone()));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_everything_is_a_clean_error() {
        assert!(AmdTctl::new(Some("/nonexistent/AMDFamily17.bin")).is_err());
    }
}
