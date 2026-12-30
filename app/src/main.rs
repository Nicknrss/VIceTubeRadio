//! VIceTubeRadio.exe: YouTube Music in a window of its own, for the station on GTA VI's radio (asi/).
//! - opens by itself with the game (`--game <pid>`, from asi/src/player.rs), hidden, and closes with it;
//! - a panel (panel.html) opens under the game's row of radios with the radio wheel, through the mod, and closes with
//!   it; Ctrl+Shift+Y opens it for the keyboard, the mouse and the whole controller (`hotkey` in settings.ini);
//! - asks for the YouTube sign-in first, on Google's own page; this program never sees the password;
//! - serves the phone's remote on the local network once the player asks for it (remote.rs).
//!
//! `VIceTubeRadio.exe icon <picture> [out]` makes an icon_rgba.bin, the station's own icon, from any square picture.
#![windows_subsystem = "windows"]

mod media;
mod remote;
mod settings;
mod state;

use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use settings::Settings;
use state::{watch_url, Cmd, Event, State};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event as Tao, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Window, WindowBuilder};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{SetCurrentProcessExplicitAppUserModelID, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

const HOME: &str = "https://music.youtube.com/";
const LOGIN: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
const HOTKEY: &str = "Ctrl+Shift+Y";
/// The page plays in a hidden window; wry's own arguments are kept; the media session is ours (media.rs). The same for
/// both pages: they share one browser, which takes only one set.
const BROWSER: &str = "--autoplay-policy=no-user-gesture-required --disable-background-timer-throttling \
    --disable-renderer-backgrounding --disable-backgrounding-occluded-windows \
    --disable-features=HardwareMediaKeyHandling,CalculateNativeWinOcclusion,msWebOOUI,msPdfOOUI,msSmartScreenProtection";
/// What the mod can say (asi/src/player.rs has the same names): the wheel, then panel.html's `act`s.
const WHEEL: [&str; 11] = ["open", "open_sony", "close", "before", "after", "ok", "tab", "previous", "next", "quieter", "louder"];
/// A page being opened gets this long to start playing before another Play opens one again: the station asks several
/// times a second until it plays.
const OPENING: Duration = Duration::from_secs(12);

/// %LOCALAPPDATA%\VIceTubeRadio\app.log. No song names, keys or addresses go into it.
pub fn log(msg: &str) {
    use std::io::Write;
    let file = settings::dir().join("app.log");
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 1 << 20) { let _ = std::fs::remove_file(&file); }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = f.write_all(format!("{t} {msg}\n").as_bytes());
    }
}

struct App {
    wheel: bool,           // the panel was opened by the game's radio wheel, not by the shortcut
    window: Window,
    view: WebView,
    screen: Window, // the panel under the game's row of radios
    panel: WebView,
    media: Option<media::Media>,
    shared: Arc<remote::Shared>,
    settings: Settings,
    proxy: EventLoopProxy<Event>,
    state: State,
    game: bool,
    before: Option<isize>, // the window in front before ours was shown: the game
    asked_login: bool,     // the sign-in page was opened and is not done yet
    opening: Option<Instant>,
    port: Option<u16>,
}

impl App {
    fn show(&mut self) {
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        if front != 0 && front != self.window.hwnd() { self.before = Some(front); }
        self.window.set_always_on_top(self.game);
        self.window.set_visible(true);
        self.window.set_minimized(false);
        self.window.set_focus();
        let _ = self.view.focus();
    }

    fn hide(&mut self) {
        self.window.set_visible(false);
        if let Some(h) = self.before.take() { unsafe { let _ = SetForegroundWindow(HWND(h as *mut _)); } }
    }

    /// The panel under the game's row of radios. With the wheel (`wheel`) the game keeps the keyboard focus and the mod
    /// says what the controller does; with the shortcut the panel has the focus.
    fn open_panel(&mut self, wheel: bool, sony: bool) {
        if !wheel && !self.state.logged_in && self.asked_login { self.show(); return; } // the sign-in comes first
        if wheel && self.window.is_visible() { return; } // the full window is in use
        let (front, own) = (unsafe { GetForegroundWindow() }.0 as isize, HWND(self.screen.hwnd() as *mut _));
        if front != 0 && front != self.window.hwnd() && front != self.screen.hwnd() { self.before = Some(front); }
        self.wheel = wheel;
        if !wheel { self.window.set_visible(false); }
        if let Some(r) = monitor_of(self.before.unwrap_or(front)) {
            let (x, y, w, h) = place(&r);
            // shown by Windows itself: the window library's own way of showing takes the focus from the game
            unsafe { let _ = SetWindowPos(own, Some(HWND_TOPMOST), x, y, w, h, SWP_SHOWWINDOW | SWP_NOACTIVATE); }
        }
        if !wheel {
            self.screen.set_focus();
            unsafe { let _ = SetForegroundWindow(own); }
            let _ = self.panel.focus();
        }
        self.tell("state", serde_json::json!(self.state));
        self.tell("opened", serde_json::json!({ "wheel": wheel, "sony": sony }));
    }

    fn panel_open(&self) -> bool { unsafe { IsWindowVisible(HWND(self.screen.hwnd() as *mut _)) }.as_bool() }

    fn hide_panel(&self) { unsafe { let _ = ShowWindow(HWND(self.screen.hwnd() as *mut _), SW_HIDE); } }

    fn close_panel(&mut self) {
        self.hide_panel();
        let before = self.before.take();
        if self.wheel { return; } // the game had the focus all along
        if let Some(h) = before { unsafe { let _ = SetForegroundWindow(HWND(h as *mut _)); } }
    }

    /// What the mod says about the radio wheel.
    fn on_wheel(&mut self, what: &str) {
        match what {
            "open" => if !self.panel_open() { self.open_panel(true, false) },
            "open_sony" => if !self.panel_open() { self.open_panel(true, true) },
            // the wheel let go: only what it opened closes
            "close" => if self.wheel && self.panel_open() { self.close_panel() },
            act => if self.wheel && self.panel_open() { self.tell("act", serde_json::json!(act)) },
        }
    }

    fn tell(&self, what: &str, data: serde_json::Value) {
        if let Err(e) = self.panel.evaluate_script(&format!("window.__panel?.{what}({data})")) { log(&format!("panel: {e}")); }
    }

    /// A message of panel.html.
    fn panel(&mut self, body: &str) {
        let Ok(m) = serde_json::from_str::<serde_json::Value>(body) else { return };
        let (data, text) = (&m["data"], |k: &str| m["data"][k].as_str().unwrap_or("").to_string());
        let n = data["n"].as_u64().unwrap_or(0);
        match m["kind"].as_str() {
            Some("ready") => self.tell("state", serde_json::json!(self.state)),
            Some("close") => self.close_panel(),
            Some("focus") => self.open_panel(false, false),
            Some("site") => { self.hide_panel(); self.show(); }
            Some("phone") => { self.hide_panel(); self.show(); self.phone(); }
            Some("volume") => if let Some(v) = data.as_u64() { self.command(Cmd::Volume(v.min(100) as u8)); },
            Some("do") => match data.as_str() {
                Some("toggle") => self.command(Cmd::Toggle),
                Some("next") => self.command(Cmd::Next),
                Some("previous") => self.command(Cmd::Previous),
                _ => {}
            },
            Some("open") => self.command(Cmd::Open { video: text("video"), list: text("list") }),
            Some("search") => self.run(&format!("window.__vtr?.search({n}, {}, 'panel_found')", serde_json::json!(text("q")))),
            Some("browse") => self.run(&format!("window.__vtr?.browse({n}, {})", serde_json::json!(text("what")))),
            _ => {}
        }
    }

    fn run(&self, js: &str) { if let Err(e) = self.view.evaluate_script(js) { log(&format!("page: {e}")); } }

    fn go(&mut self, url: &str) {
        self.opening = Some(Instant::now());
        if let Err(e) = self.view.load_url(url) { log(&format!("page: {e}")); }
    }

    fn command(&mut self, cmd: Cmd) {
        let opening = self.opening.is_some_and(|t| t.elapsed() < OPENING);
        match cmd {
            Cmd::Toggle => self.command(if self.state.playing { Cmd::Pause } else { Cmd::Play }),
            Cmd::Play if self.state.loaded => self.run("window.__vtr?.play()"),
            // nothing chosen yet: the song of last time, or the first one of the page. Not over the sign-in
            Cmd::Play if !opening && !self.asked_login => match self.settings.get("last").and_then(state::link).and_then(|(v, l)| watch_url(&v, &l)) {
                Some(url) => self.go(&url),
                None => { self.opening = Some(Instant::now()); self.run("window.__vtr?.play()"); }
            },
            Cmd::Play => {}
            Cmd::Pause => self.run("window.__vtr?.pause()"),
            Cmd::Next => self.run("window.__vtr?.next()"),
            Cmd::Previous => self.run("window.__vtr?.previous()"),
            Cmd::Volume(v) => self.run(&format!("window.__vtr?.volume({v})")),
            Cmd::Open { video, list } => if let Some(url) = watch_url(&video, &list) { self.go(&url); },
        }
    }

    /// A message of page.js.
    fn page(&mut self, body: &str) {
        let Ok(mut m) = serde_json::from_str::<serde_json::Value>(body) else { return };
        let data = m["data"].take();
        match m["kind"].as_str() {
            Some("state") => if let Ok(s) = serde_json::from_value::<State>(data) { self.state(s); },
            Some("found") => {
                let n = data["n"].as_u64().unwrap_or(0);
                self.shared.found(n, serde_json::from_value(data["songs"].clone()).unwrap_or_default());
            }
            Some("panel_found") => self.tell("found", data),
            Some("shelves") => self.tell("shelves", data),
            Some("phone") => self.phone(),
            Some("phone_reset") => {
                let key = remote::new_key();
                *self.shared.key.lock().unwrap() = key.clone();
                self.settings.set("remote_key", &key);
                self.phone();
            }
            _ => {}
        }
    }

    fn state(&mut self, s: State) {
        if s.playing { self.opening = None; }
        if s.logged_in && self.asked_login {
            self.asked_login = false;
            log("signed in");
            if self.game { self.hide(); }
        } else if !s.logged_in && !self.asked_login && !self.state.logged_in && self.settings.get("login") != Some("off") {
            // before anything else: the sign-in. Going back to YouTube Music without it leaves the page as it is
            self.asked_login = true;
            log("not signed in: the sign-in page is shown");
            if let Err(e) = self.view.load_url(LOGIN) { log(&format!("page: {e}")); }
            self.show();
        }
        if s.playing && !s.ad { if let Some((v, l)) = state::link(&s.url) { if let Some(u) = watch_url(&v, &l) { self.settings.set("last", &u); } } }
        if let Some(m) = &mut self.media { if let Err(e) = m.update(&s) { log(&format!("media session: {e}")); } }
        if self.panel_open() || s.logged_in != self.state.logged_in { self.tell("state", serde_json::json!(s)); }
        *self.shared.state.lock().unwrap() = s.clone();
        self.state = s;
    }

    fn serve(&mut self) {
        if self.port.is_some() { return; }
        self.port = remote::start(self.shared.clone(), self.proxy.clone());
        log(&match self.port { Some(p) => format!("phone remote on port {p}"), None => "phone remote: no free port".into() });
    }

    /// The phone's QR code over the page; the remote starts with the first one, and with the app from then on.
    fn phone(&mut self) {
        self.serve();
        let (Some(port), Some(ip)) = (self.port, remote::lan_ip()) else { log("phone remote: this PC has no local network address"); return };
        self.settings.set("remote", "on");
        let url = format!("http://{ip}:{port}/#{}", self.shared.key.lock().unwrap());
        let Ok(code) = qrcode::QrCode::new(url.as_bytes()) else { return };
        let bits: String = code.to_colors().iter().map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' }).collect();
        self.run(&format!("window.__vtr?.phone({})", serde_json::json!({ "size": code.width(), "bits": bits })));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "icon") { std::process::exit(make_icon(&args[1..])); }
    let game: Option<u32> = args.iter().position(|a| a == "--game").and_then(|i| args.get(i + 1)?.parse().ok());
    let _ = std::fs::create_dir_all(settings::dir());

    // one at a time: a second start shows the first one's window, unless the game asked for it
    let shown = unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Nicknrss.VIceTubeRadio"));
        let e = CreateEventW(None, false, false, w!("Local\\VIceTubeRadio_show"));
        let there = GetLastError() == ERROR_ALREADY_EXISTS;
        let Ok(e) = e else { return };
        if there { if game.is_none() { let _ = SetEvent(e); } return; }
        e.0 as isize
    };
    if let Ok(me) = std::env::current_exe() { let _ = std::fs::write(settings::dir().join("app_path.txt"), me.to_string_lossy().as_bytes()); }
    log(&format!("VIceTubeRadio {} started{}", env!("CARGO_PKG_VERSION"), if game.is_some() { " by the game" } else { "" }));

    let mut settings = Settings::load();
    let key = settings.get("remote_key").map(str::to_string).unwrap_or_else(remote::new_key);
    settings.set("remote_key", &key);
    if settings.get("hotkey").is_none() { settings.set("hotkey", HOTKEY); }

    let events = EventLoopBuilder::<Event>::with_user_event().build();
    let proxy = events.create_proxy();
    let window = match WindowBuilder::new().with_focused(false).with_title("VIceTubeRadio").with_inner_size(LogicalSize::new(1180.0, 760.0))
        .with_visible(game.is_none()).with_window_icon(icon()).build(&events) {
        Ok(w) => w,
        Err(e) => { log(&format!("window: {e}")); return; }
    };
    // before the page: its first report finds it
    let media = media::Media::new(window.hwnd(), proxy.clone()).map_err(|e| log(&format!("media session: {e}"))).ok();

    let mut context = WebContext::new(Some(settings::dir().join("WebView2")));
    let (to_page, home) = (proxy.clone(), HOME.to_string());
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_focused(false) // the game keeps the keyboard
        .with_url(home)
        .with_initialization_script(include_str!("page.js"))
        .with_additional_browser_args(BROWSER)
        // only YouTube Music's own page is listened to, not the sign-in's or any other
        .with_ipc_handler(move |r| if r.uri().host() == Some("music.youtube.com") { let _ = to_page.send_event(Event::Page(r.into_body())); })
        .with_new_window_req_handler(|url, _| {
            if url.starts_with("https://") {
                unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL); }
            }
            NewWindowResponse::Deny
        })
        .build(&window);
    let view = match view {
        Ok(v) => v,
        Err(e) => { log(&format!("WebView2: {e} (is the WebView2 Runtime installed?)")); return; }
    };

    // the panel: its page is this program's own, and goes nowhere else
    let to_panel = proxy.clone();
    let screen = WindowBuilder::new().with_focused(false).with_title("VIceTubeRadio").with_visible(false).with_decorations(false).with_transparent(true)
        .with_always_on_top(true).with_resizable(false).with_skip_taskbar(true).with_window_icon(icon()).build(&events);
    let screen = match screen { Ok(w) => w, Err(e) => { log(&format!("panel: {e}")); return; } };
    let panel = WebViewBuilder::new_with_web_context(&mut context)
        .with_focused(false) // the game keeps the keyboard
        .with_html(include_str!("panel.html"))
        .with_transparent(true)
        .with_additional_browser_args(BROWSER)
        .with_ipc_handler(move |r| { let _ = to_panel.send_event(Event::Panel(r.into_body())); })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .build(&screen);
    let panel = match panel { Ok(v) => v, Err(e) => { log(&format!("panel: {e}")); return; } };

    // the hotkey works while the game has the keyboard
    let keys = GlobalHotKeyManager::new().ok();
    let hotkey = settings.get("hotkey").and_then(|h| h.parse::<HotKey>().ok()).or_else(|| HOTKEY.parse().ok());
    if let (Some(m), Some(h)) = (&keys, hotkey) { if let Err(e) = m.register(h) { log(&format!("hotkey: {e}")); } }
    let p = proxy.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
        if e.state() == HotKeyState::Pressed { let _ = p.send_event(Event::Toggle); }
    }));

    let p = proxy.clone();
    std::thread::spawn(move || while unsafe { WaitForSingleObject(windows::Win32::Foundation::HANDLE(shown as *mut _), INFINITE) }.0 == 0 {
        let _ = p.send_event(Event::Show);
    });
    // the radio wheel: the mod sets one of these events for each thing the controller does (asi/src/player.rs)
    let to_app = proxy.clone();
    std::thread::spawn(move || {
        let made: windows::core::Result<Vec<_>> = WHEEL.iter()
            .map(|w| unsafe { CreateEventW(None, false, false, &HSTRING::from(format!("Local\\VIceTubeRadio_{w}"))) }).collect();
        let events = match made { Ok(e) => e, Err(e) => { log(&format!("radio wheel: {e}")); return; } };
        loop {
            let i = unsafe { WaitForMultipleObjects(&events, false, INFINITE) }.0 as usize;
            let Some(what) = WHEEL.get(i) else { log("radio wheel: waiting failed"); return };
            let _ = to_app.send_event(Event::Wheel(what));
        }
    });
    if let Some(pid) = game {
        let p = proxy.clone();
        std::thread::spawn(move || {
            unsafe { if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) { WaitForSingleObject(h, INFINITE); } }
            let _ = p.send_event(Event::Quit);
        });
    }

    let mut app = App { wheel: false, window, view, screen, panel, media, shared: remote::Shared::new(key), settings, proxy, state: State::default(), game: game.is_some(),
                        before: None, asked_login: false, opening: None, port: None };
    if app.settings.get("remote") == Some("on") { app.serve(); }

    events.run(move |event, _, flow| {
        let _ = (&keys, &context); // live as long as the window
        *flow = ControlFlow::Wait;
        match event {
            Tao::UserEvent(e) => match e {
                Event::Page(body) => app.page(&body),
                Event::Do(cmd) => app.command(cmd),
                Event::Search(n, q) => app.run(&format!("window.__vtr?.search({n}, {})", serde_json::json!(q))),
                Event::Panel(body) => app.panel(&body),
                Event::Toggle => if app.panel_open() { app.close_panel() } else if app.window.is_visible() && app.game { app.hide() } else { app.open_panel(false, false) },
                Event::Wheel(what) => app.on_wheel(what),
                Event::Show => app.show(),
                Event::Quit => { log("the game closed"); *flow = ControlFlow::Exit; }
            },
            Tao::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. } if window_id == app.screen.id() => app.close_panel(),
            Tao::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                // with the game, closing only puts it away: the station still needs it
                if app.game { app.hide(); } else { *flow = ControlFlow::Exit; }
            }
            _ => {}
        }
    });
}

/// Where the panel goes on a monitor (left, top, width, height): under the game's row of radios and the song's name,
/// which take the top quarter of its picture. Kept to the 16:9 middle of a wider one.
fn place(r: &RECT) -> (i32, i32, i32, i32) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let width = w.min(h * 16 / 9) * 81 / 100;
    let height = (h * 69 / 100).min(width * 53 / 100);
    (r.left + (w - width) / 2, r.top + h * 28 / 100, width, height)
}

/// The monitor a window is on, in screen pixels.
fn monitor_of(hwnd: isize) -> Option<RECT> {
    let mut i = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTOPRIMARY), &mut i) }.as_bool().then_some(i.rcMonitor)
}

fn icon() -> Option<Icon> {
    let i = image::load_from_memory(include_bytes!("../../assets/icon.png")).ok()?.into_rgba8();
    let (w, h) = i.dimensions();
    Icon::from_rgba(i.into_raw(), w, h).ok()
}

/// 256x256 straight RGBA, row by row: what asi/src/icon.rs reads.
fn make_icon(args: &[String]) -> i32 {
    let Some(from) = args.first() else { return 2 };
    let to = args.get(1).map_or("icon_rgba.bin", String::as_str);
    let Ok(i) = image::open(from) else { return 1 };
    let px = i.resize_exact(256, 256, image::imageops::FilterType::Lanczos3).into_rgba8().into_raw();
    if std::fs::write(to, px).is_ok() { 0 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_stays_under_the_radios() {
        for (l, t, r, b) in [(0, 0, 1920, 1080), (0, 0, 2560, 1440), (-3440, 200, 0, 1640), (0, 0, 1280, 800), (0, 0, 1080, 1920)] {
            let (x, y, w, h) = place(&RECT { left: l, top: t, right: r, bottom: b });
            assert!(x >= l && x + w <= r && y + h <= b);
            assert!((y - t) * 100 >= (b - t) * 27, "the radios stay in view");
            assert!((x - l - (r - x - w)).abs() <= 1, "centred");
        }
    }
}
