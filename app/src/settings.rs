//! %LOCALAPPDATA%\VIceTubeRadio\settings.ini: `key=value` lines, as in the other VIce projects.
use std::collections::BTreeMap;
use std::path::PathBuf;

pub fn dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("VIceTubeRadio")
}

pub struct Settings { map: BTreeMap<String, String> }

impl Settings {
    pub fn load() -> Self { Settings { map: parse(&std::fs::read_to_string(dir().join("settings.ini")).unwrap_or_default()) } }
    pub fn get(&self, key: &str) -> Option<&str> { self.map.get(key).map(String::as_str).filter(|v| !v.is_empty()) }
    pub fn set(&mut self, key: &str, value: &str) {
        if self.map.get(key).is_some_and(|v| v == value) { return; }
        self.map.insert(key.into(), value.replace(['\r', '\n'], " "));
        let text: String = self.map.iter().map(|(k, v)| format!("{k}={v}\r\n")).collect();
        // whole or not at all: written beside it, then renamed over it
        let (file, new) = (dir().join("settings.ini"), dir().join("settings.new"));
        if std::fs::write(&new, text).and_then(|_| std::fs::rename(&new, &file)).is_err() { crate::log("settings.ini could not be written"); }
    }
}

fn parse(t: &str) -> BTreeMap<String, String> {
    t.lines().map(str::trim).filter(|l| !l.starts_with(['#', ';']))
        .filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string())).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn lines() {
        let m = super::parse("# x=1\r\nHotkey = Ctrl+Shift+Y\r\nlast=https://a/?v=b\r\nbad");
        assert_eq!(m.len(), 2);
        assert_eq!(m["hotkey"], "Ctrl+Shift+Y");
        assert_eq!(m["last"], "https://a/?v=b");
    }
}
