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
}
