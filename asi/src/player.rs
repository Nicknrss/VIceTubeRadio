//! Which app plays YouTube Music: the one the station captures (beat.rs), lowers (inject.rs) and controls (link.rs).
//! In order:
//! 1. VIceTubeRadio.exe, the app of this project (app/): YouTube Music in a WebView2 of its own;
//! 2. a YouTube Music desktop app (APPS);
//! 3. a browser with YouTube Music in a tab or installed as an app. A browser plays every tab through one process and
//!    one volume, so all of its sound goes to the station. It is only taken once its media session is seen to be
//!    YouTube Music (is_music), so a video playing there is left alone; from then on it stays taken until it exits.
//!
//! `player = app | desktop | browser` in VIceTubeRadio.toml allows only that one (default: auto).
//! The choice is looked at again every LOOK_EVERY. It stays while its app runs, unless a better one is there and
//! nothing is lowered: the volume must go back on the app it was taken from.
use crate::log;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, BOOL, TRUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW};

const LOOK_EVERY: Duration = Duration::from_secs(2);
/// This project's app, and what its media session is called (it sets this id itself, app/src/main.rs).
pub const OWN_EXE: &str = "vicetuberadio.exe";
const OWN_ID: &str = "vicetuberadio";
/// The WebView2 processes of OWN_EXE, where its sound comes from.
const WEBVIEW_EXE: &str = "msedgewebview2.exe";
/// Desktop apps: Pear Desktop (th-ch) and YouTube Music Desktop App (ytmdesktop).
const APPS: [&str; 3] = ["youtube music.exe", "youtube music desktop app.exe", "youtube-music-desktop-app.exe"];
const APP_IDS: [&str; 4] = ["youtube-music", "youtube music", "youtube_music", "ytmdesktop"];
/// Browsers: process name, and what is in the id of their media sessions (Firefox's is a hash of its install folder).
const BROWSERS: [(&str, &[&str]); 7] = [
    ("brave.exe", &["brave"]), ("chrome.exe", &["chrome"]), ("msedge.exe", &["msedge", "microsoftedge"]),
    ("opera.exe", &["opera"]), ("vivaldi.exe", &["vivaldi"]), ("chromium.exe", &["chromium"]),
    ("firefox.exe", &["firefox", "308046b0af4a39cb"]),
];
/// YouTube Music installed as an app: Chromium makes this id from its address, so it is the same in every browser.
const PWA_ID: &str = "cinhimbnkkaeohfgghhklpknlkffjgod";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind { Browser, Desktop, Own }

#[derive(Clone, Debug, PartialEq)]
struct Proc { pid: u32, parent: u32, exe: String }

#[derive(Clone, Debug, PartialEq)]
struct Target { kind: Kind, root: u32, exe: String, pids: Vec<u32> }

struct Chooser { target: Option<Target>, looked: Option<Instant>, browser: Option<(u32, String)>, only: Option<Kind> }
static CHOOSER: Mutex<Chooser> = Mutex::new(Chooser { target: None, looked: None, browser: None, only: None });
/// The chosen app's root process (0 = none), for the capture thread's loop.
static ROOT: AtomicU32 = AtomicU32::new(0);
static PICK_ERR: AtomicBool = AtomicBool::new(false);

fn chooser() -> MutexGuard<'static, Chooser> { CHOOSER.lock().unwrap_or_else(|p| p.into_inner()) }

/// `player` from VIceTubeRadio.toml; None = auto. False = not a value it knows.
pub fn set_only(v: Option<&str>) -> bool {
    let only = match v.map(|v| v.trim_matches('"')) {
        None | Some("auto") => None,
        Some("app") => Some(Kind::Own),
        Some("desktop") => Some(Kind::Desktop),
        Some("browser") => Some(Kind::Browser),
        Some(_) => return false,
    };
    let mut c = chooser();
    c.only = only;
    c.looked = None;
    true
}

/// The root process of the app in use: its tree holds the audio.
pub fn root() -> Option<u32> { look().map(|t| t.root) }
/// Every process of the app in use.
pub fn pids() -> Vec<u32> { look().map(|t| t.pids).unwrap_or_default() }
/// The app in use is no longer the one with root `pid`.
pub fn moved_from(pid: u32) -> bool { let r = ROOT.load(Ordering::Relaxed); r != 0 && r != pid }

fn look() -> Option<Target> {
    let mut c = chooser();
    if c.looked.is_some_and(|t| t.elapsed() < LOOK_EVERY) { return c.target.clone(); }
    c.looked = Some(Instant::now());
    let procs = processes();
    if procs.is_empty() { return c.target.clone(); } // the list could not be taken: as it was
    if c.browser.as_ref().is_some_and(|(root, exe)| !procs.iter().any(|p| p.pid == *root && p.exe == *exe)) { c.browser = None; }
    let best = choose(&procs, c.browser.as_ref(), c.only);
    let next = keep_or_move(c.target.as_ref(), best, &procs, crate::inject::lowered());
    if next.as_ref().map(|t| t.root) != c.target.as_ref().map(|t| t.root) {
        match &next {
            Some(t) => log(&format!("player: {} (pid {}, {:?})", t.exe, t.root, t.kind)),
            None => log("player: YouTube Music is not open"),
        }
    }
    ROOT.store(next.as_ref().map_or(0, |t| t.root), Ordering::Relaxed);
    c.target = next.clone();
    next
}

/// The app in use after this look: the one before while it runs, unless `best` is a better one and nothing is lowered.
fn keep_or_move(now: Option<&Target>, best: Option<Target>, procs: &[Proc], lowered: bool) -> Option<Target> {
    let Some(t) = now else { return best };
    if !procs.iter().any(|p| p.pid == t.root && p.exe == t.exe) { return best; }
    if !lowered && best.as_ref().is_some_and(|b| b.kind > t.kind) { return best; }
    Some(Target { pids: tree(procs, t.root), ..t.clone() })
}

fn choose(procs: &[Proc], browser: Option<&(u32, String)>, only: Option<Kind>) -> Option<Target> {
    let allowed = |k: Kind| only.map_or(true, |o| o == k);
    let make = |kind, root: u32, exe: &str| Target { kind, root, exe: exe.to_string(), pids: tree(procs, root) };
    if allowed(Kind::Own) {
        // its WebView2's first process, not the app's own: Windows' capture of a process tree does not go from the app
        // into its WebView2, though that is its child (measured 2026-12-30: silence from the one, the music from the other)
        let web = roots(procs, OWN_EXE).find_map(|a| procs.iter().find(|p| p.parent == a.pid && p.exe == WEBVIEW_EXE));
        if let Some(p) = web { return Some(make(Kind::Own, p.pid, &p.exe)); }
    }
    if allowed(Kind::Desktop) {
        if let Some(p) = APPS.iter().find_map(|a| roots(procs, a).next()) { return Some(make(Kind::Desktop, p.pid, &p.exe)); }
    }
    browser.filter(|_| allowed(Kind::Browser)).map(|(root, exe)| make(Kind::Browser, *root, exe))
}

/// The processes named `exe` whose parent is not one.
fn roots<'a>(procs: &'a [Proc], exe: &'a str) -> impl Iterator<Item = &'a Proc> + 'a {
    procs.iter().filter(move |p| p.exe == exe && !procs.iter().any(|q| q.pid == p.parent && q.exe == exe))
}

/// `root` and the processes below it of the same program.
fn tree(procs: &[Proc], root: u32) -> Vec<u32> {
    let Some(exe) = procs.iter().find(|p| p.pid == root).map(|p| p.exe.as_str()) else { return vec![root] };
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        let parent = out[i];
        for p in procs.iter().filter(|p| p.parent == parent && p.exe == exe) {
            if !out.contains(&p.pid) { out.push(p.pid); }
        }
        i += 1;
    }
    out
}

fn processes() -> Vec<Proc> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap as isize == -1 { return out; }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            out.push(Proc { pid: e.th32ProcessID, parent: e.th32ParentProcessID, exe: String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase() });
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

/// Other processes of the programs the app in use runs its sound in. Windows remembers an app's volume per program, so
/// one of them that starts while the app is lowered starts at that volume too (inject.rs raises it).
pub fn relatives() -> Vec<u32> {
    let Some(t) = look() else { return Vec::new() };
    processes().into_iter().filter(|p| p.exe == t.exe && !t.pids.contains(&p.pid)).map(|p| p.pid).collect()
}

fn id_of(s: &Session) -> String { s.SourceAppUserModelId().map(|id| id.to_string().to_lowercase()).unwrap_or_default() }

fn id_matches(kind: Kind, exe: &str, id: &str) -> bool {
    match kind {
        Kind::Own => id.contains(OWN_ID),
        Kind::Desktop => APP_IDS.iter().any(|a| id.contains(a)) && !id.contains(OWN_ID),
        Kind::Browser => !id.contains(OWN_ID) && BROWSERS.iter().any(|(e, ids)| *e == exe && ids.iter().any(|x| id.contains(x))),
    }
}

/// The media session belongs to the app in use.
pub fn is_session(s: &Session) -> bool { look().is_some_and(|t| id_matches(t.kind, &t.exe, &id_of(s))) }

/// The app's media session. With no app in use yet, the browsers' sessions are looked at for YouTube Music.
pub fn pick(mgr: &Manager) -> windows::core::Result<Option<Session>> {
    let sessions = mgr.GetSessions()?;
    let mut all = Vec::new();
    for i in 0..sessions.Size()? { let s = sessions.GetAt(i)?; let id = id_of(&s); all.push((s, id)); }
    if look().is_none() && !find_browser(&all) { return Ok(None); }
    let Some(t) = look() else { return Ok(None) };
    let mut best: Option<(u32, Session)> = None;
    for (s, id) in all.into_iter().filter(|(_, id)| id_matches(t.kind, &t.exe, id)) {
        let playing = s.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()).is_ok_and(|p| p == Status::Playing);
        let rank = u32::from(id.contains(PWA_ID)) * 2 + u32::from(playing);
        if best.as_ref().map_or(true, |(r, _)| rank > *r) { best = Some((rank, s)); }
    }
    Ok(best.map(|(_, s)| s))
}

/// A browser whose media session is YouTube Music becomes the browser in use. True = one was found.
fn find_browser(all: &[(Session, String)]) -> bool {
    if chooser().only.is_some_and(|o| o != Kind::Browser) { return false; }
    for (s, id) in all {
        let Some((exe, _)) = BROWSERS.iter().find(|(e, _)| id_matches(Kind::Browser, e, id)) else { continue };
        if !id.contains(PWA_ID) {
            let song = s.TryGetMediaPropertiesAsync().and_then(|op| op.join())
                .and_then(|p| Ok((p.Title()?.to_string(), p.AlbumTitle()?.to_string())));
            let (title, album) = match song {
                Ok(x) => x,
                Err(e) => {
                    if !PICK_ERR.swap(true, Ordering::Relaxed) { log(&format!("player: a browser's song could not be read: {e}")); }
                    continue;
                }
            };
            if !is_music(&title, &album, &window_titles()) { continue; }
        }
        let procs = processes();
        let Some(root) = roots(&procs, exe).max_by_key(|p| tree(&procs, p.pid).len()).map(|p| p.pid) else { continue };
        let mut c = chooser();
        c.browser = Some((root, exe.to_string()));
        c.looked = None;
        return true;
    }
    false
}

/// A browser's session is YouTube Music: its window says so, or the song names its album (YouTube's videos have none).
fn is_music(title: &str, album: &str, windows: &[String]) -> bool {
    !title.is_empty() && (!album.is_empty() || windows.iter().any(|w| w.starts_with(&format!("{title} | YouTube Music"))))
}

fn window_titles() -> Vec<String> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
        if n > 0 { (*(out as *mut Vec<String>)).push(String::from_utf16_lossy(&buf[..n as usize])); }
        TRUE
    }
    let mut out: Vec<String> = Vec::new();
    unsafe { EnumWindows(Some(each), &mut out as *mut _ as LPARAM); }
    out
}

/// `open_player = true` (default): with no YouTube Music open when the game world is ready, start VIceTubeRadio.exe,
/// hidden, for as long as this game runs. It is looked for next to this DLL, then where it last ran from (it notes that
/// itself, app/src/main.rs).
pub fn open(enabled: bool) {
    if !enabled { return; }
    if chooser().only.is_some_and(|o| o != Kind::Own) || look().is_some_and(|t| t.kind != Kind::Browser) { return; }
    let noted = std::env::var_os("LOCALAPPDATA")
        .and_then(|d| std::fs::read_to_string(std::path::Path::new(&d).join("VIceTubeRadio").join("app_path.txt")).ok())
        .map(|p| std::path::PathBuf::from(p.trim()));
    let is_app = |p: &std::path::PathBuf| p.is_file() && p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(OWN_EXE));
    let Some(exe) = [Some(crate::our_dir().join("VIceTubeRadio.exe")), noted].into_iter().flatten().find(is_app) else {
        log("player: VIceTubeRadio.exe not found (put it next to the .asi, or open it once); open YouTube Music yourself");
        return;
    };
    match std::process::Command::new(&exe).args(["--game", &std::process::id().to_string()]).spawn() {
        Ok(_) => log(&format!("player: opened {}", crate::log_path(&exe))),
        Err(e) => log(&format!("player: VIceTubeRadio.exe could not be opened: {e}")),
    }
}

/// Tells VIceTubeRadio.exe what the controller does with the radio wheel: it waits for these events (app/src/main.rs has
/// the same names). false: the app is not open, or too old for them.
pub fn wheel(what: &str) -> bool {
    use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
    let name: Vec<u16> = format!("Local\\VIceTubeRadio_{what}").encode_utf16().chain(Some(0)).collect();
    unsafe {
        let e = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if e.is_null() { return false; }
        // "Open search" takes the keyboard focus: the game, in front now, is the one that may allow it
        if what == "ok" { AllowSetForegroundWindow(ASFW_ANY); }
        let ok = SetEvent(e) != 0;
        CloseHandle(e);
        ok
    }
}

/// VIceTubeRadio.exe says its panel is on the screen (app/src/main.rs, `shown`). None: the app is gone, or too old to say.
pub fn panel_shown() -> Option<bool> { said("Local\\VIceTubeRadio_panel") }

const PAUSED: &str = "Local\\VIceTubeRadio_paused";
/// The player paused the music in the panel or on the phone (app/src/main.rs, `paused`): the station stays tuned, silent,
/// and is not started again for them.
pub fn paused() -> bool { said(PAUSED) == Some(true) && look().is_some_and(|t| t.kind == Kind::Own) }

/// Another station was chosen: the pause is over, and coming back plays.
pub fn unpause() {
    use windows_sys::Win32::System::Threading::{OpenEventW, ResetEvent, EVENT_MODIFY_STATE};
    let name: Vec<u16> = PAUSED.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let e = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if !e.is_null() { ResetEvent(e); CloseHandle(e); }
    }
}

/// An event VIceTubeRadio.exe keeps set or not.
fn said(name: &str) -> Option<bool> {
    use windows_sys::Win32::System::Threading::{OpenEventW, WaitForSingleObject, SYNCHRONIZATION_SYNCHRONIZE};
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let e = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
        if e.is_null() { return None; }
        let set = WaitForSingleObject(e, 0) == 0;
        CloseHandle(e);
        Some(set)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(pid: u32, parent: u32, exe: &str) -> Proc { Proc { pid, parent, exe: exe.into() } }

    #[test]
    fn reads_what_the_app_says() {
        use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent};
        let name = format!("Local\\VIceTubeRadio_test_{}", std::process::id());
        assert_eq!(said(&name), None);
        let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let e = CreateEventW(std::ptr::null(), 1, 0, w.as_ptr());
            assert_eq!(said(&name), Some(false));
            SetEvent(e);
            assert_eq!((said(&name), said(&name)), (Some(true), Some(true))); // looking does not clear it
            ResetEvent(e);
            assert_eq!(said(&name), Some(false));
            CloseHandle(e);
        }
    }

    #[test]
    fn own_app_first_with_its_webview() {
        let procs = [p(1, 0, "explorer.exe"), p(5, 1, "brave.exe"), p(6, 5, "brave.exe"), p(8, 1, "youtube music.exe"),
                     p(10, 1, OWN_EXE), p(11, 10, WEBVIEW_EXE), p(12, 11, WEBVIEW_EXE), p(20, 1, WEBVIEW_EXE)];
        let t = choose(&procs, Some(&(5, "brave.exe".into())), None).unwrap();
        assert_eq!((t.kind, t.root, t.pids), (Kind::Own, 11, vec![11, 12])); // not another app's WebView2
        assert_eq!(choose(&procs, None, Some(Kind::Desktop)).unwrap().root, 8);
        assert_eq!(choose(&procs, Some(&(5, "brave.exe".into())), Some(Kind::Browser)).unwrap().pids, vec![5, 6]);
        assert_eq!(choose(&procs[..3], None, None), None); // a browser is never taken on its own
        assert_eq!(choose(&procs[4..5], None, None), None); // just started, no WebView2 yet
    }
    #[test]
    fn stays_while_lowered() {
        let procs = [p(5, 1, "brave.exe"), p(10, 1, OWN_EXE), p(11, 10, WEBVIEW_EXE)];
        let brave = choose(&procs, Some(&(5, "brave.exe".into())), Some(Kind::Browser));
        let own = choose(&procs, None, None);
        assert_eq!(keep_or_move(brave.as_ref(), own.clone(), &procs, true), brave);
        assert_eq!(keep_or_move(brave.as_ref(), own.clone(), &procs, false), own);
        assert_eq!(keep_or_move(brave.as_ref(), own.clone(), &procs[1..], true), own); // it exited
        assert_eq!(keep_or_move(own.as_ref(), brave, &procs, false), own); // never to a lesser one
    }
    #[test]
    fn sessions() {
        assert!(id_matches(Kind::Own, WEBVIEW_EXE, "nicknrss.vicetuberadio"));
        assert!(id_matches(Kind::Browser, "brave.exe", "brave"));
        assert!(!id_matches(Kind::Browser, "chrome.exe", "brave"));
        assert!(id_matches(Kind::Desktop, APPS[0], "com.github.th-ch.youtube-music"));
        assert!(!id_matches(Kind::Desktop, APPS[0], "nicknrss.vicetuberadio"));
    }
    #[test]
    fn music_in_a_browser() {
        let w = |s: &str| vec![s.to_string()];
        assert!(is_music("Africa", "Toto IV", &[]));
        assert!(is_music("Africa", "", &w("Africa | YouTube Music - Brave")));
        assert!(!is_music("Some video", "", &w("Some video - YouTube - Brave")));
        assert!(!is_music("", "", &w(" | YouTube Music")));
    }
    /// Read only: `cargo test --release player::tests::live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live() {
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
        let s = pick(&Manager::RequestAsync().unwrap().join().unwrap()).unwrap();
        println!("target {:?}", look());
        if let Some(s) = s {
            let p = s.TryGetMediaPropertiesAsync().unwrap().join().unwrap();
            println!("{}: {} / {} / {}", id_of(&s), p.Title().unwrap(), p.Artist().unwrap(), p.AlbumTitle().unwrap());
        }
        for l in unsafe { crate::diag::sessions() } { println!("{l}"); }
    }
}
