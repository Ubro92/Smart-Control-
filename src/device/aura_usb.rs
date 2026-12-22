//! ASUS Aura USB LED controller of the motherboard (USB HID 0B05:19AF, report id 0xEC,
//! 65-byte reports - confirmed in Armoury Crate's `Aac3572MbHal`). The command set follows
//! the open-source OpenRGB implementation of the same controller.
//!
//! Only "direct" (software) colours are used: each LED gets its own RGB value.

use super::HidTransport;
use anyhow::{bail, Result};

pub const VID: u16 = 0x0B05;
pub const PIDS: [u16; 3] = [0x19AF, 0x1939, 0x18A3];
pub const REPORT_ID: u8 = 0xEC;
/// Direct-mode channel of the on-board / 12 V RGB LEDs; ARGB headers are channels 0, 1, ...
pub const MAINBOARD_CHANNEL: u8 = 0x04;
const MODE_DIRECT: u8 = 0xFF;
const LEDS_PER_PACKET: usize = 20;

fn report(cmd: u8) -> [u8; 65] {
    let mut b = [0u8; 65];
    b[0] = REPORT_ID;
    b[1] = cmd;
    b
}

/// Switch a channel to direct mode.
pub fn mode_packet(channel: u8) -> [u8; 65] {
    let mut b = report(0x35);
    b[2] = channel;
    b[5] = MODE_DIRECT;
    b
}

/// Commit pending changes.
pub fn commit_packet() -> [u8; 65] {
    let mut b = report(0x3F);
    b[2] = 0x55;
    b
}

/// Direct colour packets for `colors` (R, G, B each) starting at LED 0; the last one applies.
pub fn direct_packets(channel: u8, colors: &[(u8, u8, u8)]) -> Vec<[u8; 65]> {
    let mut out = Vec::new();
    let chunks: Vec<&[(u8, u8, u8)]> = colors.chunks(LEDS_PER_PACKET).collect();
    for (n, chunk) in chunks.iter().enumerate() {
        let mut b = report(0x40);
        let last = n + 1 == chunks.len();
        b[2] = channel | if last { 0x80 } else { 0 };
        b[3] = (n * LEDS_PER_PACKET) as u8;
        b[4] = chunk.len() as u8;
        for (i, (r, g, bl)) in chunk.iter().enumerate() {
            b[5 + i * 3] = *r;
            b[6 + i * 3] = *g;
            b[7 + i * 3] = *bl;
        }
        out.push(b);
    }
    out
}

pub struct AuraUsb<T: HidTransport> {
    t: T,
}

impl<T: HidTransport> AuraUsb<T> {
    pub fn new(t: T) -> Self {
        AuraUsb { t }
    }

    fn request(&mut self, cmd: u8) -> Result<Vec<u8>> {
        let b = report(cmd);
        self.t.write(&b)?;
        let mut buf = [0u8; 65];
        for _ in 0..8 {
            let n = self.t.read(&mut buf, 200)?;
            if n >= 2 && buf[0] == REPORT_ID && buf[1] == (cmd & 0x7F) {
                return Ok(buf[..n].to_vec());
            }
            if n == 0 {
                break;
            }
        }
        bail!("no answer to Aura command 0x{cmd:02X}")
    }

    /// Firmware name and the raw configuration table (for the log; the layout is only
    /// partially known).
    pub fn identify(&mut self) -> Result<(String, Vec<u8>)> {
        let fw = self.request(0x82)?;
        let name: String = fw.iter().skip(2).take_while(|b| **b != 0).map(|b| *b as char).filter(|c| c.is_ascii_graphic() || *c == ' ').collect();
        let cfg = self.request(0xB0).unwrap_or_default();
        Ok((name, cfg))
    }

    /// Put a channel in direct mode (once, before streaming frames).
    pub fn enter_direct(&mut self, channel: u8) -> Result<()> {
        self.t.write(&mode_packet(channel))
    }

    /// Send one frame of colours to a channel already in direct mode.
    pub fn send_frame(&mut self, channel: u8, colors: &[(u8, u8, u8)]) -> Result<()> {
        for p in direct_packets(channel, colors) {
            self.t.write(&p)?;
        }
        self.t.write(&commit_packet())
    }

    pub fn set_direct(&mut self, channel: u8, colors: &[(u8, u8, u8)]) -> Result<()> {
        self.t.write(&mode_packet(channel))?;
        for p in direct_packets(channel, colors) {
            self.t.write(&p)?;
        }
        self.t.write(&commit_packet())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packet_layout() {
        let colors: Vec<_> = (0..25).map(|i| (i as u8, 1, 2)).collect();
        let p = direct_packets(0, &colors);
        assert_eq!(p.len(), 2);
        assert_eq!(&p[0][..5], &[0xEC, 0x40, 0x00, 0, 20]);
        assert_eq!(&p[0][5..8], &[0, 1, 2]);
        assert_eq!(&p[1][..5], &[0xEC, 0x40, 0x80, 20, 5]);
        assert_eq!(&p[1][5..8], &[20, 1, 2]);
    }

    #[test]
    fn mode_and_commit() {
        assert_eq!(&mode_packet(4)[..6], &[0xEC, 0x35, 4, 0, 0, 0xFF]);
        assert_eq!(&commit_packet()[..3], &[0xEC, 0x3F, 0x55]);
    }
}
