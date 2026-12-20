//! The whole user interface: an icon next to the clock, its menu, and notifications.
//!
//! The window is never shown. It exists to receive the icon's clicks, the worker's wake-ups, device changes,
//! the end of the Windows session and the commands of a second `mecapad.exe --on/--off/...`.

use crate::bridge::{Bridge, Level, Phase, Settings, Status, WM_BRIDGE};
use crate::config::{self, Config};
use crate::hidhide;
use crate::i18n::{fmt, text, Lang, Msg};
use crate::icon;
use crate::win::wide;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_ERROR, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
    FindWindowW, GetCursorPos, GetMessageW, GetSystemMetrics, MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, TrackPopupMenu, TranslateMessage, HICON, HMENU, ICONINFO, IDYES, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND,
    MB_YESNO, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MSG, SM_CXSMICON, SW_SHOWNORMAL, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
    WM_DESTROY, WM_DEVICECHANGE, WM_ENDSESSION, WM_NULL, WM_QUERYENDSESSION, WNDCLASSW,
};

pub const CLASS_NAME: &str = "MecaPadTrayWindow";
/// Sent by a second instance: wParam = one of the `CTL_` values.
pub const WM_CONTROL: u32 = WM_APP + 10;
pub const CTL_ON: usize = 1;
pub const CTL_OFF: usize = 2;
pub const CTL_TOGGLE: usize = 3;
pub const CTL_QUIT: usize = 4;
pub const CTL_HELLO: usize = 5;

const WM_TRAY: u32 = WM_APP + 1;
const NIN_SELECT: u32 = 0x0400;
const NIN_KEYSELECT: u32 = 0x0401;
const NOTIFYICON_VERSION_4: u32 = 4;
const DBT_DEVNODES_CHANGED: usize = 0x0007;
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "MecaPad";

const CMD_TOGGLE: usize = 1;
const CMD_AUTOSTART: usize = 2;
const CMD_ACTIVATE_ON_START: usize = 3;
const CMD_CHECK: usize = 10;
const CMD_DIAGNOSTIC: usize = 11;
const CMD_OPEN_CONFIG: usize = 12;
const CMD_RELOAD: usize = 13;
const CMD_OPEN_LOG: usize = 14;
const CMD_RESTORE: usize = 15;
const CMD_ABOUT: usize = 16;
const CMD_QUIT: usize = 99;
const CMD_PROFILE: usize = 100;
const CMD_OUTPUT: usize = 200;
/// Output rates offered in the menu (the configuration file accepts more).
const MENU_RATES: [u32; 5] = [0, 125, 250, 500, 1000];

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// What a menu command still has to do once the application state is no longer borrowed (anything that runs
/// its own message loop).
enum After {
    Nothing,
    About(String),
    /// A question with a download page to open on "yes".
    Offer(String, &'static str),
    Quit,
}

const VIGEM_URL: &str = "https://github.com/nefarius/ViGEmBus/releases/latest";
const HIDHIDE_URL: &str = "https://github.com/nefarius/HidHide/releases/latest";

struct App {
    hwnd: HWND,
    lang: Lang,
    cfg: Config,
    cfg_path: PathBuf,
    cfg_error: Option<String>,
    bridge: Bridge,
    icons: [HICON; 4],
    shown: Option<(usize, String)>,
    icon_added: bool,
    /// The "HidHide is missing" question is asked once per run.
    asked_hidhide: bool,
}

fn copy_into(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().collect();
    let n = w.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&w[..n]);
    dst[n] = 0;
}

unsafe fn make_icon(size: usize, rgb: (u8, u8, u8)) -> HICON {
    let pixels = icon::render(size, rgb);
    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size as i32;
    bmi.bmiHeader.biHeight = -(size as i32); // top row first
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let colour = CreateDIBSection(std::ptr::null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    if colour.is_null() || bits.is_null() {
        return std::ptr::null_mut();
    }
    std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
    let mask = CreateBitmap(size as i32, size as i32, 1, 1, std::ptr::null());
    let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: colour };
    let icon = CreateIconIndirect(&info);
    DeleteObject(colour);
    DeleteObject(mask);
    icon
}

fn open_in_notepad(path: &std::path::Path) {
    let (verb, exe, arg) = (wide("open"), wide("notepad.exe"), wide(&format!("\"{}\"", path.display())));
    unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), exe.as_ptr(), arg.as_ptr(), std::ptr::null(), SW_SHOWNORMAL) };
}

fn run_key(access: u32) -> Option<HKEY> {
    let mut key: HKEY = std::ptr::null_mut();
    (unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), 0, access, &mut key) } == 0).then_some(key)
}

fn autostart_enabled() -> bool {
    let Some(key) = run_key(KEY_QUERY_VALUE) else { return false };
    let found = unsafe { RegQueryValueExW(key, wide(RUN_VALUE).as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } == 0;
    unsafe { RegCloseKey(key) };
    found
}

fn set_autostart(on: bool) -> bool {
    let Some(key) = run_key(KEY_SET_VALUE) else { return false };
    let name = wide(RUN_VALUE);
    let ok = unsafe {
        if on {
            let value = wide(&format!("\"{}\"", crate::win::exe_path().display()));
            RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, value.as_ptr() as *const u8, (value.len() * 2) as u32) == 0
        } else {
            RegDeleteValueW(key, name.as_ptr()) == 0
        }
    };
    unsafe { RegCloseKey(key) };
    ok
}

impl App {
    fn t(&self, m: Msg) -> &'static str {
        text(self.lang, m)
    }

    fn profile_name(&self, id: &str) -> String {
        self.cfg.profile_choices(self.lang == Lang::Fr).into_iter().find(|(i, _)| i.eq_ignore_ascii_case(id)).map(|(_, n)| n).unwrap_or_else(|| id.to_string())
    }

    fn rate_text(&self, hz: u32) -> String {
        if hz == 0 {
            self.t(Msg::OutputAuto).to_string()
        } else {
            format!("{hz} Hz")
        }
    }

    fn status_line(&self, s: &Status) -> String {
        match s.phase {
            Phase::Idle => self.t(Msg::StatusIdle).to_string(),
            Phase::Starting => self.t(Msg::StatusStarting).to_string(),
            Phase::WaitingPad => self.t(Msg::StatusWaitingPad).to_string(),
            Phase::Error => format!("{} : {}", self.t(Msg::StatusError), s.error),
            Phase::Active => format!(
                "{} : {} · {} · {}",
                self.t(Msg::StatusActive),
                self.profile_name(&s.profile_id),
                self.rate_text(s.output_hz),
                self.t(if s.hidden { Msg::HiddenYes } else { Msg::HiddenNo })
            ),
        }
    }

    fn icon_data(&self) -> NOTIFYICONDATAW {
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = self.hwnd;
        d.uID = 1;
        d
    }

    /// Shows the state: icon colour and tooltip. Only talks to the shell when something changed.
    fn refresh(&mut self) {
        let s = self.bridge.status();
        let which = match s.phase {
            Phase::Active if s.hidden || !self.cfg.hidhide.enabled => 0,
            Phase::Active | Phase::WaitingPad | Phase::Starting => 2,
            Phase::Idle => 1,
            Phase::Error => 3,
        };
        let tip = format!("MecaPad - {}", self.status_line(&s));
        if self.icon_added && self.shown.as_ref().is_some_and(|(w, t)| *w == which && *t == tip) {
            return;
        }
        let mut d = self.icon_data();
        d.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
        d.uCallbackMessage = WM_TRAY;
        d.hIcon = self.icons[which];
        copy_into(&mut d.szTip, &tip);
        unsafe {
            if self.icon_added {
                Shell_NotifyIconW(NIM_MODIFY, &d);
            } else if Shell_NotifyIconW(NIM_ADD, &d) != 0 {
                d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                Shell_NotifyIconW(NIM_SETVERSION, &d);
                self.icon_added = true;
            }
        }
        self.shown = Some((which, tip));
    }

    fn balloon(&mut self, level: Level, message: &str) {
        if !self.icon_added {
            return;
        }
        let mut d = self.icon_data();
        d.uFlags = NIF_INFO;
        copy_into(&mut d.szInfo, message);
        copy_into(&mut d.szInfoTitle, "MecaPad");
        d.dwInfoFlags = match level {
            Level::Info => NIIF_INFO,
            Level::Warn => NIIF_WARNING,
            Level::Error => NIIF_ERROR,
        };
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }

    fn say(&mut self, level: Level, msg: Msg, arg: &str) {
        let message = fmt(self.lang, msg, arg);
        self.balloon(level, &message);
    }

    /// Notifications from the worker. Several at once: the most serious one is shown (the log has them all).
    /// A missing driver is not left to a notification that may go unseen: it comes back as a question.
    fn drain_notes(&mut self) -> After {
        let notes = self.bridge.take_notes();
        let rank = |l: Level| match l {
            Level::Info => 0,
            Level::Warn => 1,
            Level::Error => 2,
        };
        let question = |a: &App, msg: Msg| format!("{}\n\n{}", a.t(msg), a.t(Msg::AskOpenDownload));
        if notes.iter().any(|n| n.msg == Msg::NoteNoVigem) {
            return After::Offer(question(self, Msg::NoteNoVigem), VIGEM_URL);
        }
        if notes.iter().any(|n| n.msg == Msg::NoteNoHidHide) && !self.asked_hidhide {
            self.asked_hidhide = true;
            return After::Offer(question(self, Msg::NoteNoHidHide), HIDHIDE_URL);
        }
        let Some(top) = notes.iter().map(|n| rank(n.level)).max() else { return After::Nothing };
        if let Some(n) = notes.iter().rev().find(|n| rank(n.level) == top) {
            let arg = if n.msg == Msg::NoteActive { self.profile_name(&n.arg) } else { n.arg.clone() };
            self.say(n.level, n.msg, &arg);
        }
        After::Nothing
    }

    fn set_active(&mut self, on: bool) -> After {
        if on {
            self.bridge.update(Settings::from_config(&self.cfg));
            self.bridge.start();
        } else if self.bridge.is_running() {
            self.bridge.stop();
            let _ = self.bridge.take_notes();
            self.say(Level::Info, Msg::NoteStopped, "");
        }
        let after = self.drain_notes();
        self.refresh();
        after
    }

    fn save(&mut self, key: &str, value: &str) {
        if let Err(e) = config::persist(&self.cfg_path, key, value) {
            crate::warn!("Saving {key} to {}: {e}", self.cfg_path.display());
            self.say(Level::Warn, Msg::NoteSaveFailed, &e);
        }
    }

    fn reload(&mut self) {
        match config::load(&self.cfg_path) {
            Ok(cfg) => {
                self.cfg = cfg;
                self.cfg_error = None;
                self.lang = Lang::from_setting(&self.cfg.language);
                self.bridge.update(Settings::from_config(&self.cfg));
                crate::info!("Configuration reloaded from {}", self.cfg_path.display());
                self.say(Level::Info, Msg::NoteConfigReloaded, "");
            }
            Err(e) => {
                crate::warn!("Configuration not reloaded: {e}");
                self.cfg_error = Some(e.to_string());
                self.say(Level::Error, Msg::NoteConfigError, &e.to_string());
            }
        }
        self.shown = None;
        self.refresh();
    }

    fn build_menu(&self) -> HMENU {
        let status = self.bridge.status();
        let running = self.bridge.is_running();
        unsafe {
            let menu = CreatePopupMenu();
            let item = |m: HMENU, flags: u32, id: usize, label: &str| {
                AppendMenuW(m, flags, id, wide(label).as_ptr());
            };
            let check = |on: bool| if on { MF_CHECKED } else { 0 };
            item(menu, MF_STRING | MF_GRAYED, 0, &self.status_line(&status));
            item(menu, MF_SEPARATOR, 0, "");
            item(menu, MF_STRING, CMD_TOGGLE, self.t(if running { Msg::MenuDeactivate } else { Msg::MenuActivate }));

            let profiles = CreatePopupMenu();
            for (i, (id, name)) in self.cfg.profile_choices(self.lang == Lang::Fr).iter().enumerate() {
                item(profiles, MF_STRING | check(id.eq_ignore_ascii_case(&self.cfg.profile)), CMD_PROFILE + i, name);
            }
            item(menu, MF_POPUP, profiles as usize, self.t(Msg::MenuProfile));

            let rates = CreatePopupMenu();
            for (i, &hz) in MENU_RATES.iter().enumerate() {
                let label = if hz == 0 { self.t(Msg::MenuOutputAuto).to_string() } else { format!("{hz} Hz") };
                item(rates, MF_STRING | check(hz == self.cfg.output_hz), CMD_OUTPUT + i, &label);
            }
            if !MENU_RATES.contains(&self.cfg.output_hz) {
                item(rates, MF_STRING | MF_CHECKED | MF_GRAYED, 0, &format!("{} Hz", self.cfg.output_hz));
            }
            item(menu, MF_POPUP, rates as usize, self.t(Msg::MenuOutput));

            item(menu, MF_SEPARATOR, 0, "");
            item(menu, MF_STRING | check(autostart_enabled()), CMD_AUTOSTART, self.t(Msg::MenuAutostart));
            item(menu, MF_STRING | check(self.cfg.activate_on_start), CMD_ACTIVATE_ON_START, self.t(Msg::MenuActivateOnStart));

            let tools = CreatePopupMenu();
            item(tools, MF_STRING, CMD_CHECK, self.t(Msg::MenuCheck));
            item(tools, MF_STRING, CMD_DIAGNOSTIC, self.t(Msg::MenuDiagnostic));
            item(tools, MF_SEPARATOR, 0, "");
            item(tools, MF_STRING, CMD_OPEN_CONFIG, self.t(Msg::MenuOpenConfig));
            item(tools, MF_STRING, CMD_RELOAD, self.t(Msg::MenuReloadConfig));
            item(tools, MF_STRING, CMD_OPEN_LOG, self.t(Msg::MenuOpenLog));
            item(tools, MF_SEPARATOR, 0, "");
            item(tools, MF_STRING, CMD_RESTORE, self.t(Msg::MenuRestore));
            item(menu, MF_POPUP, tools as usize, self.t(Msg::MenuTools));
            item(menu, MF_STRING, CMD_ABOUT, self.t(Msg::MenuAbout));
            item(menu, MF_SEPARATOR, 0, "");
            item(menu, MF_STRING, CMD_QUIT, self.t(Msg::MenuQuit));
            menu
        }
    }

    fn command(&mut self, id: usize) -> After {
        match id {
            CMD_TOGGLE => return self.set_active(!self.bridge.is_running()),
            CMD_AUTOSTART => {
                let on = !autostart_enabled();
                if !set_autostart(on) {
                    self.say(Level::Warn, Msg::NoteSaveFailed, RUN_KEY);
                }
            }
            CMD_ACTIVATE_ON_START => {
                self.cfg.activate_on_start = !self.cfg.activate_on_start;
                let v = self.cfg.activate_on_start.to_string();
                self.save("activate_on_start", &v);
            }
            CMD_CHECK => {
                // started from here, the control panel is an ordinary program for HidHide: it shows what games see
                let (verb, exe, arg) = (wide("open"), wide("control.exe"), wide("joy.cpl"));
                unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), exe.as_ptr(), arg.as_ptr(), std::ptr::null(), SW_SHOWNORMAL) };
            }
            CMD_DIAGNOSTIC => {
                let status = self.bridge.status();
                let report = crate::diag::report(&self.cfg_path, &self.cfg, self.cfg_error.as_deref(), Some(&status));
                let path = crate::win::data_dir().join("diagnostic.txt");
                match std::fs::write(&path, report) {
                    Ok(()) => open_in_notepad(&path),
                    Err(e) => self.say(Level::Warn, Msg::NoteSaveFailed, &e.to_string()),
                }
            }
            CMD_OPEN_CONFIG => open_in_notepad(&self.cfg_path),
            CMD_RELOAD => self.reload(),
            CMD_OPEN_LOG => open_in_notepad(&crate::log::path()),
            CMD_RESTORE => {
                let was_running = self.bridge.is_running();
                self.bridge.stop();
                let _ = self.bridge.take_notes();
                match hidhide::restore() {
                    Ok(true) => self.say(Level::Info, Msg::NoteRestored, ""),
                    Ok(false) if was_running && !hidhide::has_pending() => self.say(Level::Info, Msg::NoteRestored, ""),
                    Ok(false) => self.say(Level::Info, Msg::NoteNothingToRestore, ""),
                    Err(e) => self.say(Level::Error, Msg::NoteRestoreFailed, &e.to_string()),
                }
                self.refresh();
            }
            CMD_ABOUT => return After::About(fmt(self.lang, Msg::AboutText, env!("CARGO_PKG_VERSION"))),
            CMD_QUIT => return After::Quit,
            n if (CMD_PROFILE..CMD_PROFILE + 100).contains(&n) => {
                if let Some((id, _)) = self.cfg.profile_choices(self.lang == Lang::Fr).into_iter().nth(n - CMD_PROFILE) {
                    self.cfg.profile = id.clone();
                    self.save("profile", &format!("\"{id}\""));
                    self.bridge.update(Settings::from_config(&self.cfg));
                    self.refresh();
                }
            }
            n if (CMD_OUTPUT..CMD_OUTPUT + MENU_RATES.len()).contains(&n) => {
                self.cfg.output_hz = MENU_RATES[n - CMD_OUTPUT];
                let v = self.cfg.output_hz.to_string();
                self.save("output_hz", &v);
                self.bridge.update(Settings::from_config(&self.cfg));
                self.refresh();
            }
            _ => {}
        }
        After::Nothing
    }

    /// Everything is put back before the process ends.
    fn shutdown(&mut self) {
        self.bridge.stop();
        if self.icon_added {
            let d = self.icon_data();
            unsafe { Shell_NotifyIconW(NIM_DELETE, &d) };
            self.icon_added = false;
        }
    }
}

/// Runs `f` on the application state, unless it is already in use further up the call stack.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| cell.try_borrow_mut().ok().and_then(|mut app| app.as_mut().map(f)))
}

fn finish(hwnd: HWND, after: After) {
    match after {
        After::Nothing => {}
        After::About(message) => unsafe {
            // no owner: the tray window is hidden and has no size, a box owned by it would open in a corner of the screen
            MessageBoxW(std::ptr::null_mut(), wide(&message).as_ptr(), wide("MecaPad").as_ptr(), MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND);
        },
        After::Offer(message, url) => unsafe {
            if MessageBoxW(std::ptr::null_mut(), wide(&message).as_ptr(), wide("MecaPad").as_ptr(), MB_YESNO | MB_ICONWARNING | MB_SETFOREGROUND) == IDYES {
                ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
            }
        },
        After::Quit => unsafe {
            DestroyWindow(hwnd);
        },
    }
}

fn show_menu(hwnd: HWND) {
    let Some(menu) = with_app(|a| a.build_menu()) else { return };
    let mut pt = POINT { x: 0, y: 0 };
    let id = unsafe {
        GetCursorPos(&mut pt);
        // the menu only closes on a click elsewhere when its window is the foreground one
        SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, std::ptr::null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        id as usize
    };
    if id != 0 {
        if let Some(after) = with_app(|a| a.command(id)) {
            finish(hwnd, after);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let event = (lp as u32) & 0xFFFF;
            if event == WM_CONTEXTMENU || event == NIN_SELECT || event == NIN_KEYSELECT {
                show_menu(hwnd);
            }
            0
        }
        WM_BRIDGE => {
            let after = with_app(|a| {
                let after = a.drain_notes();
                a.refresh();
                after
            });
            finish(hwnd, after.unwrap_or(After::Nothing));
            0
        }
        WM_CONTROL => {
            let after = with_app(|a| match wp {
                CTL_ON => a.set_active(true),
                CTL_OFF => a.set_active(false),
                CTL_TOGGLE => a.set_active(!a.bridge.is_running()),
                CTL_QUIT => After::Quit,
                _ => {
                    a.say(Level::Info, Msg::NoteAlreadyRunning, "");
                    After::Nothing
                }
            });
            finish(hwnd, after.unwrap_or(After::Nothing));
            0
        }
        WM_DEVICECHANGE => {
            if wp == DBT_DEVNODES_CHANGED {
                with_app(|a| a.bridge.device_changed());
            }
            1
        }
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            if wp != 0 {
                crate::info!("Windows session ending");
                with_app(|a| a.shutdown());
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            with_app(|a| a.shutdown());
            PostQuitMessage(0);
            0
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Relaxed) => {
            // Explorer restarted: the icon has to be added again
            with_app(|a| {
                a.icon_added = false;
                a.shown = None;
                a.refresh();
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// The window of an instance that is already running, if any.
pub fn find_running() -> HWND {
    unsafe { FindWindowW(wide(CLASS_NAME).as_ptr(), std::ptr::null()) }
}

/// Runs the tray until the user quits. `activate`: Some(true/false) forces the profile on/off at start, None
/// follows the configuration.
pub fn run(activate: Option<bool>) -> i32 {
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = wide(CLASS_NAME);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        if RegisterClassW(&wc) == 0 {
            crate::error!("The window class could not be registered (error {})", crate::win::last_error());
            return 1;
        }
        let hwnd = CreateWindowExW(0, class.as_ptr(), wide("MecaPad").as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null());
        if hwnd.is_null() {
            crate::error!("The window could not be created (error {})", crate::win::last_error());
            return 1;
        }
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Relaxed);

        // a previous session that ended abruptly (crash, power cut) may have left the pad hidden: undo that first
        let recovered = if hidhide::has_pending() { Some(hidhide::restore()) } else { None };

        // shown once per user, whatever folder the program is run from
        let welcomed = crate::win::data_dir().join("welcome-shown");
        let first_run = !welcomed.exists();
        let cfg_path = config::locate();
        let (cfg, cfg_error) = match config::load(&cfg_path) {
            Ok(c) => (c, None),
            Err(e) => {
                crate::warn!("Configuration {}: {e} - default settings are used", cfg_path.display());
                (Config::default(), Some(e.to_string()))
            }
        };
        crate::info!("Configuration: {} (profile {}, output {} Hz, read {} Hz)", cfg_path.display(), cfg.profile, cfg.output_hz, cfg.read_hz);
        let size = (GetSystemMetrics(SM_CXSMICON).max(16) as usize).min(64);
        let icons = [make_icon(size, icon::GREEN), make_icon(size, icon::GRAY), make_icon(size, icon::ORANGE), make_icon(size, icon::RED)];
        let lang = Lang::from_setting(&cfg.language);
        let start = activate.unwrap_or(cfg.activate_on_start);
        let bridge = Bridge::new(Settings::from_config(&cfg), hwnd as isize);
        let mut app = App { hwnd, lang, cfg, cfg_path, cfg_error, bridge, icons, shown: None, icon_added: false, asked_hidhide: false };
        app.refresh();
        match recovered {
            Some(Ok(true)) => app.say(Level::Info, Msg::NoteRecovered, ""),
            Some(Err(e)) => app.say(Level::Error, Msg::NoteRestoreFailed, &e.to_string()),
            _ => {}
        }
        if let Some(e) = app.cfg_error.clone() {
            app.say(Level::Error, Msg::NoteConfigError, &e);
        }
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        if first_run {
            // the icon may sit behind the "^" of the notification area: say where the program went
            finish(hwnd, After::About(text(lang, Msg::Welcome).to_string()));
            let _ = std::fs::write(&welcomed, "");
        }
        if start {
            with_app(|a| {
                a.bridge.start();
                a.refresh();
            });
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // normally done by WM_DESTROY already; harmless to repeat
        if let Some(mut app) = APP.with(|cell| cell.borrow_mut().take()) {
            app.shutdown();
            for icon in app.icons {
                if !icon.is_null() {
                    DestroyIcon(icon);
                }
            }
        }
        0
    }
}
