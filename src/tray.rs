//! System tray icon (Windows). The only thing resident besides the fan loop: a hidden
//! message window owned by the icon, a menu, and a tooltip with the live numbers.

use crate::{info, warn};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct Msg {
    hwnd: isize,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: Point,
}

#[link(name = "user32")]
extern "system" {
    fn PeekMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32, remove: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
}

const PM_REMOVE: u32 = 1;

fn pump_messages() {
    let mut msg = Msg { hwnd: 0, message: 0, wparam: 0, lparam: 0, time: 0, pt: Point { x: 0, y: 0 } };
    unsafe {
        while PeekMessageW(&mut msg, 0, 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Run the tray on the calling thread until `stop` is set (menu "Esci" sets it too).
/// `open_settings` launches the settings window.
pub fn run(stop: Arc<AtomicBool>, tooltip: Arc<Mutex<String>>, open_settings: impl Fn()) {
    let menu = Menu::new();
    let item_settings = MenuItem::new("Impostazioni…", true, None);
    let item_resync = MenuItem::new("Risincronizza luci", true, None);
    let item_quit = MenuItem::new("Esci", true, None);
    let built = menu
        .append_items(&[&item_settings, &item_resync, &PredefinedMenuItem::separator(), &item_quit])
        .map_err(|e| e.to_string())
        .and_then(|_| {
            let icon = Icon::from_resource(1, None).map_err(|e| e.to_string())?;
            TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .with_tooltip("Tabula")
                .with_icon(icon)
                .build()
                .map_err(|e| e.to_string())
        });
    let tray = match built {
        Ok(t) => Some(t),
        Err(e) => {
            warn!("cannot create the tray icon ({e}): Tabula keeps running without it");
            None
        }
    };
    if tray.is_some() {
        info!("tray icon ready (double-click: settings, right-click: menu)");
    }

    let mut shown = String::new();
    while !stop.load(Ordering::SeqCst) {
        pump_messages();
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id == *item_settings.id() {
                open_settings();
            } else if ev.id == *item_resync.id() {
                crate::status::request_resync();
            } else if ev.id == *item_quit.id() {
                stop.store(true, Ordering::SeqCst);
            }
        }
        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if matches!(ev, TrayIconEvent::DoubleClick { .. }) {
                open_settings();
            }
        }
        if let Some(t) = &tray {
            let text = tooltip.lock().map(|g| g.clone()).unwrap_or_default();
            if text != shown {
                let _ = t.set_tooltip(Some(&text));
                shown = text;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
