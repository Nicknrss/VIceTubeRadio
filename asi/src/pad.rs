//! Controller skip: hold d-pad left (the radio wheel) and press B for the music app's next song, X to go back (Circle and
//! Square on a DualSense or DualShock 4). Read straight from the controller, only while the game window is in front:
//! through XInput (as larp reads it), or, for those two, which are not XInput devices and which vodka reads over HID, from their HID
//! reports (hidpad.rs). link.rs acts on a press only while the game plays our station. `controller_skip = false` in
//! VIceTubeRadio.toml turns it off. While the wheel is open on our station in a car and VIceTubeRadio.exe runs, its panel
//! is open under the radios (struct Wheel). Let go of the d-pad and hold.rs keeps the wheel open for the game: the d-pad
//! then moves in the panel, A chooses, B goes back and closes. The triggers and the left stick go on driving, and the right
//! stick stays the game's: it picks another station, or none, in the wheel; the panel then closes and the wheel stays until
//! the stick rests for a moment (AWAY), or B, with A, LB and RB the game's again. They are too for as long as the
//! d-pad is held by hand: A turns the radio off. Where hold.rs cannot (`hold_wheel = false`, or no way in), the wheel is held by hand as before: LT and RT
//! move, X chooses, Y goes to the next tab, X held with LT or RT changes the song, Y held with them the volume.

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
pub(crate) const UP: u16 = 0x0001;
pub(crate) const DOWN: u16 = 0x0002;
pub(crate) const DPAD_LEFT: u16 = 0x0004;
pub(crate) const RIGHT: u16 = 0x0008;
pub(crate) const START: u16 = 0x0010;
pub(crate) const LB: u16 = 0x0100;
pub(crate) const RB: u16 = 0x0200;
pub(crate) const A: u16 = 0x1000;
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

/// `hold_wheel` in VIceTubeRadio.toml.
pub static HOLD: AtomicBool = AtomicBool::new(true);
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
/// The app shows its panel within this, or it is taken as closed.
const SHOWN: Duration = Duration::from_millis(1500);
/// The game's radio is asked for four times a second, and changes for a moment while the wheel moves.
const LOST: Duration = Duration::from_millis(700);
/// On another station of the wheel held for the player: it closes this long after the right stick last moved.
const AWAY: Duration = Duration::from_millis(1500);

/// What the controller does with the panel, from its readings. The words are the events of player::wheel.
#[derive(Default)]
struct Wheel {
    held: Option<Instant>, // the d-pad down since
    open: bool,
    panel: bool, // the app answered: X is the panel's
    /// X and Y: pressed since the panel opened, and whether a trigger was pulled with it (then letting go does nothing)
    x: Option<bool>,
    y: Option<bool>,
    /// The wheel is held for the player (hold.rs): since when, and since when they have let go of the d-pad
    kept: Option<Instant>,
    free: bool,
    panel_seen: bool,
    spent: bool, // closed with the d-pad still down: it opens nothing until let go
    lost: Option<Instant>, // the radio is on another station since
    moved: Option<Instant>, // the right stick, last
    away: Option<Instant>,  // picking another station with it, the panel closed: since, or since it last moved
    dirs: u16,              // the d-pad as of the last reading
    dir: Option<(u16, Instant)>, // the one that is held, and when it repeats
    /// The trigger pulled since the panel opened (one held before it, the gas, is the game's), and when it repeats
    trigger: Option<(u16, Instant)>,
}

const DIRS: [(u16, &str); 4] = [(UP, "up"), (DOWN, "down"), (DPAD_LEFT, "left"), (RIGHT, "right")];

impl Wheel {
    /// The wheel held for the player. `stick`: the right stick is moving (it is the game's); `front`: the game is in front;
    /// `shown`: the app's panel is on the screen. "close" is said once; "open": back on our station, the wheel still held.
    fn kept(&mut self, last: u16, now: u16, stick: bool, ours: bool, front: bool, shown: bool, t: Instant) -> Vec<&'static str> {
        let mut out = Vec::new();
        let Some(since) = self.kept else { return out };
        let (down, up) = (now & !last, last & !now);
        let dirs = now & (UP | DOWN | DPAD_LEFT | RIGHT);
        let pressed = dirs & !self.dirs;
        self.dirs = dirs;
        if stick { self.moved = Some(t); }
        if let Some(rest) = self.away {
            if stick || dirs != 0 || now & (A | LB | RB) != 0 { self.away = Some(t); }
            if !front || down & (START | B) != 0 || t.duration_since(rest) >= AWAY {
                *self = Wheel { spent: now & DPAD_LEFT != 0, ..Default::default() };
            } else if ours && !stick {
                *self = Wheel { open: true, kept: Some(t), free: true, dirs, ..Default::default() };
                out.push("open");
            }
            return out;
        }
        self.lost = if ours { None } else { self.lost.or(Some(t)) };
        // the stick went on to another station: at once. Otherwise it may be the radio read wrong for a moment
        let picked = self.moved.is_some_and(|m| t.duration_since(m) < LOST);
        let lost = self.lost.is_some_and(|l| !self.free || picked || t.duration_since(l) >= LOST);
        if front && lost && self.free && picked {
            *self = Wheel { kept: self.kept, free: true, away: Some(t), dirs, ..Default::default() };
            out.push("close");
            return out;
        }
        if !front || lost || down & START != 0 || (!shown && t.duration_since(since) >= SHOWN) || (!shown && self.panel_seen) {
            // held by hand still: nothing opens again until the d-pad is let go, unless the station changed
            *self = Wheel { held: if lost && now & DPAD_LEFT != 0 { Some(t) } else { None }, spent: !lost && now & DPAD_LEFT != 0, ..Default::default() };
            out.push("close");
            return out;
        }
        self.panel_seen |= shown;
        self.free |= now & DPAD_LEFT == 0;
        if !self.free { return out; } // the wheel is the game's: A there is the radio on or off
        if down & X != 0 { self.x = Some(false); }
        if down & Y != 0 { self.y = Some(false); }
        {
            let new = DIRS.into_iter().find(|(b, _)| pressed & b != 0);
            if let Some((b, _)) = new { self.dir = Some((b, t + REPEAT_AFTER)); }
            if let Some((b, due)) = self.dir {
                if dirs & b == 0 { self.dir = None; }
                else if new.is_some() || t >= due {
                    let side = b == DPAD_LEFT || b == RIGHT;
                    if let (Some(used), true) = (&mut self.x, side) {
                        if new.is_some() { out.push(if b == RIGHT { "next" } else { "previous" }); } // a song at a time
                        *used = true;
                    } else if let (Some(used), false) = (&mut self.y, side) {
                        out.push(if b == UP { "louder" } else { "quieter" });
                        *used = true;
                    } else { out.extend(DIRS.into_iter().find(|d| d.0 == b).map(|d| d.1)); }
                    if new.is_none() { self.dir = Some((b, t + REPEAT)); }
                }
            }
        }
        for (b, what) in [(A, "ok"), (B, "back"), (LB, "lb"), (RB, "rb")] { if down & b != 0 { out.push(what); } }
        if up & X != 0 && self.x.take() == Some(false) { out.push("toggle"); }
        if up & Y != 0 && self.y.take() == Some(false) { out.push("search"); }
        out
    }

    /// `ours`: the car radio is on our station and the game is in front.
    fn step(&mut self, last: u16, now: u16, ours: bool, t: Instant) -> Vec<&'static str> {
        let mut out = Vec::new();
        if now & DPAD_LEFT == 0 || !ours {
            if self.open { out.push("close"); }
            let left = now & DPAD_LEFT != 0;
            let held = if left { self.held.or(Some(t)) } else { None };
            *self = Wheel { held, spent: self.spent && left, ..Default::default() };
            return out;
        }
        if last & DPAD_LEFT == 0 { self.spent = false; }
        let since = *self.held.get_or_insert(t);
        if !self.open {
            if !self.spent && t.duration_since(since) >= OPEN_AFTER { self.open = true; out.push("open"); }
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
    let (ours, t) = (crate::link::BY_RADIO.load(Ordering::Relaxed), Instant::now());
    if wheel.kept.is_some() {
        let said = wheel.kept(last, now, crate::hold::stick(), ours, front, crate::player::panel_shown() == Some(true), t);
        if wheel.kept.is_some() { crate::hold::allow(wheel.away.is_some()); crate::hold::ask(); } else { crate::hold::end(); log("pad: the radio wheel is let go"); }
        for what in said { crate::player::wheel(match (what, sony) { ("open", false) => "keep", ("open", true) => "keep_sony", _ => what }); }
        return;
    }
    for what in wheel.step(last, now, front && ours, t) {
        let keep = what == "open" && HOLD.load(Ordering::Relaxed) && crate::hold::ready() && crate::player::panel_shown().is_some();
        let sent = crate::player::wheel(match (what, keep, sony) {
            ("open", true, false) => "keep", ("open", true, true) => "keep_sony",
            ("open", false, true) => "open_sony",
            _ => what,
        });
        if what == "open" {
            log(if !sent { "pad: no panel: VIceTubeRadio.exe is not open (X and B skip)" }
                else if keep { "pad: panel opened with the radio wheel, which stays open until B" } else { "pad: panel opened with the radio wheel" });
            wheel.panel = sent;
            if sent && keep {
                (wheel.kept, wheel.dirs) = (Some(t), now & (UP | DOWN | DPAD_LEFT | RIGHT));
                crate::hold::ask();
                return;
            }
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
    let mut hold = crate::hold::Install::default();
    while !STOP.load(Ordering::SeqCst) {
        let scan = Instant::now() >= next_scan;
        if scan { next_scan = Instant::now() + SCAN; }
        let front = game_in_front();
        if scan && HOLD.load(Ordering::Relaxed) { hold.step(crate::image_base()); }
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
                    if !ok { read(&mut wheels[i], 0, 0, false, false); }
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
                    Err(()) => { log(&format!("pad: the {} is gone", h.name())); hid = None; read(&mut hid_wheel, 0, 0, false, true); }
                }
            }
        }
        std::thread::sleep(POLL);
    }
    if wheels.iter().chain([&hid_wheel]).any(|w| w.open) { crate::player::wheel("close"); }
    crate::hold::remove(); // the game's own reading again, before the DLL can be unloaded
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
    fn the_wheel_kept_for_the_player() {
        const D: u16 = DPAD_LEFT;
        let t0 = Instant::now();
        let kept = || Wheel { open: true, held: Some(t0), kept: Some(t0), dirs: D, ..Default::default() };
        let (mut w, mut last, mut ms) = (kept(), D, 0u64);
        // `n` readings of 10 ms; the panel is on the screen from the third on
        let go = |w: &mut Wheel, last: &mut u16, ms: &mut u64, now: u16, stick: bool, n: u32, ours: bool, front: bool| {
            let mut out = Vec::new();
            for _ in 0..n { *ms += 10; out.extend(w.kept(*last, now, stick, ours, front, *ms > 20, t0 + Duration::from_millis(*ms))); *last = now; }
            out.join(" ")
        };
        macro_rules! go { ($now:expr, $n:expr) => { go(&mut w, &mut last, &mut ms, $now, false, $n, true, true) }; }
        assert_eq!(go!(D | A, 3), ""); assert_eq!(go!(D | LB, 3), ""); // the game's: the radio off, the next station
        assert_eq!(go!(D, 100), "");                     // still held by hand: not a move to the left
        assert_eq!(go!(0, 100), "");                     // let go: nothing closes
        assert_eq!(go!(D, 5), "left");
        assert_eq!(go!(0, 2), "");
        assert_eq!(go!(DOWN, 60), "down down down");     // held: goes on
        assert_eq!(go!(A, 3), "ok");
        assert_eq!(go!(LB, 3), "lb");
        assert_eq!(go!(LT | RT, 50), "");                // driving
        assert_eq!(go!(X, 3), "");
        assert_eq!(go!(X | RIGHT, 100), "next");         // one song, however long
        assert_eq!(go!(0, 2), "");
        assert_eq!(go!(X, 3), ""); assert_eq!(go!(0, 1), "toggle");
        assert_eq!(go!(Y, 1), ""); assert_eq!(go!(Y | UP, 2), "louder"); assert_eq!(go!(0, 1), "");
        assert_eq!(go!(Y, 1), ""); assert_eq!(go!(0, 1), "search");
        assert_eq!(go(&mut w, &mut last, &mut ms, 0, true, 90, true, true), "");       // the right stick: the game's
        go!(0, 80);
        assert_eq!(go(&mut w, &mut last, &mut ms, 0, false, 30, false, true), "");        // the radio read wrong for a moment
        assert_eq!(go!(B, 3), "back");                   // the app says when that closes the panel
        assert_eq!(w.kept(last, 0, false, true, true, false, t0 + Duration::from_millis(ms + 10)), ["close"]);
        assert!(w.kept.is_none());
        let t = |ms| t0 + Duration::from_millis(ms);
        assert_eq!(kept().kept(0, 0, false, true, false, true, t(10)), ["close"]);       // another window
        assert_eq!(kept().kept(D, D, false, false, true, true, t(10)), ["close"]);       // the stick went on to another station
        assert_eq!(kept().kept(0, 0, false, true, true, false, t(1600)), ["close"]);     // the app never answered
        assert_eq!(kept().kept(0, START, false, true, true, true, t(10)), ["close"]);
        // closed with the d-pad still down: it does not open at once again
        let mut w = kept();
        w.kept(D, D | START, false, true, true, true, t(10));
        assert!((0..100).all(|i| w.step(D, D, true, t(20 + i * 10)).is_empty()));
        w.step(D, 0, true, t(1100)); w.step(0, D, true, t(1200));
        assert_eq!(w.step(D, D, true, t(1500)), ["open"]);
    }

    #[test]
    fn the_right_stick_picks_another_station() {
        let t0 = Instant::now();
        let t = |ms| t0 + Duration::from_millis(ms);
        // let go of the d-pad, the panel on the screen, then the stick moves on to another station
        let gone = || {
            let mut w = Wheel { open: true, kept: Some(t0), ..Default::default() };
            assert!(w.kept(0, 0, false, true, true, true, t(10)).is_empty());
            assert!(w.kept(0, 0, true, true, true, true, t(20)).is_empty());
            assert_eq!(w.kept(0, 0, true, false, true, true, t(30)), ["close"]);
            assert!(w.kept.is_some(), "the wheel stays for the next station");
            w
        };
        let mut w = gone();
        for i in 1..30 { assert!(w.kept(0, 0, true, false, true, false, t(30 + i * 100)).is_empty()); assert!(w.kept.is_some()); }
        assert!(w.kept(0, 0, false, false, true, false, t(4000)).is_empty() && w.kept.is_some());
        assert!(w.kept(0, 0, false, false, true, false, t(4500)).is_empty() && w.kept.is_none()); // it rests: chosen
        let mut w = gone();
        assert!(w.kept(0, B, false, false, true, false, t(40)).is_empty() && w.kept.is_none());
        let mut w = gone();
        for i in 1..30 { assert!(w.kept(0, A, false, false, true, false, t(30 + i * 100)).is_empty() && w.kept.is_some()); } // A: the game's
        let mut w = gone();
        assert!(w.kept(0, 0, true, true, true, false, t(40)).is_empty()); // passing ours
        assert_eq!(w.kept(0, 0, false, true, true, false, t(50)), ["open"]); // back on it
        assert!(w.kept(0, 0, false, true, true, true, t(60)).is_empty());
        assert_eq!(w.kept(0, A, false, true, true, true, t(70)), ["ok"]);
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
