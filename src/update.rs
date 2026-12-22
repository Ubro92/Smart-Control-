//! Self-update from the project's GitHub releases. No HTTP library is linked: Windows 10+
//! ships `curl.exe`, `tar.exe` (which reads zip files) and `certutil.exe`, and those are used
//! instead. Only `tabula.exe` is replaced; `settings.json` and the logs are never touched.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

const API: &str = "https://api.github.com/repos/Ubro92/Smart-Control-/releases/latest";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub tag: String,
    pub version: (u32, u32, u32),
    pub url: String,
    pub sha256: Option<String>,
    pub notes: String,
}

/// "v0.8.0-build.27" / "0.8.0" -> (0, 8, 0)
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let core = s.trim().trim_start_matches('v').split(|c| c == '-' || c == '+').next()?;
    let mut it = core.split('.').map(|p| p.parse::<u32>());
    Some((it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?))
}

pub fn is_newer(candidate: (u32, u32, u32), current: &str) -> bool {
    parse_version(current).is_some_and(|c| candidate > c)
}

pub fn parse_release(json: &str) -> Result<Release> {
    let v: Value = serde_json::from_str(json).context("unexpected answer from GitHub")?;
    if let Some(m) = v.get("message").and_then(|m| m.as_str()) {
        bail!("GitHub: {m}");
    }
    let tag = v["tag_name"].as_str().ok_or_else(|| anyhow!("no release found"))?.to_string();
    let version = parse_version(&tag).ok_or_else(|| anyhow!("cannot read the version from tag '{tag}'"))?;
    let asset = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str().is_some_and(|n| n.ends_with(".zip"))))
        .ok_or_else(|| anyhow!("the release has no zip file"))?;
    Ok(Release {
        tag,
        version,
        url: asset["browser_download_url"].as_str().ok_or_else(|| anyhow!("asset without a download link"))?.to_string(),
        sha256: asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(|s| s.to_lowercase()),
        notes: v["body"].as_str().unwrap_or("").trim().to_string(),
    })
}

fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn run(cmd: &mut Command, what: &str) -> Result<Vec<u8>> {
    let out = quiet(cmd).output().with_context(|| format!("cannot run {what}"))?;
    if !out.status.success() {
        bail!("{what} failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

/// Ask GitHub for the newest release.
pub fn latest() -> Result<Release> {
    let out = run(
        Command::new("curl").args(["-sSL", "--max-time", "20", "-H", "User-Agent: Tabula", "-H", "Accept: application/vnd.github+json", API]),
        "curl",
    )?;
    parse_release(&String::from_utf8_lossy(&out))
}

/// Hash of a file as lowercase hex (certutil on Windows, sha256sum elsewhere).
fn sha256_of(path: &Path) -> Result<String> {
    #[cfg(windows)]
    let out = run(Command::new("certutil").arg("-hashfile").arg(path).arg("SHA256"), "certutil")?;
    #[cfg(not(windows))]
    let out = run(Command::new("sha256sum").arg(path), "sha256sum")?;
    let text = String::from_utf8_lossy(&out);
    text.lines()
        .map(|l| l.split_whitespace().next().unwrap_or("").replace(' ', "").to_lowercase())
        .find(|l| l.len() == 64 && l.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| anyhow!("cannot read the file hash"))
}

fn find_exe(dir: &Path) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_exe(&p) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("tabula.exe")) {
            return Some(p);
        }
    }
    None
}

/// Name the running exe is moved to while it is replaced; deleted at the next start.
pub fn old_exe(exe: &Path) -> PathBuf {
    exe.with_file_name("tabula.old.exe")
}

/// Remove the leftover of a previous update (call at startup, errors ignored).
pub fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old_exe(&exe));
        let _ = std::fs::remove_dir_all(exe.with_file_name("update-tmp"));
    }
}

/// Download, verify and install `rel` over the running executable. The new version starts
/// the next time Tabula is launched.
pub fn install(rel: &Release) -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe.with_file_name("update-tmp");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let result = (|| -> Result<()> {
        let zip = dir.join("update.zip");
        run(Command::new("curl").args(["-sSL", "--fail", "--max-time", "300", "-o"]).arg(&zip).arg(&rel.url), "curl")?;
        match &rel.sha256 {
            Some(want) => {
                let got = sha256_of(&zip)?;
                if &got != want {
                    bail!("the downloaded file is corrupt (hash mismatch), nothing was changed");
                }
            }
            None => bail!("the release has no checksum, refusing to install"),
        }
        let out = dir.join("x");
        std::fs::create_dir_all(&out)?;
        run(Command::new("tar").arg("-xf").arg(&zip).arg("-C").arg(&out), "tar")?;
        let new_exe = find_exe(&out).ok_or_else(|| anyhow!("tabula.exe not found in the download"))?;
        let old = old_exe(&exe);
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&exe, &old).context("cannot move the running program aside")?;
        if let Err(e) = std::fs::copy(&new_exe, &exe) {
            let _ = std::fs::rename(&old, &exe);
            return Err(e).context("cannot write the new program, the old one was restored");
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result.map(|_| exe)
}

/// Start the freshly installed program and let the caller exit. `exe` is the path returned by
/// `install` (the running process may already see itself under the `.old` name). The background
/// process is asked to quit cleanly; the new one waits for it before starting.
pub fn restart(exe: &Path) -> Result<()> {
    crate::status::request_stop();
    let mut cmd = Command::new(exe);
    cmd.arg("--after-update").current_dir(exe.parent().unwrap_or(Path::new(".")));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0008 | 0x0000_0200); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    }
    cmd.spawn().context("cannot start the new version")?;
    Ok(())
}

/// A release made while the program was still called CamLite is installed by that old updater
/// as `camlite.exe`. When running under that name, copy ourselves to `tabula.exe`, start it and
/// tell the caller to exit.
pub fn migrate_from_camlite() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    if !exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case("camlite.exe")) {
        return false;
    }
    let new = exe.with_file_name("tabula.exe");
    if std::fs::copy(&exe, &new).is_err() {
        return false; // keep running under the old name rather than not at all
    }
    let mut cmd = Command::new(&new);
    cmd.arg("--migrated").arg(&exe).current_dir(exe.parent().unwrap_or(Path::new(".")));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    cmd.spawn().is_ok()
}

/// Second half of the migration, run by `tabula.exe`: remove the old files once the old
/// process has quit, and move the autostart task to the new name.
pub fn finish_migration(old: &Path) {
    let old_old = old.with_file_name("camlite.old.exe");
    for _ in 0..60 {
        let a = !old.exists() || std::fs::remove_file(old).is_ok();
        let b = !old_old.exists() || std::fs::remove_file(&old_old).is_ok();
        if a && b {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    crate::autostart::migrate_old_task();
}

/// First thing the new version does after an update: wait until the previous one has quit
/// (its renamed file can then be deleted) and clear the stop request.
pub fn finish_update() {
    if let Ok(exe) = std::env::current_exe() {
        let old = old_exe(&exe);
        for _ in 0..60 {
            if !old.exists() || std::fs::remove_file(&old).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
    let _ = crate::status::take_stop_request();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v0.8.0-build.27"), Some((0, 8, 0)));
        assert_eq!(parse_version("0.10.2"), Some((0, 10, 2)));
        assert_eq!(parse_version("junk"), None);
        assert!(is_newer((0, 9, 0), "0.8.0"));
        assert!(is_newer((0, 10, 0), "0.9.5"));
        assert!(!is_newer((0, 8, 0), "0.8.0"));
        assert!(!is_newer((0, 7, 9), "0.8.0"));
    }

    #[test]
    fn release_json() {
        let j = r#"{"tag_name":"v0.9.0-build.30","body":"notes","assets":[{"name":"Tabula-0.9.0.zip","browser_download_url":"https://x/y.zip","digest":"sha256:ABCD"}]}"#;
        let r = parse_release(j).unwrap();
        assert_eq!(r.version, (0, 9, 0));
        assert_eq!(r.url, "https://x/y.zip");
        assert_eq!(r.sha256.as_deref(), Some("abcd"));
        assert!(parse_release(r#"{"message":"Not Found"}"#).is_err());
        assert!(parse_release(r#"{"tag_name":"v1.0.0","assets":[]}"#).is_err());
    }

    #[test]
    fn stop_request_is_consumed_once() {
        let _ = crate::status::take_stop_request();
        assert!(!crate::status::take_stop_request());
        crate::status::request_stop();
        assert!(crate::status::take_stop_request());
        assert!(!crate::status::take_stop_request());
    }

    #[test]
    fn install_swaps_the_exe_name_logic() {
        let p = Path::new("C:/x/tabula.exe");
        assert_eq!(old_exe(p), Path::new("C:/x/tabula.old.exe"));
    }
}
