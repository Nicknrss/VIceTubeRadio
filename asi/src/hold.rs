//! Holds the radio wheel open for the panel. The player lets go of d-pad left on our station and the game goes on seeing
//! it held, so the wheel and its slow motion stay while the controller moves in the panel; the other buttons and the right
//! stick (it picks stations) are kept from the game meanwhile. The triggers and the left stick stay the game's: driving.
//! Where: IGameInputReading::GetGamepadState, which the game itself calls. Every PC port hands it its input through
//! GameInput, so this covers every controller and every way a port reads it. That way in, and the layout below, are
//! from Bogdy Menu's pads.cpp (MIT, ByBogdy and the Kerosene contributors).
//!   IGameInput          slot 4 GetCurrentReading(kind, device, IGameInputReading**)
//!   IGameInputReading   slot 2 Release, slot 22 GetGamepadState(GameInputGamepadState*) -> bool
//! The hold ends by itself when pad.rs stops asking for it (HOLD_MS): nothing that goes wrong here can leave it stuck.
use crate::log;
use crate::probe::readable;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{VirtualAlloc, VirtualProtect, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_READWRITE};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// GameInputGamepadState
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Pad { buttons: u32, lt: f32, rt: f32, lx: f32, ly: f32, rx: f32, ry: f32 }
const LEFT: u32 = 0x100;
const KIND_GAMEPAD: u32 = 0x40000;
const SLOT_STATE: usize = 22;
const HOLD_MS: u64 = 400;

type State = unsafe extern "system" fn(*mut core::ffi::c_void, *mut Pad) -> bool;

/// Asked for until then (GetTickCount64).
static UNTIL: AtomicU64 = AtomicU64::new(0);
/// The player has let go of the d-pad since: from then on it is ours to hold.
static HELD: AtomicBool = AtomicBool::new(false);
/// Buttons the game does not see until they are let go: the one that closed the panel must not act in the game.
static SWALLOW: AtomicU32 = AtomicU32::new(0);
/// Buttons the game goes on seeing while the wheel is held for the player, besides the d-pad (WHEEL or none).
static ALLOW: AtomicU32 = AtomicU32::new(0);
/// The wheel's own: A turns the radio on and off, LB and RB go to the next station.
const WHEEL: u32 = 0x4 | 0x400 | 0x800;
/// When the game last asked for the controller.
static ASKED: AtomicU64 = AtomicU64::new(0);
/// When the right stick was last off its centre.
static STICK: AtomicU64 = AtomicU64::new(0);
const MOVED: f32 = 0.35;
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// The stub's jump target; the stub is never freed (another mod may have kept its address).
static TARGET: AtomicUsize = AtomicUsize::new(0);

fn now() -> u64 { unsafe { GetTickCount64() } }

/// What the game is told, from what the controller says. The right stick is always the game's: it picks the station in
/// the wheel (and turns the camera once the wheel is closed).
fn told(mut p: Pad, asked: bool, allow: u32, held: &AtomicBool, swallow: &AtomicU32) -> Pad {
    if asked {
        if p.buttons & LEFT == 0 { held.store(true, Relaxed); }
        // still held by hand: the wheel is the game's, with all its buttons
        p.buttons = if held.load(Relaxed) { LEFT | p.buttons & allow } else { p.buttons | LEFT };
    } else {
        let still = p.buttons & swallow.load(Relaxed);
        swallow.store(still, Relaxed);
        p.buttons &= !still;
    }
    p
}

unsafe extern "system" fn state(reading: *mut core::ffi::c_void, out: *mut Pad) -> bool {
    let f: State = std::mem::transmute(ORIGINAL.load(Acquire));
    let ok = f(reading, out);
    if ok && !out.is_null() {
        let t = now();
        ASKED.store(t, Relaxed);
        if (*out).rx.abs().max((*out).ry.abs()) > MOVED { STICK.store(t, Relaxed); }
        *out = told(*out, t < UNTIL.load(Relaxed), ALLOW.load(Relaxed), &HELD, &SWALLOW);
    }
    ok
}

/// The game asks for the controller through us: the wheel can be held.
pub fn ready() -> bool { ORIGINAL.load(Acquire) != 0 && now().saturating_sub(ASKED.load(Relaxed)) < 1000 }

/// The right stick is being moved, as the game reads it: any controller, also one XInput does not know.
pub fn stick() -> bool { now().saturating_sub(STICK.load(Relaxed)) < 100 }

/// The player is picking another station, the panel closed: the wheel's buttons are the game's.
pub fn allow(wheel: bool) { ALLOW.store(if wheel { WHEEL } else { 0 }, Relaxed); }

/// The panel is open: hold the wheel for a moment more. Asked for again on every reading (pad.rs).
pub fn ask() {
    let t = now();
    if t >= UNTIL.load(Relaxed) { HELD.store(false, Relaxed); }
    UNTIL.store(t + HOLD_MS, Relaxed);
}

/// The panel is closed. What is down now reaches the game once it is let go and pressed again.
pub fn end() {
    if UNTIL.load(Relaxed) == 0 { return; }
    SWALLOW.store(if HELD.load(Relaxed) { u32::MAX } else { 0 }, Relaxed);
    UNTIL.store(0, Relaxed);
    allow(false);
}

/// The game's own import of GameInputCreate, found by the DLL's name: ports clear the image's import directory once they
/// have bound it, but leave its entries. None: not there, or not bound.
unsafe fn game_input_create(base: usize) -> Option<usize> {
    let (thunk, size) = import_slot(base)?;
    let f = *((base + thunk as usize) as *const usize);
    (f != 0 && f >> 63 == 0 && !(base..base + size).contains(&f) && readable(f, 1)).then_some(f)
}

/// `readable`, over a range whose pages may differ (ports patch some of them).
unsafe fn all_readable(a: usize, n: usize) -> bool { (a..a + n).step_by(0x1000).all(|p| readable(p, 1)) && readable(a + n - 1, 1) }

/// (address table's RVA, image size)
unsafe fn import_slot(base: usize) -> Option<(u32, usize)> {
    let r32 = |a: usize| core::ptr::read_unaligned(a as *const u32);
    let nt = base + r32(base + 0x3c) as usize;
    let size = r32(nt + 0x50) as usize;
    let count = core::ptr::read_unaligned((nt + 6) as *const u16) as usize;
    let table = nt + 24 + core::ptr::read_unaligned((nt + 20) as *const u16) as usize;
    const NAME: &[u8] = b"gameinput.dll\0";
    for s in (0..count).map(|i| table + 40 * i) {
        let (len, at, flags) = (r32(s + 8) as usize, r32(s + 12) as usize, r32(s + 36));
        if flags & 0x2000_0000 != 0 || flags & 0x4000_0000 == 0 || at >= size { continue; } // readable data only
        let len = len.min(size - at);
        if !all_readable(base + at, len) { continue; }
        let d = std::slice::from_raw_parts((base + at) as *const u8, len);
        for i in (0..len.saturating_sub(NAME.len())).filter(|&i| d[i] | 32 == b'g' && d[i..i + NAME.len()].eq_ignore_ascii_case(NAME)) {
            let name = ((at + i) as u32).to_le_bytes();
            // the import entry: 20 bytes, the name at 12, the address table at 16
            for j in (12..len.saturating_sub(8)).step_by(4).filter(|&j| d[j..j + 4] == name) {
                let thunk = u32::from_le_bytes(d[j + 4..j + 8].try_into().ok()?);
                if thunk != 0 && (thunk as usize) < size - 8 { return Some((thunk, size)); }
            }
        }
    }
    None
}

unsafe fn put(slot: *mut usize, value: usize) -> bool {
    let mut old = 0;
    if VirtualProtect(slot as _, 8, PAGE_READWRITE, &mut old) == 0 { return false; }
    (*(slot as *const AtomicUsize)).store(value, SeqCst);
    VirtualProtect(slot as _, 8, old, &mut old);
    true
}

/// jmp [rip+0] ; the target. A stub of an earlier load of this DLL just passes calls on.
unsafe fn stub(target: usize) -> Option<usize> {
    let p = VirtualAlloc(std::ptr::null(), 0x2000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
    if p == 0 { return None; }
    // the code on one page, the target on the next: that one stays writable
    let code: [u8; 6] = [0xff, 0x25, 0xfa, 0x0f, 0, 0]; // 0x1000 - 6
    std::ptr::copy_nonoverlapping(code.as_ptr(), p as *mut u8, code.len());
    *((p + 0x1000) as *mut usize) = target;
    let mut old = 0;
    if VirtualProtect(p as _, 0x1000, PAGE_EXECUTE_READ, &mut old) == 0
        && VirtualProtect(p as _, 0x1000, PAGE_EXECUTE_READWRITE, &mut old) == 0 { return None; }
    FlushInstructionCache(GetCurrentProcess(), p as _, code.len());
    Some(p)
}

#[derive(Default)]
pub struct Install { input: usize, done: bool }

impl Install {
    /// Called now and then until it is in: a port has a gamepad reading to give only once it sees a controller.
    pub fn step(&mut self, image: usize) {
        if self.done || image == 0 { return; }
        unsafe {
            if self.input == 0 {
                let Some(create) = game_input_create(image) else {
                    self.done = true;
                    log("hold: the game's GameInput was not found: the radio wheel has to be held by hand");
                    return;
                };
                let create: unsafe extern "system" fn(*mut usize) -> i32 = std::mem::transmute(create);
                let rc = create(&mut self.input); // kept, never released
                if rc < 0 || !readable(self.input, 8) || !readable(*(self.input as *const usize), 40) {
                    (self.done, self.input) = (true, 0);
                    log(&format!("hold: GameInputCreate failed ({rc:#x}): the radio wheel has to be held by hand"));
                    return;
                }
            }
            let current: unsafe extern "system" fn(usize, u32, usize, *mut usize) -> i32 = std::mem::transmute(*(*(self.input as *const usize) as *const usize).add(4));
            let mut reading = 0usize;
            if current(self.input, KIND_GAMEPAD, 0, &mut reading) < 0 || !readable(reading, 8) { return; }
            let table = *(reading as *const usize) as *mut usize;
            if readable(table as usize, (SLOT_STATE + 1) * 8) {
                self.done = true;
                let slot = table.add(SLOT_STATE);
                ORIGINAL.store(*slot, Release);
                let ok = stub(state as *const () as usize).is_some_and(|s| { TARGET.store(s + 0x1000, SeqCst); put(slot, s) });
                if !ok { ORIGINAL.store(0, Release); }
                log(if ok { "hold: ready: the radio wheel stays open for the panel" } else { "hold: the game's controller reading could not be changed: the radio wheel has to be held by hand" });
            }
            let release: unsafe extern "system" fn(usize) -> u32 = std::mem::transmute(*table.add(2));
            release(reading);
        }
    }
}

/// Before the DLL goes: the stub passes calls straight on.
pub fn remove() {
    UNTIL.store(0, Relaxed);
    let t = TARGET.swap(0, SeqCst);
    if t == 0 { return; }
    unsafe { (*(t as *const AtomicUsize)).store(ORIGINAL.load(Acquire), SeqCst); }
    std::thread::sleep(std::time::Duration::from_millis(50)); // a call already in here comes back
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_stays_and_the_driving_too() {
        let (held, swallow) = (AtomicBool::new(false), AtomicU32::new(0));
        let all = Pad { buttons: 0, lt: 0.2, rt: 1.0, lx: -0.5, ly: 0.1, rx: 0.9, ry: -0.9 };
        let tell = |b: u32, asked: bool| told(Pad { buttons: b, ..all }, asked, 0, &held, &swallow);
        assert_eq!(tell(LEFT | 4, false), Pad { buttons: LEFT | 4, ..all }); // the panel closed: as it is
        assert_eq!(tell(LEFT | 4, true), Pad { buttons: LEFT | 4, ..all });      // held by hand
        assert_eq!(tell(0, true), Pad { buttons: LEFT, ..all }); // let go: still held, never a gap, and the stick is the game's
        assert_eq!(tell(LEFT | 0x200, true), Pad { buttons: LEFT, ..all }); // moving in the panel
        assert_eq!(told(Pad { buttons: 4 | 8 | 0x400, ..all }, true, WHEEL, &held, &swallow).buttons, LEFT | 4 | 0x400); // another station: the wheel's own
        swallow.store(u32::MAX, Relaxed); // closed with B (8)
        assert_eq!(tell(8, false).buttons, 0);
        assert_eq!(tell(8 | 1, false).buttons, 1); // another button is the game's
        assert_eq!(tell(0, false).buttons, 0);
        assert_eq!(tell(8, false).buttons, 8);
    }

    /// The whole way in, on a GameInput made here: found by name in an image, hooked, read, let go.
    #[test]
    fn hooks_a_reading() {
        #[repr(C)] struct Obj { table: *const usize }
        static mut READING_TABLE: [usize; 23] = [0; 23];
        static mut INPUT_TABLE: [usize; 5] = [0; 5];
        static mut READING: Obj = Obj { table: std::ptr::null() };
        static mut INPUT: Obj = Obj { table: std::ptr::null() };
        unsafe extern "system" fn release(_: usize) -> u32 { 1 }
        unsafe extern "system" fn get(_: *mut core::ffi::c_void, out: *mut Pad) -> bool { *out = Pad { buttons: 8, rt: 1.0, rx: 1.0, ..Default::default() }; true }
        unsafe extern "system" fn current(_: usize, kind: u32, _: usize, out: *mut usize) -> i32 { assert_eq!(kind, KIND_GAMEPAD); *out = &raw mut READING as usize; 0 }
        unsafe extern "system" fn create(out: *mut usize) -> i32 { *out = &raw mut INPUT as usize; 0 }
        unsafe {
            READING_TABLE[2] = release as *const () as usize; READING_TABLE[22] = get as *const () as usize;
            INPUT_TABLE[4] = current as *const () as usize;
            READING.table = &raw const READING_TABLE as *const usize; INPUT.table = &raw const INPUT_TABLE as *const usize;
            // an image: one data section with the name, the entry and the bound address
            let img = VirtualAlloc(std::ptr::null(), 0x3000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            let w32 = |o: usize, v: u32| *((img + o) as *mut u32) = v;
            w32(0x3c, 0x80); w32(0x80 + 0x50, 0x3000); *((img + 0x86) as *mut u16) = 1; *((img + 0x94) as *mut u16) = 0xf0;
            let s = 0x80 + 24 + 0xf0;
            w32(s + 8, 0x1000); w32(s + 12, 0x1000); w32(s + 36, 0x4000_0040);
            std::ptr::copy_nonoverlapping(b"GameInput.dll\0".as_ptr(), (img + 0x1105) as *mut u8, 14);
            w32(0x1200 + 12, 0x1105); w32(0x1200 + 16, 0x1300);
            *((img + 0x1300) as *mut usize) = create as *const () as usize;
            let mut i = Install::default();
            i.step(img);
            assert!(i.done && READING_TABLE[22] != get as *const () as usize);
            let call = || { let f: State = std::mem::transmute(READING_TABLE[22]); let mut p = Pad::default(); assert!(f(std::ptr::null_mut(), &mut p)); p };
            assert_eq!((call().buttons, call().rx), (8, 1.0));
            assert!(ready());
            ask();
            assert_eq!((call().buttons, call().rx, call().rt), (LEFT, 1.0, 1.0));
            assert!(stick());
            end();
            assert_eq!(call().buttons, 0); // B closed the panel: not for the game
            ask();
            remove();
            assert_eq!(call().buttons, 8);
        }
    }
}
