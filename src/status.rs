//! Tiny file-based channel between the background process (fan loop + tray) and the
//! settings window, which are separate processes so the resident one stays small.
//!
//! * the window "touches" a flag file while it is open (heartbeat);
//! * while the flag is fresh the background process publishes live readings in a JSON file.
//!
//! Both files live in the temp folder, so nothing is written next to the exe.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FanLive {
    #[serde(default)]
    pub kind: crate::config::FanKind,
    pub channel: u8,
    pub name: String,
    pub temp: Option<f32>,
    pub target: f32,
    pub duty: u8,
    pub failsafe: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct StatusFile {
    pub connected: bool,
    /// (LED channel, accessory name) in daisy-chain order, as reported by the controller.
    #[serde(default)]
    pub accessories: Vec<(u8, String)>,
    pub sensors: BTreeMap<String, f32>,
    pub fans: Vec<FanLive>,
}

const FLAG_FRESH: Duration = Duration::from_secs(8);

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(name)
}

pub fn status_path() -> PathBuf {
    tmp("tabula-status.json")
}

pub fn gui_flag_path() -> PathBuf {
    tmp("tabula-gui.flag")
}

fn stop_flag_path() -> PathBuf {
    tmp("tabula-stop.flag")
}

/// Ask the running background process to quit cleanly (used by the updater).
pub fn request_stop() {
    let _ = std::fs::write(stop_flag_path(), b"1");
}

/// True (once) when a recent stop request is pending; the request is consumed.
pub fn take_stop_request() -> bool {
    let p = stop_flag_path();
    let fresh = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d < Duration::from_secs(60));
    if p.exists() {
        let _ = std::fs::remove_file(&p);
    }
    fresh
}

fn resync_flag_path() -> PathBuf {
    tmp("tabula-resync.flag")
}

/// Ask the running background process to send all lights (and fan settings) to the devices again.
pub fn request_resync() {
    let _ = std::fs::write(resync_flag_path(), b"1");
}

/// True (once) when a recent resync request is pending; the request is consumed.
pub fn take_resync_request() -> bool {
    let p = resync_flag_path();
    let fresh = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d < Duration::from_secs(60));
    if p.exists() {
        let _ = std::fs::remove_file(&p);
    }
    fresh
}

/// Called periodically by the settings window.
pub fn touch_gui_flag() {
    let _ = std::fs::write(gui_flag_path(), b"1");
}

pub fn clear_gui_flag() {
    let _ = std::fs::remove_file(gui_flag_path());
}

/// True while a settings window is open (its heartbeat is recent).
pub fn gui_open() -> bool {
    std::fs::metadata(gui_flag_path())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < FLAG_FRESH)
}

pub fn write_status(s: &StatusFile) {
    if let Ok(text) = serde_json::to_string(s) {
        let tmp_path = tmp("tabula-status.json.tmp");
        if std::fs::write(&tmp_path, text).is_ok() {
            let _ = std::fs::rename(&tmp_path, status_path());
        }
    }
}

/// Latest published status, if it is recent enough to be trusted.
pub fn read_status() -> Option<StatusFile> {
    let p = status_path();
    let age = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok())?;
    if age > Duration::from_secs(10) {
        return None;
    }
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_roundtrip() {
        let mut s = StatusFile { connected: true, ..Default::default() };
        s.sensors.insert("cpu.tctl".into(), 47.5);
        s.fans.push(FanLive { kind: Default::default(), channel: 1, name: "Front".into(), temp: Some(47.5), target: 10.0, duty: 10, failsafe: false });
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<StatusFile>(&text).unwrap(), s);
    }
}
