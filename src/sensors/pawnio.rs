//! AMD Ryzen CPU temperatures through the PawnIO driver.
//!
//! PawnIO (https://pawnio.eu) is a signed kernel driver that runs small signed
//! modules. We load its `AMDFamily17` module (Zen / Zen+ / Zen 2 / 3 / 4 / 5) and
//! call `ioctl_read_smn` - the same path LibreHardwareMonitor uses for the
//! "CPU (Tctl/Tdie)" and "CCDx (Tdie)" readings in HWiNFO-style tools.
//!
//! The module binary (`assets/pawnio/AMDFamily17.bin`, signed build from the official
//! PawnIO.Modules release 0.2.11, LGPL-2.1-or-later) is embedded in the executable.
//! A newer `AMDFamily17.bin` placed next to the exe (or set via `pawnio_module`) overrides it.
//! The driver itself must be installed (https://pawnio.eu) and CamLite must run elevated.

use super::winmutex::NamedMutex;
use super::SensorProvider;
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::path::PathBuf;

static EMBEDDED_MODULE: &[u8] = include_bytes!("../../assets/pawnio/AMDFamily17.bin");
const MODULE_FILE: &str = "AMDFamily17.bin";

const SMN_THM_TCON_CUR_TMP: u32 = 0x0005_9800;
const TEMP_RANGE_SEL_MASK: u32 = 0x8_0000;
const TEMP_TJ_SEL_MASK: u32 = 0x3_0000;
const PCI_MUTEX: &str = "Global\\Access_PCI";

/// Executes functions of a loaded PawnIO module.
pub trait PawnModule {
    fn execute(&mut self, name: &str, input: &[i64], out_len: usize) -> Result<Vec<i64>>;
}

/// Decode THM_TCON_CUR_TMP into degrees Celsius (Tctl; equals Tdie on Zen 2 and later).
pub fn decode_tctl(raw: u32) -> Option<f32> {
    let offset = raw & TEMP_RANGE_SEL_MASK != 0 || raw & TEMP_TJ_SEL_MASK == TEMP_TJ_SEL_MASK;
    let t = (raw >> 21) as f32 * 0.125 - if offset { 49.0 } else { 0.0 };
    (-20.0..=150.0).contains(&t).then_some(t)
}

/// Decode a per-CCD temperature register (12-bit field, 0.125 C steps, -305 C bias).
pub fn decode_ccd(raw: u32, needs_valid_bit: bool) -> Option<f32> {
    let v = raw & 0xFFF;
    let present = if needs_valid_bit { raw & 0x800 != 0 } else { v > 0 };
    let t = v as f32 * 0.125 - 305.0;
    (present && t < 125.0).then_some(t)
}

/// (family, model) from CPUID.1:EAX.
pub fn decode_cpuid_eax(eax: u32) -> (u32, u32) {
    let base_family = (eax >> 8) & 0xF;
    let family = if base_family == 0xF { base_family + ((eax >> 20) & 0xFF) } else { base_family };
    let model = if base_family >= 0x6 { (((eax >> 16) & 0xF) << 4) | ((eax >> 4) & 0xF) } else { (eax >> 4) & 0xF };
    (family, model)
}

#[cfg(target_arch = "x86_64")]
pub fn cpu_family_model() -> Option<(u32, u32)> {
    #[allow(unused_unsafe)]
    let r = unsafe { core::arch::x86_64::__cpuid(1) };
    Some(decode_cpuid_eax(r.eax))
}

#[cfg(not(target_arch = "x86_64"))]
pub fn cpu_family_model() -> Option<(u32, u32)> {
    None
}

/// SMN base address of the first CCD temperature register, how many CCDs, and
/// whether presence is signalled by the valid bit (Zen 5 Turin) or a non-zero value.
pub fn ccd_map(family: u32, model: u32) -> Option<(u32, u32, bool)> {
    match (family, model) {
        (0x1A, m) if m <= 0x2F => Some((0x0005_99F0, 16, true)),
        (_, 0x61) | (_, 0x44) => Some((0x0005_9B08, 8, false)), // Zen 4 Raphael, Zen 5 Granite Ridge
        (_, 0x31) | (_, 0x71) | (_, 0x21) => Some((0x0005_9954, 8, false)), // Zen 2 / 3
        _ => None,
    }
}

/// Look for an override module file; None means "use the embedded one".
pub fn find_override(explicit: Option<&str>) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Some(p) = explicit {
        cands.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            cands.push(dir.join(MODULE_FILE));
            cands.push(dir.join("modules").join(MODULE_FILE));
        }
    }
    cands.into_iter().find(|p| p.is_file())
}

pub struct AmdCpu {
    module: Box<dyn PawnModule>,
    pci: Option<NamedMutex>,
    ccd: Option<(u32, u32, bool)>,
}

impl AmdCpu {
    /// Open the PawnIO driver, load the AMD module and verify a Tctl read works.
    pub fn new(explicit_module: Option<&str>) -> Result<Self> {
        let blob: Vec<u8> = match find_override(explicit_module) {
            Some(p) => {
                crate::info!("using PawnIO module override {}", p.display());
                std::fs::read(&p).with_context(|| format!("cannot read {}", p.display()))?
            }
            None => EMBEDDED_MODULE.to_vec(),
        };
        let module = open_module(&blob)?;
        let (family, model) = cpu_family_model().unwrap_or((0, 0));
        let mut me = Self::with_module(module, family, model);
        let t = me.read_tctl().context("test read of Tctl failed (not a Ryzen CPU?)")?;
        crate::info!("CPU family 0x{family:X} model 0x{model:X}, Tctl {t:.1} C, per-CCD temperatures: {}", if me.ccd.is_some() { "yes" } else { "n/a" });
        Ok(me)
    }

    pub fn with_module(module: Box<dyn PawnModule>, family: u32, model: u32) -> Self {
        AmdCpu { module, pci: NamedMutex::open(PCI_MUTEX), ccd: ccd_map(family, model) }
    }

    fn read_smn(&mut self, addr: u32) -> Result<u32> {
        let out = self.module.execute("ioctl_read_smn", &[addr as i64], 1)?;
        match out.first() {
            Some(v) => Ok(*v as u32),
            None => bail!("ioctl_read_smn returned no data"),
        }
    }

    pub fn read_tctl(&mut self) -> Result<f32> {
        let raw = self.read_smn(SMN_THM_TCON_CUR_TMP)?;
        decode_tctl(raw).with_context(|| format!("implausible Tctl register value 0x{raw:08X}"))
    }
}

impl SensorProvider for AmdCpu {
    fn name(&self) -> &'static str {
        "amd-cpu"
    }

    fn read(&mut self, out: &mut HashMap<String, f32>) -> Result<()> {
        // Serialise with other tools touching the PCI config space (HWiNFO, LHM, ...).
        let mutex = self.pci.take();
        let result = match mutex.as_ref().map(|m| m.lock(500)) {
            Some(None) => Err(anyhow::anyhow!("PCI bus busy (another monitoring tool holds the lock)")),
            _guard => self.read_inner(out), // the guard stays alive for the whole arm
        };
        self.pci = mutex;
        result
    }
}

impl AmdCpu {
    fn read_inner(&mut self, out: &mut HashMap<String, f32>) -> Result<()> {
        out.insert("cpu.tctl".into(), self.read_tctl()?);
        if let Some((base, count, valid_bit)) = self.ccd {
            let mut max: Option<f32> = None;
            for i in 0..count {
                // a failed read of a CCD register is not fatal
                if let Ok(raw) = self.read_smn(base + i * 4) {
                    if let Some(t) = decode_ccd(raw, valid_bit) {
                        out.insert(format!("cpu.ccd{}", i + 1), t);
                        max = Some(max.map_or(t, |m: f32| m.max(t)));
                    }
                }
            }
            if let Some(m) = max {
                out.insert("cpu.ccds.max".into(), m);
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
pub fn open_module(blob: &[u8]) -> Result<Box<dyn PawnModule>> {
    Ok(Box::new(win::Device::open_and_load(blob)?))
}

#[cfg(not(windows))]
pub fn open_module(_blob: &[u8]) -> Result<Box<dyn PawnModule>> {
    bail!("PawnIO is only available on Windows")
}

/// Direct DeviceIoControl access to `\\?\GLOBALROOT\Device\PawnIO` (same protocol
/// LibreHardwareMonitor uses; no PawnIOLib.dll needed).
#[cfg(windows)]
mod win {
    use super::PawnModule;
    use anyhow::{bail, Result};
    use std::os::raw::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(name: *const u16, access: u32, share: u32, sa: *mut c_void, disp: u32, flags: u32, tmpl: *mut c_void) -> *mut c_void;
        fn DeviceIoControl(h: *mut c_void, code: u32, inb: *const c_void, inl: u32, outb: *mut c_void, outl: u32, ret: *mut u32, ov: *mut c_void) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
        fn GetLastError() -> u32;
    }

    const DEVICE_TYPE: u32 = 41394 << 16;
    const IOCTL_LOAD_BINARY: u32 = DEVICE_TYPE | (0x821 << 2);
    const IOCTL_EXECUTE_FN: u32 = DEVICE_TYPE | (0x841 << 2);
    const FN_NAME_LENGTH: usize = 32;
    const OPEN_EXISTING: u32 = 3;
    const FILE_SHARE_READ_WRITE: u32 = 3;
    const FILE_READ_WRITE_DATA: u32 = 3;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

    pub struct Device(*mut c_void);

    impl Device {
        pub fn open_and_load(blob: &[u8]) -> Result<Device> {
            let path: Vec<u16> = "\\\\?\\GLOBALROOT\\Device\\PawnIO".encode_utf16().chain(std::iter::once(0)).collect();
            let invalid = -1isize as *mut c_void;
            let h = unsafe {
                CreateFileW(path.as_ptr(), FILE_READ_WRITE_DATA, FILE_SHARE_READ_WRITE, std::ptr::null_mut(), OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, std::ptr::null_mut())
            };
            if h == invalid || h.is_null() {
                let code = unsafe { GetLastError() };
                match code {
                    2 | 3 => bail!("PawnIO driver not found (error {code}): install it from https://pawnio.eu"),
                    5 => bail!("access to PawnIO denied (error 5): run camlite as Administrator"),
                    _ => bail!("cannot open the PawnIO device (Windows error {code})"),
                }
            }
            let dev = Device(h);
            let mut ret = 0u32;
            let ok = unsafe {
                DeviceIoControl(dev.0, IOCTL_LOAD_BINARY, blob.as_ptr() as *const c_void, blob.len() as u32, std::ptr::null_mut(), 0, &mut ret, std::ptr::null_mut())
            };
            if ok == 0 {
                let code = unsafe { GetLastError() };
                bail!("PawnIO refused the AMD module (Windows error {code}): is the driver up to date?");
            }
            Ok(dev)
        }
    }

    impl PawnModule for Device {
        fn execute(&mut self, name: &str, input: &[i64], out_len: usize) -> Result<Vec<i64>> {
            let mut inb = vec![0u8; FN_NAME_LENGTH + input.len() * 8];
            let n = name.len().min(FN_NAME_LENGTH - 1);
            inb[..n].copy_from_slice(&name.as_bytes()[..n]);
            for (i, v) in input.iter().enumerate() {
                inb[FN_NAME_LENGTH + i * 8..FN_NAME_LENGTH + i * 8 + 8].copy_from_slice(&v.to_le_bytes());
            }
            let mut outb = vec![0u8; out_len * 8];
            let mut ret = 0u32;
            let ok = unsafe {
                DeviceIoControl(self.0, IOCTL_EXECUTE_FN, inb.as_ptr() as *const c_void, inb.len() as u32, outb.as_mut_ptr() as *mut c_void, outb.len() as u32, &mut ret, std::ptr::null_mut())
            };
            if ok == 0 {
                let code = unsafe { GetLastError() };
                bail!("PawnIO call '{name}' failed (Windows error {code})");
            }
            let words = (ret as usize / 8).min(out_len);
            Ok((0..words).map(|i| i64::from_le_bytes(outb[i * 8..i * 8 + 8].try_into().unwrap())).collect())
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct FakeModule {
        regs: Rc<RefCell<HashMap<u32, u32>>>,
        fail: Rc<RefCell<bool>>,
    }
    impl PawnModule for FakeModule {
        fn execute(&mut self, name: &str, input: &[i64], _out_len: usize) -> Result<Vec<i64>> {
            assert_eq!(name, "ioctl_read_smn");
            if *self.fail.borrow() {
                bail!("driver error");
            }
            Ok(vec![*self.regs.borrow().get(&(input[0] as u32)).unwrap_or(&0) as i64])
        }
    }

    fn tctl_raw(deg: f32, flag_bits: u32) -> u32 {
        (((deg * 8.0) as u32) << 21) | flag_bits
    }

    #[test]
    fn decodes_tctl() {
        assert_eq!(decode_tctl(tctl_raw(55.5, 0)), Some(55.5));
        assert_eq!(decode_tctl(tctl_raw(120.0, 0x80000)), Some(71.0)); // RANGE_SEL
        assert_eq!(decode_tctl(tctl_raw(120.0, 0x30000)), Some(71.0)); // TJ_SEL == 3
        assert_eq!(decode_tctl(tctl_raw(60.0, 0x10000)), Some(60.0)); // TJ_SEL partial: no offset
        assert_eq!(decode_tctl(0xFFFF_FFFF), None);
    }

    #[test]
    fn decodes_ccd() {
        // 52 C: (52 + 305) / 0.125 = 2856
        assert_eq!(decode_ccd(2856, false), Some(52.0));
        assert_eq!(decode_ccd(0, false), None);
        assert_eq!(decode_ccd(2856, true), Some(52.0)); // 2856 has bit 0x800 set
        assert_eq!(decode_ccd(0x0FF, true), None); // valid bit missing
        assert_eq!(decode_ccd(0xFFF, false), None); // > 125 C: garbage
    }

    #[test]
    fn cpuid_decoding_matches_known_cpus() {
        // Ryzen 7 7700 (Raphael): family 0x19, model 0x61 -> EAX 0x00A60F12? build it from fields
        let eax = (0x0A << 20) | (0x6 << 16) | (0xF << 8) | (0x1 << 4) | 2;
        assert_eq!(decode_cpuid_eax(eax), (0x19, 0x61));
        // Ryzen 5 3600 (Matisse): family 0x17 model 0x71
        let eax = (0x08 << 20) | (0x7 << 16) | (0xF << 8) | (0x1 << 4);
        assert_eq!(decode_cpuid_eax(eax), (0x17, 0x71));
    }

    #[test]
    fn ccd_map_selects_register_bases() {
        assert_eq!(ccd_map(0x19, 0x61), Some((0x59B08, 8, false)));
        assert_eq!(ccd_map(0x17, 0x71), Some((0x59954, 8, false)));
        assert_eq!(ccd_map(0x1A, 0x10), Some((0x599F0, 16, true)));
        assert_eq!(ccd_map(0x17, 0x08), None);
    }

    #[test]
    fn provider_reports_tctl_and_ccds() {
        let regs = Rc::new(RefCell::new(HashMap::new()));
        regs.borrow_mut().insert(0x59800, tctl_raw(47.5, 0));
        regs.borrow_mut().insert(0x59B08, 2856); // CCD1 52 C
        regs.borrow_mut().insert(0x59B0C, 2944); // CCD2 63 C
        let fail = Rc::new(RefCell::new(false));
        let mut p = AmdCpu::with_module(Box::new(FakeModule { regs, fail: fail.clone() }), 0x19, 0x61);
        let mut out = HashMap::new();
        p.read(&mut out).unwrap();
        assert_eq!(out["cpu.tctl"], 47.5);
        assert_eq!(out["cpu.ccd1"], 52.0);
        assert_eq!(out["cpu.ccd2"], 63.0);
        assert_eq!(out["cpu.ccds.max"], 63.0);
        assert!(!out.contains_key("cpu.ccd3"));
        *fail.borrow_mut() = true;
        assert!(p.read(&mut HashMap::new()).is_err());
        *fail.borrow_mut() = false;
        assert!(p.read(&mut HashMap::new()).is_ok(), "provider recovers after an error");
    }

    #[test]
    fn unknown_cpu_still_gives_tctl() {
        let regs = Rc::new(RefCell::new(HashMap::new()));
        regs.borrow_mut().insert(0x59800, tctl_raw(40.0, 0));
        let mut p = AmdCpu::with_module(Box::new(FakeModule { regs, fail: Rc::new(RefCell::new(false)) }), 0x17, 0x01);
        let mut out = HashMap::new();
        p.read(&mut out).unwrap();
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn embedded_module_is_present() {
        assert!(EMBEDDED_MODULE.len() > 1000);
    }

    #[test]
    fn override_lookup_prefers_explicit_path() {
        let dir = std::env::temp_dir().join(format!("camlite-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("custom.bin");
        std::fs::write(&f, b"x").unwrap();
        assert_eq!(find_override(Some(f.to_str().unwrap())), Some(f.clone()));
        assert_eq!(find_override(Some("/nonexistent/none.bin")), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn opening_the_driver_off_windows_is_a_clean_error() {
        if cfg!(not(windows)) {
            assert!(AmdCpu::new(None).is_err());
        }
    }
}
