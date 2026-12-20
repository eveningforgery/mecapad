//! XInput, loaded at run time: reading the real pad (with the Guide button when the system DLL exports the
//! extended call), its USB identity, and its vibration motors.

use crate::win::wide;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gamepad {
    pub buttons: u16,
    pub lt: u8,
    pub rt: u8,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub packet: u32,
    pub pad: Gamepad,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CapsEx {
    kind: u8,
    sub_type: u8,
    flags: u16,
    pad: Gamepad,
    left_motor: u16,
    right_motor: u16,
    vendor_id: u16,
    product_id: u16,
    product_version: u16,
    unknown1: u16,
    unknown2: u32,
    // room to spare in case a later xinput writes a longer structure
    reserve: [u32; 8],
}

#[repr(C)]
struct Vibration {
    left: u16,
    right: u16,
}

type GetStateFn = unsafe extern "system" fn(u32, *mut State) -> u32;
type CapsExFn = unsafe extern "system" fn(u32, u32, u32, *mut CapsEx) -> u32;
type SetStateFn = unsafe extern "system" fn(u32, *const Vibration) -> u32;

pub const SLOTS: usize = 4;

#[derive(Clone, Copy)]
pub struct XInput {
    get_state: GetStateFn,
    caps_ex: Option<CapsExFn>,
    set_state: Option<SetStateFn>,
    /// The Guide button is reported (extended read available).
    pub has_guide: bool,
    pub dll: &'static str,
}

impl XInput {
    pub fn load() -> Option<XInput> {
        for dll in ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"] {
            unsafe {
                let h = LoadLibraryW(wide(dll).as_ptr());
                if h.is_null() {
                    continue;
                }
                let plain = GetProcAddress(h, c"XInputGetState".as_ptr() as *const u8);
                // ordinal 100 = XInputGetStateEx (same structure, plus the Guide button); ordinal 108 = XInputGetCapabilitiesEx
                let ex = if dll == "xinput9_1_0.dll" { None } else { GetProcAddress(h, 100usize as *const u8) };
                let caps = if dll == "xinput1_4.dll" { GetProcAddress(h, 108usize as *const u8) } else { None };
                let set = GetProcAddress(h, c"XInputSetState".as_ptr() as *const u8);
                let Some(get) = ex.or(plain) else { continue };
                return Some(XInput {
                    get_state: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetStateFn>(get),
                    caps_ex: caps.map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, CapsExFn>(f)),
                    set_state: set.map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, SetStateFn>(f)),
                    has_guide: ex.is_some(),
                    dll,
                });
            }
        }
        None
    }

    /// The state of a slot, or None when nothing is connected there.
    #[inline]
    pub fn read(&self, slot: u32) -> Option<State> {
        let mut s = State::default();
        (unsafe { (self.get_state)(slot, &mut s) } == 0).then_some(s)
    }

    /// Bit i set = slot i is connected.
    pub fn connected_mask(&self) -> u8 {
        (0..SLOTS as u32).fold(0u8, |m, i| if self.read(i).is_some() { m | 1 << i } else { m })
    }

    /// Real USB vendor/product id of the pad in a slot, when XInput can tell.
    pub fn ids(&self, slot: u32) -> Option<(u16, u16)> {
        let f = self.caps_ex?;
        let mut c = CapsEx::default();
        if unsafe { f(1, slot, 0, &mut c) } != 0 || (c.vendor_id == 0 && c.product_id == 0) {
            return None;
        }
        Some((c.vendor_id, c.product_id))
    }

    /// Drives the motors of a slot (0..255 each, as the virtual pad receives them).
    pub fn rumble(&self, slot: u32, large: u8, small: u8) {
        if let Some(f) = self.set_state {
            let v = Vibration { left: large as u16 * 257, right: small as u16 * 257 };
            unsafe { f(slot, &v) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_xinput() {
        assert_eq!(std::mem::size_of::<Gamepad>(), 12);
        assert_eq!(std::mem::size_of::<State>(), 16);
        assert!(std::mem::size_of::<CapsEx>() >= 32);
        assert_eq!(std::mem::offset_of!(CapsEx, vendor_id), 20);
    }

    #[test]
    fn loads_and_reads_without_a_pad() {
        let x = XInput::load().expect("xinput is part of Windows");
        // whatever is plugged in, the calls must be safe and consistent
        let mask = x.connected_mask();
        for i in 0..SLOTS as u32 {
            assert_eq!(x.read(i).is_some(), mask & (1 << i) != 0);
            let _ = x.ids(i);
        }
    }
}
