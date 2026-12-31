//! What the page, the media session, the phone and the window tell each other.
use serde::{Deserialize, Serialize};

/// The player as page.js reports it. It comes from a web page: data, never code or paths.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art: String,
    pub playing: bool,
    pub ad: bool,
    pub loaded: bool,
    pub logged_in: bool,
    pub at: f64,
    pub length: f64,
    pub volume: f64,
    /// The song's own address, to go on from at the next start.
    pub url: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd { Play, Pause, Toggle, Next, Previous, Volume(u8), Open { video: String, list: String } }

#[derive(Debug)]
pub enum Event {
    Page(String),
    /// A message of YouTube's page for televisions (tv.js).
    Tv(String),
    Do(Cmd),
    /// A search from the phone: its number and the words; the answer goes to remote.rs.
    Search(u64, String),
    /// A message of the panel (panel.html).
    Panel(String),
    /// The radio wheel, through the mod (asi/src/player.rs): the panel opens, closes, or does one of its `act`s.
    Wheel(&'static str),
    /// The shortcut: the panel opens with the keyboard focus, or closes.
    Toggle,
    /// Started again by hand: the full window.
    Show,
    /// The browser's data is deleted: signed out.
    Cleared,
    /// WebView2 itself crashed: the app starts again.
    Crashed,
    Quit,
}

/// YouTube's ids: letters, digits, - and _. Anything else is dropped, so nothing else gets into an address or a script.
pub fn is_id(s: &str) -> bool { !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') }

/// A pasted YouTube or YouTube Music link: (video, list), either may be empty.
pub fn link(text: &str) -> Option<(String, String)> {
    let rest = text.trim().strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let arg = |k: &str| query.split(['&', '#']).find_map(|p| p.strip_prefix(k)?.strip_prefix('=')).filter(|v| is_id(v)).unwrap_or("").to_string();
    let (video, list) = match host {
        "youtu.be" => (Some(path).filter(|p| is_id(p)).unwrap_or("").to_string(), arg("list")),
        "music.youtube.com" | "www.youtube.com" | "youtube.com" | "m.youtube.com" => (arg("v"), arg("list")),
        _ => return None,
    };
    (!video.is_empty() || !list.is_empty()).then_some((video, list))
}

pub fn watch_url(video: &str, list: &str) -> Option<String> {
    let mut args = Vec::new();
    if is_id(video) { args.push(format!("v={video}")); }
    if is_id(list) { args.push(format!("list={list}")); }
    (!args.is_empty()).then(|| format!("https://music.youtube.com/watch?{}", args.join("&")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links() {
        let l = |s: &str| link(s).map(|(a, b)| format!("{a}|{b}"));
        assert_eq!(l("https://music.youtube.com/watch?v=QAo_Ycocl1E&list=RDAMVM1").as_deref(), Some("QAo_Ycocl1E|RDAMVM1"));
        assert_eq!(l(" https://youtu.be/QAo_Ycocl1E?si=x ").as_deref(), Some("QAo_Ycocl1E|"));
        assert_eq!(l("https://music.youtube.com/playlist?list=LM").as_deref(), Some("|LM"));
        assert_eq!(l("https://example.com/watch?v=QAo_Ycocl1E"), None);
        assert_eq!(l("https://music.youtube.com/watch?v=a'b"), None);
        assert_eq!(l("toto africa"), None);
    }
    #[test]
    fn addresses() {
        assert_eq!(watch_url("abc", "").as_deref(), Some("https://music.youtube.com/watch?v=abc"));
        assert_eq!(watch_url("", "LM").as_deref(), Some("https://music.youtube.com/watch?list=LM"));
        assert_eq!(watch_url("\"", "x y"), None);
    }
}
