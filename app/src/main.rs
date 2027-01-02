//! VIceTubeRadio.exe: YouTube Music in a window of its own, for the station on GTA VI's radio (asi/).
//! - opens by itself with the game (`--game <pid>`, from asi/src/player.rs), hidden, and closes with it;
//! - a panel (panel.html) opens under the game's row of radios with the radio wheel, through the mod, and closes with
//!   it; Ctrl+Shift+Y opens it for the keyboard, the mouse and the whole controller (`hotkey` in settings.ini);
//! - asks for the YouTube sign-in first, with a QR code in the panel: YouTube's own for televisions (tv.js), which then
//!   plays there. Or on Google's own page, with the keyboard. This program never sees the password;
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
use windows::core::{w, Interface, HSTRING};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{SetCurrentProcessExplicitAppUserModelID, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, ClearBrowsingDataCompletedHandler, ProcessFailedEventHandler};
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

const HOME: &str = "https://music.youtube.com/";
const LOGIN: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
/// YouTube for televisions: signs in with a code for the phone. Only a television's browser gets it.
const TV: &str = "https://www.youtube.com/tv";
const TV_AGENT: &str = "Mozilla/5.0 (PlayStation; PlayStation 5/2.26) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/13.0 Safari/605.1.15";
const HOTKEY: &str = "Ctrl+Shift+Y";
/// The page plays in a hidden window; wry's own arguments are kept; the media session is ours (media.rs). The same for
/// both pages: they share one browser, which takes only one set.
const BROWSER: &str = "--autoplay-policy=no-user-gesture-required --disable-background-timer-throttling \
    --disable-renderer-backgrounding --disable-backgrounding-occluded-windows \
    --disable-features=HardwareMediaKeyHandling,CalculateNativeWinOcclusion,msWebOOUI,msPdfOOUI,msSmartScreenProtection";
/// What the mod can say (asi/src/player.rs has the same names): the wheel, then panel.html's `act`s.
const WHEEL: [&str; 22] = ["open", "open_sony", "keep", "keep_sony", "close", "before", "after", "ok", "tab", "previous", "next", "quieter", "louder",
    "up", "down", "left", "right", "back", "toggle", "search", "lb", "rb"];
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
    shown: HANDLE,         // set while the panel is on the screen: the mod holds the radio wheel for it (asi/src/pad.rs)
    paused: HANDLE,        // set while the player has paused the music: the mod leaves it so (asi/src/link.rs)
    leaving: bool,         // signing out: what the page still says about the account is old
    wheel: bool,           // the panel was opened by the game's radio wheel, not by the shortcut
    window: Window,
    view: WebView,
    screen: Window, // the panel under the game's row of radios
    panel: WebView,
    tv_window: Window, // never shown
    tv: Option<WebView>, // YouTube for televisions, once it is needed
    tv_in: bool,       // signed in there: it is the player
    code: serde_json::Value, // its sign-in code, for the panel
    context: WebContext,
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
        if self.asked_login { // left without signing in: back to the site, and to the code
            self.asked_login = false;
            if let Err(e) = self.view.load_url(HOME) { log(&format!("page: {e}")); }
        }
        if let Some(h) = self.before.take() { unsafe { let _ = SetForegroundWindow(HWND(h as *mut _)); } }
    }

    /// The panel under the game's row of radios. With the wheel (`wheel`) the game keeps the keyboard focus and the mod
    /// says what the controller does; with the shortcut the panel has the focus.
    /// `keep`: the mod holds the wheel, and the whole controller is the panel's.
    fn open_panel(&mut self, wheel: bool, sony: bool, keep: bool) {
        if !wheel && self.asked_login { self.show(); return; } // signing in with the keyboard
        if wheel && self.window.is_visible() { return; } // the full window is in use
        let (front, own) = (unsafe { GetForegroundWindow() }.0 as isize, HWND(self.screen.hwnd() as *mut _));
        if front != 0 && front != self.window.hwnd() && front != self.screen.hwnd() { self.before = Some(front); }
        self.wheel = wheel;
        unsafe { let _ = SetEvent(self.shown); }
        if !wheel { self.window.set_visible(false); }
        if let Some(r) = monitor_of(self.before.unwrap_or(front)) {
            let (x, y, w, h) = place(&r);
            // shown by Windows itself: the window library's own way of showing takes the focus from the game
            // twice: coming from a monitor of another scale, the first one is resized on the way
            for _ in 0..2 { unsafe { let _ = SetWindowPos(own, Some(HWND_TOPMOST), x, y, w, h, SWP_SHOWWINDOW | SWP_NOACTIVATE); } }
        }
        if !wheel {
            self.screen.set_focus();
            unsafe { let _ = SetForegroundWindow(own); }
            let _ = self.panel.focus();
        }
        self.tell_state();
        self.tell("opened", serde_json::json!({ "wheel": wheel, "sony": sony, "keep": keep }));
    }

    fn panel_open(&self) -> bool { unsafe { IsWindowVisible(HWND(self.screen.hwnd() as *mut _)) }.as_bool() }

    fn hide_panel(&self) { unsafe { let _ = ShowWindow(HWND(self.screen.hwnd() as *mut _), SW_HIDE); let _ = ResetEvent(self.shown); } }

    fn close_panel(&mut self) {
        self.hide_panel();
        if !self.game && self.tv_in { let _ = self.proxy.send_event(Event::Quit); } // started by hand: it was the only window
        let before = self.before.take();
        if self.wheel { return; } // the game had the focus all along
        if let Some(h) = before { unsafe { let _ = SetForegroundWindow(HWND(h as *mut _)); } }
    }

    /// What the mod says about the radio wheel.
    fn on_wheel(&mut self, what: &str) {
        match what {
            "open" | "open_sony" | "keep" | "keep_sony" => if !self.panel_open() { self.open_panel(true, what.ends_with("sony"), what.starts_with("keep")) },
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
            Some("ready") => {
                let old = self.settings.get("searches").and_then(|s| serde_json::from_str(s).ok()).unwrap_or(serde_json::Value::Null);
                self.tell("searches", old);
                if let Some(g) = self.settings.get("glass").and_then(|g| g.parse::<u8>().ok()) { self.tell("glass", serde_json::json!(g)); }
                self.tell("guide", serde_json::json!(self.settings.get("guide").is_some()));
                self.tell_state();
            }
            Some("close") => self.close_panel(),
            Some("focus") => self.open_panel(false, false, false),
            Some("site") => { self.hide_panel(); self.show(); }
            Some("keyboard") => { self.hide_panel(); self.sign_in(); }
            Some("code") => { self.settings.set("login", "on"); self.start_tv(); self.tell_state(); }
            Some("guest") => { self.settings.set("login", "off"); self.tell_state(); }
            Some("leave") => self.leave(data["switch"] == true),
            Some("glass") => if let Some(g) = data.as_u64() { self.settings.set("glass", &g.min(100).to_string()); },
            Some("guide") => self.settings.set("guide", "seen"),
            Some("searches") => self.settings.set("searches", &data.to_string()),
            Some("phone") => { self.hide_panel(); self.show(); self.phone(); }
            Some("volume") => if let Some(v) = data.as_u64() { self.command(Cmd::Volume(v.min(100) as u8)); },
            Some("do") => match data.as_str() {
                Some("toggle") => self.command(Cmd::Toggle),
                Some("next") => self.command(Cmd::Next),
                Some("previous") => self.command(Cmd::Previous),
                _ => {}
            },
            Some("open") => self.command(Cmd::Open { video: text("video"), list: text("list") }),
            Some("search") => self.run(&format!("window.__vtr?.find({n}, {})", serde_json::json!(text("q")))),
            Some("suggest") => self.run(&format!("window.__vtr?.suggest({})", serde_json::json!(text("q")))),
            Some("browse") if self.tv_in && (data["tv"] == true || matches!(data["what"].as_str(), Some("home" | "playlists" | "albums"))) =>
                self.run_tv(&format!("window.__vtr?.browse({n}, {})", serde_json::json!(text("what")))),
            Some("browse") => self.run(&format!("window.__vtr?.browse({n}, {})", serde_json::json!(text("what")))),
            _ => {}
        }
    }

    fn run(&self, js: &str) { if let Err(e) = self.view.evaluate_script(js) { log(&format!("page: {e}")); } }

    fn run_tv(&self, js: &str) { if let Some(Err(e)) = self.tv.as_ref().map(|t| t.evaluate_script(js)) { log(&format!("tv page: {e}")); } }

    /// To the page that plays.
    fn play(&self, js: &str) { if self.tv_in { self.run_tv(js) } else { self.run(js) } }

    fn needs_login(&self) -> bool { !self.state.logged_in && self.settings.get("login") != Some("off") }

    fn tell_state(&self) {
        self.tell("login", serde_json::json!({ "needed": self.needs_login(), "code": self.code, "tv": self.tv_in }));
        self.tell("state", serde_json::json!(self.state));
    }

    /// Google's own page, for the keyboard.
    fn sign_in(&mut self) {
        self.asked_login = true;
        if let Err(e) = self.view.load_url(LOGIN) { log(&format!("page: {e}")); }
        self.show();
    }

    fn start_tv(&mut self) {
        if self.tv.is_some() { return; }
        let to_tv = self.proxy.clone();
        let tv = WebViewBuilder::new_with_web_context(&mut self.context)
            .with_focused(false)
            .with_url(TV)
            .with_user_agent(TV_AGENT)
            .with_initialization_script(include_str!("tv.js"))
            .with_additional_browser_args(BROWSER)
            .with_ipc_handler(move |r| if r.uri().host() == Some("www.youtube.com") { let _ = to_tv.send_event(Event::Tv(r.into_body())); })
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .build(&self.tv_window);
        match tv { Ok(v) => self.tv = Some(v), Err(e) => log(&format!("tv page: {e}")) }
    }

    /// A message of tv.js.
    fn tv(&mut self, body: &str) {
        let Ok(mut m) = serde_json::from_str::<serde_json::Value>(body) else { return };
        let data = m["data"].take();
        match m["kind"].as_str() {
            Some("code") => {
                if self.tv_in { log("the television sign-in ended"); self.tv_in = false; self.state(State::default()); }
                self.settings.set("tv", "off");
                if self.code.is_null() { log("the sign-in code is ready"); }
                self.code = data;
                self.tell_state();
            }
            Some("state") => if let Ok(s) = serde_json::from_value::<State>(data) {
                if !self.tv_in {
                    log("signed in with the phone");
                    self.tv_in = true;
                    self.code = serde_json::Value::Null;
                    self.settings.set("tv", "on");
                    self.settings.set("login", "on");
                    self.run("window.__vtr?.pause()");
                    self.state(s);
                    self.tell_state();
                    if !self.game { self.window.set_visible(false); if !self.panel_open() { self.open_panel(false, false, false); } }
                } else { self.state(s); }
            },
            Some("shelves") => self.tell("shelves", data),
            _ => {}
        }
    }

    /// Signs out on this PC, however it was signed in: everything the app's browser keeps is deleted. `switch`: the panel
    /// then asks for the next account; otherwise it goes on without one.
    fn leave(&mut self, switch: bool) {
        self.play("window.__vtr?.pause()");
        unsafe { let _ = ResetEvent(self.paused); }
        self.leaving = true;
        self.tv = None;
        self.tv_in = false;
        self.code = serde_json::Value::Null;
        self.settings.set("tv", "off");
        self.settings.set("login", if switch { "on" } else { "off" });
        self.settings.set("last", "");
        self.state(State::default());
        self.tell_state();
        let p = self.proxy.clone();
        let done = ClearBrowsingDataCompletedHandler::create(Box::new(move |r| {
            if let Err(e) = r { log(&format!("signing out: {e}")); }
            let _ = p.send_event(Event::Cleared);
            Ok(())
        }));
        let r = unsafe { self.view.webview().cast::<ICoreWebView2_13>().and_then(|v| v.Profile()).and_then(|p| p.cast::<ICoreWebView2Profile2>()).and_then(|p| p.ClearBrowsingDataAll(&done)) };
        if let Err(e) = r { log(&format!("signing out: {e}")); self.left(); }
    }

    fn left(&mut self) {
        log("signed out");
        if let Err(e) = self.view.load_url(HOME) { log(&format!("page: {e}")); }
    }

    fn go(&mut self, url: &str) {
        self.opening = Some(Instant::now());
        if self.tv_in {
            if let Some((v, l)) = state::link(url) { self.run_tv(&format!("window.__vtr?.open({}, {})", serde_json::json!(v), serde_json::json!(l))); }
            return;
        }
        if let Err(e) = self.view.load_url(url) { log(&format!("page: {e}")); }
    }

    fn is_paused(&self) -> bool { unsafe { WaitForSingleObject(self.paused, 0) }.0 == 0 }

    fn command(&mut self, cmd: Cmd) {
        if matches!(cmd, Cmd::Play | Cmd::Next | Cmd::Previous | Cmd::Open { .. }) { unsafe { let _ = ResetEvent(self.paused); } }
        let opening = self.opening.is_some_and(|t| t.elapsed() < OPENING);
        match cmd {
            // the player's own button, in the panel or on the phone; the mod's pauses come as Pause
            Cmd::Toggle if self.state.playing && !self.is_paused() => {
                unsafe { let _ = SetEvent(self.paused); } // first: or the mod plays it again
                self.command(Cmd::Pause);
            }
            Cmd::Toggle => self.command(Cmd::Play),
            Cmd::Play if self.state.loaded => self.play("window.__vtr?.play()"),
            // nothing chosen yet: the song of last time, or the first one of the page. Not over the sign-in
            Cmd::Play if !opening && !self.asked_login && !self.needs_login() => match self.settings.get("last").and_then(state::link).and_then(|(v, l)| watch_url(&v, &l)) {
                Some(url) => self.go(&url),
                None => { self.opening = Some(Instant::now()); self.play("window.__vtr?.play()"); }
            },
            Cmd::Play => {}
            Cmd::Pause => self.play("window.__vtr?.pause()"),
            Cmd::Next => self.play("window.__vtr?.next()"),
            Cmd::Previous => self.play("window.__vtr?.previous()"),
            Cmd::Volume(v) => self.play(&format!("window.__vtr?.volume({v})")),
            Cmd::Open { video, list } => if let Some(url) = watch_url(&video, &list) { self.go(&url); },
        }
    }

    /// A message of page.js.
    fn page(&mut self, body: &str) {
        let Ok(mut m) = serde_json::from_str::<serde_json::Value>(body) else { return };
        let data = m["data"].take();
        match m["kind"].as_str() {
            Some("state") => if let Ok(s) = serde_json::from_value::<State>(data) { self.music(s); },
            Some("found") => {
                let n = data["n"].as_u64().unwrap_or(0);
                self.shared.found(n, serde_json::from_value(data["songs"].clone()).unwrap_or_default());
            }
            Some("panel_found") => self.tell("found", data),
            Some("suggested") => self.tell("suggested", data),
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

    /// The player of YouTube Music's site.
    fn music(&mut self, s: State) {
        if self.leaving { if s.logged_in { return; } self.leaving = false; }
        if s.logged_in {
            if self.asked_login {
                self.asked_login = false;
                log("signed in");
                if self.game { self.hide(); }
            }
            if self.tv.take().is_some() { // the site's own sign-in is the better one
                self.tv_in = false;
                self.code = serde_json::Value::Null;
                self.settings.set("tv", "off");
            }
        } else if self.tv_in { return; } else if self.tv.is_none() && (self.settings.get("tv") == Some("on") || self.settings.get("login") != Some("off")) {
            log("not signed in: the panel shows the code");
            self.start_tv();
        }
        self.state(s);
    }

    fn state(&mut self, s: State) {
        if s.playing { self.opening = None; }
        if s.playing && !s.ad { if let Some((v, l)) = state::link(&s.url) { if let Some(u) = watch_url(&v, &l) { self.settings.set("last", &u); } } }
        if let Some(m) = &mut self.media { if let Err(e) = m.update(&s) { log(&format!("media session: {e}")); } }
        let changed = s.logged_in != self.state.logged_in;
        *self.shared.state.lock().unwrap() = s.clone();
        self.state = s;
        if changed { self.tell_state(); } else if self.panel_open() { self.tell("state", serde_json::json!(self.state)); }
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
    // how many times it started again after a crash of WebView2 (below)
    let again: u32 = args.iter().position(|a| a == "--again").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(0);
    let _ = std::fs::create_dir_all(settings::dir());

    // one at a time: a second start shows the first one's window, unless the game asked for it
    let shown = unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Nicknrss.VIceTubeRadio"));
        let e = CreateEventW(None, false, false, w!("Local\\VIceTubeRadio_show"));
        let mut there = GetLastError() == ERROR_ALREADY_EXISTS;
        let Ok(mut e) = e else { return };
        // started again after a crash: the one before is still closing
        for _ in 0..50 {
            if !there || again == 0 { break; }
            let _ = CloseHandle(e);
            std::thread::sleep(Duration::from_millis(100));
            let Ok(new) = CreateEventW(None, false, false, w!("Local\\VIceTubeRadio_show")) else { return };
            there = GetLastError() == ERROR_ALREADY_EXISTS;
            e = new;
        }
        if there { if game.is_none() { let _ = SetEvent(e); } return; }
        e.0 as isize
    };
    if let Ok(me) = std::env::current_exe() { let _ = std::fs::write(settings::dir().join("app_path.txt"), me.to_string_lossy().as_bytes()); }
    log(&format!("VIceTubeRadio {} started{}", env!("CARGO_PKG_VERSION"), if game.is_some() { " by the game" } else { "" }));

    let mut settings = Settings::load();
    let key = settings.get("remote_key").map(str::to_string).unwrap_or_else(remote::new_key);
    settings.set("remote_key", &key);
    if settings.get("hotkey").is_none() { settings.set("hotkey", HOTKEY); }

    let started = Instant::now();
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

    // overlays that hook every program (RivaTuner's, for one) can crash WebView2's browser, and all the pages with it
    let (p, mut token) = (proxy.clone(), 0);
    let failed = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        let mut kind = Default::default();
        if let Some(a) = args { unsafe { a.ProcessFailedKind(&mut kind)?; } }
        if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED { let _ = p.send_event(Event::Crashed); }
        Ok(())
    }));
    if let Err(e) = unsafe { view.webview().add_ProcessFailed(&failed, &mut token) } { log(&format!("WebView2: {e}")); }

    // the panel: its page is this program's own, and goes nowhere else
    let to_panel = proxy.clone();
    let screen = WindowBuilder::new().with_focused(false).with_title("VIceTubeRadio").with_visible(false).with_decorations(false).with_transparent(true)
        .with_undecorated_shadow(false)
        // the page's own transparency and nothing of Windows' behind it: its way to make a window transparent draws a frosted square there
        .with_no_redirection_bitmap(true)
        .with_always_on_top(true).with_resizable(false).with_skip_taskbar(true).with_window_icon(icon()).build(&events);
    let screen = match screen { Ok(w) => w, Err(e) => { log(&format!("panel: {e}")); return; } };
    plain(screen.hwnd());
    let panel = WebViewBuilder::new_with_web_context(&mut context)
        .with_focused(false) // the game keeps the keyboard
        .with_html(include_str!("panel.html"))
        .with_transparent(true)
        .with_additional_browser_args(BROWSER)
        .with_ipc_handler(move |r| { let _ = to_panel.send_event(Event::Panel(r.into_body())); })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .build(&screen);
    let panel = match panel { Ok(v) => v, Err(e) => { log(&format!("panel: {e}")); return; } };

    let tv_window = WindowBuilder::new().with_focused(false).with_title("VIceTubeRadio TV").with_visible(false).with_skip_taskbar(true)
        .with_inner_size(LogicalSize::new(960.0, 540.0)).build(&events);
    let tv_window = match tv_window { Ok(w) => w, Err(e) => { log(&format!("tv window: {e}")); return; } };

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

    let shown = match unsafe { CreateEventW(None, true, false, w!("Local\\VIceTubeRadio_panel")) } { Ok(e) => e, Err(e) => { log(&format!("panel event: {e}")); return; } };
    let paused = match unsafe { CreateEventW(None, true, false, w!("Local\\VIceTubeRadio_paused")) } { Ok(e) => e, Err(e) => { log(&format!("pause event: {e}")); return; } };
    let mut app = App { shown, paused, leaving: false, wheel: false, window, view, screen, panel, tv_window, tv: None, tv_in: false, code: serde_json::Value::Null, context, media, shared: remote::Shared::new(key), settings, proxy, state: State::default(), game: game.is_some(),
                        before: None, asked_login: false, opening: None, port: None };
    if app.settings.get("remote") == Some("on") { app.serve(); }

    events.run(move |event, _, flow| {
        let _ = &keys; // lives as long as the window
        *flow = ControlFlow::Wait;
        match event {
            Tao::UserEvent(e) => match e {
                Event::Page(body) => app.page(&body),
                Event::Tv(body) => app.tv(&body),
                Event::Do(cmd) => app.command(cmd),
                Event::Search(n, q) => app.run(&format!("window.__vtr?.search({n}, {})", serde_json::json!(q))),
                Event::Panel(body) => app.panel(&body),
                Event::Toggle => if app.panel_open() { app.close_panel() } else if app.window.is_visible() && app.game { app.hide() } else { app.open_panel(false, false, false) },
                Event::Wheel(what) => app.on_wheel(what),
                Event::Cleared => app.left(),
                Event::Show => if app.tv_in { app.open_panel(false, false, false) } else { app.show() },
                Event::Crashed => {
                    // not for ever: five in one game, unless it held for ten minutes
                    let times = if started.elapsed() > Duration::from_secs(600) { 1 } else { again + 1 };
                    log(&format!("WebView2 crashed: starting again ({times})"));
                    if let (true, Ok(me)) = (times <= 5, std::env::current_exe()) {
                        let mut c = std::process::Command::new(me);
                        if let Some(pid) = game { c.args(["--game", &pid.to_string()]); }
                        let _ = c.args(["--again", &times.to_string()]).spawn();
                    }
                    *flow = ControlFlow::Exit;
                }
                Event::Quit => { log("closing"); *flow = ControlFlow::Exit; }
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
    let width = w.min(h * 16 / 9) * 64 / 100;
    let height = (h * 69 / 100).min(width * 50 / 100);
    (r.left + (w - width) / 2, r.top + h * 28 / 100, width, height)
}

/// No border, corners, shadow or frosted glass around or behind the panel: it draws itself, its edge too. The glass comes
/// from programs that give it to every window as it is made (Windhawk's Translucent Windows): a plain popup, as this makes
/// it, is not one of theirs, and what they did is taken back.
fn plain(hwnd: isize) {
    use windows::Win32::Graphics::Dwm::{DwmEnableBlurBehindWindow, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_NONE, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWM_BB_ENABLE, DWM_BLURBEHIND};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowLongPtrW, GWL_STYLE, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_POPUP};
    let (corner, none, back) = (DWMWCP_DONOTROUND.0, DWMWA_COLOR_NONE, DWMSBT_NONE.0);
    let own = HWND(hwnd as *mut _);
    unsafe {
        // the window library leaves the title bar's style on, and Windows its faint buttons in the corner
        SetWindowLongPtrW(HWND(hwnd as *mut _), GWL_STYLE, (WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0 as isize);
        let _ = DwmSetWindowAttribute(HWND(hwnd as *mut _), DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const corner).cast(), 4);
        let _ = DwmSetWindowAttribute(HWND(hwnd as *mut _), DWMWA_BORDER_COLOR, (&raw const none).cast(), 4);
        let _ = DwmSetWindowAttribute(own, DWMWA_SYSTEMBACKDROP_TYPE, (&raw const back).cast(), 4);
        let _ = DwmExtendFrameIntoClientArea(own, &MARGINS::default());
        let _ = DwmEnableBlurBehindWindow(own, &DWM_BLURBEHIND { dwFlags: DWM_BB_ENABLE, ..Default::default() });
        // the older kind of glass; Windows has no documented way to it. {19 = accent policy, {0 = none, ..}, its size}
        if let Some(f) = GetModuleHandleW(w!("user32.dll")).ok().and_then(|m| GetProcAddress(m, windows::core::s!("SetWindowCompositionAttribute"))) {
            #[repr(C)] struct Data { kind: u32, at: *mut [u32; 4], size: usize }
            let f: unsafe extern "system" fn(HWND, *mut Data) -> i32 = std::mem::transmute(f);
            let mut policy = [0u32; 4];
            f(own, &mut Data { kind: 19, at: &mut policy, size: 16 });
        }
    }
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
