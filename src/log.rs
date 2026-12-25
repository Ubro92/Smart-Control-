//! Tiny logger: stderr plus optional file (UTC timestamps, no extra crates).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static FILE: Mutex<Option<File>> = Mutex::new(None);
/// While set, INFO lines are dropped (warnings and errors still go through). Used during the
/// colour fade, which would otherwise write dozens of near-identical lines a second.
static QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_quiet(q: bool) {
    QUIET.store(q, std::sync::atomic::Ordering::Relaxed);
}

pub fn init(path: Option<&Path>) {
    if let Some(p) = path {
        // Start a fresh file when the old one grew too large.
        if std::fs::metadata(p).map(|m| m.len() > 1_000_000).unwrap_or(false) {
            let _ = std::fs::remove_file(p);
        }
        if let Ok(f) = OpenOptions::new().create(true).append(true).open(p) {
            if let Ok(mut g) = FILE.lock() {
                *g = Some(f);
            }
        }
    }
}

pub fn timestamp() -> String {
    let s = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (h, m, sec) = ((s / 3600) % 24, (s / 60) % 60, s % 60);
    format!("{h:02}:{m:02}:{sec:02}Z")
}

pub fn write(level: &str, msg: &str) {
    if level == "INFO" && QUIET.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let line = format!("{} {level:<5} {msg}", timestamp());
    eprintln!("{line}");
    if let Ok(mut g) = FILE.lock() {
        if let Some(f) = g.as_mut() {
            let _ = writeln!(f, "{line}");
        }
    }
}

#[macro_export]
macro_rules! info { ($($a:tt)*) => { $crate::log::write("INFO", &format!($($a)*)) }; }
#[macro_export]
macro_rules! warn { ($($a:tt)*) => { $crate::log::write("WARN", &format!($($a)*)) }; }
