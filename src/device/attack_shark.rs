//! Attack Shark X1 mouse (2.4 GHz dongle 1D57:FA60, cable 1D57:2111).
//!
//! Protocol decoded from a `hidapi.dll` trace of the original software (dongle):
//! * Two HID collections on interface 2: usage page 0x0A (input only) and 0x0B (feature only).
//! * Reading a block: feature SET report `A0 [id len 00 01 00 00 00]`, poll feature GET `A0`
//!   until byte 1 is 01, then feature GET of report `id` (`len` bytes, id included).
//! * Writing a block: feature SET of the whole block (no handshake); the mouse acks on the input
//!   collection with `03 B1 50 00 id`.
//! * Blocks start `id len 01`; the last two bytes (04 and 08) are a 16-bit big-endian sum of
//!   bytes 3.. . The 06 block is `06 09 01 v ~v 00 00 00 00`.
//! * Input collection sends `03 B1 40 flag percent` every ~2 s (battery).
//!
//! Writes always read the current block first and only change the bytes we understand, so
//! unknown settings pass through untouched.

use anyhow::{bail, Result};

pub const VID: u16 = 0x1D57;
/// Dongle, then cable. (Bluetooth uses 045E:00B1 and is not supported yet.)
pub const PIDS: [u16; 2] = [0xFA60, 0x2111];

pub const DPI_ID: u8 = 0x04;
pub const DPI_LEN: usize = 0x38;
pub const RATE_ID: u8 = 0x06;
pub const RATE_LEN: usize = 9;

/// Highest DPI we write: one byte holds `dpi/50 - 1`. Larger values need extra bits we have
/// not seen yet, so they are refused rather than guessed.
pub const MAX_DPI: u32 = 12800;

pub trait MouseIo {
    fn set_feature(&mut self, data: &[u8]) -> Result<()>;
    /// Feature GET of report `id`; returns the bytes including the id.
    fn get_feature(&mut self, id: u8, len: usize) -> Result<Vec<u8>>;
    /// Next input report, or `None` on timeout.
    fn read_input(&mut self, timeout_ms: i32) -> Result<Option<Vec<u8>>>;
    fn pause(&mut self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

pub fn checksum(b: &[u8]) -> u16 {
    b.iter().skip(3).fold(0u16, |a, &x| a.wrapping_add(x as u16))
}

/// Read one block from the mouse and validate its header.
pub fn read_block(io: &mut dyn MouseIo, id: u8, len: usize) -> Result<Vec<u8>> {
    io.set_feature(&[0xA0, id, len as u8, 0, 1, 0, 0, 0])?;
    let mut ready = false;
    for _ in 0..50 {
        io.pause(20);
        let st = io.get_feature(0xA0, 8)?;
        if st.get(1) == Some(&1) {
            ready = true;
            break;
        }
    }
    if !ready {
        bail!("the mouse did not answer the read request for block {id:02x}");
    }
    let b = io.get_feature(id, len)?;
    if b.len() < len || b[0] != id || b[1] as usize != len {
        bail!("unexpected answer for block {id:02x}: {:02x?}", b);
    }
    Ok(b)
}

/// Send a block and wait briefly for the mouse's ack. Returns whether the ack was seen.
pub fn write_block(io: &mut dyn MouseIo, block: &[u8]) -> Result<bool> {
    io.set_feature(block)?;
    let id = block[0];
    for _ in 0..10 {
        match io.read_input(100)? {
            Some(r) if r.len() >= 5 && r[0] == 0x03 && r[1] == 0xB1 && r[2] == 0x50 && r[4] == id => return Ok(true),
            Some(_) => {}
            None => {}
        }
    }
    Ok(false)
}

// ---------------------------------------------------------------- battery

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    /// Byte 3 of the report (01 seen on the dongle); meaning not confirmed.
    pub flag: u8,
}

pub fn parse_battery(r: &[u8]) -> Option<Battery> {
    (r.len() >= 5 && r[0] == 0x03 && r[1] == 0xB1 && r[2] == 0x40 && r[4] <= 100).then(|| Battery { percent: r[4], flag: r[3] })
}

/// Wait for the periodic battery report (about every 2 s).
pub fn read_battery(io: &mut dyn MouseIo, timeout_ms: i32) -> Result<Option<Battery>> {
    let mut left = timeout_ms;
    while left > 0 {
        let step = left.min(500);
        if let Some(r) = io.read_input(step)? {
            if let Some(b) = parse_battery(&r) {
                return Ok(Some(b));
            }
        }
        left -= step;
    }
    Ok(None)
}

// ---------------------------------------------------------------- DPI block (04)

pub const STAGES: usize = 6;
const DPI_AT: usize = 8;
const COLOR_AT: usize = 25;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dpi {
    pub stages: [u32; STAGES],
    pub colors: [[u8; 3]; STAGES],
}

pub fn parse_dpi(b: &[u8]) -> Result<Dpi> {
    if b.len() != DPI_LEN || b[0] != DPI_ID || b[1] as usize != DPI_LEN {
        bail!("not a DPI block");
    }
    let stored = u16::from_be_bytes([b[50], b[51]]);
    if stored != checksum(&b[..50]) {
        bail!("DPI block checksum mismatch");
    }
    let mut d = Dpi { stages: [0; STAGES], colors: [[0; 3]; STAGES] };
    for i in 0..STAGES {
        d.stages[i] = (b[DPI_AT + i] as u32 + 1) * 50;
        d.colors[i] = [b[COLOR_AT + i * 3], b[COLOR_AT + i * 3 + 1], b[COLOR_AT + i * 3 + 2]];
    }
    Ok(d)
}

/// Change one stage (0-based) in a DPI block and fix the checksum.
pub fn with_stage_dpi(block: &[u8], stage: usize, dpi: u32) -> Result<Vec<u8>> {
    parse_dpi(block)?;
    if stage >= STAGES {
        bail!("stage must be 1..={STAGES}");
    }
    if dpi < 50 || dpi > MAX_DPI || dpi % 50 != 0 {
        bail!("DPI must be a multiple of 50 between 50 and {MAX_DPI}");
    }
    let mut b = block.to_vec();
    b[DPI_AT + stage] = (dpi / 50 - 1) as u8;
    let c = checksum(&b[..50]).to_be_bytes();
    b[50] = c[0];
    b[51] = c[1];
    Ok(b)
}

// ---------------------------------------------------------------- report rate (06)

/// Codes seen: 01 = 1000 Hz, 02 = 500 Hz (confirmed by the trace). 04/08 are the usual codes
/// for 250/125 Hz but have not been seen, so they are read-only guesses.
pub fn parse_rate(b: &[u8]) -> Option<u32> {
    if b.len() < RATE_LEN || b[0] != RATE_ID || b[3].wrapping_add(b[4]) != 0xFF {
        return None;
    }
    match b[3] {
        1 => Some(1000),
        2 => Some(500),
        4 => Some(250),
        8 => Some(125),
        _ => None,
    }
}

pub fn rate_block(hz: u32) -> Result<Vec<u8>> {
    let v: u8 = match hz {
        1000 => 1,
        500 => 2,
        _ => bail!("report rate must be 1000 or 500"),
    };
    Ok(vec![RATE_ID, RATE_LEN as u8, 1, v, 0xFF - v, 0, 0, 0, 0])
}

// ---------------------------------------------------------------- high level

pub fn describe(io: &mut dyn MouseIo) -> Result<String> {
    use std::fmt::Write;
    let mut out = String::new();
    let dpi = parse_dpi(&read_block(io, DPI_ID, DPI_LEN)?)?;
    let rate = parse_rate(&read_block(io, RATE_ID, RATE_LEN)?);
    let bat = read_battery(io, 3000)?;
    match bat {
        Some(b) => {
            let _ = writeln!(out, "battery: {}%", b.percent);
        }
        None => {
            let _ = writeln!(out, "battery: no report received");
        }
    }
    match rate {
        Some(r) => {
            let _ = writeln!(out, "report rate: {r} Hz");
        }
        None => {
            let _ = writeln!(out, "report rate: unknown code");
        }
    }
    for i in 0..STAGES {
        let c = dpi.colors[i];
        let _ = writeln!(out, "DPI stage {}: {} (colour {:02X}{:02X}{:02X})", i + 1, dpi.stages[i], c[0], c[1], c[2]);
    }
    Ok(out)
}

pub fn set_dpi(io: &mut dyn MouseIo, stage: usize, dpi: u32) -> Result<bool> {
    let cur = read_block(io, DPI_ID, DPI_LEN)?;
    let new = with_stage_dpi(&cur, stage.wrapping_sub(1), dpi)?;
    write_block(io, &new)
}

pub fn set_rate(io: &mut dyn MouseIo, hz: u32) -> Result<bool> {
    let b = rate_block(hz)?;
    write_block(io, &b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|x| u8::from_str_radix(x, 16).unwrap()).collect()
    }

    // Captured from the original software.
    const DPI_BEFORE: &str = "04 38 01 01 01 3f 20 00 17 2f 3f 6f 9f 8f 00 00 00 00 00 00 00 01 00 00 03 ff 00 00 00 ff 00 00 00 ff ff ff 00 00 ff ff ff 00 ff ff 40 00 ff ff ff 02 0f bc 00 00 00 00";
    const DPI_S1_1300: &str = "04 38 01 01 01 3f 20 00 19 2f 3f 6f 9f 8f 00 00 00 00 00 00 00 01 00 00 03 ff 00 00 00 ff 00 00 00 ff ff ff 00 00 ff ff ff 00 ff ff 40 00 ff ff ff 02 0f be 00 00 00 00";
    const DPI_S3_3300: &str = "04 38 01 01 01 3f 20 00 19 2f 41 6f 9f 8f 00 00 00 00 00 00 00 01 00 00 03 ff 00 00 00 ff 00 00 00 ff ff ff 00 00 ff ff ff 00 ff ff 40 00 ff ff ff 02 0f c0 00 00 00 00";

    struct Mock {
        feature: Vec<(u8, Vec<u8>)>,
        sent: Vec<Vec<u8>>,
        input: Vec<Vec<u8>>,
    }
    impl MouseIo for Mock {
        fn set_feature(&mut self, d: &[u8]) -> Result<()> {
            self.sent.push(d.to_vec());
            Ok(())
        }
        fn get_feature(&mut self, id: u8, _len: usize) -> Result<Vec<u8>> {
            if id == 0xA0 {
                return Ok(hex("a0 01 00 00 00 00 00 00"));
            }
            Ok(self.feature.iter().find(|(i, _)| *i == id).unwrap().1.clone())
        }
        fn read_input(&mut self, _t: i32) -> Result<Option<Vec<u8>>> {
            Ok(if self.input.is_empty() { None } else { Some(self.input.remove(0)) })
        }
        fn pause(&mut self, _ms: u64) {}
    }

    #[test]
    fn dpi_parse_and_checksum_match_the_capture() {
        let d = parse_dpi(&hex(DPI_BEFORE)).unwrap();
        assert_eq!(d.stages, [1200, 2400, 3200, 5600, 8000, 7200]);
        assert_eq!(d.colors[0], [0xFF, 0, 0]);
        assert_eq!(d.colors[1], [0, 0xFF, 0]);
        assert_eq!(d.colors[5], [0xFF, 0, 0xFF]);
        // our encoder reproduces the exact packets the original software sent
        let b = with_stage_dpi(&hex(DPI_BEFORE), 0, 1300).unwrap();
        assert_eq!(b, hex(DPI_S1_1300));
        let b = with_stage_dpi(&b, 2, 3300).unwrap();
        assert_eq!(b, hex(DPI_S3_3300));
    }

    #[test]
    fn dpi_rejects_bad_values_and_corrupt_blocks() {
        let b = hex(DPI_BEFORE);
        assert!(with_stage_dpi(&b, 6, 1000).is_err());
        assert!(with_stage_dpi(&b, 0, 1234).is_err());
        assert!(with_stage_dpi(&b, 0, 20000).is_err());
        let mut bad = b.clone();
        bad[9] ^= 1;
        assert!(parse_dpi(&bad).is_err());
    }

    #[test]
    fn rate_blocks_match_the_capture() {
        assert_eq!(rate_block(500).unwrap(), hex("06 09 01 02 fd 00 00 00 00"));
        assert_eq!(rate_block(1000).unwrap(), hex("06 09 01 01 fe 00 00 00 00"));
        assert!(rate_block(250).is_err());
        assert_eq!(parse_rate(&hex("06 09 01 01 fe 00 00 00 00")), Some(1000));
        assert_eq!(parse_rate(&hex("06 09 01 02 fd 00 00 00 00")), Some(500));
        assert_eq!(parse_rate(&hex("06 09 01 02 fe 00 00 00 00")), None);
    }

    #[test]
    fn button_block_checksum_rule_holds() {
        // not implemented yet, but the capture confirms the sum rule used by every block
        let b = hex("08 3b 01 02 00 00 03 00 00 04 00 00 0d 00 00 05 00 00 06 00 00 3c 00 00 01 00 00 01 00 00 01 00 00 01 00 00 01 00 00 01 00 00 01 00 00 01 00 00 01 00 00 0a 00 00 09 00 00 00 79");
        assert_eq!(checksum(&b[..b.len() - 2]), u16::from_be_bytes([b[b.len() - 2], b[b.len() - 1]]));
    }

    #[test]
    fn battery_report() {
        assert_eq!(parse_battery(&hex("03 b1 40 01 64")), Some(Battery { percent: 100, flag: 1 }));
        assert_eq!(parse_battery(&hex("03 b1 50 00 04")), None);
    }

    #[test]
    fn read_modify_write_flow() {
        let mut m = Mock { feature: vec![(0x04, hex(DPI_BEFORE))], sent: vec![], input: vec![hex("03 b1 40 01 64"), hex("03 b1 50 00 04")] };
        let acked = set_dpi(&mut m, 1, 1300).unwrap();
        assert!(acked);
        assert_eq!(m.sent[0], hex("a0 04 38 00 01 00 00 00"));
        assert_eq!(m.sent[1], hex(DPI_S1_1300));
    }
}
