//! Tiny file logger: `%LOCALAPPDATA%\MecaPad\mecapad.log`, kept under about 1 MB (one previous file is kept as `.old`).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

static LOG: Mutex<Option<File>> = Mutex::new(None);
const MAX_BYTES: u64 = 1_000_000;

pub fn path() -> PathBuf {
    crate::win::data_dir().join("mecapad.log")
}

pub fn init() {
    let p = path();
    if std::fs::metadata(&p).map(|m| m.len() > MAX_BYTES).unwrap_or(false) {
        let _ = std::fs::rename(&p, p.with_extension("log.old"));
    }
    if let Ok(f) = OpenOptions::new().create(true).append(true).open(&p) {
        *LOG.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }
}

pub fn write(level: &str, msg: &str) {
    let line = format!("{} [{}] {}\r\n", crate::win::timestamp(), level, msg);
    if let Some(f) = LOG.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = f.write_all(line.as_bytes());
        let _ = f.flush();
    }
}

#[macro_export]
macro_rules! info {
    ($($a:tt)*) => { $crate::log::write("info", &format!($($a)*)) };
}
#[macro_export]
macro_rules! warn {
    ($($a:tt)*) => { $crate::log::write("warn", &format!($($a)*)) };
}
#[macro_export]
macro_rules! error {
    ($($a:tt)*) => { $crate::log::write("ERROR", &format!($($a)*)) };
}
