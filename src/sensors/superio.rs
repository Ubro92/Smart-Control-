//! Motherboard fans and temperatures through the Nuvoton NCT679x Super I/O chip,
//! accessed with the signed PawnIO `LpcIO` module (the way LibreHardwareMonitor does).
//!
//! Register map ported from LibreHardwareMonitor's `Nct677X.cs` (MPL-2.0). Fan control is
//! opt-in: before taking over a header its original mode/duty are saved and put back on exit.

use super::pawnio::PawnModule;
use super::winmutex::NamedMutex;
use super::SensorProvider;
use anyhow::{bail, Context, Result};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub static EMBEDDED_LPCIO: &[u8] = include_bytes!("../../assets/pawnio/LpcIO.bin");
const ISA_MUTEX: &str = "Global\\Access_ISABUS.HTP.Method";

pub const FAN_COUNT: usize = 7;
const FAN_COUNT_REG: [u16; FAN_COUNT] = [0x4B0, 0x4B2, 0x4B4, 0x4B6, 0x4B8, 0x4BA, 0x4CC];
const PWM_OUT_REG: [u16; FAN_COUNT] = [0x001, 0x003, 0x011, 0x013, 0x015, 0xA09, 0xB09];
const MODE_REG: [u16; FAN_COUNT] = [0x102, 0x202, 0x302, 0x802, 0x902, 0xA02, 0xB02];
const CMD_REG: [u16; FAN_COUNT] = [0x109, 0x209, 0x309, 0x809, 0x909, 0xA09, 0xB09];
const TEMPS: [(&str, u16); 7] = [
    ("mobo.temp.systin", 0x490),
    ("mobo.temp.cputin", 0x491),
    ("mobo.temp.auxtin0", 0x492),
    ("mobo.temp.auxtin1", 0x493),
    ("mobo.temp.auxtin2", 0x494),
    ("mobo.temp.auxtin3", 0x495),
    ("mobo.temp.tsensor", 0x496),
];

/// Header names on the ASUS TUF GAMING B650-PLUS WIFI (from Armoury Crate's FanInfo.data).
pub const HEADER_NAMES: [&str; FAN_COUNT] =
    ["Chassis Fan 1", "CPU Fan", "Chassis Fan 2", "Chassis Fan 3", "CPU OPT Fan", "Chassis Fan 4", "AIO Pump"];

pub fn header_name(channel: u8) -> &'static str {
    HEADER_NAMES.get((channel as usize).wrapping_sub(1)).copied().unwrap_or("?")
}

/// (chip id, revision) -> chip name, for the NCT679x family that shares this register map.
pub fn chip_name(id: u8, rev: u8) -> Option<&'static str> {
    match (id, rev) {
        (0xD8, 0x02) => Some("NCT6799D"),
        (0xD4, 0x2B) => Some("NCT6798D"),
        (0xD4, 0x51) => Some("NCT6797D"),
        _ => None,
    }
}

pub fn rpm_from_count(high: u8, low: u8) -> Option<f32> {
    let count = ((high as u32) << 5) | (low as u32 & 0x1F);
    if count >= 0x1FFF {
        return Some(0.0);
    }
    (count >= 0x15).then(|| 1_350_000.0 / count as f32)
}

pub struct NuvotonSio {
    module: Box<dyn PawnModule>,
    isa: Option<NamedMutex>,
    base: u16,
    pub chip: &'static str,
    saved: [Option<(u8, u8)>; FAN_COUNT],
    warned: bool,
    diag_at: Option<std::time::Instant>,
    relocks: u32,
}

impl NuvotonSio {
    pub fn new(module: Box<dyn PawnModule>) -> Result<Self> {
        let mut me = NuvotonSio { module, isa: NamedMutex::open(ISA_MUTEX), base: 0, chip: "", saved: [None; FAN_COUNT], warned: false, diag_at: None, relocks: 0 };
        me.detect()?;
        let m = me.isa.take();
        let d = { let _g = m.as_ref().and_then(|m| m.lock(1000)); me.diagnose() };
        me.isa = m;
        crate::info!("Super I/O: {d}");
        Ok(me)
    }

    fn call(&mut self, f: &str, input: &[i64], out: usize) -> Result<Vec<i64>> {
        self.module.execute(f, input, out)
    }
    fn sio_in(&mut self, reg: u8) -> Result<u8> {
        Ok(self.call("ioctl_superio_inb", &[reg as i64], 1)?.first().copied().unwrap_or(0) as u8)
    }
    fn sio_inw(&mut self, reg: u8) -> Result<u16> {
        Ok(self.call("ioctl_superio_inw", &[reg as i64], 1)?.first().copied().unwrap_or(0) as u16)
    }
    fn sio_out(&mut self, reg: u8, v: u8) -> Result<()> {
        self.call("ioctl_superio_outb", &[reg as i64, v as i64], 0).map(|_| ())
    }

    fn detect(&mut self) -> Result<()> {
        let m = self.isa.take();
        let _g = m.as_ref().and_then(|m| m.lock(1000));
        let r = self.detect_locked();
        drop(_g);
        self.isa = m;
        r
    }

    fn detect_locked(&mut self) -> Result<()> {
        self.call("ioctl_select_slot", &[0], 0)?;
        // Enter config mode (0x87 twice on the register port).
        self.call("ioctl_pio_outb", &[0x2E, 0x87], 0)?;
        self.call("ioctl_pio_outb", &[0x2E, 0x87], 0)?;
        let r = self.detect_inner();
        let _ = self.call("ioctl_pio_outb", &[0x2E, 0xAA], 0);
        r
    }

    fn detect_inner(&mut self) -> Result<()> {
        let id = self.sio_in(0x20)?;
        let rev = self.sio_in(0x21)?;
        let Some(name) = chip_name(id, rev) else {
            bail!("no supported Nuvoton Super I/O (chip id 0x{id:02X}, rev 0x{rev:02X})");
        };
        self.chip = name;
        self.call("ioctl_find_bars", &[], 0)?;
        self.sio_out(0x07, 0x0B)?; // hardware monitor logical device
        let a = self.sio_inw(0x60)?;
        let b = self.sio_inw(0x60)?;
        if a != b || a < 0x100 || a & 0xF007 != 0 {
            bail!("{name}: invalid hardware-monitor base address 0x{a:04X}");
        }
        // Some boards lock the I/O space of the hardware monitor.
        if self.sio_inw(0x20)? == ((id as u16) << 8 | rev as u16) {
            let v = self.sio_in(0x28)?;
            if v & 0x10 != 0 {
                self.sio_out(0x28, v & !0x10)?;
            }
        }
        self.base = a;
        // Vendor check: Nuvoton id 0x5CA3.
        let hi = self.read_reg(0x804F)?;
        let lo = self.read_reg(0x004F)?;
        if (hi as u16) << 8 | lo as u16 != 0x5CA3 {
            bail!("{name}: unexpected vendor id 0x{:02X}{:02X}", hi, lo);
        }
        Ok(())
    }

    fn read_reg(&mut self, addr: u16) -> Result<u8> {
        let (idx, data) = (self.base as i64 + 5, self.base as i64 + 6);
        self.call("ioctl_pio_outb", &[idx, 0x4E], 0)?;
        self.call("ioctl_pio_outb", &[data, (addr >> 8) as i64], 0)?;
        self.call("ioctl_pio_outb", &[idx, (addr & 0xFF) as i64], 0)?;
        Ok(self.call("ioctl_pio_inb", &[data], 1)?.first().copied().unwrap_or(0) as u8)
    }

    fn write_reg(&mut self, addr: u16, v: u8) -> Result<()> {
        let (idx, data) = (self.base as i64 + 5, self.base as i64 + 6);
        self.call("ioctl_pio_outb", &[idx, 0x4E], 0)?;
        self.call("ioctl_pio_outb", &[data, (addr >> 8) as i64], 0)?;
        self.call("ioctl_pio_outb", &[idx, (addr & 0xFF) as i64], 0)?;
        self.call("ioctl_pio_outb", &[data, v as i64], 0).map(|_| ())
    }

    /// One-shot register dump for the log: tells whether banked reads really work.
    pub fn diagnose(&mut self) -> String {
        let mut o = format!("{} base 0x{:04X}", self.chip, self.base);
        let _ = self.write_reg(0x4E, 0x00);
        let rb = self.read_reg(0x04E).unwrap_or(0xEE);
        o += &format!(" | bank-select readback 0x{rb:02X}");
        let mut regs: Vec<(u16, &str)> = vec![(0x490, "systin"), (0x491, "cputin"), (0x4B2, "cpufan.cnt.hi"), (0x4B3, "cpufan.cnt.lo"), (0x4C2, "cpufan.rpm.hi"), (0x4C3, "cpufan.rpm.lo")];
        regs.extend([(0x003, "pwm.cpu"), (0x202, "mode.cpu"), (0x209, "cmd.cpu"), (0xB09, "cmd.pump"), (0x000, "bank0.r0"), (0x020, "bank0.r20")]);
        for (a, n) in regs {
            match self.read_reg(a) {
                Ok(v) => o += &format!(" | {n}[0x{a:03X}]=0x{v:02X}"),
                Err(e) => o += &format!(" | {n}: {e:#}"),
            }
        }
        o
    }

    pub fn fan_rpm(&mut self, i: usize) -> Result<Option<f32>> {
        let hi = self.read_reg(FAN_COUNT_REG[i])?;
        let lo = self.read_reg(FAN_COUNT_REG[i] + 1)?;
        Ok(rpm_from_count(hi, lo))
    }

    /// Current duty (0-100 %).
    pub fn duty(&mut self, i: usize) -> Result<f32> {
        Ok(self.read_reg(PWM_OUT_REG[i])? as f32 / 2.55)
    }

    /// Take manual control of header `i` (0-based) and set `percent`.
    pub fn set_manual(&mut self, i: usize, percent: u8) -> Result<()> {
        if self.saved.iter().all(|s| s.is_none()) {
            self.diag_at = Some(std::time::Instant::now());
        }
        if self.saved[i].is_none() {
            let m = self.read_reg(MODE_REG[i])?;
            let c = self.read_reg(CMD_REG[i])?;
            self.saved[i] = Some((m, c));
        }
        self.write_reg(MODE_REG[i], 0)?;
        let want = (percent.min(100) as f32 * 2.55).round() as u8;
        self.write_reg(CMD_REG[i], want)?;
        let back = self.read_reg(CMD_REG[i])?;
        if back != want && !self.warned {
            self.warned = true;
            crate::warn!("motherboard fan {}: wrote command 0x{want:02X} but read back 0x{back:02X} (header not under our control?)", i + 1);
        }
        Ok(())
    }

    /// Give header `i` back to the BIOS.
    pub fn restore(&mut self, i: usize) -> Result<()> {
        if let Some((m, c)) = self.saved[i].take() {
            self.write_reg(CMD_REG[i], c)?;
            self.write_reg(MODE_REG[i], m)?;
        }
        Ok(())
    }

    pub fn restore_all(&mut self) {
        for i in 0..FAN_COUNT {
            if let Err(e) = self.restore(i) {
                crate::warn!("could not restore motherboard fan {}: {e:#}", i + 1);
            }
        }
    }

    pub fn is_manual(&self, i: usize) -> bool {
        self.saved[i].is_some()
    }

    /// True while the hardware monitor answers (vendor register reads 0xA3).
    fn alive(&mut self) -> bool {
        matches!(self.read_reg(0x004F), Ok(0xA3))
    }

    /// The board firmware can lock the hardware-monitor I/O space again (reads then return
    /// 0xFF). Unlock it again the same way detection did.
    fn ensure_access(&mut self) -> Result<()> {
        if self.alive() {
            return Ok(());
        }
        self.call("ioctl_select_slot", &[0], 0)?;
        self.call("ioctl_pio_outb", &[0x2E, 0x87], 0)?;
        self.call("ioctl_pio_outb", &[0x2E, 0x87], 0)?;
        let r = (|| -> Result<()> {
            self.sio_out(0x07, 0x0B)?;
            let act = self.sio_in(0x30)?;
            if act & 1 == 0 {
                self.sio_out(0x30, act | 1)?;
            }
            let v = self.sio_in(0x28)?;
            if v & 0x10 != 0 {
                self.sio_out(0x28, v & !0x10)?;
            }
            Ok(())
        })();
        let _ = self.call("ioctl_pio_outb", &[0x2E, 0xAA], 0);
        r?;
        if self.alive() {
            self.relocks += 1;
            if self.relocks <= 3 {
                crate::warn!("Super I/O was locked again by the firmware: unlocked it ({} time(s))", self.relocks);
            }
            Ok(())
        } else {
            bail!("Super I/O hardware monitor not responding (reads 0xFF)")
        }
    }

    fn with_bus<R>(&mut self, f: impl FnOnce(&mut Self) -> Result<R>) -> Result<R> {
        let m = self.isa.take();
        let r = match m.as_ref().map(|m| m.lock(500)) {
            Some(None) => Err(anyhow::anyhow!("ISA bus busy (another monitoring tool holds the lock)")),
            _g => self.ensure_access().and_then(|_| f(self)),
        };
        self.isa = m;
        r
    }
}

/// Handle shared between the sensor provider and the fan controller (engine thread only).
pub type SharedSio = Rc<RefCell<NuvotonSio>>;

thread_local! {
    static ACTIVE: RefCell<Option<SharedSio>> = const { RefCell::new(None) };
}

pub fn open(blob: Option<&[u8]>) -> Result<SharedSio> {
    let module = super::pawnio::open_module(blob.unwrap_or(EMBEDDED_LPCIO)).context("PawnIO LpcIO module")?;
    let sio: SharedSio = Rc::new(RefCell::new(NuvotonSio::new(module)?));
    ACTIVE.with(|a| *a.borrow_mut() = Some(sio.clone()));
    Ok(sio)
}

/// Panic-hook helper: hand every motherboard header back to the BIOS (engine thread only).
pub fn emergency_restore() {
    ACTIVE.with(|a| {
        if let Some(s) = a.borrow().as_ref() {
            if let Ok(mut s) = s.try_borrow_mut() {
                s.restore_all();
            }
        }
    });
}

pub struct SioSensors(pub SharedSio);

impl SensorProvider for SioSensors {
    fn name(&self) -> &'static str {
        "superio"
    }
    fn read(&mut self, out: &mut HashMap<String, f32>) -> Result<()> {
        self.0.borrow_mut().with_bus(|s| {
            if s.diag_at.is_some_and(|t| t.elapsed().as_secs() >= 8) {
                s.diag_at = None;
                let d = s.diagnose();
                crate::info!("Super I/O after taking control: {d}");
            }
            for (id, reg) in TEMPS {
                let t = s.read_reg(reg)? as i8 as i32;
                if (1..=125).contains(&t) {
                    out.insert(id.to_string(), t as f32);
                }
            }
            for i in 0..FAN_COUNT {
                if let Some(r) = s.fan_rpm(i)? {
                    out.insert(format!("fan.mobo.{}.rpm", i + 1), r);
                }
                out.insert(format!("fan.mobo.{}.duty", i + 1), s.duty(i)?);
            }
            Ok(())
        })
    }
}

/// Fan output used by the runner for motherboard headers.
pub trait FanSink {
    fn set_duty(&mut self, channel: u8, percent: u8) -> Result<()>;
    fn restore(&mut self);
    /// Give one header back to the BIOS.
    fn release(&mut self, channel: u8);
}

impl FanSink for SharedSio {
    fn set_duty(&mut self, channel: u8, percent: u8) -> Result<()> {
        let i = (channel as usize).checked_sub(1).filter(|i| *i < FAN_COUNT).context("bad motherboard fan channel")?;
        self.borrow_mut().with_bus(|s| s.set_manual(i, percent))
    }
    fn restore(&mut self) {
        let _ = self.borrow_mut().with_bus(|s| {
            s.restore_all();
            Ok(())
        });
    }
    fn release(&mut self, channel: u8) {
        if let Some(i) = (channel as usize).checked_sub(1).filter(|i| *i < FAN_COUNT) {
            let _ = self.borrow_mut().with_bus(|s| s.restore(i));
        }
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;

    /// Simulated NCT6799D behind the LpcIO module API.
    #[derive(Default)]
    pub struct FakeSio {
        pub regs: HashMap<u16, u8>,
        pub bank: u8,
        pub idx: u8,
        pub log: Vec<(u16, u8)>,
        pub config: bool,
        pub ldn: u8,
        /// Simulates the firmware locking the I/O space: reads return 0xFF until bit 4 of
        /// register 0x28 is cleared.
        pub locked: bool,
    }
    impl PawnModule for FakeSio {
        fn execute(&mut self, name: &str, i: &[i64], _o: usize) -> Result<Vec<i64>> {
            const BASE: i64 = 0x290;
            Ok(match name {
                "ioctl_select_slot" | "ioctl_find_bars" => vec![],
                "ioctl_pio_outb" => {
                    let (port, v) = (i[0], i[1] as u8);
                    if port == 0x2E {
                        self.config = v == 0x87 || (self.config && v != 0xAA);
                    } else if port == BASE + 5 {
                        self.idx = v;
                    } else if port == BASE + 6 {
                        if self.idx == 0x4E {
                            self.bank = v;
                        } else {
                            let a = (self.bank as u16) << 8 | self.idx as u16;
                            self.regs.insert(a, v);
                            self.log.push((a, v));
                        }
                    }
                    vec![]
                }
                "ioctl_pio_inb" if self.locked => vec![0xFF],
                "ioctl_pio_inb" => {
                    let a = (self.bank as u16) << 8 | self.idx as u16;
                    vec![*self.regs.get(&a).unwrap_or(&0) as i64]
                }
                "ioctl_superio_inb" => vec![match i[0] {
                    0x20 => 0xD8,
                    0x21 => 0x02,
                    0x28 => if self.locked { 0x10 } else { 0 },
                    _ => 0,
                }],
                "ioctl_superio_inw" => vec![match i[0] {
                    0x60 => BASE,
                    0x20 => 0xD802,
                    _ => 0,
                }],
                "ioctl_superio_outb" => {
                    if i[0] == 7 {
                        self.ldn = i[1] as u8;
                    }
                    if i[0] == 0x28 && i[1] & 0x10 == 0 {
                        self.locked = false;
                    }
                    vec![]
                }
                other => bail!("unexpected call {other}"),
            })
        }
    }

    pub fn board() -> Box<FakeSio> {
        let mut f = FakeSio::default();
        f.regs.insert(0x804F, 0x5C);
        f.regs.insert(0x004F, 0xA3);
        Box::new(f)
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;

    #[test]
    fn rpm_decoding() {
        assert_eq!(rpm_from_count(0xFF, 0x1F), Some(0.0));
        assert_eq!(rpm_from_count(0, 0x10), None);
        let r = rpm_from_count(0x10, 0x00).unwrap(); // count 512
        assert!((r - 1_350_000.0 / 512.0).abs() < 0.01);
    }

    #[test]
    fn detects_and_reads() {
        let mut f = board();
        f.regs.insert(0x490, 38);
        f.regs.insert(0x4B2, 0x10); // CPU fan count 512
        f.regs.insert(0x4B3, 0);
        f.regs.insert(0x003, 128);
        let mut s = NuvotonSio::new(f).unwrap();
        assert_eq!(s.chip, "NCT6799D");
        let r = s.fan_rpm(1).unwrap().unwrap();
        assert!((r - 2636.7).abs() < 1.0);
        assert!((s.duty(1).unwrap() - 50.2).abs() < 0.5);
        let shared: SharedSio = Rc::new(RefCell::new(s));
        let mut p = SioSensors(shared);
        let mut out = HashMap::new();
        p.read(&mut out).unwrap();
        assert_eq!(out["mobo.temp.systin"], 38.0);
        assert!(out["fan.mobo.2.rpm"] > 2600.0);
    }

    #[test]
    fn manual_control_and_restore() {
        let mut f = board();
        f.regs.insert(0x202, 5); // original mode
        f.regs.insert(0x209, 77); // original command
        let mut s = NuvotonSio::new(f).unwrap();
        s.set_manual(1, 40).unwrap();
        assert_eq!(s.read_reg(0x202).unwrap(), 0);
        assert_eq!(s.read_reg(0x209).unwrap(), 102);
        s.set_manual(1, 50).unwrap();
        assert!(s.is_manual(1));
        s.restore(1).unwrap();
        assert_eq!(s.read_reg(0x202).unwrap(), 5);
        assert_eq!(s.read_reg(0x209).unwrap(), 77);
        assert!(!s.is_manual(1));
    }

    #[test]
    fn recovers_when_firmware_relocks_the_chip() {
        let mut s = NuvotonSio::new(board()).unwrap();
        // simulate the lock through a fresh module state
        let mut f = board();
        f.locked = true;
        s.module = f;
        s.with_bus(|s| {
            assert!(s.alive());
            Ok(())
        })
        .unwrap();
        assert_eq!(s.relocks, 1);
    }

    #[test]
    fn rejects_unknown_chip() {
        struct Other;
        impl PawnModule for Other {
            fn execute(&mut self, _: &str, _: &[i64], _: usize) -> Result<Vec<i64>> {
                Ok(vec![0x11])
            }
        }
        assert!(NuvotonSio::new(Box::new(Other)).is_err());
    }
}
