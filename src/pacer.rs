//! Paces a loop at a given period without keeping a core busy: sleeps on a high-resolution waitable timer until
//! shortly before the deadline, then (optionally) spins for the last stretch. Falls back to Sleep(1) + spin where
//! high-resolution timers are missing (before Windows 10 1803).

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::Threading::{
    CreateWaitableTimerExW, GetCurrentProcess, GetCurrentThread, SetProcessInformation, SetThreadPriority, SetWaitableTimer, Sleep,
    WaitForSingleObject, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, THREAD_PRIORITY_HIGHEST,
};

const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x2;
const TIMER_ALL_ACCESS: u32 = 0x1F0003;

/// Monotonic clock in performance-counter ticks.
#[inline]
pub fn now() -> i64 {
    let mut t = 0i64;
    unsafe { QueryPerformanceCounter(&mut t) };
    t
}

pub fn frequency() -> i64 {
    let mut f = 0i64;
    unsafe { QueryPerformanceFrequency(&mut f) };
    f.max(1)
}

pub struct Pacer {
    timer: HANDLE,
    freq: i64,
    /// Final stretch that is spun instead of slept, in ticks.
    pub spin_ticks: i64,
    faults: u32,
}

impl Pacer {
    pub fn new(spin_us: u32) -> Pacer {
        let freq = frequency();
        let timer = unsafe { CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS) };
        Pacer { timer, freq, spin_ticks: spin_us as i64 * freq / 1_000_000, faults: 0 }
    }

    pub fn high_res(&self) -> bool {
        !self.timer.is_null() && self.faults < 3
    }

    /// Waits until `target` (performance-counter ticks).
    pub fn wait_until(&mut self, target: i64) {
        let remain = target - now();
        // only sleep when there is more than ~50 µs to gain
        if remain > self.spin_ticks + self.freq / 20_000 {
            let sleep_ticks = remain - self.spin_ticks;
            if self.high_res() {
                let due: i64 = -(sleep_ticks * 10_000_000 / self.freq); // relative, 100 ns units
                if due < 0 {
                    let ok = unsafe { SetWaitableTimer(self.timer, &due, 0, None, std::ptr::null(), 0) != 0 && WaitForSingleObject(self.timer, 100) == 0 };
                    self.faults = if ok { 0 } else { self.faults + 1 };
                }
            } else if sleep_ticks > self.freq / 500 {
                unsafe { Sleep(1) };
            }
        }
        while now() < target {
            std::hint::spin_loop();
        }
    }
}

impl Drop for Pacer {
    fn drop(&mut self) {
        if !self.timer.is_null() {
            unsafe { CloseHandle(self.timer) };
        }
    }
}

/// Raises the calling thread's priority: the loop must not wait behind ordinary work.
pub fn raise_thread_priority() {
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
}

/// Opts the process out of Windows' power throttling. A program without a visible window is otherwise treated as
/// background work on Windows 11: its timers lose their resolution and its threads may be moved to efficiency cores.
pub fn disable_power_throttling() {
    const EXECUTION_SPEED: u32 = 0x1;
    const IGNORE_TIMER_RESOLUTION: u32 = 0x4;
    unsafe {
        for mask in [EXECUTION_SPEED | IGNORE_TIMER_RESOLUTION, EXECUTION_SPEED] {
            let state = PROCESS_POWER_THROTTLING_STATE { Version: 1, ControlMask: mask, StateMask: 0 };
            let size = std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32;
            if SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, &state as *const _ as *const _, size) != 0 {
                break; // the second mask is for Windows 10, which does not know the timer flag
            }
        }
    }
}

/// Measures what the pacer really achieves at a loop rate: (average rate in Hz, median lateness in µs, 99th
/// percentile lateness in µs, worst lateness in µs).
pub fn bench(loop_hz: u32, spin_us: u32, seconds: f64) -> (f64, f64, f64, f64) {
    let mut pacer = Pacer::new(spin_us);
    let freq = frequency();
    let period = freq / loop_hz.max(1) as i64;
    let start = now();
    let end = start + (seconds * freq as f64) as i64;
    let mut next = start;
    let mut late: Vec<f64> = Vec::with_capacity((loop_hz as f64 * seconds) as usize + 16);
    loop {
        next += period;
        let cur = now();
        if next < cur {
            next = cur;
        }
        pacer.wait_until(next);
        let t = now();
        late.push((t - next) as f64 * 1e6 / freq as f64);
        if t >= end {
            break;
        }
    }
    let elapsed = (now() - start) as f64 / freq as f64;
    let rate = late.len() as f64 / elapsed;
    late.sort_by(|a, b| a.total_cmp(b));
    let pick = |q: f64| late[((late.len() - 1) as f64 * q) as usize];
    (rate, pick(0.5), pick(0.99), pick(1.0))
}
