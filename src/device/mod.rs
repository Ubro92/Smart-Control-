//! Hardware devices. Each device talks through a small transport trait so the
//! protocol code can be tested without hardware.

pub mod attack_shark;
pub mod aura_usb;
pub mod hid;
pub mod nzxt_sdv2;

use anyhow::Result;

/// A HID endpoint. `write` takes the full report including the report-id byte.
/// `read` returns the number of bytes read (0 on timeout); the first byte is the
/// report id.
pub trait HidTransport {
    fn write(&mut self, data: &[u8]) -> Result<()>;
    fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<usize>;
}
