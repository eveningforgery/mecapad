//! Small Win32 helpers shared by the other modules.

use std::path::PathBuf;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetFinalPathNameByHandleW, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// UTF-16, NUL-terminated.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// UTF-16 buffer (up to the first NUL) -> String.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// REG_MULTI_SZ style buffer -> list (empty strings, typically the terminator, are skipped).
pub fn multi_sz_parse(buf: &[u16]) -> Vec<String> {
    buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

/// List -> REG_MULTI_SZ style buffer: every string NUL-terminated, then one more NUL.
pub fn multi_sz_build(list: &[String]) -> Vec<u16> {
    let mut out = Vec::new();
    for s in list {
        if s.is_empty() {
            continue;
        }
        out.extend(s.encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

pub fn last_error() -> u32 {
    unsafe { GetLastError() }
}

/// Closes the handle when dropped.
pub struct OwnedHandle(pub HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// The path of a file as the kernel names it (`\Device\HarddiskVolume3\Users\...`): the form HidHide keeps its
/// application list in. None when the file cannot be opened.
pub fn nt_path(path: &std::path::Path) -> Option<String> {
    const VOLUME_NAME_NT: u32 = 0x2;
    let w = wide(&path.to_string_lossy());
    unsafe {
        let h = CreateFileW(
            w.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        );
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let h = OwnedHandle(h);
        let mut buf = vec![0u16; 1024];
        let mut n = GetFinalPathNameByHandleW(h.0, buf.as_mut_ptr(), buf.len() as u32, VOLUME_NAME_NT);
        if n as usize >= buf.len() {
            buf = vec![0u16; n as usize + 1];
            n = GetFinalPathNameByHandleW(h.0, buf.as_mut_ptr(), buf.len() as u32, VOLUME_NAME_NT);
        }
        if n == 0 || n as usize >= buf.len() {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

/// Local time as "2026-12-20 21:04:05.123".
pub fn timestamp() -> String {
    unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        )
    }
}

pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("mecapad.exe"))
}

/// `%LOCALAPPDATA%\MecaPad` (log, recovery state). Created on demand.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join("MecaPad");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Writes a file through a temporary one, so a crash never leaves it half written.
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_sz_round_trip() {
        let list = vec!["HID\\VID_045E&PID_02FF&IG_00\\8&1".to_string(), "USB\\VID_045E&PID_02EA\\3032".to_string()];
        let buf = multi_sz_build(&list);
        assert_eq!(buf.last(), Some(&0));
        assert_eq!(buf[buf.len() - 2], 0);
        assert_eq!(multi_sz_parse(&buf), list);
        assert_eq!(multi_sz_build(&[]), vec![0]);
        assert!(multi_sz_parse(&[0]).is_empty() && multi_sz_parse(&[]).is_empty());
        assert_eq!(from_wide(&wide("abc")), "abc");
    }

    #[test]
    fn nt_path_of_this_exe_is_a_device_path() {
        let p = nt_path(&exe_path()).expect("own exe can be opened");
        assert!(p.starts_with("\\Device\\"), "{p}");
        assert!(p.to_lowercase().ends_with(".exe"));
    }
}
