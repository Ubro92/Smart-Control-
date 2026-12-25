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

    /// Attack Shark X1: input collection (usage page 0x0A) + feature collection (0x0B) of interface 2.
    pub struct MouseHid {
        input: HidDevice,
        feature: HidDevice,
    }

    impl crate::device::attack_shark::MouseIo for MouseHid {
        fn set_feature(&mut self, data: &[u8]) -> Result<()> {
            self.feature.send_feature_report(data).map_err(|e| anyhow!("feature write failed: {e}"))
        }
        fn get_feature(&mut self, id: u8, len: usize) -> Result<Vec<u8>> {
            let mut buf = vec![0u8; len.max(2)];
            buf[0] = id;
            let n = self.feature.get_feature_report(&mut buf).map_err(|e| anyhow!("feature read failed: {e}"))?;
            buf.truncate(n);
            Ok(buf)
        }
        fn read_input(&mut self, timeout_ms: i32) -> Result<Option<Vec<u8>>> {
            let mut buf = [0u8; 64];
            let n = self.input.read_timeout(&mut buf, timeout_ms).map_err(|e| anyhow!("input read failed: {e}"))?;
            Ok((n > 0).then(|| buf[..n].to_vec()))
        }
    }

    /// Open the Attack Shark X1 (dongle or cable). Returns the handles and the USB PID.
    pub fn open_mouse() -> Result<(MouseHid, u16)> {
        use crate::device::attack_shark::{PIDS, VID};
        let api = HidApi::new().context("cannot initialise the HID subsystem")?;
        for pid in PIDS {
            let find = |page: u16| api.device_list().find(|i| i.vendor_id() == VID && i.product_id() == pid && i.interface_number() == 2 && i.usage_page() == page);
            if let (Some(inp), Some(feat)) = (find(0x0A), find(0x0B)) {
                let input = inp.open_device(&api).context("cannot open the mouse input interface (is the Attack Shark software running?)")?;
                let feature = feat.open_device(&api).context("cannot open the mouse feature interface (is the Attack Shark software running?)")?;
                return Ok((MouseHid { input, feature }, pid));
            }
        }
        bail!("no Attack Shark X1 found (looked for {VID:04x}:fa60 dongle and {VID:04x}:2111 cable)")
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

    pub struct MouseHid;
    impl crate::device::attack_shark::MouseIo for MouseHid {
        fn set_feature(&mut self, _d: &[u8]) -> Result<()> {
            bail!("HID is only supported on Windows")
        }
        fn get_feature(&mut self, _id: u8, _len: usize) -> Result<Vec<u8>> {
            bail!("HID is only supported on Windows")
        }
        fn read_input(&mut self, _t: i32) -> Result<Option<Vec<u8>>> {
            bail!("HID is only supported on Windows")
        }
    }
    pub fn open_mouse() -> Result<(MouseHid, u16)> {
        bail!("HID is only supported on Windows")
    }

    pub fn open_smart_device() -> Result<(HidApiTransport, u16)> {
        bail!("HID access is only implemented for Windows (build with the Windows target)")
    }
}

pub use imp::{open_aura, open_mouse, open_smart_device, scan, HidApiTransport, MouseHid};
