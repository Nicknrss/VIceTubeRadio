//! The app's own Windows media session: what the mod (asi/src/player.rs) finds, reads and controls. WebView2 has one
//! too, but it is called "msedgewebview2.exe" for every program that uses WebView2, so main.rs turns that one off.
use crate::state::{Cmd, Event, State};
use tao::event_loop::EventLoopProxy;
use windows::core::{factory, Result, HSTRING};
use windows::Foundation::{TypedEventHandler, Uri};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls, SystemMediaTransportControlsButton as Button,
    SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
};
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;

pub struct Media { smtc: SystemMediaTransportControls, shown: Option<(String, String, String, String)>, playing: Option<bool> }

impl Media {
    pub fn new(hwnd: isize, proxy: EventLoopProxy<Event>) -> Result<Self> {
        let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let smtc: SystemMediaTransportControls = unsafe { interop.GetForWindow(HWND(hwnd as *mut _))? };
        smtc.SetIsEnabled(true)?;
        smtc.SetIsPlayEnabled(true)?;
        smtc.SetIsPauseEnabled(true)?;
        smtc.SetIsNextEnabled(true)?;
        smtc.SetIsPreviousEnabled(true)?;
        smtc.ButtonPressed(&TypedEventHandler::<SystemMediaTransportControls, Pressed>::new(move |_, args| {
            let cmd = match args.as_ref().map(|a| a.Button()).transpose()? {
                Some(Button::Play) => Cmd::Play,
                Some(Button::Pause) => Cmd::Pause,
                Some(Button::Next) => Cmd::Next,
                Some(Button::Previous) => Cmd::Previous,
                _ => return Ok(()),
            };
            let _ = proxy.send_event(Event::Do(cmd));
            Ok(())
        }))?;
        let mut m = Media { smtc, shown: None, playing: None };
        m.update(&State::default())?; // there from the start: the station can ask it to play before a song was chosen
        Ok(m)
    }

    pub fn update(&mut self, s: &State) -> Result<()> {
        if self.playing != Some(s.playing) {
            self.smtc.SetPlaybackStatus(if s.playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })?;
            self.playing = Some(s.playing);
        }
        let title = if s.title.is_empty() { "YouTube Music" } else { &s.title };
        let now = (title.to_string(), s.artist.clone(), s.album.clone(), s.art.clone());
        if self.shown.as_ref() == Some(&now) { return Ok(()); }
        let d = self.smtc.DisplayUpdater()?;
        d.ClearAll()?;
        d.SetType(MediaPlaybackType::Music)?;
        let m = d.MusicProperties()?;
        m.SetTitle(&HSTRING::from(title))?;
        m.SetArtist(&HSTRING::from(&s.artist))?;
        m.SetAlbumTitle(&HSTRING::from(&s.album))?;
        if s.art.starts_with("https://") {
            if let Ok(uri) = Uri::CreateUri(&HSTRING::from(&s.art)) { d.SetThumbnail(&RandomAccessStreamReference::CreateFromUri(&uri)?)?; }
        }
        d.Update()?;
        self.shown = Some(now);
        Ok(())
    }
}
