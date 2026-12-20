//! Named Windows mutex, used to serialise PCI/SMN access with other monitoring
//! tools (HWiNFO, LibreHardwareMonitor, ...). No-op on other platforms.

#[cfg(windows)]
mod imp {
    use std::os::raw::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attrs: *mut c_void, initial_owner: i32, name: *const u16) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, millis: u32) -> u32;
        fn ReleaseMutex(handle: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GetLastError() -> u32;
    }

    pub struct NamedMutex(*mut c_void);

    pub struct Guard<'a>(&'a NamedMutex);

    impl NamedMutex {
        pub fn open(name: &str) -> Option<Self> {
            let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            let h = unsafe { CreateMutexW(std::ptr::null_mut(), 0, wide.as_ptr()) };
            if h.is_null() {
                None
            } else {
                Some(NamedMutex(h))
            }
        }

        /// Create the mutex only if nobody else holds it: used as a single-instance guard.
        /// Returns None when another process already created it (even a more privileged one).
        pub fn open_unique(name: &str) -> Option<Self> {
            const ERROR_ALREADY_EXISTS: u32 = 183;
            const ERROR_ACCESS_DENIED: u32 = 5;
            let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            let h = unsafe { CreateMutexW(std::ptr::null_mut(), 0, wide.as_ptr()) };
            let err = unsafe { GetLastError() };
            if h.is_null() {
                let _ = ERROR_ACCESS_DENIED; // a higher-privilege instance owns it
                return None;
            }
            if err == ERROR_ALREADY_EXISTS {
                unsafe { CloseHandle(h) };
                return None;
            }
            Some(NamedMutex(h))
        }

        pub fn lock(&self, timeout_ms: u32) -> Option<Guard<'_>> {
            const WAIT_OBJECT_0: u32 = 0;
            const WAIT_ABANDONED: u32 = 0x80;
            let r = unsafe { WaitForSingleObject(self.0, timeout_ms) };
            if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
                Some(Guard(self))
            } else {
                None
            }
        }
    }

    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            unsafe {
                ReleaseMutex((self.0).0);
            }
        }
    }

    impl Drop for NamedMutex {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub struct NamedMutex;
    pub struct Guard<'a>(std::marker::PhantomData<&'a ()>);
    impl NamedMutex {
        pub fn open(_name: &str) -> Option<Self> {
            Some(NamedMutex)
        }
        pub fn open_unique(_name: &str) -> Option<Self> {
            Some(NamedMutex)
        }
        pub fn lock(&self, _timeout_ms: u32) -> Option<Guard<'_>> {
            Some(Guard(std::marker::PhantomData))
        }
    }
}

pub use imp::{Guard, NamedMutex};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_and_lock() {
        let m = NamedMutex::open("Global\\CamLiteTestMutex").unwrap();
        let g = m.lock(100);
        assert!(g.is_some());
    }
}
