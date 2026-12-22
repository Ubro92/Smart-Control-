//! Optional "start at logon" through the Task Scheduler (elevated, so the CPU sensor works
//! without a UAC prompt at every boot). Nothing is installed: the task just points at the exe.

use anyhow::{bail, Context, Result};
use std::process::Command;

const TASK: &str = "Tabula";

fn run(cmd: &mut Command) -> Result<(bool, String)> {
    let out = cmd.output().context("cannot run schtasks (Windows only)")?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Ok((out.status.success(), text.trim().to_string()))
}

/// Moving from the CamLite name: drop its scheduled task and recreate it as Tabula.
pub fn migrate_old_task() {
    let had = run(Command::new("schtasks").args(["/Query", "/TN", "CamLite"])).is_ok_and(|(ok, _)| ok);
    if had {
        let _ = run(Command::new("schtasks").args(["/Delete", "/TN", "CamLite", "/F"]));
        let _ = set_enabled(true);
    }
}

pub fn is_enabled() -> bool {
    run(Command::new("schtasks").args(["/Query", "/TN", TASK])).is_ok_and(|(ok, _)| ok)
}

pub fn set_enabled(on: bool) -> Result<String> {
    let (ok, text) = if on {
        let exe = std::env::current_exe()?;
        run(Command::new("schtasks")
            .args(["/Create", "/TN", TASK, "/SC", "ONLOGON", "/RL", "HIGHEST", "/F", "/TR"])
            .arg(format!("\"{}\" run", exe.display())))?
    } else {
        run(Command::new("schtasks").args(["/Delete", "/TN", TASK, "/F"]))?
    };
    if !ok {
        bail!("schtasks failed (Tabula must run as Administrator): {text}");
    }
    Ok(text)
}
