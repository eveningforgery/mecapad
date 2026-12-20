//! The diagnostic report: everything needed to understand a setup without being in front of it. It only reads.

use crate::bridge::{Phase, Status};
use crate::config::Config;
use crate::devices;
use crate::hidhide::{self, HidHide};
use crate::win::{from_wide, wide};
use crate::xinput::{XInput, SLOTS};
use std::fmt::Write;
use std::path::Path;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

fn reg_string(subkey: &str, value: &str) -> String {
    let (k, v) = (wide(subkey), wide(value));
    let mut buf = [0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, k.as_ptr(), v.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr() as *mut _, &mut size) };
    if rc == 0 {
        from_wide(&buf)
    } else {
        String::new()
    }
}

pub fn windows_version() -> String {
    const KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = reg_string(KEY, "CurrentBuild");
    let name = if build.parse::<u32>().unwrap_or(0) >= 22000 { "Windows 11".to_string() } else { reg_string(KEY, "ProductName") };
    format!("{name} {} (build {build})", reg_string(KEY, "DisplayVersion"))
}

fn rate(hz: u32) -> String {
    if hz == 0 {
        "automatic (on change)".into()
    } else {
        format!("{hz} Hz")
    }
}

/// `status` is the running session's, when the report is asked from the tray.
pub fn report(cfg_path: &Path, cfg: &Config, cfg_error: Option<&str>, status: Option<&Status>) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "MecaPad {} - diagnostic report", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(o, "(contains device identifiers and program paths; nothing else from this PC)");
    let _ = writeln!(o, "Time      : {}", crate::win::timestamp());
    let _ = writeln!(o, "System    : {}", windows_version());
    let _ = writeln!(o, "Program   : {}", crate::win::exe_path().display());

    let _ = writeln!(o, "\n== Configuration ==");
    let _ = writeln!(o, "File      : {}", cfg_path.display());
    match cfg_error {
        Some(e) => {
            let _ = writeln!(o, "ERROR     : {e}  (default settings are used)");
        }
        None => {
            let _ = writeln!(o, "Status    : valid");
        }
    }
    let profile = cfg.resolve(&cfg.profile).unwrap_or_default();
    let _ = writeln!(o, "Profile   : {} ({})", cfg.profile, profile.summary());
    let _ = writeln!(o, "Output    : {}", rate(cfg.output_hz));
    let _ = writeln!(o, "Read      : {} Hz (loop {} Hz)", cfg.read_hz, crate::profile::loop_hz(cfg.read_hz));
    let _ = writeln!(o, "Options   : activate_on_start={}, rumble={}, source_slot={}, spin_us={}, hidhide.enabled={}", cfg.activate_on_start, cfg.rumble, cfg.source_slot, cfg.spin_us, cfg.hidhide.enabled);
    if !cfg.hidhide.extra_devices.is_empty() {
        let _ = writeln!(o, "Extra devices to hide: {:?}", cfg.hidhide.extra_devices);
    }
    if !cfg.profiles.is_empty() {
        let _ = writeln!(o, "Custom profiles: {}", cfg.profiles.keys().cloned().collect::<Vec<_>>().join(", "));
    }

    let running = status.is_some_and(|s| matches!(s.phase, Phase::Starting | Phase::Active | Phase::WaitingPad));
    if let Some(s) = status {
        let _ = writeln!(o, "\n== Session ==");
        let _ = writeln!(o, "Phase     : {:?}{}", s.phase, if s.error.is_empty() { String::new() } else { format!(" ({})", s.error) });
        if running {
            let _ = writeln!(o, "Real pad  : XInput slot {} {}", s.source_slot, s.pad_name);
            let _ = writeln!(o, "Virtual   : XInput slot {}", s.virtual_slot);
            let _ = writeln!(o, "Hidden    : {}", if s.hidden { "yes" } else { "NO (games can see the real pad)" });
            let _ = writeln!(o, "Last second: {} reads of the real pad, {} changes from it, {} reports sent to the virtual pad", s.reads_per_s, s.changes_per_s, s.sent_per_s);
        }
    }

    let _ = writeln!(o, "\n== ViGEmBus (virtual pad driver) ==");
    match vigem_client::Client::connect() {
        Ok(_) => {
            let _ = writeln!(o, "Installed and reachable");
        }
        Err(vigem_client::Error::BusNotFound) => {
            let _ = writeln!(o, "NOT INSTALLED - get ViGEmBus_1.22.0_x64_x86_arm64.exe from https://github.com/nefarius/ViGEmBus/releases");
        }
        Err(e) => {
            let _ = writeln!(o, "PROBLEM: {e}");
        }
    }

    let _ = writeln!(o, "\n== HidHide ==");
    let (mut hidden, mut cloak): (Vec<String>, bool) = (Vec::new(), false);
    match HidHide::open().and_then(|h| h.snapshot()) {
        Ok(s) => {
            hidden = s.devices.clone();
            cloak = s.active;
            let _ = writeln!(o, "Installed. Cloak (hiding): {}, inverse mode: {}", if s.active { "ON" } else { "off" }, if s.inverse { "ON" } else { "off" });
            let _ = writeln!(o, "Applications allowed to see hidden devices ({}):", s.apps.len());
            for a in &s.apps {
                let _ = writeln!(o, "    {a}");
            }
            let _ = writeln!(o, "Hidden devices ({}):", s.devices.len());
            for d in &s.devices {
                let _ = writeln!(o, "    {d}");
            }
        }
        Err(hidhide::HhError::NotInstalled) => {
            let _ = writeln!(o, "NOT INSTALLED - get it from https://github.com/nefarius/HidHide/releases");
        }
        Err(e) => {
            let _ = writeln!(o, "PROBLEM: {e}");
        }
    }
    match hidhide::load_owned() {
        Some(owned) => {
            let _ = writeln!(o, "MecaPad's own entries (removed when the profile is turned off), since {}:", owned.created);
            let _ = writeln!(o, "    application entry added: {}, cloak was on before: {}", owned.app_added, owned.cloak_was_on);
            for d in &owned.devices {
                let _ = writeln!(o, "    {d}");
            }
        }
        None => {
            let _ = writeln!(o, "MecaPad currently has no entry of its own in HidHide.");
        }
    }

    let _ = writeln!(o, "\n== XInput (as this program sees it) ==");
    match XInput::load() {
        Some(x) => {
            let _ = writeln!(o, "{} (Guide button: {})", x.dll, if x.has_guide { "yes" } else { "no" });
            for i in 0..SLOTS as u32 {
                match x.read(i) {
                    Some(s) => {
                        let ids = x.ids(i).map(|(v, p)| format!("{v:04X}:{p:04X}")).unwrap_or_else(|| "ids unknown".into());
                        let _ = writeln!(o, "    slot {i}: connected, {ids}, left stick {:>6},{:>6}", s.pad.lx, s.pad.ly);
                    }
                    None => {
                        let _ = writeln!(o, "    slot {i}: -");
                    }
                }
            }
        }
        None => {
            let _ = writeln!(o, "XInput could not be loaded");
        }
    }

    let _ = writeln!(o, "\n== XInput pads in the device tree ==");
    let pads = devices::xinput_pads();
    if pads.is_empty() {
        let _ = writeln!(o, "none");
    }
    for p in &pads {
        let _ = writeln!(o, "{} - {}", if p.is_virtual { "VIRTUAL" } else { "REAL" }, p.name());
        for n in &p.tree {
            let _ = writeln!(o, "    {}{}", if devices::is_filterable_class(&n.class_guid) { "[hide] " } else { "       " }, n.describe());
        }
        let chain: Vec<&str> = p.ancestors.iter().take(4).map(|a| a.id.as_str()).collect();
        let _ = writeln!(o, "    below: {}", chain.join(" < "));
    }
    let plan = devices::hide_plan(&pads, None);
    let _ = writeln!(o, "Nodes MecaPad hides while the profile is on ({}):", plan.len());
    for d in &plan {
        let _ = writeln!(o, "    {d}");
    }
    // a pad hidden by something else stays hidden when MecaPad is off: worth knowing when "the pad is not detected"
    let ours = hidhide::load_owned().map(|o| o.devices).unwrap_or_default();
    let foreign: Vec<&String> = plan
        .iter()
        .filter(|d| hidden.iter().any(|h| h.eq_ignore_ascii_case(d)) && !ours.iter().any(|x| x.eq_ignore_ascii_case(d)))
        .collect();
    if !foreign.is_empty() {
        let _ = writeln!(o, "WARNING: these nodes of the real pad are already in HidHide's hidden list, and not by MecaPad{}:", if cloak { "" } else { " (the cloak is off, so they are visible for now)" });
        for d in &foreign {
            let _ = writeln!(o, "    {d}");
        }
        let _ = writeln!(o, "    While the cloak is on, games and tools cannot see this pad even when MecaPad is off.");
        let _ = writeln!(o, "    If that is not wanted, remove them in \"HidHide Configuration Client\" (Devices tab).");
    }

    if !running {
        let hz = crate::profile::loop_hz(cfg.read_hz);
        let (r, p50, p99, max) = crate::pacer::bench(hz, cfg.spin_us, 0.4);
        let _ = writeln!(o, "\n== Timer ==");
        let _ = writeln!(o, "Loop asked {hz} Hz, measured {r:.0} Hz; lateness median {p50:.0} us, 99 % {p99:.0} us, worst {max:.0} us");
    }
    o.replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_runs_on_any_machine() {
        let cfg = Config::default();
        let r = report(Path::new("mecapad.toml"), &cfg, None, None);
        for section in ["== Configuration ==", "== ViGEmBus", "== HidHide ==", "== XInput", "== Timer =="] {
            assert!(r.contains(section), "missing {section}");
        }
        assert!(r.contains("mecaprecis"));
        assert!(windows_version().contains("build"));
    }
}
