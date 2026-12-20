//! Ask Windows for administrator rights (UAC) when started without them.
//! PawnIO only lets elevated processes talk to the driver.

/// Quote command-line arguments for ShellExecute's parameter string.
pub fn quote_args(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if a.is_empty() || a.contains(' ') || a.contains('\t') || a.contains('"') {
                format!("\"{}\"", a.replace('"', "\\\""))
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
mod imp {
    use std::os::raw::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(h: *mut c_void) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        fn GetTokenInformation(token: *mut c_void, class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(hwnd: *mut c_void, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
    }

    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_CLASS: u32 = 20;
    const SW_SHOWNORMAL: i32 = 1;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn is_elevated() -> bool {
        unsafe {
            let mut token: *mut c_void = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let mut elevated: u32 = 0;
            let mut ret: u32 = 0;
            let ok = GetTokenInformation(token, TOKEN_ELEVATION_CLASS, &mut elevated as *mut u32 as *mut c_void, 4, &mut ret);
            CloseHandle(token);
            ok != 0 && elevated != 0
        }
    }

    /// Start `exe` again with the "runas" verb (UAC prompt). True if Windows accepted the request.
    pub fn relaunch_elevated(exe: &str, params: &str) -> bool {
        let (op, file, p) = (wide("runas"), wide(exe), wide(params));
        let r = unsafe { ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), file.as_ptr(), p.as_ptr(), std::ptr::null(), SW_SHOWNORMAL) };
        r > 32
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_elevated() -> bool {
        true
    }
    pub fn relaunch_elevated(_exe: &str, _params: &str) -> bool {
        false
    }
}

pub use imp::{is_elevated, relaunch_elevated};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_only_when_needed() {
        let a = vec!["run".to_string(), "--config".to_string(), "C:\\My Folder\\s.json".to_string(), "".to_string()];
        assert_eq!(quote_args(&a), "run --config \"C:\\My Folder\\s.json\" \"\"");
        assert_eq!(quote_args(&[]), "");
    }
}
