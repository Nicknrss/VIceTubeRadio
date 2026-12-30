<div align="center">

<img src="logo.png" alt="" width="150">

# VIceTubeRadio

**YouTube Music as a real station on GTA VI's radio.**
It plays from the car like any other station, and you choose the music over the game or from your phone.

</div>

> **Status: early version, not tried in the game yet, and no release yet:** [build it](#building) to try it. The code that touches the game comes from [GTA VI Spotify Radio](https://github.com/c4k3ss/GTA-VI-Spotify-Radio) 0.3.5, which is tested on several ports. The YouTube Music side is new.
> A fan project, not affiliated with Rockstar Games, Take-Two Interactive, Google or YouTube.

## What it does

- **A station on the wheel:** "YouTube Music", with the song, the artists and the album cover.
- **Through the game's audio:** the car's speakers, the radio volume and the game's effects.
- **YouTube Music over the game:** `Ctrl+Shift+Y` shows it and puts it away again.
- **Your phone as the remote:** read a QR code, then play, pause, skip, search and change the volume.
- **Follows the radio:** tune in and it plays, tune away and it pauses.
- **Dances to the beat:** the in-car dance follows the song's tempo.

It is written in Rust. The two pages it shows, the phone's remote and a small script inside YouTube Music, are HTML and JavaScript, because that is what a browser runs.

## Requirements

- GTA VI, the Xbox Series build **1.0.2.1**, on a PC port that loads `.asi` files. On another build it changes nothing.
- **Windows 11.** It comes with the WebView2 Runtime, which the app needs.
- The game in a window or borderless, to see YouTube Music over it.

## Install

1. Download `VIceTubeRadio.zip` from the [releases](https://github.com/Nicknrss/VIceTubeRadio/releases).
2. Close the game and put `VIceTubeRadio.asi` and `VIceTubeRadio.exe` in your port's `mods` folder.
3. Open `VIceTubeRadio.exe` once. **It asks you to sign in to YouTube first**, on Google's own page. The app never sees your password; the sign-in stays in its own browser profile on your PC.
4. Start the game, get in a car and pick **YouTube Music** on the wheel.

The app opens and closes with the game from then on. Do not use it together with GTA VI Spotify Radio (`vi_radio.asi`): both change the same places, so this one stays idle if it finds the other.

## Your phone

1. In the YouTube Music window, press **Phone**.
2. Point the phone's camera at the code. The phone and the PC must be on the same network.
3. If Windows asks about the firewall, allow **private networks**.

The remote is off until you press that button. It answers only devices on your local network that have the key in the code. The connection is plain HTTP, so use it on a network you trust. **Disconnect phones** makes a new key.

## Controls

| | |
|---|---|
| `Ctrl+Shift+Y` | show or hide YouTube Music (`hotkey` in `%LOCALAPPDATA%\VIceTubeRadio\settings.ini`) |
| D-pad left (wheel) + **B** / **Circle** | next song |
| D-pad left (wheel) + **X** / **Square** | previous song |

## Other ways to play

The station looks for VIceTubeRadio's own window first, then the desktop apps [Pear Desktop](https://github.com/pear-devs/pear-desktop) and [YouTube Music Desktop App](https://github.com/ytmdesktop/ytmdesktop), then a browser playing YouTube Music. In a browser, **the sound of every tab goes to the station**, because a browser plays them all together. The phone's remote and the shortcut work only with VIceTubeRadio's own window.

## Settings

A `VIceTubeRadio.toml` next to the `.asi`, one setting per line. All are optional.

| Setting | Default | |
|---|---|---|
| `player` | `auto` | `app`, `desktop` or `browser` uses only that one |
| `open_player` | `true` | open `VIceTubeRadio.exe` with the game |
| `album_art` | `true` | the song's cover as the station's icon |
| `volume_db` | `0` | the station louder or quieter, from -20 to 10 |
| `pause_on_start` | `true` | pause music that was already playing when the game loads |
| `continuous_playback` | `false` | go on unheard while you are on another station |
| `world_radios` | `false` | other cars' and shops' radios play it too |
| `controller_skip` | `true` | the controller buttons above |
| `auto_update` | `on` | `ask` or `off`; updates the `.asi` from this repository's releases |
| `auto_update_rc` | `off` | also take test versions |

For your own station icon: `VIceTubeRadio.exe icon picture.png icon_rgba.bin`, and put the file next to the `.asi`.

## Good to know

- **Ads play on the station** without YouTube Premium.
- Keep YouTube Music's own volume at 100% and use the radio's.
- While the station plays, the app is turned down in Windows' volume mixer, so you hear it only through the game. It goes back up when you tune away or close the game. After a crash, the next game start puts it back.
- Your antivirus may say the game is using the microphone. It is the capture of the music app's sound; no microphone is read.

**Something wrong?** Open an issue with `VIceTubeRadio.log`, next to the `.asi`.

## From the same author

VIceTubeRadio is one of four projects for playing GTA VI on PC. Each one works on its own.

| | |
|---|---|
| **[VIceStation](https://github.com/Nicknrss/VIceStation)** | **Start here to play.** Installs the PC port that fits your graphics card, tunes it, explains crashes and backs up your saves. |
| **[VIceMenu](https://github.com/Nicknrss/VIceMenu)** | The in-game menu for story mode: characters and vehicles. |
| **[VIce Codex](https://github.com/Nicknrss/vice-codex)** | The 100% guide that reads your save. |

## Building

[Rust](https://rustup.rs) with the MSVC toolchain; `rust-toolchain.toml` picks the version.

```
cargo build --release
cargo test --release
```

Rename `target\release\vice_tube_radio.dll` to `VIceTubeRadio.asi`. `asi/` is the station inside the game and `app/` is the window and the phone's remote.

## Licence and credits

MIT, see [`LICENSE`](LICENSE).

- **[GTA VI Spotify Radio](https://github.com/c4k3ss/GTA-VI-Spotify-Radio)** by c4k3ss (MIT): the station, the audio in the game, the wheel, the dance and the updates are its work, adapted here.
- **[VI-Patch](https://github.com/ZiZc3/VI-Patch)**: the custom radio's wave player method, by way of the project above.

No game files or game code are included.
