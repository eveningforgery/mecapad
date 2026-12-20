//! The session: reads the real pad through XInput, applies the profile, and feeds a virtual Xbox 360 pad
//! (ViGEmBus) while HidHide keeps the real pad out of the games' sight.
//!
//! Everything runs in one worker thread started by [`Bridge::start`]. The tray only talks to it through
//! [`Shared`]: a stop flag, a settings generation counter, and a status / notification box it is told to read
//! with a posted window message.

use crate::config::Config;
use crate::devices;
use crate::engine::{norm_axis, wire_axis, wire_trigger, StickEngine, TriggerEngine, Vec2};
use crate::hidhide::{self, HhError};
use crate::i18n::Msg;
use crate::pacer::{self, Pacer};
use crate::profile::{loop_hz, Profile};
use crate::xinput::{Gamepad, XInput, SLOTS};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Posted to the tray window whenever the status changed or a notification is waiting.
pub const WM_BRIDGE: u32 = WM_APP + 2;

/// Consecutive failed reads: the last state is held below this, the output is neutral above it...
const NEUTRAL_AFTER_MS: i64 = 50;
/// ...and the pad is considered unplugged after this.
const LOST_AFTER_MS: i64 = 400;

/// What the worker needs from the configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub profile_id: String,
    pub profile: Profile,
    pub output_hz: u32,
    pub read_hz: u32,
    pub rumble: bool,
    pub source_slot: i32,
    pub spin_us: u32,
    pub hide: bool,
    pub extra_devices: Vec<String>,
}

impl Settings {
    pub fn from_config(cfg: &Config) -> Settings {
        Settings {
            profile_id: cfg.profile.clone(),
            profile: cfg.resolve(&cfg.profile).unwrap_or_default(),
            output_hz: cfg.output_hz,
            read_hz: cfg.read_hz,
            rumble: cfg.rumble,
            source_slot: cfg.source_slot,
            spin_us: cfg.spin_us,
            hide: cfg.hidhide.enabled,
            extra_devices: cfg.hidhide.extra_devices.clone(),
        }
    }
}

/// A profile with its curves prepared: one call turns a pad state into the state the game receives.
pub struct Transform {
    left: StickEngine,
    right: StickEngine,
    lt: TriggerEngine,
    rt: TriggerEngine,
}

impl Transform {
    pub fn new(p: &Profile) -> Transform {
        Transform {
            left: StickEngine::new(&p.left),
            right: StickEngine::new(&p.right),
            lt: TriggerEngine::new(&p.left_trigger),
            rt: TriggerEngine::new(&p.right_trigger),
        }
    }

    /// Buttons are passed through; a stick or trigger left at its defaults keeps its exact raw value.
    pub fn apply(&self, g: &Gamepad) -> Gamepad {
        let mut o = *g;
        if !self.left.is_identity() {
            let v = self.left.apply(Vec2::new(norm_axis(g.lx), norm_axis(g.ly)));
            o.lx = wire_axis(v.x);
            o.ly = wire_axis(v.y);
        }
        if !self.right.is_identity() {
            let v = self.right.apply(Vec2::new(norm_axis(g.rx), norm_axis(g.ry)));
            o.rx = wire_axis(v.x);
            o.ry = wire_axis(v.y);
        }
        if !self.lt.is_identity() {
            o.lt = wire_trigger(self.lt.apply(g.lt as f64 / 255.0));
        }
        if !self.rt.is_identity() {
            o.rt = wire_trigger(self.rt.apply(g.rt as f64 / 255.0));
        }
        o
    }
}

fn to_virtual(g: &Gamepad) -> XGamepad {
    XGamepad {
        buttons: XButtons::from(g.buttons),
        left_trigger: g.lt,
        right_trigger: g.rt,
        thumb_lx: g.lx,
        thumb_ly: g.ly,
        thumb_rx: g.rx,
        thumb_ry: g.ry,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    /// No session: nothing is changed on the system.
    #[default]
    Idle,
    Starting,
    /// The virtual pad is fed from the real one.
    Active,
    /// The virtual pad exists (neutral) and waits for a real pad.
    WaitingPad,
    /// The last session could not start or stopped on an error.
    Error,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub phase: Phase,
    /// The real pad is hidden from games (HidHide applied).
    pub hidden: bool,
    pub pad_name: String,
    pub source_slot: i32,
    pub virtual_slot: i32,
    pub profile_id: String,
    pub output_hz: u32,
    /// Reports sent to the virtual pad / reads of the real pad / state changes of the real pad during the
    /// last full second.
    pub sent_per_s: u32,
    pub reads_per_s: u32,
    pub changes_per_s: u32,
    pub error: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

/// A notification for the user, shown by the tray in their language.
#[derive(Clone, Debug)]
pub struct Note {
    pub level: Level,
    pub msg: Msg,
    pub arg: String,
}

pub struct Shared {
    stop: AtomicBool,
    generation: AtomicU32,
    rescan: AtomicBool,
    settings: Mutex<Settings>,
    status: Mutex<Status>,
    notes: Mutex<Vec<Note>>,
    hwnd: AtomicIsize,
    /// XInput slot of the real pad for the vibration thread (-1 = none).
    rumble_slot: AtomicI32,
    rumble_on: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn new(settings: Settings, hwnd: isize) -> Shared {
        let status = Status { profile_id: settings.profile_id.clone(), output_hz: settings.output_hz, source_slot: -1, virtual_slot: -1, ..Status::default() };
        Shared {
            stop: AtomicBool::new(false),
            generation: AtomicU32::new(0),
            rescan: AtomicBool::new(false),
            settings: Mutex::new(settings),
            status: Mutex::new(status),
            notes: Mutex::new(Vec::new()),
            hwnd: AtomicIsize::new(hwnd),
            rumble_slot: AtomicI32::new(-1),
            rumble_on: AtomicBool::new(true),
        }
    }

    fn wake_ui(&self) {
        let h = self.hwnd.load(Relaxed);
        if h != 0 {
            unsafe { PostMessageW(h as _, WM_BRIDGE, 0, 0) };
        }
    }

    fn note(&self, level: Level, msg: Msg, arg: &str) {
        lock(&self.notes).push(Note { level, msg, arg: arg.to_string() });
        self.wake_ui();
    }

    fn status(&self, f: impl FnOnce(&mut Status)) {
        f(&mut lock(&self.status));
        self.wake_ui();
    }

    fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }
}

/// The tray's handle on the worker.
pub struct Bridge {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
    xinput: Option<XInput>,
}

impl Bridge {
    pub fn new(settings: Settings, hwnd: isize) -> Bridge {
        Bridge { shared: Arc::new(Shared::new(settings, hwnd)), worker: None, xinput: XInput::load() }
    }

    pub fn is_running(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }

    /// Starts a session (no effect when one is running).
    pub fn start(&mut self) {
        if self.is_running() {
            return;
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        let Some(xi) = self.xinput else {
            self.shared.status(|s| {
                s.phase = Phase::Error;
                s.error = "XInput missing".into();
            });
            self.shared.note(Level::Error, Msg::NoteNoXInput, "");
            return;
        };
        self.shared.stop.store(false, Relaxed);
        self.shared.status(|s| {
            s.phase = Phase::Starting;
            s.error.clear();
        });
        let shared = self.shared.clone();
        self.worker = std::thread::Builder::new().name("mecapad-bridge".into()).spawn(move || run(shared, xi)).ok();
    }

    /// Stops the session and waits until everything is put back (virtual pad removed, HidHide restored).
    pub fn stop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }

    /// New settings, applied by a running session without unplugging the virtual pad.
    pub fn update(&self, settings: Settings) {
        self.shared.status(|s| {
            s.profile_id = settings.profile_id.clone();
            s.output_hz = settings.output_hz;
        });
        *lock(&self.shared.settings) = settings;
        self.shared.generation.fetch_add(1, Relaxed);
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.status).clone()
    }

    pub fn take_notes(&self) -> Vec<Note> {
        std::mem::take(&mut *lock(&self.shared.notes))
    }

    /// Windows reported a device arriving or leaving: have the hidden list checked again.
    pub fn device_changed(&self) {
        self.shared.rescan.store(true, Relaxed);
    }
}

/// Thread body: one session, then whatever it changed is undone, however it ended.
fn run(shared: Arc<Shared>, xi: XInput) {
    crate::info!("Session starting");
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| session(&shared, &xi)));
    shared.rumble_slot.store(-1, Relaxed);
    let restore_error = match hidhide::restore() {
        Ok(_) => None,
        Err(e) => {
            crate::error!("HidHide could not be restored: {e}");
            shared.note(Level::Error, Msg::NoteRestoreFailed, &e.to_string());
            Some(e.to_string())
        }
    };
    let error = match outcome {
        Ok(Ok(())) => None,
        Ok(Err(e)) => Some(e),
        Err(_) => {
            shared.note(Level::Error, Msg::NoteSessionFailed, "internal error (see the log)");
            Some("internal error".to_string())
        }
    };
    let error = error.or(restore_error);
    crate::info!("Session ended{}", error.as_ref().map(|e| format!(" ({e})")).unwrap_or_default());
    shared.status(|s| {
        s.phase = if error.is_some() { Phase::Error } else { Phase::Idle };
        s.error = error.unwrap_or_default();
        s.hidden = false;
        s.source_slot = -1;
        s.virtual_slot = -1;
        s.sent_per_s = 0;
        s.reads_per_s = 0;
        s.changes_per_s = 0;
    });
}

/// Outcome of one pass over HidHide.
#[derive(Clone, Copy, Default)]
struct HideState {
    hidden: bool,
    /// The last problem reported, so the same balloon is not shown at every device change.
    reported: Option<Msg>,
    /// The last pass failed for a reason that may go away (HidHide held by another program): worth trying again.
    retry: bool,
}

fn report(shared: &Shared, hs: &mut HideState, level: Level, msg: Msg, arg: &str) {
    if hs.reported != Some(msg) {
        hs.reported = Some(msg);
        shared.note(level, msg, arg);
    }
}

/// Hides every real XInput pad present (plus the extra devices of the configuration). Additive and safe to
/// repeat: entries that are already there are left alone.
fn hide_pass(shared: &Shared, xi: &XInput, st: &Settings, source: Option<u32>, mut hs: HideState) -> HideState {
    hs.retry = false;
    let pads = devices::xinput_pads();
    let ids = source.and_then(|s| xi.ids(s));
    let mut list = devices::hide_plan(&pads, ids);
    for d in &st.extra_devices {
        if !d.trim().is_empty() && !list.iter().any(|x| x.eq_ignore_ascii_case(d)) {
            list.push(d.trim().to_string());
        }
    }
    if let Some(name) = pads.iter().find(|p| !p.is_virtual).map(|p| p.name()) {
        shared.status(|s| s.pad_name = name);
    }
    if list.is_empty() {
        if source.is_some() {
            crate::warn!("A pad answers in XInput but its device nodes were not found: nothing to hide");
            report(shared, &mut hs, Level::Warn, Msg::NoteNoPadNodes, "");
        }
        return hs;
    }
    match hidhide::apply(&list) {
        Ok(a) => {
            hs.hidden = true;
            if a.inverse {
                crate::warn!("HidHide runs in inverse mode");
                report(shared, &mut hs, Level::Warn, Msg::NoteHidHideInverse, "");
            } else {
                hs.reported = None;
            }
        }
        Err(HhError::NotInstalled) => {
            crate::warn!("HidHide is not installed: the real pad stays visible");
            report(shared, &mut hs, Level::Warn, Msg::NoteNoHidHide, "");
        }
        Err(e @ HhError::Busy(_)) => {
            if hs.reported != Some(Msg::NoteHidHideBusy) {
                crate::warn!("{e}");
            }
            hs.retry = true;
            report(shared, &mut hs, Level::Warn, Msg::NoteHidHideBusy, "");
        }
        Err(e) => {
            if hs.reported != Some(Msg::NoteHidHideError) {
                crate::error!("{e}");
            }
            hs.retry = true;
            report(shared, &mut hs, Level::Error, Msg::NoteHidHideError, &e.to_string());
        }
    }
    hs
}

/// The slot the real pad is read from: the configured one, or the first connected slot that is not ours.
fn pick_source(xi: &XInput, virtual_slot: Option<u32>, wanted: i32) -> Option<u32> {
    if (0..SLOTS as i32).contains(&wanted) {
        let w = wanted as u32;
        return (Some(w) != virtual_slot && xi.read(w).is_some()).then_some(w);
    }
    (0..SLOTS as u32).find(|&i| Some(i) != virtual_slot && xi.read(i).is_some())
}

/// The XInput slot our virtual pad landed in: the slot that appeared after it was plugged in.
fn find_virtual_slot(shared: &Shared, xi: &XInput, before: u8, target: &mut Xbox360Wired<Client>) -> Option<u32> {
    let deadline = Instant::now() + Duration::from_secs(4);
    let id = TargetId::XBOX360_WIRED;
    while Instant::now() < deadline && !shared.stop.load(Relaxed) {
        let new = xi.connected_mask() & !before;
        if new.count_ones() == 1 {
            return Some(new.trailing_zeros());
        }
        if new.count_ones() > 1 {
            // a real pad arrived at the same moment: ours is the one with the virtual pad's identity
            let ours: Vec<u32> = (0..SLOTS as u32).filter(|&i| new & (1 << i) != 0 && xi.ids(i) == Some((id.vendor, id.product))).collect();
            if ours.len() == 1 {
                return Some(ours[0]);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    // last resort: what the bus driver says
    target.get_user_index().ok().filter(|&i| i < SLOTS as u32 && before & (1 << i) == 0 && xi.read(i).is_some())
}

/// What a run of the loop did in total.
#[derive(Clone, Copy, Debug, Default)]
pub struct Totals {
    pub seconds: f64,
    pub reads: u64,
    pub changes: u64,
    pub sends: u64,
}

fn rate_text(hz: u32) -> String {
    if hz == 0 {
        "automatic".to_string()
    } else {
        format!("{hz} Hz")
    }
}

fn session(shared: &Arc<Shared>, xi: &XInput) -> Result<(), String> {
    // the counter first: a change made while the session starts is then picked up by the loop
    let generation = shared.generation.load(Relaxed);
    let st = shared.settings();
    shared.rumble_on.store(st.rumble, Relaxed);
    pacer::raise_thread_priority();

    // 1. the bus first: without it nothing is touched
    let client = match Client::connect() {
        Ok(c) => c,
        Err(vigem_client::Error::BusNotFound) => {
            crate::error!("ViGEmBus is not installed");
            shared.note(Level::Error, Msg::NoteNoVigem, "");
            return Err("ViGEmBus not installed".into());
        }
        Err(e) => {
            crate::error!("ViGEmBus: {e}");
            shared.note(Level::Error, Msg::NoteVigemError, &e.to_string());
            return Err(format!("ViGEmBus: {e}"));
        }
    };

    // 2. hide the real pad before the virtual one shows up
    let before = xi.connected_mask();
    let first = (0..SLOTS as u32).find(|&i| before & (1 << i) != 0);
    for i in 0..SLOTS as u32 {
        if before & (1 << i) != 0 {
            crate::info!("XInput slot {i} before the session: {}", xi.ids(i).map(|(v, p)| format!("{v:04X}:{p:04X}")).unwrap_or_else(|| "unknown ids".into()));
        }
    }
    let mut hide = HideState::default();
    if st.hide {
        hide = hide_pass(shared, xi, &st, first, hide);
    } else {
        crate::warn!("Hiding is turned off in the configuration: games will see the real pad too");
    }
    shared.status(|s| s.hidden = hide.hidden);

    // 3. the virtual pad
    let fail = |what: &str, e: vigem_client::Error| {
        crate::error!("Virtual pad, {what}: {e}");
        shared.note(Level::Error, Msg::NoteVigemError, &e.to_string());
        format!("virtual pad: {e}")
    };
    let mut target = Xbox360Wired::new(client, TargetId::XBOX360_WIRED);
    target.plugin().map_err(|e| fail("plug in", e))?;
    target.wait_ready().map_err(|e| fail("wait until ready", e))?;
    let Some(vslot) = find_virtual_slot(shared, xi, before, &mut target) else {
        let _ = target.unplug();
        if shared.stop.load(Relaxed) {
            return Ok(());
        }
        crate::error!("The virtual pad did not appear in XInput (slots before: {before:04b}, now: {:04b})", xi.connected_mask());
        shared.note(Level::Error, Msg::NoteNoVirtualSlot, "");
        return Err("virtual pad not visible in XInput".into());
    };
    crate::info!("Virtual Xbox 360 pad plugged in, XInput slot {vslot}");
    shared.status(|s| s.virtual_slot = vslot as i32);

    // vibration: the game drives the virtual pad's motors, we repeat that on the real pad
    match target.request_notification() {
        Ok(req) => {
            let (sh, x) = (shared.clone(), *xi);
            req.spawn_thread(move |_, n| {
                let slot = sh.rumble_slot.load(Relaxed);
                if slot >= 0 && sh.rumble_on.load(Relaxed) {
                    x.rumble(slot as u32, n.large_motor, n.small_motor);
                }
            });
        }
        Err(e) => crate::warn!("Vibration is not forwarded: {e}"),
    }

    let mut sink = |_: Option<&Gamepad>, g: &XGamepad| target.update(g).map_err(|e| e.to_string());
    let result = pump(shared, xi, st, generation, Some(vslot), hide, &mut sink);

    // sticks centred, virtual pad unplugged (HidHide is restored by the caller)
    let _ = target.update(&XGamepad::default());
    if let Err(e) = target.unplug() {
        crate::warn!("Unplugging the virtual pad: {e}");
    }
    drop(target);
    result.map(|t| crate::info!("{:.0} s: {} reads, {} changes from the pad, {} reports sent", t.seconds, t.reads, t.changes, t.sends))
}

/// Where the loop sends its result: the raw state of the real pad (None while there is none) and what the
/// profile made of it.
type Sink<'a> = dyn FnMut(Option<&Gamepad>, &XGamepad) -> Result<(), String> + 'a;

/// The loop: read the real pad, apply the profile, hand the result (and the raw state it comes from) to `sink`,
/// at the pace asked.
/// `vslot` is the XInput slot of our own virtual pad (never read), None when there is none (dry run).
fn pump(
    shared: &Arc<Shared>,
    xi: &XInput,
    mut st: Settings,
    mut generation: u32,
    vslot: Option<u32>,
    mut hide: HideState,
    sink: &mut Sink,
) -> Result<Totals, String> {
    let freq = pacer::frequency();
    let mut pace = Pacer::new(st.spin_us);
    let mut transform = Transform::new(&st.profile);
    let mut period = freq / loop_hz(st.read_hz) as i64;
    let mut out_period = if st.output_hz > 0 { freq / st.output_hz as i64 } else { 0 };
    crate::info!(
        "Profile \"{}\" ({}), read {} Hz, output {}, timer: {}",
        st.profile_id,
        st.profile.summary(),
        st.read_hz,
        rate_text(st.output_hz),
        if pace.high_res() { "high resolution" } else { "Sleep fallback" }
    );

    let mut source = pick_source(xi, vslot, st.source_slot);
    shared.rumble_slot.store(source.map_or(-1, |s| s as i32), Relaxed);
    shared.status(|s| {
        s.phase = if source.is_some() { Phase::Active } else { Phase::WaitingPad };
        s.source_slot = source.map_or(-1, |x| x as i32);
    });
    match source {
        Some(s) => {
            crate::info!("Reading the real pad in XInput slot {s}");
            shared.note(Level::Info, Msg::NoteActive, &st.profile_id);
        }
        None => {
            crate::warn!("No real pad connected yet");
            shared.note(Level::Warn, Msg::NoteWaitingPad, "");
        }
    }

    let neutral = XGamepad::default();
    let mut last_raw: Option<Gamepad> = None;
    let mut out = neutral;
    let mut last_sent: Option<XGamepad> = None;
    let mut fail_since = 0i64;
    let mut last_scan = 0i64;
    let started = pacer::now();
    let mut next = started;
    let mut next_out = started;
    let (mut second, mut sends, mut reads, mut changes) = (started, 0u32, 0u32, 0u32);
    let mut totals = Totals::default();
    let mut submit_errors = 0u32;
    let mut housekeeping = started;
    let mut rescan_at = 0i64;
    let mut last_hide_pass = started;
    let mut hide_job: Option<JoinHandle<HideState>> = None;
    let mut result = Ok(());

    while !shared.stop.load(Relaxed) {
        let now = pacer::now();
        if now >= next {
            next += period;
            if next <= now {
                next = now + period; // never a burst to catch up
            }
        }

        // settings changed from the tray
        let g = shared.generation.load(Relaxed);
        if g != generation {
            generation = g;
            let new = shared.settings();
            transform = Transform::new(&new.profile);
            period = freq / loop_hz(new.read_hz) as i64;
            out_period = if new.output_hz > 0 { freq / new.output_hz as i64 } else { 0 };
            next_out = now;
            pace.spin_ticks = new.spin_us as i64 * freq / 1_000_000;
            last_raw = None;
            shared.rumble_on.store(new.rumble, Relaxed);
            if !new.rumble {
                if let Some(s) = source {
                    xi.rumble(s, 0, 0);
                }
            }
            if new.hide && (!st.hide || new.extra_devices != st.extra_devices) {
                rescan_at = now;
            }
            if new.source_slot != st.source_slot {
                source = None;
                last_scan = 0;
                shared.rumble_slot.store(-1, Relaxed);
            }
            crate::info!("Settings updated: profile \"{}\" ({}), read {} Hz, output {}", new.profile_id, new.profile.summary(), new.read_hz, rate_text(new.output_hz));
            st = new;
        }

        // read the real pad
        match source {
            Some(slot) => match xi.read(slot) {
                Some(s) => {
                    fail_since = 0;
                    reads += 1;
                    if last_raw != Some(s.pad) {
                        // the engine is a pure function of the input: nothing is recomputed while the pad does not move
                        if last_raw.is_some() {
                            changes += 1;
                        }
                        out = to_virtual(&transform.apply(&s.pad));
                        last_raw = Some(s.pad);
                    }
                }
                None => {
                    if fail_since == 0 {
                        fail_since = now;
                    }
                    let ms = (now - fail_since) * 1000 / freq;
                    if ms >= LOST_AFTER_MS {
                        crate::warn!("The real pad (slot {slot}) no longer answers: output kept neutral until it is back");
                        source = None;
                        fail_since = 0;
                        last_raw = None;
                        out = neutral;
                        shared.rumble_slot.store(-1, Relaxed);
                        shared.status(|s| {
                            s.phase = Phase::WaitingPad;
                            s.source_slot = -1;
                        });
                        shared.note(Level::Warn, Msg::NoteWaitingPad, "");
                    } else if ms >= NEUTRAL_AFTER_MS {
                        last_raw = None;
                        out = neutral;
                    }
                }
            },
            None => {
                if now - last_scan >= freq / 4 {
                    last_scan = now;
                    if let Some(s) = pick_source(xi, vslot, st.source_slot) {
                        crate::info!("Reading the real pad in XInput slot {s}");
                        source = Some(s);
                        fail_since = 0;
                        shared.rumble_slot.store(s as i32, Relaxed);
                        shared.status(|x| {
                            x.phase = Phase::Active;
                            x.source_slot = s as i32;
                        });
                        shared.note(Level::Info, Msg::NotePadBack, "");
                        rescan_at = now; // a pad that was not there before has nodes to hide
                    }
                }
            }
        }

        // send: automatic = whenever the state differs from the last one sent; fixed rate = at every deadline
        let due = match last_sent {
            None => true,
            Some(prev) if out_period == 0 || source.is_none() => prev != out,
            Some(_) => now >= next_out,
        };
        if due {
            if out_period > 0 {
                next_out += out_period;
                if next_out <= now {
                    next_out = now + out_period; // absolute deadlines, never a burst
                }
            }
            match sink(last_raw.as_ref(), &out) {
                Ok(()) => {
                    last_sent = Some(out);
                    sends += 1;
                    submit_errors = 0;
                }
                Err(e) => {
                    submit_errors += 1;
                    if submit_errors == 1 {
                        crate::warn!("The virtual pad refused a report: {e}");
                    }
                    if submit_errors > 4000 {
                        crate::error!("The virtual pad no longer accepts reports: {e}");
                        shared.note(Level::Error, Msg::NoteSessionFailed, &e);
                        result = Err(format!("virtual pad: {e}"));
                        break;
                    }
                }
            }
        }

        // once a second: the rates really achieved (read by the tray when it builds the report)
        if now - second >= freq {
            {
                let mut status = lock(&shared.status);
                status.sent_per_s = sends;
                status.reads_per_s = reads;
                status.changes_per_s = changes;
            }
            totals.sends += sends as u64;
            totals.reads += reads as u64;
            totals.changes += changes as u64;
            second = now;
            sends = 0;
            reads = 0;
            changes = 0;
        }

        // ten times a second: device changes and the result of a hiding pass
        if now - housekeeping >= freq / 10 {
            housekeeping = now;
            if shared.rescan.swap(false, Relaxed) && st.hide {
                rescan_at = now + freq * 3 / 10; // let Windows finish creating the nodes
            }
            if hide_job.as_ref().is_some_and(|j| j.is_finished()) {
                if let Some(Ok(hs)) = hide_job.take().map(|j| j.join()) {
                    hide = hs;
                    shared.status(|s| s.hidden = hs.hidden);
                }
            }
            if hide.retry && rescan_at == 0 && hide_job.is_none() && now - last_hide_pass >= freq * 3 {
                rescan_at = now; // HidHide was held by another program: try again every few seconds
            }
            if rescan_at != 0 && now >= rescan_at && hide_job.is_none() && st.hide && vslot.is_some() {
                rescan_at = 0;
                last_hide_pass = now;
                // device enumeration takes milliseconds: never in this loop
                let (sh, x, s, src, hs) = (shared.clone(), *xi, st.clone(), source, hide);
                hide_job = std::thread::Builder::new().name("mecapad-hide".into()).spawn(move || hide_pass(&sh, &x, &s, src, hs)).ok();
            }
        }

        let wake = if source.is_none() {
            now + freq / 50
        } else if out_period > 0 {
            next_out // fixed rate: the pad is read at the moment its report goes out
        } else {
            next
        };
        pace.wait_until(wake);
    }

    shared.rumble_slot.store(-1, Relaxed);
    if let Some(s) = source {
        xi.rumble(s, 0, 0);
    }
    if let Some(j) = hide_job.take() {
        let _ = j.join();
    }
    totals.sends += sends as u64;
    totals.reads += reads as u64;
    totals.changes += changes as u64;
    totals.seconds = (pacer::now() - started) as f64 / freq as f64;
    result.map(|_| totals)
}

/// A session without the drivers: reads the real pad and applies the profile, sending the result nowhere, and
/// tells what it measured. Nothing on the system is changed. Two parts: the pad itself (automatic mode, to see
/// how often and how finely it really reports), then the pacing of the fixed output rate if one is configured.
pub fn dry_run(settings: Settings, seconds: f64) -> Result<String, String> {
    use std::collections::BTreeSet;
    use std::fmt::Write;
    let xi = XInput::load().ok_or("XInput could not be loaded")?;
    let mut st = settings;
    st.hide = false;
    st.rumble = false;
    let virtual_id = (TargetId::XBOX360_WIRED.vendor, TargetId::XBOX360_WIRED.product);
    if st.source_slot < 0 {
        // a virtual pad of a running MecaPad (or of another tool) is not what we want to measure
        if let Some(real) = (0..SLOTS as u32).find(|&i| xi.read(i).is_some() && xi.ids(i) != Some(virtual_id)) {
            st.source_slot = real as i32;
        }
    }
    let Some(slot) = pick_source(&xi, None, st.source_slot) else {
        return Err("No pad answers in XInput. Plug the pad in and try again.".into());
    };
    let ids = xi.ids(slot).map(|(v, p)| format!("{v:04X}:{p:04X}")).unwrap_or_else(|| "ids unknown".into());
    let freq = pacer::frequency() as f64;
    pacer::raise_thread_priority();
    let run = |st: &Settings, secs: f64, sink: &mut Sink| {
        let shared = Arc::new(Shared::new(st.clone(), 0));
        let stopper = {
            let sh = shared.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs_f64(secs));
                sh.stop.store(true, Relaxed);
            })
        };
        let totals = pump(&shared, &xi, st.clone(), 0, None, HideState::default(), sink);
        let _ = stopper.join();
        totals
    };

    let mut o = String::new();
    let _ = writeln!(o, "Dry run - nothing was changed on the system (no virtual pad, HidHide untouched)");
    let _ = writeln!(o, "Real pad : XInput slot {slot} ({ids})");
    let _ = writeln!(o, "Profile  : {} ({})", st.profile_id, st.profile.summary());

    // 1. the pad itself: every change is taken as it comes
    let auto = Settings { output_hz: 0, read_hz: 1000, ..st.clone() };
    let (mut raw_x, mut out_x) = (BTreeSet::new(), BTreeSet::new());
    let t = run(&auto, seconds, &mut |raw, g| {
        if let Some(r) = raw {
            raw_x.insert(r.lx);
            out_x.insert(g.thumb_lx);
        }
        Ok(())
    })?;
    let secs = t.seconds.max(0.001);
    let _ = writeln!(o, "\n1) The pad itself, {:.1} s (keep the left stick moving in circles during this part)", t.seconds);
    let _ = writeln!(o, "   reads               : {:.0} per second", t.reads as f64 / secs);
    let _ = writeln!(o, "   changes from the pad: {:.0} per second  (with a stick moving, this is how often the pad really reports)", t.changes as f64 / secs);
    let _ = writeln!(o, "   left stick, X axis  : {} different raw values seen, {} after the profile", raw_x.len(), out_x.len());

    // 2. the fixed output rate, if any: how regular it is on this PC
    if st.output_hz > 0 {
        let mut times: Vec<i64> = Vec::new();
        let t = run(&st, 2.0, &mut |_, _| {
            times.push(pacer::now());
            Ok(())
        })?;
        let mut gaps: Vec<f64> = times.windows(2).map(|w| (w[1] - w[0]) as f64 * 1000.0 / freq).collect();
        gaps.sort_by(|a, b| a.total_cmp(b));
        let pick = |q: f64| if gaps.is_empty() { 0.0 } else { gaps[((gaps.len() - 1) as f64 * q) as usize] };
        let _ = writeln!(o, "\n2) Output at {}, {:.1} s", rate_text(st.output_hz), t.seconds);
        let _ = writeln!(o, "   reports produced    : {:.1} per second", t.sends as f64 / t.seconds.max(0.001));
        let _ = writeln!(o, "   time between reports: median {:.2} ms, 99 % under {:.2} ms, longest {:.2} ms", pick(0.5), pick(0.99), pick(1.0));
    } else {
        let _ = writeln!(o, "\n2) Output is automatic: every change above is sent at once ({:.0} reports per second during part 1)", t.sends as f64 / secs);
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::presets;
    use std::collections::BTreeSet;

    fn preset(id: &str) -> Profile {
        presets().into_iter().find(|p| p.id == id).unwrap().profile
    }

    fn pad(lx: i16, ly: i16) -> Gamepad {
        Gamepad { buttons: 0x1000, lt: 128, rt: 255, lx, ly, rx: 1234, ry: -4321 }
    }

    #[test]
    fn native_profile_changes_nothing() {
        let t = Transform::new(&preset("native"));
        for (x, y) in [(0, 0), (1, -1), (32767, -32768), (-12345, 23456), (257, 31000)] {
            let g = pad(x, y);
            assert_eq!(t.apply(&g), g);
        }
    }

    #[test]
    fn mecaprecis_left_stick() {
        let t = Transform::new(&preset("mecaprecis"));
        // centre and anything inside the 6 % cross stay at zero, on each axis separately
        assert_eq!((t.apply(&pad(0, 0)).lx, t.apply(&pad(0, 0)).ly), (0, 0));
        let inside = (0.05 * 32767.0) as i16;
        assert_eq!((t.apply(&pad(inside, 0)).lx, t.apply(&pad(0, -inside)).ly), (0, 0));
        // on a diagonal the square gate first stretches the circle to the square (x 1.41): 4 % stays inside
        let diagonal = (0.04 * 32767.0) as i16;
        let d = t.apply(&pad(diagonal, -diagonal));
        assert_eq!((d.lx, d.ly), (0, 0));
        let o = t.apply(&pad(inside, 20000));
        assert_eq!(o.lx, 0, "the cross keeps a straight line straight");
        assert!(o.ly > 0);
        // just outside the dead zone the anti dead zone already gives about 6 %
        let just = t.apply(&pad((0.07 * 32767.0) as i16, 0)).lx as f64 / 32767.0;
        assert!((0.05..0.09).contains(&just), "{just}");
        // full travel reaches full output, corners included (square gate)
        assert_eq!(t.apply(&pad(32767, 0)).lx, 32767);
        assert_eq!(t.apply(&pad(-32768, 0)).lx, -32768);
        let corner = t.apply(&pad(23170, 23170));
        assert_eq!((corner.lx, corner.ly), (32767, 32767));
        // right stick and buttons untouched, triggers follow the 0.9 curve
        let g = pad(1000, 1000);
        let o = t.apply(&g);
        assert_eq!((o.rx, o.ry, o.buttons), (g.rx, g.ry, g.buttons));
        assert_eq!(o.rt, 255);
        assert!(o.lt > 128, "a 0.9 exponent reacts a little earlier: {}", o.lt);
    }

    #[test]
    fn mecaprecis_is_eight_bit() {
        let t = Transform::new(&preset("mecaprecis"));
        let mut seen = BTreeSet::new();
        for x in (-32768i32..=32767).step_by(7) {
            seen.insert(t.apply(&pad(x as i16, 0)).lx);
        }
        assert!(seen.len() <= 256, "{} positions", seen.len());
        assert!(seen.len() > 200, "{} positions", seen.len());
        // every value sits on the 8-bit grid: k/128 below zero, k/127 above
        for v in seen {
            let grid = if v < 0 { v as f64 / 32768.0 * 128.0 } else { v as f64 / 32767.0 * 127.0 };
            assert!((grid - grid.round()).abs() < 0.01, "{v} is off the grid");
        }
    }

    #[test]
    fn settings_follow_the_configuration() {
        let cfg = Config::default();
        let s = Settings::from_config(&cfg);
        assert_eq!((s.profile_id.as_str(), s.output_hz, s.read_hz, s.hide), ("mecaprecis", 250, 1000, true));
        assert_eq!(s.profile, preset("mecaprecis"));
    }

    #[test]
    fn virtual_report_layout() {
        let g = Gamepad { buttons: 0x0401, lt: 1, rt: 2, lx: 3, ly: -4, rx: 5, ry: -6 };
        let x = to_virtual(&g);
        assert_eq!(u16::from(x.buttons), 0x0401);
        assert_eq!((x.left_trigger, x.right_trigger, x.thumb_lx, x.thumb_ly, x.thumb_rx, x.thumb_ry), (1, 2, 3, -4, 5, -6));
    }
}
