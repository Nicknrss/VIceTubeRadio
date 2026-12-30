//! The phone's remote: a small web page served on the local network. Only private addresses are answered, and every
//! call needs the key from the QR code (128 random bits, sent in a header a foreign web page cannot add).
use crate::state::{is_id, link, Cmd, Event, State};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;
use tiny_http::{Header, Method, Request, Response, Server};

const PORTS: std::ops::Range<u16> = 47810..47820;
const PAGE: &str = include_str!("remote.html");

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Song { id: String, title: String, by: String, art: String }

pub struct Shared {
    pub state: Mutex<State>,
    pub key: Mutex<String>,
    waiting: Mutex<HashMap<u64, mpsc::Sender<Vec<Song>>>>,
    number: AtomicU64,
}

impl Shared {
    pub fn new(key: String) -> Arc<Self> {
        Arc::new(Shared { state: Mutex::default(), key: Mutex::new(key), waiting: Mutex::default(), number: AtomicU64::new(1) })
    }
    /// The page's answer to search `n`.
    pub fn found(&self, n: u64, mut songs: Vec<Song>) {
        songs.retain(|s| is_id(&s.id));
        if let Some(tx) = self.waiting.lock().unwrap().remove(&n) { let _ = tx.send(songs); }
    }
}

pub fn new_key() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("Windows' random numbers");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Starts answering; the port, or None if none of them is free.
pub fn start(shared: Arc<Shared>, proxy: EventLoopProxy<Event>) -> Option<u16> {
    let (server, port) = PORTS.into_iter().find_map(|p| Server::http(("0.0.0.0", p)).ok().map(|s| (Arc::new(s), p)))?;
    for _ in 0..4 {
        let (server, shared, proxy) = (server.clone(), shared.clone(), proxy.clone());
        std::thread::spawn(move || while let Ok(r) = server.recv() { answer(r, &shared, &proxy); });
    }
    Some(port)
}

fn near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local(),
        IpAddr::V6(a) => a.is_loopback() || a.to_ipv4_mapped().is_some_and(|a| near(IpAddr::V4(a))),
    }
}

/// As long for a wrong key as for a right one.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && !a.is_empty() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn answer(mut r: Request, shared: &Shared, proxy: &EventLoopProxy<Event>) {
    let (status, kind, body) = respond(&mut r, shared, proxy);
    let h = |k: &str, v: &str| Header::from_bytes(k, v).expect("a plain header");
    let _ = r.respond(Response::from_string(body).with_status_code(status).with_header(h("Content-Type", kind))
        .with_header(h("Cache-Control", "no-store")).with_header(h("X-Content-Type-Options", "nosniff"))
        .with_header(h("Referrer-Policy", "no-referrer")).with_header(h("X-Frame-Options", "DENY"))
        .with_header(h("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src https:; connect-src 'self'")));
}

fn respond(r: &mut Request, shared: &Shared, proxy: &EventLoopProxy<Event>) -> (u16, &'static str, String) {
    const JSON: &str = "application/json; charset=utf-8";
    let no = |code| (code, JSON, "{}".to_string());
    if !r.remote_addr().is_some_and(|a| near(a.ip())) { return no(403); }
    let url = r.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    if path == "/" && *r.method() == Method::Get { return (200, "text/html; charset=utf-8", PAGE.into()); }
    let key = r.headers().iter().find(|h| h.field.equiv("X-Key")).map(|h| h.value.as_str().to_string()).unwrap_or_default();
    if !same(&key, &shared.key.lock().unwrap()) { return no(403); }
    match (r.method(), path) {
        (Method::Get, "/api/state") => (200, JSON, serde_json::to_string(&*shared.state.lock().unwrap()).unwrap_or_default()),
        (Method::Get, "/api/search") => {
            let q: String = decode(query.strip_prefix("q=").unwrap_or("")).chars().take(200).collect();
            let n = shared.number.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = mpsc::channel();
            shared.waiting.lock().unwrap().insert(n, tx);
            let _ = proxy.send_event(Event::Search(n, q));
            let songs = rx.recv_timeout(Duration::from_secs(8)).unwrap_or_default();
            shared.waiting.lock().unwrap().remove(&n);
            (200, JSON, serde_json::to_string(&songs).unwrap_or_default())
        }
        (Method::Post, "/api/cmd") => {
            let mut body = String::new();
            if r.as_reader().take(4096).read_to_string(&mut body).is_err() { return no(400); }
            match command(&body) { Some(c) => { let _ = proxy.send_event(Event::Do(c)); no(200) } None => no(400) }
        }
        _ => no(404),
    }
}

fn command(body: &str) -> Option<Cmd> {
    #[derive(Deserialize)]
    struct Body { c: String, #[serde(default)] v: Option<String> }
    let b: Body = serde_json::from_str(body).ok()?;
    let v = b.v.unwrap_or_default();
    Some(match b.c.as_str() {
        "toggle" => Cmd::Toggle,
        "next" => Cmd::Next,
        "previous" => Cmd::Previous,
        "volume" => Cmd::Volume(v.parse::<u8>().ok()?.min(100)),
        // a song starts its own radio, so more songs follow it
        "song" if is_id(&v) => Cmd::Open { list: format!("RDAMVM{v}"), video: v },
        "open" => { let (video, list) = link(&v)?; Cmd::Open { video, list } }
        _ => return None,
    })
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten()
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match hex { Some(x) => { out.push(x); i += 3; } None => { out.push(if b[i] == b'+' { b' ' } else { b[i] }); i += 1; } }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// This PC on the local network: a connected Ethernet or Wi-Fi adapter with a gateway, so not a VPN's address.
pub fn lan_ip() -> Option<Ipv4Addr> {
    use ipconfig::{IfType, OperStatus};
    let all = ipconfig::get_adapters().ok()?;
    let mut found: Vec<(u32, Ipv4Addr)> = all.iter()
        .filter(|a| a.oper_status() == OperStatus::IfOperStatusUp && !a.gateways().is_empty())
        .filter(|a| matches!(a.if_type(), IfType::EthernetCsmacd | IfType::Ieee80211))
        .flat_map(|a| a.ip_addresses().iter().filter_map(|ip| match ip {
            IpAddr::V4(v) if v.is_private() => Some((a.ipv4_metric(), *v)), _ => None }).collect::<Vec<_>>())
        .collect();
    found.sort();
    found.first().map(|x| x.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn who_may() {
        for (ip, ok) in [("192.168.1.5", true), ("10.0.0.2", true), ("127.0.0.1", true), ("8.8.8.8", false), ("::ffff:192.168.1.5", true), ("2001:db8::1", false)] {
            assert_eq!(near(ip.parse().unwrap()), ok, "{ip}");
        }
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("", "") && !same("ab", "abc"));
        assert_ne!(new_key(), new_key());
        assert_eq!(new_key().len(), 32);
    }
    #[test]
    fn commands() {
        assert_eq!(command(r#"{"c":"next"}"#), Some(Cmd::Next));
        assert_eq!(command(r#"{"c":"volume","v":"130"}"#), Some(Cmd::Volume(100)));
        assert_eq!(command(r#"{"c":"song","v":"QAo_Ycocl1E"}"#), Some(Cmd::Open { video: "QAo_Ycocl1E".into(), list: "RDAMVMQAo_Ycocl1E".into() }));
        assert_eq!(command(r#"{"c":"song","v":"a');alert(1)"}"#), None);
        assert_eq!(command(r#"{"c":"open","v":"https://example.com/?v=a"}"#), None);
        assert_eq!(command("x"), None);
    }
    #[test]
    fn words() { assert_eq!(decode("caf%C3%A9+a%20b%zz%"), "café a b%zz%"); }
}
