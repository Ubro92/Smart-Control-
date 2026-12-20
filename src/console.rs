//! Windows-only helpers for the GUI-subsystem build (no console window by default).

#[cfg(windows)]
mod imp {
    use std::os::windows::io::IntoRawHandle;

    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(pid: u32) -> i32;
        fn SetStdHandle(which: u32, handle: *mut std::ffi::c_void) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }

    /// The release exe has no console of its own. For command-line use (`camlite sensors`, ...)
    /// borrow the console of the terminal it was started from and point stdout/stderr at it.
    pub fn attach_parent_console() {
        const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
        const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
        const STD_ERROR_HANDLE: u32 = -12i32 as u32;
        unsafe {
            if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
                return; // started from Explorer: no console to attach to
            }
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
                let h = f.into_raw_handle();
                SetStdHandle(STD_OUTPUT_HANDLE, h);
                SetStdHandle(STD_ERROR_HANDLE, h);
            }
        }
    }

    pub fn message_box(title: &str, text: &str) {
        let w = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        const MB_ICONERROR: u32 = 0x10;
        unsafe {
            MessageBoxW(0, w(text).as_ptr(), w(title).as_ptr(), MB_ICONERROR);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn attach_parent_console() {}
    pub fn message_box(title: &str, text: &str) {
        eprintln!("{title}: {text}");
    }
}

pub use imp::{attach_parent_console, message_box};
