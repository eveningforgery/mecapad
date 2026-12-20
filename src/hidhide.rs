//! HidHide (Nefarius' "device firewall") through its driver interface: hide the real pad from games while the
//! profile is active, and put everything back afterwards.
//!
//! HidHide's configuration is global and usually already in use (joysticks hidden behind Joystick Gremlin / vJoy,
//! DS4Windows...). So MecaPad never replaces anything: it adds its own entries, remembers exactly which ones on
//! disk *before* changing anything, and removes only those when it stops (also after a crash, at the next start).
//!
//! Driver contract: `Shared/HidHideIoctlContract.h` of https://github.com/nefarius/HidHide (MIT).

use crate::win::{last_error, multi_sz_build, multi_sz_parse, wide, OwnedHandle};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use windows_sys::Win32::Foundation::{GENERIC_READ, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

// CTL_CODE(IoControlDeviceType = 32769, function, METHOD_BUFFERED, FILE_READ_DATA)
const fn ctl(function: u32) -> u32 {
    (32769 << 16) | (1 << 14) | (function << 2)
}
const IOCTL_GET_WHITELIST: u32 = ctl(2048);
const IOCTL_SET_WHITELIST: u32 = ctl(2049);
const IOCTL_GET_BLACKLIST: u32 = ctl(2050);
const IOCTL_SET_BLACKLIST: u32 = ctl(2051);
const IOCTL_GET_ACTIVE: u32 = ctl(2052);
const IOCTL_SET_ACTIVE: u32 = ctl(2053);
const IOCTL_GET_WLINVERSE: u32 = ctl(2054);

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_SHARING_VIOLATION: u32 = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HhError {
    /// The driver's control device does not exist: HidHide is not installed (or its driver is not loaded).
    NotInstalled,
    /// The control device is opened by someone else (it accepts one client at a time), typically the
    /// "HidHide Configuration Client" window.
    Busy(u32),
    Win32(&'static str, u32),
}

impl std::fmt::Display for HhError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HhError::NotInstalled => f.write_str("HidHide is not installed"),
            HhError::Busy(code) => write!(f, "HidHide is in use by another program (error {code})"),
            HhError::Win32(what, code) => write!(f, "HidHide {what} failed (error {code})"),
        }
    }
}

/// HidHide's whole configuration at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The global "cloak" switch: hidden devices are only hidden while it is on.
    pub active: bool,
    /// Inverse mode: the application list is then a list of applications that are denied.
    pub inverse: bool,
    /// Applications (kernel paths, `\Device\HarddiskVolumeN\...`).
    pub apps: Vec<String>,
    /// Hidden device instance paths.
    pub devices: Vec<String>,
}

pub struct HidHide {
    h: OwnedHandle,
}

impl HidHide {
    pub fn open() -> Result<HidHide, HhError> {
        let name = wide(r"\\.\HidHide");
        // the driver's device is exclusive: retry briefly in case another tool is just passing through
        let mut last = 0;
        for attempt in 0..6 {
            let h = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    std::ptr::null_mut(),
                )
            };
            if h != INVALID_HANDLE_VALUE {
                return Ok(HidHide { h: OwnedHandle(h) });
            }
            last = last_error();
            match last {
                ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => return Err(HhError::NotInstalled),
                ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION if attempt < 5 => std::thread::sleep(std::time::Duration::from_millis(120)),
                ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION => return Err(HhError::Busy(last)),
                _ => return Err(HhError::Win32("open", last)),
            }
        }
        Err(HhError::Busy(last))
    }

    fn get_bool(&self, code: u32, what: &'static str) -> Result<bool, HhError> {
        let (mut value, mut needed) = (0u8, 0u32);
        let ok = unsafe {
            DeviceIoControl(self.h.0, code, std::ptr::null(), 0, &mut value as *mut u8 as *mut _, 1, &mut needed, std::ptr::null_mut())
        };
        if ok == 0 {
            return Err(HhError::Win32(what, last_error()));
        }
        Ok(value != 0)
    }

    fn set_bool(&self, code: u32, value: bool, what: &'static str) -> Result<(), HhError> {
        let (v, mut needed) = (value as u8, 0u32);
        let ok = unsafe {
            DeviceIoControl(self.h.0, code, &v as *const u8 as *const _, 1, std::ptr::null_mut(), 0, &mut needed, std::ptr::null_mut())
        };
        if ok == 0 {
            return Err(HhError::Win32(what, last_error()));
        }
        Ok(())
    }

    fn get_list(&self, code: u32, what: &'static str) -> Result<Vec<String>, HhError> {
        unsafe {
            // first call without a buffer: the driver answers with the size it needs
            let mut needed = 0u32;
            if DeviceIoControl(self.h.0, code, std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut needed, std::ptr::null_mut()) == 0 {
                let e = last_error();
                const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
                const ERROR_MORE_DATA: u32 = 234;
                if e != ERROR_INSUFFICIENT_BUFFER && e != ERROR_MORE_DATA {
                    return Err(HhError::Win32(what, e));
                }
                if needed == 0 {
                    needed = 128 * 1024;
                }
            }
            let mut buf = vec![0u16; (needed as usize).div_ceil(2).max(1)];
            let bytes = (buf.len() * 2) as u32;
            if DeviceIoControl(self.h.0, code, std::ptr::null(), 0, buf.as_mut_ptr() as *mut _, bytes, &mut needed, std::ptr::null_mut()) == 0 {
                return Err(HhError::Win32(what, last_error()));
            }
            buf.truncate((needed as usize / 2).min(buf.len()));
            Ok(multi_sz_parse(&buf))
        }
    }

    fn set_list(&self, code: u32, list: &[String], what: &'static str) -> Result<(), HhError> {
        let buf = multi_sz_build(list);
        let mut needed = 0u32;
        let ok = unsafe {
            DeviceIoControl(self.h.0, code, buf.as_ptr() as *const _, (buf.len() * 2) as u32, std::ptr::null_mut(), 0, &mut needed, std::ptr::null_mut())
        };
        if ok == 0 {
            return Err(HhError::Win32(what, last_error()));
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Result<Snapshot, HhError> {
        Ok(Snapshot {
            active: self.get_bool(IOCTL_GET_ACTIVE, "read cloak state")?,
            inverse: self.get_bool(IOCTL_GET_WLINVERSE, "read inverse mode")?,
            apps: self.get_list(IOCTL_GET_WHITELIST, "read application list")?,
            devices: self.get_list(IOCTL_GET_BLACKLIST, "read device list")?,
        })
    }

    /// Writes only what differs between two snapshots (inverse mode is never changed).
    pub fn write(&self, from: &Snapshot, to: &Snapshot) -> Result<(), HhError> {
        if from.apps != to.apps {
            self.set_list(IOCTL_SET_WHITELIST, &to.apps, "write application list")?;
        }
        if from.devices != to.devices {
            self.set_list(IOCTL_SET_BLACKLIST, &to.devices, "write device list")?;
        }
        if from.active != to.active {
            self.set_bool(IOCTL_SET_ACTIVE, to.active, "write cloak state")?;
        }
        Ok(())
    }
}

/// What MecaPad changed in HidHide, kept on disk so it can be undone exactly, even after a crash.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Owned {
    /// Our entry in the application list (kernel path).
    pub app_path: String,
    /// We added that entry (it was not there before).
    pub app_added: bool,
    /// Inverse mode: we took our entry out of the (deny) list and must put it back.
    pub app_removed: bool,
    /// State of the global cloak switch before we touched it.
    pub cloak_was_on: bool,
    /// Device entries we added (entries that were already hidden are not ours).
    pub devices: Vec<String>,
    pub created: String,
}

fn has(list: &[String], item: &str) -> bool {
    list.iter().any(|x| x.eq_ignore_ascii_case(item))
}

fn remove(list: &mut Vec<String>, item: &str) {
    list.retain(|x| !x.eq_ignore_ascii_case(item));
}

/// The configuration to write so that `devices` are hidden from everything but `app`, and the record of what
/// that adds. `previous` is the record of an earlier apply that is still in effect: its "before" values are kept.
pub fn plan_apply(before: &Snapshot, app: &str, devices: &[String], previous: Option<&Owned>) -> (Snapshot, Owned) {
    let mut after = before.clone();
    let mut owned = previous.cloned().unwrap_or_else(|| Owned {
        app_path: app.to_string(),
        cloak_was_on: before.active,
        created: crate::win::timestamp(),
        ..Owned::default()
    });
    owned.app_path = app.to_string();
    if !app.is_empty() {
        if before.inverse {
            // the list names the applications that are denied: we must not be on it
            if has(&after.apps, app) {
                remove(&mut after.apps, app);
                owned.app_removed = true;
            }
        } else if !has(&after.apps, app) {
            after.apps.push(app.to_string());
            owned.app_added = true;
        }
    }
    for d in devices {
        if d.is_empty() || has(&after.devices, d) {
            continue;
        }
        after.devices.push(d.clone());
        if !has(&owned.devices, d) {
            owned.devices.push(d.clone());
        }
    }
    after.active = true;
    (after, owned)
}

/// The configuration to write to undo `owned`, decided from the current state: only our own entries are removed,
/// and the cloak switch goes back off only if it was off before us.
pub fn plan_restore(current: &Snapshot, owned: &Owned) -> Snapshot {
    let mut after = current.clone();
    for d in &owned.devices {
        remove(&mut after.devices, d);
    }
    if owned.app_added {
        remove(&mut after.apps, &owned.app_path);
    }
    if owned.app_removed && !has(&after.apps, &owned.app_path) && !owned.app_path.is_empty() {
        after.apps.push(owned.app_path.clone());
    }
    if !owned.cloak_was_on {
        after.active = false;
    }
    after
}

pub fn owned_file() -> PathBuf {
    crate::win::data_dir().join("hidhide-owned.toml")
}

pub fn load_owned() -> Option<Owned> {
    let text = std::fs::read_to_string(owned_file()).ok()?;
    toml::from_str(&text).ok()
}

fn save_owned(o: &Owned) -> Result<(), String> {
    let text = toml::to_string(o).map_err(|e| e.to_string())?;
    crate::win::write_atomic(&owned_file(), &text).map_err(|e| e.to_string())
}

/// Result of [`apply`].
#[derive(Debug, Default, Clone)]
pub struct Applied {
    /// HidHide runs in inverse mode: the pad is only hidden from the applications on its list.
    pub inverse: bool,
}

/// Hides `devices` and allows this program to keep seeing them. Safe to call again with more devices.
pub fn apply(devices: &[String]) -> Result<Applied, HhError> {
    let hh = HidHide::open()?;
    let before = hh.snapshot()?;
    let app = crate::win::nt_path(&crate::win::exe_path()).unwrap_or_default();
    if app.is_empty() {
        crate::warn!("HidHide: this program's kernel path could not be resolved; it is not added to the application list");
    }
    let previous = load_owned();
    let (after, owned) = plan_apply(&before, &app, devices, previous.as_ref());
    // the record is written BEFORE anything is changed, so a crash can always be undone
    if let Err(e) = save_owned(&owned) {
        crate::warn!("HidHide: the recovery record could not be written ({e})");
    }
    hh.write(&before, &after)?;
    let added: Vec<String> = after.devices.iter().filter(|d| !has(&before.devices, d)).cloned().collect();
    if !added.is_empty() || before.active != after.active || before.apps != after.apps {
        crate::info!(
            "HidHide applied: {} device(s) added, application list {}, cloak {}",
            added.len(),
            if before.apps != after.apps { "updated" } else { "unchanged" },
            if before.active { "already on" } else { "turned on" }
        );
        for d in &added {
            crate::info!("    hidden: {d}");
        }
    }
    Ok(Applied { inverse: before.inverse })
}

/// Undoes what [`apply`] added. Ok(false) = there was nothing to undo. The record is only deleted once the
/// real state has been read back and matches.
pub fn restore() -> Result<bool, HhError> {
    let Some(owned) = load_owned() else { return Ok(false) };
    let hh = match HidHide::open() {
        Ok(h) => h,
        Err(HhError::NotInstalled) => {
            // HidHide was uninstalled meanwhile: nothing is hidden any more
            let _ = std::fs::remove_file(owned_file());
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    let current = hh.snapshot()?;
    let target = plan_restore(&current, &owned);
    hh.write(&current, &target)?;
    let check = hh.snapshot()?;
    let left: Vec<&String> = owned.devices.iter().filter(|d| has(&check.devices, d)).collect();
    if left.is_empty() {
        let _ = std::fs::remove_file(owned_file());
        crate::info!(
            "HidHide restored: {} device entr{} removed, cloak {}",
            owned.devices.len(),
            if owned.devices.len() == 1 { "y" } else { "ies" },
            if check.active { "on (as before)" } else { "off (as before)" }
        );
        Ok(true)
    } else {
        crate::warn!("HidHide restore incomplete, still hidden: {left:?}");
        Err(HhError::Win32("restore", 0))
    }
}

/// True when a record of an earlier apply is still on disk (a session is active, or one ended abruptly).
pub fn has_pending() -> bool {
    owned_file().exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    const APP: &str = r"\Device\HarddiskVolume3\Games\MecaPad\mecapad.exe";
    const GREMLIN: &str = r"\Device\HarddiskVolume3\Program Files\Joystick Gremlin\joystick_gremlin.exe";
    const STICK: &str = r"HID\VID_231D&PID_0200\7&2f0a&0&0000";
    const PEDALS: &str = r"HID\VID_3344&PID_01F8\7&1b2c&0&0000";
    const PAD_HID: &str = r"HID\VID_045E&PID_02FF&IG_00\9&3a7c&0&0000";
    const PAD_USB: &str = r"USB\VID_045E&PID_02EA\3032363030303937";

    #[test]
    fn ioctl_codes_match_the_driver_contract() {
        assert_eq!(IOCTL_GET_WHITELIST, 0x8001_6000);
        assert_eq!(IOCTL_SET_WHITELIST, 0x8001_6004);
        assert_eq!(IOCTL_GET_BLACKLIST, 0x8001_6008);
        assert_eq!(IOCTL_SET_BLACKLIST, 0x8001_600C);
        assert_eq!(IOCTL_GET_ACTIVE, 0x8001_6010);
        assert_eq!(IOCTL_SET_ACTIVE, 0x8001_6014);
        assert_eq!(IOCTL_GET_WLINVERSE, 0x8001_6018);
    }

    /// The Star Citizen setup: joysticks hidden behind Joystick Gremlin, cloak always on.
    fn star_citizen() -> Snapshot {
        Snapshot { active: true, inverse: false, apps: s(&[GREMLIN]), devices: s(&[STICK, PEDALS]) }
    }

    #[test]
    fn apply_then_restore_leaves_an_existing_setup_exactly_as_it_was() {
        let before = star_citizen();
        let (after, owned) = plan_apply(&before, APP, &s(&[PAD_HID, PAD_USB]), None);
        assert!(after.active);
        assert_eq!(after.apps, s(&[GREMLIN, APP]));
        assert_eq!(after.devices, s(&[STICK, PEDALS, PAD_HID, PAD_USB]));
        assert!(owned.app_added && owned.cloak_was_on && !owned.app_removed);
        assert_eq!(owned.devices, s(&[PAD_HID, PAD_USB]));
        assert_eq!(plan_restore(&after, &owned), before);
    }

    #[test]
    fn restore_turns_the_cloak_back_off_only_if_it_was_off() {
        let before = Snapshot { active: false, ..star_citizen() };
        let (after, owned) = plan_apply(&before, APP, &s(&[PAD_HID]), None);
        assert!(after.active && !owned.cloak_was_on);
        assert_eq!(plan_restore(&after, &owned), before);
    }

    #[test]
    fn entries_that_were_already_there_are_not_ours() {
        // the pad and this program were already in HidHide (set up by hand): nothing is taken out afterwards
        let before = Snapshot { active: true, inverse: false, apps: s(&[GREMLIN, &APP.to_uppercase()]), devices: s(&[STICK, &PAD_HID.to_lowercase()]) };
        let (after, owned) = plan_apply(&before, APP, &s(&[PAD_HID, PAD_USB]), None);
        assert_eq!(after.apps, before.apps);
        assert_eq!(after.devices.len(), 3);
        assert!(!owned.app_added);
        assert_eq!(owned.devices, s(&[PAD_USB]));
        assert_eq!(plan_restore(&after, &owned), before);
    }

    #[test]
    fn a_second_apply_extends_the_first_and_keeps_its_before_values() {
        let before = Snapshot { active: false, inverse: false, apps: vec![], devices: s(&[STICK]) };
        let (mid, owned1) = plan_apply(&before, APP, &s(&[PAD_HID]), None);
        // the pad was replugged on another port: one more node to hide
        let (after, owned2) = plan_apply(&mid, APP, &s(&[PAD_HID, PAD_USB]), Some(&owned1));
        assert!(!owned2.cloak_was_on && owned2.app_added);
        assert_eq!(owned2.devices, s(&[PAD_HID, PAD_USB]));
        assert_eq!(plan_restore(&after, &owned2), before);
    }

    #[test]
    fn changes_made_by_the_user_meanwhile_are_kept() {
        let before = star_citizen();
        let (mut during, owned) = plan_apply(&before, APP, &s(&[PAD_HID]), None);
        during.devices.push("HID\\VID_044F&PID_B10A\\1".into());
        during.apps.push("\\Device\\HarddiskVolume3\\other.exe".into());
        let after = plan_restore(&during, &owned);
        assert_eq!(after.devices, s(&[STICK, PEDALS, "HID\\VID_044F&PID_B10A\\1"]));
        assert_eq!(after.apps, s(&[GREMLIN, "\\Device\\HarddiskVolume3\\other.exe"]));
        assert!(after.active);
    }

    #[test]
    fn inverse_mode_keeps_this_program_off_the_deny_list() {
        let before = Snapshot { active: true, inverse: true, apps: s(&[APP, GREMLIN]), devices: vec![] };
        let (after, owned) = plan_apply(&before, APP, &s(&[PAD_HID]), None);
        assert_eq!(after.apps, s(&[GREMLIN]));
        assert!(owned.app_removed && !owned.app_added && after.inverse);
        let back = plan_restore(&after, &owned);
        assert!(back.apps.contains(&APP.to_string()) && back.devices.is_empty());
    }

    #[test]
    fn owned_record_round_trips() {
        let o = Owned { app_path: APP.into(), app_added: true, app_removed: false, cloak_was_on: true, devices: s(&[PAD_HID, PAD_USB]), created: "x".into() };
        let back: Owned = toml::from_str(&toml::to_string(&o).unwrap()).unwrap();
        assert_eq!(back, o);
    }
}
