//! VIceTubeRadio.exe: YouTube Music in a window of its own, for the station on GTA VI's radio (asi/).
//! - opens by itself with the game (`--game <pid>`, from asi/src/player.rs), hidden, and closes with it;
//! - Ctrl+Shift+Y shows it over the game and hides it again (`hotkey` in settings.ini);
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
use tao::platform::windows::WindowExtWindows;
use tao::window::{Icon, Window, WindowBuilder};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{SetCurrentProcessExplicitAppUserModelID, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow, SW_SHOWNORMAL};
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

const HOME: &str = "https://music.youtube.com/";
const LOGIN: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
const HOTKEY: &str = "Ctrl+Shift+Y";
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
    window: Window,
    view: WebView,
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
    let window = match WindowBuilder::new().with_title("VIceTubeRadio").with_inner_size(LogicalSize::new(1180.0, 760.0))
        .with_visible(game.is_none()).with_window_icon(icon()).build(&events) {
        Ok(w) => w,
        Err(e) => { log(&format!("window: {e}")); return; }
    };
    // before the page: its first report finds it
    let media = media::Media::new(window.hwnd(), proxy.clone()).map_err(|e| log(&format!("media session: {e}"))).ok();

    let mut context = WebContext::new(Some(settings::dir().join("WebView2")));
    let (to_page, home) = (proxy.clone(), HOME.to_string());
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(home)
        .with_initialization_script(include_str!("page.js"))
        // the page plays in a hidden window; wry's own arguments are kept; the media session is ours (media.rs)
        .with_additional_browser_args("--autoplay-policy=no-user-gesture-required --disable-background-timer-throttling \
            --disable-renderer-backgrounding --disable-backgrounding-occluded-windows \
            --disable-features=HardwareMediaKeyHandling,CalculateNativeWinOcclusion,msWebOOUI,msPdfOOUI,msSmartScreenProtection")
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
    if let Some(pid) = game {
        let p = proxy.clone();
        std::thread::spawn(move || {
            unsafe { if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) { WaitForSingleObject(h, INFINITE); } }
            let _ = p.send_event(Event::Quit);
        });
    }

    let mut app = App { window, view, media, shared: remote::Shared::new(key), settings, proxy, state: State::default(), game: game.is_some(),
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
                Event::Toggle => if app.window.is_visible() && app.window.is_focused() { app.hide() } else { app.show() },
                Event::Show => app.show(),
                Event::Quit => { log("the game closed"); *flow = ControlFlow::Exit; }
            },
            Tao::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                // with the game, closing only puts it away: the station still needs it
                if app.game { app.hide(); } else { *flow = ControlFlow::Exit; }
            }
            _ => {}
        }
    });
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
