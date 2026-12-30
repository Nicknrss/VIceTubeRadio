//! Controller skip: hold d-pad left (the radio wheel) and press B for the music app's next song, X to go back (Circle and
//! Square on a DualSense or DualShock 4). Read straight from the controller, only while the game window is in front:
//! through XInput (as larp reads it), or, for those two, which are not XInput devices and which vodka reads over HID, from their HID
//! reports (hidpad.rs). link.rs acts on a press only while the game plays our station. `controller_skip = false` in
//! VIceTubeRadio.toml turns it off. While the wheel is open on our station in a car and VIceTubeRadio.exe runs, its panel
//! is open under the radios (struct Wheel): LT and RT move in it, X chooses (so it no longer goes back a song), Y goes to
//! the next tab, X held with LT or RT changes the song, Y held with them the volume. The game sees the buttons too (with the wheel open X and B do nothing there).

use crate::log;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Threading::WaitForSingleObject;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

// XINPUT_GAMEPAD wButtons (hidpad.rs reports a DualSense or DualShock 4 in the same layout)
pub(crate) const DPAD_LEFT: u16 = 0x0004;
pub(crate) const B: u16 = 0x2000;
pub(crate) const X: u16 = 0x4000;
pub(crate) const Y: u16 = 0x8000;
// two bits XInput leaves free: the triggers, pulled past TRIGGER
pub(crate) const LT: u16 = 0x0400;
pub(crate) const RT: u16 = 0x0800;
const TRIGGER: u8 = 80;
/// A press waits this long for link.rs (a busy tick can take a moment); older ones are dropped, never acted on late.
const FRESH: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(10);
/// An empty controller slot is slow to ask (XInput); empty ones are looked at this often.
const SCAN: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Skip { Next, Previous }

static STOP: AtomicBool = AtomicBool::new(false);
static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static PRESSES: Mutex<Vec<(Instant, Skip)>> = Mutex::new(Vec::new());

/// XINPUT_STATE
#[repr(C)]
#[derive(Default)]
struct State { packet: u32, buttons: u16, lt: u8, rt: u8, lx: i16, ly: i16, rx: i16, ry: i16 }
type GetState = unsafe extern "system" fn(u32, *mut State) -> u32;

fn presses() -> std::sync::MutexGuard<'static, Vec<(Instant, Skip)>> { PRESSES.lock().unwrap_or_else(|p| p.into_inner()) }

/// The presses waiting for link.rs, oldest first, with when each was made; each is handed out once.
pub fn take() -> Vec<(Instant, Skip)> {
    presses().drain(..).filter(|(t, _)| fresh(*t)).collect()
}

/// A press made at `t` may still be acted on (link.rs checks again right before it skips).
pub fn fresh(t: Instant) -> bool { t.elapsed() < FRESH }

/// A press is waiting (link.rs then ticks at once).
pub fn pending() -> bool { presses().iter().any(|(t, _)| fresh(*t)) }

pub fn start() {
    let mut t = match THREAD.lock() { Ok(t) => t, Err(_) => return };
    // an unload has begun (vi_link_stop): nothing new starts (checked under the lock stop() takes)
    if t.is_some() || crate::QUIT.load(Ordering::SeqCst) { return; }
    STOP.store(false, Ordering::SeqCst);
    match std::thread::Builder::new().name("VIceTubeRadio pad".into()).spawn(run) {
        Ok(h) => { *t = Some(h); }
        Err(e) => log(&format!("pad: thread spawn failed: {e}")),
    }
}

/// Stop the thread and wait for it (up to 5 s). true = gone.
pub fn stop() -> bool {
    STOP.store(true, Ordering::SeqCst);
    let h = match THREAD.lock() { Ok(mut t) => t.take(), Err(_) => return false };
    let Some(h) = h else { return true };
    use std::os::windows::io::AsRawHandle;
    if unsafe { WaitForSingleObject(h.as_raw_handle() as _, 5000) } != WAIT_OBJECT_0 {
        log("pad: thread did not stop within 5 s");
        if let Ok(mut t) = THREAD.lock() { *t = Some(h); }
        return false;
    }
    let _ = h.join();
    true
}

/// XInput, loaded here (no import of ours, so no load failure where it is missing); run() frees it when it ends.
fn xinput() -> Option<(HMODULE, GetState)> {
    for name in ["xinput1_4.dll", "xinput9_1_0.dll"] {
        let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let m = LoadLibraryW(w.as_ptr());
            if m.is_null() { continue; }
            if let Some(f) = GetProcAddress(m, b"XInputGetState\0".as_ptr()) {
                return Some((m, std::mem::transmute::<unsafe extern "system" fn() -> isize, GetState>(f)));
            }
            FreeLibrary(m);
        }
    }
    None
}

/// The foreground window belongs to this process (the game), so a press meant for another window is not taken.
fn game_in_front() -> bool {
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() { return false; }
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, &mut pid);
        pid == std::process::id()
    }
}

/// The skips a controller's new reading asks for: X / B pressed since the last one (`last`), with d-pad left held.
fn skips(last: u16, now: u16) -> impl Iterator<Item = Skip> {
    let down = now & !last;
    let held = now & DPAD_LEFT != 0;
    [(B, Skip::Next), (X, Skip::Previous)].into_iter().filter(move |&(bit, _)| held && down & bit != 0).map(|(_, s)| s)
}

/// Queues the skips a new reading asks for (only while the game window is in front).
fn note(last: u16, now: u16, front: bool) {
    if !front { return; }
    let new: Vec<Skip> = skips(last, now).collect();
    if new.is_empty() { return; }
    let mut p = presses();
    p.retain(|(t, _)| t.elapsed() < FRESH); // none taken (the link thread gone): no pile-up
    p.extend(new.into_iter().map(|s| (Instant::now(), s)));
}

/// The wheel held this long opens the panel: a tap of the d-pad changes the station and opens nothing.
const OPEN_AFTER: Duration = Duration::from_millis(180);
const REPEAT_AFTER: Duration = Duration::from_millis(420);
const REPEAT: Duration = Duration::from_millis(130);

/// What the controller does with the panel, from its readings. The words are the events of player::wheel.
#[derive(Default)]
struct Wheel {
    held: Option<Instant>, // the d-pad down since
    open: bool,
    panel: bool, // the app answered: X is the panel's
    /// X and Y: pressed since the panel opened, and whether a trigger was pulled with it (then letting go does nothing)
    x: Option<bool>,
    y: Option<bool>,
    /// The trigger pulled since the panel opened (one held before it, the gas, is the game's), and when it repeats
    trigger: Option<(u16, Instant)>,
}

impl Wheel {
    /// `ours`: the car radio is on our station and the game is in front.
    fn step(&mut self, last: u16, now: u16, ours: bool, t: Instant) -> Vec<&'static str> {
        let mut out = Vec::new();
        if now & DPAD_LEFT == 0 || !ours {
            if self.open { out.push("close"); }
            let held = if now & DPAD_LEFT == 0 { None } else { self.held.or(Some(t)) };
            *self = Wheel { held, ..Default::default() };
            return out;
        }
        let since = *self.held.get_or_insert(t);
        if !self.open {
            if t.duration_since(since) >= OPEN_AFTER { self.open = true; out.push("open"); }
            return out;
        }
        let (down, up) = (now & !last, last & !now);
        if down & X != 0 { self.x = Some(false); }
        if down & Y != 0 { self.y = Some(false); }
        let pulled = [LT, RT].into_iter().find(|b| down & b != 0);
        if let Some(b) = pulled { self.trigger = Some((b, t + REPEAT_AFTER)); }
        if let Some((b, due)) = self.trigger {
            if now & b == 0 { self.trigger = None; }
            else if pulled.is_some() || t >= due {
                let left = b == LT;
                if let Some(used) = &mut self.x {
                    if pulled.is_some() { out.push(if left { "previous" } else { "next" }); } // a song at a time
                    *used = true;
                } else if let Some(used) = &mut self.y {
                    out.push(if left { "quieter" } else { "louder" });
                    *used = true;
                } else { out.push(if left { "before" } else { "after" }); }
                if pulled.is_none() { self.trigger = Some((b, t + REPEAT)); }
            }
        }
        if up & X != 0 && self.x.take() == Some(false) { out.push("ok"); }
        if up & Y != 0 && self.y.take() == Some(false) { out.push("tab"); }
        out
    }
}

/// One controller's new reading: the panel's while it is open, a skip otherwise.
fn read(wheel: &mut Wheel, last: u16, now: u16, front: bool, sony: bool) {
    for what in wheel.step(last, now, front && crate::link::BY_RADIO.load(Ordering::Relaxed), Instant::now()) {
        let sent = crate::player::wheel(if what == "open" && sony { "open_sony" } else { what });
        if what == "open" {
            log(if sent { "pad: panel opened with the radio wheel" } else { "pad: no panel: VIceTubeRadio.exe is not open (X and B skip)" });
            wheel.panel = sent;
        }
    }
    note(last, if wheel.panel { now & !X } else { now }, front);
}

fn run() {
    let xi = xinput();
    match xi { Some(_) => log("pad: hold d-pad left (radio wheel) and press B = next song, X = previous; the wheel on our station opens the panel"),
               None => log("pad: XInput not found (a DualSense or DualShock 4 is still read over HID)") }
    log("pad: a DualSense or DualShock 4: hold d-pad left and press Circle = next song, Square = previous");
    let mut last = [0u16; 4];
    let mut wheels: [Wheel; 4] = Default::default();
    let mut hid_wheel = Wheel::default();
    let mut connected = [false; 4];
    // a DualSense or DualShock 4 is not an XInput device and vodka reads it over HID (hidpad.rs); read here only
    // while no XInput pad is connected, or a pad seen both ways would skip twice for one press
    let mut hid: Option<crate::hidpad::Hid> = None;
    let mut hid_last: Option<u16> = None; // None: the first reading is the baseline
    let mut hid_err = String::new();
    let mut next_scan = Instant::now();
    while !STOP.load(Ordering::SeqCst) {
        let scan = Instant::now() >= next_scan;
        if scan { next_scan = Instant::now() + SCAN; }
        let front = game_in_front();
        if let Some((_, get)) = xi {
            for i in 0..4 {
                if !connected[i] && !scan { continue; }
                let mut s = State::default();
                let ok = unsafe { get(i as u32, &mut s) } == 0;
                let now = if !ok { 0 } else { (s.buttons & !(LT | RT)) | if s.lt > TRIGGER { LT } else { 0 } | if s.rt > TRIGGER { RT } else { 0 } };
                if ok != connected[i] {
                    log(&format!("pad: controller {} {}", i + 1, if ok { "connected" } else { "gone" }));
                    connected[i] = ok;
                    // the first reading is the baseline: buttons already down then (held through a reconnect, or at
                    // start) are not new presses
                    last[i] = now;
                    if !ok { read(&mut wheels[i], 0, 0, front, false); }
                    continue;
                }
                read(&mut wheels[i], last[i], now, front, false);
                last[i] = now;
            }
        }
        if connected.iter().any(|&c| c) {
            if let Some(h) = hid.take() { log(&format!("pad: an XInput controller is connected; the {} is no longer read over HID", h.name())); }
        } else {
            if hid.is_none() && scan {
                match crate::hidpad::Hid::open() {
                    Ok(Some(h)) => { hid = Some(h); hid_last = None; hid_err.clear(); }
                    Ok(None) => hid_err.clear(),
                    Err(e) => if e != hid_err { log(&format!("pad: controller found but not readable: {e}")); hid_err = e; },
                }
            }
            if let Some(h) = hid.as_mut() {
                match h.poll() {
                    // nothing new still counts: what is held goes on repeating, and opens the panel
                    Ok(new) => if let Some(now) = new.or(hid_last) {
                        if let Some(prev) = hid_last { read(&mut hid_wheel, prev, now, front, true); }
                        hid_last = Some(now);
                    },
                    Err(()) => { log(&format!("pad: the {} is gone", h.name())); hid = None; read(&mut hid_wheel, 0, 0, front, true); }
                }
            }
        }
        std::thread::sleep(POLL);
    }
    if wheels.iter().chain([&hid_wheel]).any(|w| w.open) { crate::player::wheel("close"); }
    drop(hid); // cancels its pending read and closes the device before the DLL can be unloaded
    if let Some((module, _)) = xi { unsafe { FreeLibrary(module); } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_drives_the_panel() {
        const D: u16 = DPAD_LEFT;
        let t0 = Instant::now();
        let (mut w, mut last, mut ms) = (Wheel::default(), 0u16, 0u64);
        // readings of 10 ms, `n` of them
        let mut go = |now: u16, n: u32, ours: bool| {
            let mut out = Vec::new();
            for _ in 0..n { ms += 10; out.extend(w.step(last, now, ours, t0 + Duration::from_millis(ms))); last = now; }
            out.join(" ")
        };
        assert_eq!(go(D, 10, true), "");               // a tap: only the station
        assert_eq!(go(0, 1, true), "");
        assert_eq!(go(RT, 5, true), "");               // driving
        assert_eq!(go(D | RT, 100, true), "open");     // the gas held since before is not for the panel
        assert_eq!(go(D, 3, true), "");
        assert_eq!(go(D | RT, 3, true), "after");
        assert_eq!(go(D, 3, true), "");
        assert_eq!(go(D | LT, 60, true), "before before before"); // held: goes on
        assert_eq!(go(D, 1, true), "");
        assert_eq!(go(D | X, 5, true), "");
        assert_eq!(go(D, 1, true), "ok");
        assert_eq!(go(D | Y, 5, true), "");
        assert_eq!(go(D, 1, true), "tab");
        go(D | X, 2, true);
        assert_eq!(go(D | X | RT, 100, true), "next"); // one song, however long
        assert_eq!(go(D, 2, true), "");                // and nothing is chosen
        go(D | Y, 2, true);
        assert_eq!(go(D | Y | LT, 2, true), "quieter");
        assert_eq!(go(D, 2, true), "");
        assert_eq!(go(D, 1, false), "close");          // another station in the wheel, or another window
        assert_eq!(go(D, 1, true), "open");            // back on ours, still held
        assert_eq!(go(X, 1, true), "close");
        assert_eq!(go(0, 5, true), "");
    }

    #[test]
    fn x_and_b_skip_only_with_dpad_left_held() {
        let v = |last, now| skips(last, now).collect::<Vec<_>>();
        assert_eq!(v(0, X), vec![]);                                   // X alone: the game's
        assert_eq!(v(DPAD_LEFT, DPAD_LEFT | X), vec![Skip::Previous]);
        assert_eq!(v(DPAD_LEFT, DPAD_LEFT | B), vec![Skip::Next]);
        assert_eq!(v(0, DPAD_LEFT | X), vec![Skip::Previous]);             // both in the same poll
        assert_eq!(v(DPAD_LEFT | X, DPAD_LEFT | X), vec![]);           // held: once, not every poll
        assert_eq!(v(X, DPAD_LEFT | X), vec![]);                       // X first, then the wheel: not a new press
        assert_eq!(v(DPAD_LEFT, DPAD_LEFT | X | B), vec![Skip::Next, Skip::Previous]);
    }
}
