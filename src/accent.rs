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

/// Push a colour towards a pure, bright one (hue kept) by `amount` percent. Windows often picks
/// washed-out pastels from a wallpaper; on LEDs they look white-ish. Greys are left alone because
/// they have no hue to keep.
pub fn vivid(rgb: (u8, u8, u8), amount: u8) -> (u8, u8, u8) {
    let k = amount.min(100) as f32 / 100.0;
    let (r, g, b) = (rgb.0 as f32 / 255.0, rgb.1 as f32 / 255.0, rgb.2 as f32 / 255.0);
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    if k == 0.0 || max == 0.0 || d / max < 0.08 {
        return rgb;
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    let s = d / max;
    let s = s + (1.0 - s) * k;
    let v = max + (1.0 - max) * k;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r1, g1, b1) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (to(r1), to(g1), to(b1))
}

#[cfg(windows)]
pub fn windows_accent() -> Option<(u8, u8, u8)> {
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
