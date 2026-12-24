//! hidapi-backed transport and device discovery (Windows).
//! On other platforms only a stub exists so the rest of the code can be built
//! and unit-tested everywhere.

#[cfg(windows)]
mod imp {
    use crate::device::nzxt_sdv2::{PIDS, VID};
    use crate::device::HidTransport;
    use anyhow::{anyhow, bail, Context, Result};
    use hidapi::{HidApi, HidDevice};

    pub struct HidApiTransport {
        dev: HidDevice,
    }

    impl HidTransport for HidApiTransport {
        fn write(&mut self, data: &[u8]) -> Result<()> {
            let n = self.dev.write(data).map_err(|e| anyhow!("HID write failed: {e}"))?;
            if n == 0 {
                bail!("HID write wrote 0 bytes");
            }
            Ok(())
        }

        fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<usize> {
            self.dev.read_timeout(buf, timeout_ms).map_err(|e| anyhow!("HID read failed: {e}"))
        }
    }

    /// Open the motherboard's ASUS Aura LED controller (the vendor-defined HID interface).
    pub fn open_aura() -> Result<HidApiTransport> {
        use crate::device::aura_usb::{PIDS, VID};
        let api = HidApi::new().context("cannot initialise the HID subsystem")?;
        let mut cands: Vec<_> = api.device_list().filter(|i| i.vendor_id() == VID && PIDS.contains(&i.product_id())).collect();
        if cands.is_empty() {
            bail!("no ASUS Aura LED controller found (USB {VID:04x}:19af)");
        }
        // Prefer the interface with the vendor usage page 0xFF72 used by Armoury Crate.
        cands.sort_by_key(|i| i.usage_page() != 0xFF72);
        let info = cands[0];
        let dev = info.open_device(&api).context("found the ASUS Aura LED controller but cannot open it (is Armoury Crate / LightingService running?)")?;
        Ok(HidApiTransport { dev })
    }

    /// Read-only survey of every HID interface (ids, usages, and for the Attack Shark mouse
    /// dongle the HID report descriptor). Written to `hidscan.txt` by `tabula hidscan`.
    pub fn scan() -> String {
        use std::fmt::Write;
        let api = match HidApi::new() {
            Ok(a) => a,
            Err(e) => return format!("cannot initialise the HID subsystem: {e}"),
        };
        let mut out = String::new();
        let mut list: Vec<_> = api.device_list().collect();
        list.sort_by_key(|i| (i.vendor_id(), i.product_id(), i.interface_number(), i.usage_page(), i.usage()));
        let _ = writeln!(out, "HID interfaces: {}", list.len());
        for i in &list {
            let _ = writeln!(
                out,
                "{:04x}:{:04x} if={:<2} usage={:04x}/{:04x} {} | {}",
                i.vendor_id(),
                i.product_id(),
                i.interface_number(),
                i.usage_page(),
                i.usage(),
                i.manufacturer_string().unwrap_or("?"),
                i.product_string().unwrap_or("?")
            );
        }
        for i in &list {
            let mfr = i.manufacturer_string().unwrap_or("");
            let wanted = i.vendor_id() == 0x1D57 || (i.vendor_id() == 0x045E && !mfr.contains("Microsoft"));
            if !wanted {
                continue;
            }
            let _ = writeln!(out, "\n== {:04x}:{:04x} interface {} usage {:04x}/{:04x}", i.vendor_id(), i.product_id(), i.interface_number(), i.usage_page(), i.usage());
            match i.open_device(&api) {
                Ok(dev) => {
                    let mut buf = [0u8; 4096];
                    match dev.get_report_descriptor(&mut buf) {
                        Ok(n) => {
                            let hex: Vec<String> = buf[..n].iter().map(|b| format!("{b:02x}")).collect();
                            let _ = writeln!(out, "report descriptor ({n} bytes):\n{}", hex.join(" "));
                        }
                        Err(e) => {
                            let _ = writeln!(out, "report descriptor: {e}");
                        }
                    }
                }
                Err(e) => {
                    let _ = writeln!(out, "cannot open: {e}");
                }
            }
        }
        out
    }

    /// Open the first NZXT Smart Device V2 found. Returns the transport and its PID.
    pub fn open_smart_device() -> Result<(HidApiTransport, u16)> {
        let api = HidApi::new().context("cannot initialise the HID subsystem")?;
        for info in api.device_list() {
            if info.vendor_id() == VID && PIDS.contains(&info.product_id()) {
                let pid = info.product_id();
                let dev = info.open_device(&api).with_context(|| {
                    format!("found NZXT device {VID:04x}:{pid:04x} but cannot open it (is NZXT CAM still running? close it and disable its autostart)")
                })?;
                return Ok((HidApiTransport { dev }, pid));
            }
        }
        let pids: Vec<String> = PIDS.iter().map(|p| format!("{p:04x}")).collect();
        bail!("no NZXT Smart Device V2 found (looked for {VID:04x}:{})", pids.join("/"))
    }
}

#[cfg(not(windows))]
mod imp {
    use crate::device::HidTransport;
    use anyhow::{bail, Result};

    pub struct HidApiTransport;

    impl HidTransport for HidApiTransport {
        fn write(&mut self, _data: &[u8]) -> Result<()> {
            bail!("HID access is only implemented for Windows")
        }
        fn read(&mut self, _buf: &mut [u8], _timeout_ms: i32) -> Result<usize> {
            bail!("HID access is only implemented for Windows")
        }
    }

    pub fn open_aura() -> Result<HidApiTransport> {
        bail!("HID access is only implemented for Windows")
    }

    pub fn scan() -> String {
        "HID access is only implemented for Windows".into()
    }

    pub fn open_smart_device() -> Result<(HidApiTransport, u16)> {
        bail!("HID access is only implemented for Windows (build with the Windows target)")
    }
}

pub use imp::{open_aura, open_smart_device, scan, HidApiTransport};
