//! AMD FCH (PIIX4-compatible) SMBus through the signed PawnIO `SmbusPIIX4` module.
//! Used to find the RAM modules; only *reads* are exposed here.

use super::pawnio::{open_module, PawnModule};
use super::winmutex::NamedMutex;
use anyhow::{bail, Context, Result};

static EMBEDDED: &[u8] = include_bytes!("../../assets/pawnio/SmbusPIIX4.bin");
const SMBUS_MUTEX: &str = "Global\\Access_SMBUS.HTP.Method";
const BYTE_DATA: i64 = 2;

pub struct Smbus {
    m: Box<dyn PawnModule>,
    lock: Option<NamedMutex>,
}

impl Smbus {
    pub fn open() -> Result<Self> {
        let m = open_module(EMBEDDED).context("PawnIO SmbusPIIX4 module")?;
        Ok(Self::with_module(m))
    }

    pub fn with_module(m: Box<dyn PawnModule>) -> Self {
        Smbus { m, lock: NamedMutex::open(SMBUS_MUTEX) }
    }

    /// (I/O base, PCI id dword, subsystem id dword)
    pub fn identity(&mut self) -> Result<(u16, u32, u32)> {
        let o = self.m.execute("ioctl_identity", &[], 3)?;
        if o.len() < 3 {
            bail!("short identity answer");
        }
        Ok((o[1] as u16, o[2] as u32, (o[2] >> 32) as u32))
    }

    pub fn select_port(&mut self, port: i64) -> Result<i64> {
        Ok(self.m.execute("ioctl_piix4_port_sel", &[port], 1)?.first().copied().unwrap_or(-1))
    }

    /// Read one register of a device; None when nothing answers (NACK / timeout).
    pub fn read_byte(&mut self, addr: u8, reg: u8) -> Option<u8> {
        self.m.execute("ioctl_smbus_xfer", &[addr as i64, 1, reg as i64, BYTE_DATA], 1).ok().and_then(|o| o.first().map(|v| *v as u8))
    }

    /// Run `f` while holding the SMBus mutex shared with other monitoring tools.
    pub fn locked<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Result<R> {
        let l = self.lock.take();
        let r = match l.as_ref().map(|l| l.lock(2000)) {
            Some(None) => Err(anyhow::anyhow!("SMBus busy (another tool holds the lock)")),
            _g => Ok(f(self)),
        };
        self.lock = l;
        r
    }
}

/// Read-only survey of the RAM slots: every SPD address (0x50-0x57) on both FCH ports plus
/// the usual RGB-controller addresses, with the first registers of each device that answers.
pub fn survey() -> Result<Vec<String>> {
    let mut s = Smbus::open()?;
    let mut out = Vec::new();
    let (base, pci, sub) = s.identity()?;
    out.push(format!("SMBus controller: I/O base 0x{base:04X}, PCI id 0x{pci:08X}, subsystem 0x{sub:08X}"));
    let lines = s.locked(|s| {
        let mut lines = Vec::new();
        let original = s.select_port(-1).unwrap_or(0);
        for port in 0..=1i64 {
            if s.select_port(port).is_err() {
                lines.push(format!("port {port}: cannot select"));
                continue;
            }
            for addr in (0x50u8..=0x57).chain(0x70..=0x77) {
                let Some(first) = s.read_byte(addr, 0x00) else { continue };
                let regs: Vec<String> = (0u8..8).map(|r| s.read_byte(addr, r).map_or("--".into(), |v| format!("{v:02X}"))).collect();
                lines.push(format!("port {port} addr 0x{addr:02X}: reg0=0x{first:02X} regs[0..8]={}", regs.join(" ")));
            }
        }
        let _ = s.select_port(original);
        lines
    })?;
    out.extend(lines);
    Ok(out)
}
