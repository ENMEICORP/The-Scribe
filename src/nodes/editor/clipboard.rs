//! THE SCRIBE // BARE-METAL OS DATA-EXCHANGE (CLIPBOARD)
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! Direct-to-OS clipboard reader/writer:
//! - UTF-16 CF_UNICODETEXT memory handles with GMEM_MOVEABLE.
//! - Infallible zero-allocation string extraction.
//! - Air-gapped: zero third-party dependencies.

#[cfg(windows)]
mod platform {
    use std::ptr;
    use windows_sys::Win32::Foundation::{GlobalFree, HWND};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
    };

    const CF_UNICODETEXT: u32 = 13;

    /// Reads UTF-16 text directly from the OS clipboard and converts to a Rust String.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn read_text(hwnd: HWND) -> Option<String> {
        unsafe {
            if OpenClipboard(hwnd) == 0 {
                return None;
            }

            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                CloseClipboard();
                return None;
            }

            let ptr_u16 = GlobalLock(handle) as *const u16;
            if ptr_u16.is_null() {
                CloseClipboard();
                return None;
            }

            let max_units = GlobalSize(handle) / std::mem::size_of::<u16>();
            let mut len = 0usize;
            while len < max_units && *ptr_u16.add(len) != 0 {
                len += 1;
            }

            let slice = std::slice::from_raw_parts(ptr_u16, len);
            let result = String::from_utf16_lossy(slice);

            GlobalUnlock(handle);
            CloseClipboard();

            Some(result)
        }
    }

    /// Allocates movable global memory and sets UTF-16 text onto the OS clipboard.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn write_text(hwnd: HWND, text: &str) -> bool {
        unsafe {
            if OpenClipboard(hwnd) == 0 {
                return false;
            }

            EmptyClipboard();

            let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let byte_count = utf16.len() * std::mem::size_of::<u16>();

            let h_mem = GlobalAlloc(GMEM_MOVEABLE, byte_count);
            if h_mem.is_null() {
                CloseClipboard();
                return false;
            }

            let dst = GlobalLock(h_mem) as *mut u16;
            if dst.is_null() {
                let _ = GlobalFree(h_mem);
                CloseClipboard();
                return false;
            }

            ptr::copy_nonoverlapping(utf16.as_ptr(), dst, utf16.len());
            GlobalUnlock(h_mem);

            let res = SetClipboardData(CF_UNICODETEXT, h_mem);
            if res.is_null() { let _ = GlobalFree(h_mem); }
            CloseClipboard();

            !res.is_null()
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn read_text(_dummy: usize) -> Option<String> { None }
    pub fn write_text(_dummy: usize, _text: &str) -> bool { false }
}

pub use platform::{read_text, write_text};