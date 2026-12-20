//! MecaPad: a tray utility that applies a stick profile (ProInput's presets, "Mécanique et Précis" first) to an
//! XInput pad through a virtual Xbox 360 pad (ViGEmBus), hiding the real pad meanwhile (HidHide).
//!
//! Copyright (C) 2026 MecaPad contributors. Processing engine ported from ProInput (C) Damosgore.
//! This program is free software: you can redistribute it and/or modify it under the terms of the GNU General
//! Public License as published by the Free Software Foundation, either version 3 of the License, or (at your
//! option) any later version. It is distributed WITHOUT ANY WARRANTY; see the LICENSE file.

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod bridge;
mod config;
mod devices;
mod diag;
mod engine;
mod hidhide;
mod i18n;
mod icon;
mod log;
mod pacer;
mod profile;
mod tray;
mod win;
mod xinput;

use std::io::Write;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, WriteConsoleW, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, PostMessageW, MB_ICONINFORMATION, MB_OK};

const HELP: &str = "MecaPad - stick profile for XInput pads (virtual Xbox 360 pad + HidHide)

  mecapad                 start in the notification area (next to the clock)
  mecapad --no-activate   start without turning the profile on
  mecapad --on | --off | --toggle | --quit
                          control the instance that is already running (--on starts one if needed)
  mecapad --restore       put HidHide back as it was (after a crash; also done automatically at start)
  mecapad --diagnose [--out FILE]
                          write the diagnostic report
  mecapad --test [SECONDS]
                          dry run: read the pad and apply the profile for a few seconds without creating the
                          virtual pad or touching HidHide, then show the rates measured (move the left stick)
  mecapad --bench         measure how regular the timer is on this PC
  mecapad --version";

/// Prints to the console the program was started from. False when there is none (double-click).
fn say(text: &str) -> bool {
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if !h.is_null() && h != INVALID_HANDLE_VALUE {
            // redirected to a file or a pipe
            let mut out = std::io::stdout();
            let _ = out.write_all(text.as_bytes());
            let _ = out.write_all(b"\n");
            let _ = out.flush();
            return true;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return false;
        }
        let con = CreateFileW(win::wide("CONOUT$").as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if con == INVALID_HANDLE_VALUE {
            return false;
        }
        let w: Vec<u16> = format!("\r\n{}\r\n", text.replace("\r\n", "\n").replace('\n', "\r\n")).encode_utf16().collect();
        let mut written = 0u32;
        WriteConsoleW(con, w.as_ptr() as *const _, w.len() as u32, &mut written, std::ptr::null());
        CloseHandle(con);
        true
    }
}

fn say_or_box(text: &str) {
    if !say(text) {
        unsafe { MessageBoxW(std::ptr::null_mut(), win::wide(text).as_ptr(), win::wide("MecaPad").as_ptr(), MB_OK | MB_ICONINFORMATION) };
    }
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("?").to_string();
        crate::error!("PANIC in thread {name}: {info}");
        // the worker undoes its own changes when it unwinds; anywhere else the process is about to end
        if !name.starts_with("mecapad-") {
            let _ = hidhide::restore();
        }
    }));
}

fn bench() -> String {
    let mut out = String::from("Timer regularity (rate asked -> measured; lateness median / 99 % / worst, in microseconds)\n");
    for (hz, spin) in [(250u32, 0u32), (250, 200), (500, 0), (1000, 0), (2000, 0), (2000, 200)] {
        let (rate, p50, p99, max) = pacer::bench(hz, spin, 1.0);
        out.push_str(&format!("  {hz:>5} Hz, spin {spin:>3} us -> {rate:>7.1} Hz; {p50:>6.1} / {p99:>6.1} / {max:>7.1}\n"));
    }
    out
}

fn run(args: &[String]) -> i32 {
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    const KNOWN: [&str; 13] = ["--no-activate", "--on", "--off", "--toggle", "--quit", "--restore", "--diagnose", "--out", "--test", "--bench", "--version", "--help", "-h"];
    let out_file = value("--out");
    let test_seconds = value("--test").filter(|v| !v.starts_with("--"));
    if let Some(bad) = args.iter().find(|a| !KNOWN.contains(&a.as_str()) && Some(*a) != out_file.as_ref() && Some(*a) != test_seconds.as_ref()) {
        say_or_box(&format!("Unknown option: {bad}\n\n{HELP}"));
        return 2;
    }
    if has("--help") || has("-h") {
        say_or_box(HELP);
        return 0;
    }
    if has("--version") {
        say_or_box(&format!("MecaPad {}", env!("CARGO_PKG_VERSION")));
        return 0;
    }
    if has("--bench") {
        pacer::disable_power_throttling();
        pacer::raise_thread_priority();
        say_or_box(&bench());
        return 0;
    }

    if has("--test") {
        let seconds = test_seconds.and_then(|v| v.parse::<f64>().ok()).unwrap_or(5.0).clamp(1.0, 60.0);
        let cfg = config::load(&config::locate()).unwrap_or_default();
        pacer::disable_power_throttling();
        return match bridge::dry_run(bridge::Settings::from_config(&cfg), seconds) {
            Ok(report) => {
                say_or_box(&report);
                0
            }
            Err(e) => {
                say_or_box(&e);
                1
            }
        };
    }

    log::init();
    install_panic_hook();

    if has("--diagnose") {
        let path = config::locate();
        let (cfg, err) = match config::load(&path) {
            Ok(c) => (c, None),
            Err(e) => (config::Config::default(), Some(e.to_string())),
        };
        let report = diag::report(&path, &cfg, err.as_deref(), None);
        let target = out_file.map(std::path::PathBuf::from).unwrap_or_else(|| win::data_dir().join("diagnostic.txt"));
        let saved = std::fs::write(&target, &report);
        let printed = say(&report);
        return match saved {
            Ok(()) => {
                if !printed {
                    say_or_box(&format!("Diagnostic report written to\n{}", target.display()));
                }
                0
            }
            Err(e) => {
                say_or_box(&format!("The report could not be written to {}: {e}", target.display()));
                1
            }
        };
    }

    // one instance at a time: two would fight over the pad and over HidHide
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, win::wide("Local\\MecaPad.SingleInstance").as_ptr()) };
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let _mutex = win::OwnedHandle(mutex);
    let control = [("--on", tray::CTL_ON), ("--off", tray::CTL_OFF), ("--toggle", tray::CTL_TOGGLE), ("--quit", tray::CTL_QUIT)]
        .into_iter()
        .find(|(flag, _)| has(flag))
        .map(|(_, code)| code);

    if already {
        if has("--restore") {
            say_or_box("MecaPad is running: turn the profile off from its menu (or use --off) and HidHide is restored.");
            return 1;
        }
        let hwnd = tray::find_running();
        if hwnd.is_null() {
            say_or_box("MecaPad is already running but does not answer.");
            return 1;
        }
        unsafe { PostMessageW(hwnd, tray::WM_CONTROL, control.unwrap_or(tray::CTL_HELLO), 0) };
        return 0;
    }

    if has("--restore") {
        return match hidhide::restore() {
            Ok(true) => {
                say_or_box("HidHide was put back as it was before MecaPad.");
                0
            }
            Ok(false) => {
                say_or_box("Nothing to restore: MecaPad has no entry in HidHide.");
                0
            }
            Err(e) => {
                say_or_box(&format!("HidHide could not be restored: {e}"));
                1
            }
        };
    }
    if matches!(control, Some(tray::CTL_OFF) | Some(tray::CTL_QUIT)) {
        return 0; // nothing is running: nothing to turn off
    }

    crate::info!("MecaPad {} starting on {}", env!("CARGO_PKG_VERSION"), diag::windows_version());
    pacer::disable_power_throttling();
    let activate = if has("--no-activate") {
        Some(false)
    } else if matches!(control, Some(tray::CTL_ON) | Some(tray::CTL_TOGGLE)) {
        Some(true)
    } else {
        None
    };
    let code = tray::run(activate);
    crate::info!("MecaPad stopped");
    code
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(run(&args));
}
