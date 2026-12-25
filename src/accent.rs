//! The Windows accent colour. With "Choose an accent colour automatically from my background"
//! turned on in Windows, it follows the wallpaper, so reading it lets the lights follow the
//! wallpaper too. Read through `reg.exe` (no extra library; one short call every few seconds).

/// Value of `name` in the text printed by `reg query`, e.g. `AccentColor    REG_DWORD    0xffd77800`.
pub fn parse_reg_dword(output: &str, name: &str) -> Option<u32> {
    output.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        (it.next()? == name && it.next()? == "REG_DWORD").then(|| u32::from_str_radix(it.next()?.trim_start_matches("0x"), 16).ok()).flatten()
    })
}

/// `AccentColor` is stored as 0xAABBGGRR.
pub fn abgr_to_rgb(v: u32) -> (u8, u8, u8) {
    ((v & 0xff) as u8, ((v >> 8) & 0xff) as u8, ((v >> 16) & 0xff) as u8)
}

/// `ColorizationColor` is stored as 0xAARRGGBB.
pub fn argb_to_rgb(v: u32) -> (u8, u8, u8) {
    (((v >> 16) & 0xff) as u8, ((v >> 8) & 0xff) as u8, (v & 0xff) as u8)
}

/// RGB -> (hue 0..6, saturation, value).
fn to_hsv(rgb: (u8, u8, u8)) -> (f32, f32, f32) {
    let (r, g, b) = (rgb.0 as f32 / 255.0, rgb.1 as f32 / 255.0, rgb.2 as f32 / 255.0);
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    if max == 0.0 || d == 0.0 {
        return (0.0, 0.0, max);
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h, d / max, max)
}

fn from_hsv(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = h.rem_euclid(6.0);
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (to(r), to(g), to(b))
}

/// Push a colour towards a pure, bright one (hue kept) by `amount` percent. Windows often picks
/// washed-out pastels from a wallpaper; on LEDs they look white-ish. Greys are left alone because
/// they have no hue to keep.
pub fn vivid(rgb: (u8, u8, u8), amount: u8) -> (u8, u8, u8) {
    let k = amount.min(100) as f32 / 100.0;
    let (h, s, v) = to_hsv(rgb);
    if k == 0.0 || v == 0.0 || s < 0.08 {
        return rgb;
    }
    from_hsv(h, s + (1.0 - s) * k, v + (1.0 - v) * k)
}

/// Colour `t` (0..=1) of the way from `a` to `b`. Goes round the colour wheel by the short way
/// (red -> green passes through yellow, not through a muddy brown); greys are mixed directly.
pub fn blend(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    let (ha, sa, va) = to_hsv(a);
    let (hb, sb, vb) = to_hsv(b);
    if sa < 0.08 || sb < 0.08 {
        let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
        return (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2));
    }
    let mut dh = hb - ha;
    if dh > 3.0 {
        dh -= 6.0;
    } else if dh < -3.0 {
        dh += 6.0;
    }
    from_hsv(ha + dh * t, sa + (sb - sa) * t, va + (vb - va) * t)
}

/// Read a DWORD straight from `HKCU\Software\Microsoft\Windows\DWM` (no process is started, so
/// it is cheap enough to poll several times a second).
#[cfg(windows)]
fn dwm_dword(name: &str) -> Option<u32> {
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(hkey: isize, sub: *const u16, value: *const u16, flags: u32, ty: *mut u32, data: *mut core::ffi::c_void, len: *mut u32) -> i32;
    }
    const HKCU: isize = 0x8000_0001u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x10;
    let w = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (sub, val) = (w(r"Software\Microsoft\Windows\DWM"), w(name));
    let (mut data, mut len) = (0u32, 4u32);
    let rc = unsafe { RegGetValueW(HKCU, sub.as_ptr(), val.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut data as *mut u32 as *mut _, &mut len) };
    (rc == 0).then_some(data)
}

#[cfg(windows)]
pub fn windows_accent() -> Option<(u8, u8, u8)> {
    dwm_dword("AccentColor").map(abgr_to_rgb).or_else(|| dwm_dword("ColorizationColor").map(argb_to_rgb)).or_else(windows_accent_slow)
}

/// Fallback through `reg.exe`, in case the direct registry read fails.
#[cfg(windows)]
fn windows_accent_slow() -> Option<(u8, u8, u8)> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Microsoft\Windows\DWM"])
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    parse_reg_dword(&text, "AccentColor").map(abgr_to_rgb).or_else(|| parse_reg_dword(&text, "ColorizationColor").map(argb_to_rgb))
}

#[cfg(not(windows))]
pub fn windows_accent() -> Option<(u8, u8, u8)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_reg_output() {
        let t = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\DWM\r\n    ColorizationColor    REG_DWORD    0xc40078d7\r\n    AccentColor    REG_DWORD    0xffd77800\r\n    EnableAeroPeek    REG_DWORD    0x1\r\n";
        assert_eq!(parse_reg_dword(t, "AccentColor"), Some(0xffd77800));
        assert_eq!(abgr_to_rgb(0xffd77800), (0x00, 0x78, 0xd7));
        assert_eq!(argb_to_rgb(0xc40078d7), (0x00, 0x78, 0xd7));
        assert_eq!(parse_reg_dword(t, "Missing"), None);
    }

    #[test]
    fn blend_goes_the_short_way_round() {
        let (red, green) = ((255, 0, 0), (0, 255, 0));
        assert_eq!(blend(red, green, 0.0), red);
        assert_eq!(blend(red, green, 1.0), green);
        assert_eq!(blend(red, green, 0.5), (255, 255, 0), "yellow, not brown");
        // across the 0/360 degree seam: rose to orange goes through red
        assert_eq!(blend((255, 0, 128), (255, 128, 0), 0.5), (255, 0, 0), "passes through red, not through the other side of the wheel");
        assert_eq!(blend((100, 100, 100), (200, 200, 200), 0.5), (150, 150, 150));
    }

    #[test]
    fn vivid_keeps_hue_and_skips_greys() {
        assert_eq!(vivid((200, 150, 150), 100), (255, 0, 0));
        assert_eq!(vivid((200, 150, 150), 0), (200, 150, 150));
        let blue = vivid((150, 180, 220), 100);
        assert_eq!((blue.2, blue.0), (255, 0));
        assert!(blue.1 > 0 && blue.1 < 255, "hue is kept");
        assert_eq!(vivid((128, 128, 128), 100), (128, 128, 128));
        let half = vivid((200, 150, 150), 50);
        assert!(half.0 > 200 && half.1 < 150 && half.1 == half.2);
    }
}
