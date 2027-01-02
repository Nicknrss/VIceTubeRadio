<div align="center">

<img src="logo.png" alt="" width="150">

# VIceTubeRadio

**YouTube Music as a real station on GTA VI's radio.**
It plays from the car like any other station, and you choose the music with the controller, under the radio wheel.

**[User guide](docs/GUIDE.md)** · **[Guia em português](docs/GUIA.md)**

<img src="docs/in-game.jpg" alt="GTA VI with the radio wheel open on the YouTube Music station and the VIceTubeRadio panel under it: the song playing on the left, the home page with mixes on the right" width="900">

<sub>In the game, version 0.3.0. The panel has changed since: see <a href="#controls">Controls</a>.</sub>

</div>

> **Status: beta.** I am still working on it and updating it often, so expect some bugs. **Testing it helps a lot:** good or bad, tell me how it went in an [issue](https://github.com/Nicknrss/VIceTubeRadio/issues), with your port, your controller and `VIceTubeRadio.log` from the `mods` folder.
>
> Version 0.3.0 was played in the game on one port, Vodka Continued AMD: the station, the covers and the panel work. On CNF, the station, the panel, the wheel that stays open and the pause work in the game (0.4.2), and so do the covers on the wheel and its own buttons (0.5.1). The look of the panel in 0.5.1 is tested only outside the game so far. The code that touches the game comes from [GTA VI Spotify Radio](https://github.com/c4k3ss/GTA-VI-Spotify-Radio) 0.3.5, which is tested on several ports.
> A fan project, not affiliated with Rockstar Games, Take-Two Interactive, Google or YouTube.

## What it does

<div align="center">
<img src="docs/wheel.jpg" alt="The radio wheel with YouTube Music chosen between the game's own stations, showing the album cover, Un Verano Sin Ti and Bad Bunny" width="700">
</div>

- **A station on the wheel:** "YouTube Music", with the song, the artists and the album cover.
- **Through the game's audio:** the car's speakers, the radio volume and the game's effects.
- **Choose without leaving the game:** pick the station on the radio wheel and a panel opens under the radios, with your home page, playlists, albums and their songs. Let go of the d-pad: the wheel stays open until you close it.
- **Search with the controller:** keys on the screen, suggestions as you type, your recent searches, and songs, videos, artists, albums and playlists.
- **The keyboard:** `Ctrl+Shift+Y` opens the same panel for the keyboard and the mouse.
- **Your phone as the remote:** read a QR code, then play, pause, skip, search and change the volume.
- **Follows the radio:** tune in and it plays, tune away and it pauses.
- **Dances to the beat:** the in-car dance follows the song's tempo.

It is written in Rust. The pages it shows and the small scripts inside YouTube's pages are HTML and JavaScript, because that is what a browser runs.

## Requirements

- GTA VI, the Xbox Series build **1.0.2.1**, on a PC port that loads `.asi` files. On another build it changes nothing.
- **Windows 11.** It comes with the WebView2 Runtime, which the app needs.
- The game in a window or borderless, to see the panel over it.

## Install

1. Download `VIceTubeRadio.zip` from the [releases](https://github.com/Nicknrss/VIceTubeRadio/releases).
2. Close the game and put `VIceTubeRadio.asi` and `VIceTubeRadio.exe` in your port's `mods` folder.
3. Start the game, get in a car and pick **YouTube Music** on the wheel. The panel opens under the radios.
4. **Sign in with your phone:** point its camera at the QR code in the panel and approve. You can close the panel once it is read. The panel also offers to go on without an account, or to sign in with the keyboard.

The app never sees your password; the sign-in stays in its own browser profile on your PC.

The app opens and closes with the game from then on. Do not use it together with GTA VI Spotify Radio (`vi_radio.asi`): both change the same places, so this one stays idle if it finds the other.

## Your phone

1. In the panel, open **Settings** and choose **Control from your phone**.
2. Point the phone's camera at the code. The phone and the PC must be on the same network.
3. If Windows asks about the firewall, allow **private networks**.

The remote is off until you press that button. It answers only devices on your local network that have the key in the code. The connection is plain HTTP, so use it on a network you trust. **Disconnect phones** makes a new key.

## Controls

<div align="center">
<img src="docs/panel.gif" alt="The panel: searching with the controller, playing a song and pausing it" width="800">

<sub>The 0.4.1 panel, recorded on the desktop.</sub>
</div>

Open the radio wheel (hold d-pad left) in a car and pick the station. Then **let go: the wheel stays open**, in slow motion, and the controller is the panel's until you close it with **B**:

| Xbox | PlayStation | |
|---|---|---|
| d-pad | d-pad | move |
| **A** | **Cross** | choose: opens a playlist, an album or an artist, or plays the song |
| **B** | **Circle** | back; from a tab, closes the panel and the wheel, and the camera is free again |
| **LB** / **RB** | **L1** / **R1** | change tab |
| **X** | **Square** | pause, and stay on the station in silence, or play again; on the search keys, delete |
| **Y** | **Triangle** | search; on the search keys, space |
| hold **X** + left / right | hold **Square** + left / right | previous or next song |
| hold **Y** + up / down | hold **Triangle** + up / down | volume |
| right stick | right stick | the game's: picks another station on the wheel |
| hold d-pad left + **A** | hold d-pad left + **Cross** | the game's: turns the radio on or off |

Move the right stick to another station and the panel closes. The wheel stays for you to go on choosing, with **A**, **LB** and **RB** as in the game, and closes when the stick rests for a moment, or with **B**. Back on YouTube Music, the panel opens again.

The triggers and the left stick still drive the car. The game does not see the other buttons meanwhile.

The panel shows this list the first time it opens, and again in **Settings > Controls**. **Settings > Transparency** sets how much of the game shows behind it.

If `VIceTubeRadio.log` says that the wheel has to be held by hand, or with `hold_wheel = false`, keep d-pad left held: **LT** / **RT** move, **X** chooses, **Y** changes tab, and **X** or **Y** held with a trigger changes the song or the volume.

**With the keyboard:** `Ctrl+Shift+Y` opens and closes the panel (`hotkey` in `%LOCALAPPDATA%\VIceTubeRadio\settings.ini`). It has the keyboard then: arrows, `Enter`, `Esc`, `F1` and `F2` for the tabs, `/` to search. The game goes on running.

With another player (below) there is no panel: with the wheel held, **B** is the next song and **X** the previous one.

## Other ways to play

The station looks for VIceTubeRadio's own window first, then the desktop apps [Pear Desktop](https://github.com/pear-devs/pear-desktop) and [YouTube Music Desktop App](https://github.com/ytmdesktop/ytmdesktop), then a browser playing YouTube Music. In a browser, **the sound of every tab goes to the station**, because a browser plays them all together. The panel and the phone's remote work only with VIceTubeRadio's own window.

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
| `hold_wheel` | `true` | the wheel stays open for the panel when you let go of the d-pad |
| `controller_skip` | `true` | the controller buttons above, and the panel with the wheel |
| `auto_update` | `on` | `ask` or `off`; updates the `.asi` from this repository's releases |
| `auto_update_rc` | `off` | also take test versions |

For your own station icon: `VIceTubeRadio.exe icon picture.png icon_rgba.bin`, and put the file next to the `.asi`.

## Good to know

- **How the QR code works:** it is the sign-in of YouTube for televisions, and the music then plays from that page, hidden. It is not made for apps like this one, so a change at YouTube can stop it; signing in with the keyboard uses YouTube Music's site instead. To sign out or change account, open **Settings** in the panel. You can also remove the device in your Google account.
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
- **Bogdy Menu** (MIT, ByBogdy and the Kerosene contributors): where every port hands the game its controller input.
- **[VI-Patch](https://github.com/ZiZc3/VI-Patch)**: the custom radio's wave player method, by way of the project above.

No game files or game code are included.
