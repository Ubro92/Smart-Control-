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

    /// Write one word (little-endian on the wire) to `cmd` of device `addr`.
    /// Only used for the ENE register-pointer protocol seen in Armoury Crate's ENE HAL.
    pub fn write_word(&mut self, addr: u8, cmd: u8, val: u16) -> bool {
        self.m.execute("ioctl_smbus_xfer", &[addr as i64, 0, cmd as i64, 3, val as i64], 0).is_ok()
    }

    /// Write one byte to `cmd` of device `addr` (ENE data register protocol).
    pub fn write_byte(&mut self, addr: u8, cmd: u8, val: u8) -> bool {
        self.m.execute("ioctl_smbus_xfer", &[addr as i64, 0, cmd as i64, 2, val as i64], 0).is_ok()
    }

    /// SMBus block write (length byte + up to 32 data bytes), as the ENE HAL does for colours.
    pub fn write_block(&mut self, addr: u8, cmd: u8, data: &[u8]) -> bool {
        if data.is_empty() || data.len() > 32 {
            return false;
        }
        let mut bytes = vec![data.len() as u8];
        bytes.extend_from_slice(data);
        bytes.resize(40, 0);
        let mut input = vec![addr as i64, 0, cmd as i64, 5];
        for c in bytes.chunks(8) {
            input.push(i64::from_le_bytes(c.try_into().unwrap()));
        }
        self.m.execute("ioctl_smbus_xfer", &input, 0).is_ok()
    }

    /// ENE register read: point the chip at `reg` (word write to command 0, bytes swapped),
    /// then read command 0x81. This is exactly what the ENE HAL does.
    pub fn ene_read(&mut self, addr: u8, reg: u16) -> Option<u8> {
        if !self.write_word(addr, 0x00, reg.swap_bytes()) {
            return None;
        }
        self.read_byte(addr, 0x81)
    }

    /// ENE register write: set the pointer, then write the data byte (command 0x01).
    pub fn ene_write(&mut self, addr: u8, reg: u16, val: u8) -> bool {
        self.write_word(addr, 0x00, reg.swap_bytes()) && self.write_byte(addr, 0x01, val)
    }

    /// ENE block register write: pointer, then block write on command 0x03.
    pub fn ene_write_block(&mut self, addr: u8, reg: u16, data: &[u8]) -> bool {
        self.write_word(addr, 0x00, reg.swap_bytes()) && self.write_block(addr, 0x03, data)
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
        // Identify ENE RGB controllers at the addresses that answered (reads only; the one
        // write is the register pointer, as done by Armoury Crate's ENE HAL).
        for port in 0..=1i64 {
            if s.select_port(port).is_err() {
                continue;
            }
            for addr in 0x70u8..=0x77 {
                if s.read_byte(addr, 0x00).is_none() {
                    continue;
                }
                let name: String = (0u16..16)
                    .filter_map(|i| s.ene_read(addr, 0x1000 + i))
                    .map(|b| if (0x20..0x7F).contains(&b) { b as char } else { '.' })
                    .collect();
                let cfg: Vec<String> = [0x1C00u16, 0x1C01, 0x1C02, 0x1C03, 0x8020, 0x8021, 0x8022, 0x8023, 0x80A0]
                    .iter()
                    .map(|r| s.ene_read(addr, *r).map_or("--".into(), |v| format!("{v:02X}")))
                    .collect();
                lines.push(format!("ENE probe port {port} addr 0x{addr:02X}: name='{name}' regs[1C00..1C03,8020..8023,80A0]={}", cfg.join(" ")));
            }
        }
        let _ = s.select_port(original);
        lines
    })?;
    out.extend(lines);
    Ok(out)
}
