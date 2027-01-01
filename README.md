<div align="center">

<br/>

<img src=".github/assets/logo.png" alt="Anora" width="140" />

# Anora

**A native music player for YouTube Music, Spotify and your own files, with lyrics that keep time word by word.**

<br/>

![Platforms](https://img.shields.io/badge/windows%20·%20macOS%20·%20linux-2b2a28?style=flat-square&labelColor=121110)
![Rust](https://img.shields.io/badge/rust-1.99-b5651d?style=flat-square&labelColor=121110&logo=rust&logoColor=white)
![GPUI](https://img.shields.io/badge/ui-gpui-6e6259?style=flat-square&labelColor=121110)
![Memory](https://img.shields.io/badge/memory-%3C%20250%20MB-3fb950?style=flat-square&labelColor=121110)
![No Electron](https://img.shields.io/badge/electron-none-c94fd8?style=flat-square&labelColor=121110)
![License](https://img.shields.io/badge/license-GPL--3.0-8a63d2?style=flat-square&labelColor=121110)
[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/anora/)

[![Download](https://img.shields.io/badge/download-Anora--Setup.exe-f3ede2?style=for-the-badge&labelColor=161412)](https://github.com/skidium/Anora/releases/latest)

[Download](https://github.com/skidium/Anora/releases/latest) · [Website](https://skidium.github.io/Anora/) · [Features](#features) · [Getting started](#getting-started) · [How it works](#how-it-works) · [Keys](#keys) · [Credits](#credits) · [Disclaimer](#disclaimer)

<br/>

<img src=".github/assets/player.png" alt="The full-screen player: cover art and controls on the left, lyrics lighting up word by word on the right" width="100%" />

<sub>The full-screen player, with lyrics that light up as they're sung.</sub>

<br/><br/>

<img src=".github/assets/home.png" alt="The home page: song mixes, Listen again and albums, with the library in the sidebar" width="100%" />

<sub>Home: your YouTube Music mixes and recommendations, with your library and playlists in the sidebar.</sub>

</div>

> [!IMPORTANT]
> Anora is not made by, affiliated with, or endorsed by YouTube, Google, Spotify or any lyrics service. It uses your own sessions and the same web endpoints those sites use, which their terms may not allow. Read the [disclaimer](#disclaimer) before signing in.

---

## Why

Music on a PC usually means a browser tab or an Electron app, a few hundred megabytes for what is mostly a play button. Anora is the player without the browser: written in Rust, drawn on the GPU with [GPUI](https://www.gpui.rs), and kept under **250 MB** of memory even with the full-screen player and lyrics open.

Anora is a native music player that does what only a desktop app can: its own audio engine, local files, downloads and a window that stays out of your way.

---

<div align="center">

<h2><a id="features"></a>Features</h2>

<table>
  <tr>
    <td width="50%" valign="top">

#### Listening
- **YouTube Music**: home, search, albums, artists, playlists, your library and history. Click any artist or album name to go there, even an artist YouTube doesn't link. Albums with more than one disc show each disc under its own heading (Settings › Content › Separate discs).
- **Spotify playlists and liked songs**, matched to YouTube Music and played from there.
- **Your own music**: add folders and Anora scans them. Rescanning updates every page at once.
- **Age-restricted songs still play**: from another upload of the same song, your own file of it, or an extension that has it.
- **Navidrome**: connect your own music server and play its albums, playlists and songs.
- **Downloads** with the album's cover, year, track number and album artist embedded, queued three at a time.
- **Artist pages** with full-bleed artwork, top songs, latest release and the bio. Pick where the photograph and colours come from: Apple Music, Spotify, YouTube Music, Deezer or Yandex Music.
- **Anora playlists**: kept on your computer, with songs from YouTube Music, Spotify and your own files side by side. Any song can also go into a YouTube Music playlist, picked from a list you can search and sort A–Z.
- **Copy to YouTube Music**: turn a Spotify or Anora playlist into a private YouTube Music playlist in one click.
- **YouTube tab**: search all of YouTube, for music YouTube Music doesn't carry: unreleased songs, live sets, covers and remixes.
- **Extensions**: add sources that search, play, download and find lyrics, plus playlists, song-menu commands and now-playing hooks. Try the [Internet Archive extension](https://github.com/skidium/Anora/releases/latest): free concerts, old records and Creative Commons music, lossless where the uploader shared it. [Write your own](https://skidium.github.io/Anora/extensions.html) in Rust.

#### Lyrics
- **19 providers raced in your order**: lrc.red, BiniLyrics, Zarz (Apple Music), Paxsenix, LyricsFlow, BetterLyrics, LyricsPlus, Unison, LiriQo, AMLL TTML DB, Spicy Lyrics, NetEase Cloud Music, PetitLyrics, KuGou, LRCLIB, YouTube Music, YouTube captions, Genius and more.
- **Lyrics saved with your files**: embedded in the file or in an `.lrc` beside it, they come first. Save synced lyrics beside your songs to have them offline.
- **Word and syllable timing** with a soft wipe, background vocals and duet sides.
- **Letter-by-letter mode**: long words rise one letter at a time.
- **Pick the source** per song from the lyrics panel.

    </td>
    <td width="50%" valign="top">

#### Sound
- **Native audio engine**: gapless playback, crossfade and **Automix** beat-matched blends. Songs start and seek almost instantly.
- **Equalizer, speed and skip silence.**
- **Sleep timer** that fades out.

#### Wrapped
- **Your year in music** as a story you click through: minutes listened, top songs, artists and album, your biggest month and longest streak.
- **Then the whole page**, with a button to save your top songs as a playlist.
- **In the sidebar from December 1**; Settings › Wrapped shows the year so far.

#### Phones
- **Anora for iPhone and Android**: both are in the [latest release](https://github.com/skidium/Anora/releases/latest).
- **Updates on iPhone**: add `https://skidium.github.io/Anora/source.json` as a source in AltStore or SideStore, and they offer every new version.
- **Control the computer from your phone** over Wi-Fi, and move the music from one to the other without losing your place. Off until you add a phone (devices button in the player).

#### The app
- **Full-screen player** with an animated backdrop drawn from the artwork.
- **Album covers up close**: click a cover to bring it up large; it tilts toward the pointer.
- **Last.fm and ListenBrainz scrobbling**: pauses count, skips after the threshold still count. The mask beside the settings cog starts a private session that sends nothing.
- **Edit a song's info**: fix the title, artist or album of what's playing (player's … menu → Edit Song Info). Anora shows and scrobbles your version every time it plays; Settings › Edited Songs lists them to change or revert.
- **Discord presence** through the local Discord app. Anora never asks for your Discord token.
- **Updates itself** on Windows and macOS when it starts, and tells you while it's open; turn it off in Settings › Desktop to choose when.
- **Sign in with your name and password**: YouTube Music and Spotify open their own sign-in pages. Nothing to install, and Anora never sees your password.
- **Collapsible sidebar**: slide it down to a strip of icons, or back.
- **Custom title bar**, light and dark themes, keyboard shortcuts for everything.

    </td>
  </tr>
</table>

</div>

---

## Getting started

### Install

**Windows**

Get `Anora-Setup-1.13.0.exe` from the [latest release](https://github.com/skidium/Anora/releases/latest) and run it. It installs for your user only, so it doesn't ask for admin rights. It adds Anora to the Start menu, and you remove it from **Settings → Apps** like anything else.

If you used an earlier version under another name, Anora moves its settings, library and sign-ins over the first time it starts.

**macOS** (11 or later, Apple Silicon or Intel)

Download `Anora-<version>-macos-universal.dmg` from the [latest release](https://github.com/skidium/Anora/releases/latest), open it and drag **Anora** onto Applications. Anora isn't notarized by Apple, so the first time you open it macOS refuses: open **System Settings › Privacy & Security** and choose **Open Anyway**.

**Linux** (x86-64)

On Ubuntu, Debian, Mint or Pop!_OS, download `anora_<version>_amd64.deb` and open it, or run `sudo apt install ./anora_<version>_amd64.deb`. It adds Anora to your app menu and pulls in the libraries it needs.

On any other distribution, download `Anora-<version>-x86_64.AppImage`, make it executable (`chmod +x Anora-*.AppImage`) and run it. It needs glibc 2.35 or later, ALSA and xkbcommon, which desktop installs already have.

On Linux, Anora doesn't update itself yet: download the new version from the releases page. The notification-area icon and Start with Windows are Windows only. The system media controls work on Windows and macOS; on macOS, Control Center and notch apps can also seek, and notch apps that show a queue get the upcoming songs.

### Sign in

Anora has one sign-in screen for everything. It opens from the setup guide the first time, and later from **Sign In** at the bottom of the sidebar or **Settings › Account**. At the top, pick **Name and Password** (recommended) or **Browser Extension**.

- **YouTube Music and Spotify**: click **Sign In**. The service's own page opens in a clean window of your default browser, beside Anora. Any browser built on Chrome's or Firefox's engine works, which is nearly all of them; if yours is Safari, Anora uses another one you have. Type your account name and password there. Once you're signed in, Anora notices, closes the window and keeps that sign-in fresh. If the window stays open, click **I'm Signed In**. Google and Spotify don't let other apps ask for your password, so Anora never sees it.
- **Last.fm**: type your Last.fm name and password and click **Sign In**. The password goes only to Last.fm, over a secure connection, and Anora doesn't keep it. Prefer not to type it? **Use Browser** lets you approve Anora on Last.fm's own page. A copy of Anora built without a Last.fm key asks for your own free API key and secret first.

Everything Anora keeps for an account goes in the system's keychain (Credential Manager on Windows, Keychain on macOS, the Secret Service on Linux), never in a file.

Prefer the extension? Choose **Browser Extension** and follow the two steps there. Anora then follows the YouTube Music and Spotify accounts your browser uses. It's also the way in if you only have Safari. **Settings › Account** also has sign-in through your own Google or Spotify developer app.

### Extensions

Open **Settings › Extensions**, choose **Choose Extension…** and pick an `.anp` file. Each extension gets its own page in the sidebar; turn it off or remove it in the same place. Extensions are Rust programs, built for each system they run on: the [tutorial](https://skidium.github.io/Anora/extensions.html) walks through writing one, and [`docs/EXTENSIONS.md`](docs/EXTENSIONS.md) is the reference.

### From source

#### Prerequisites

- Windows 10 or 11 (x64), macOS 11 or later, or Linux (x86-64)
- On Linux: `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libfontconfig-dev libasound2-dev libdbus-1-dev libssl-dev libvulkan-dev pkg-config` (see `.github/workflows/desktop.yml`)
- The MSVC toolchain (Visual Studio Build Tools)
- Rust 1.99 or newer

#### Run it

```powershell
git clone https://github.com/skidium/Anora.git
cd Anora
cargo run --release -p anora
```

Some sign-ins need keys of your own, read at build time or at launch from the environment. None are required to play music:

| Variable | For |
|---|---|
| `ANORA_GOOGLE_CLIENT_ID`, `ANORA_GOOGLE_CLIENT_SECRET` | Signing in through your own Google app |
| `ANORA_SPOTIFY_CLIENT_ID` | Spotify's official API instead of the browser session |
| `ANORA_LASTFM_API_KEY`, `ANORA_LASTFM_SECRET` | A built-in Last.fm app (otherwise you paste your own in Settings) |

#### Build the installer

Install [Inno Setup 6](https://jrsoftware.org/isinfo.php), then:

```powershell
cargo build --release -p anora
iscc installer\anora.iss
```

You get `target\installer\Anora-Setup-1.13.0.exe`.

---

## How it works

```
Anora/
├── crates/
│   ├── ui/           # The window and every screen, on gpui-kit. Binary: anora
│   ├── state/        # Queue, player state machine, settings, sleep timer, scrobble rules
│   ├── audio/        # Decoding, decks, gapless, crossfade, Automix, EQ, speed
│   ├── providers/    # YouTube Music, Spotify, lyrics, local files, downloads, scrobbling
│   ├── auth/         # Sign-in window, browser-extension bridge, Google device sign-in, Spotify PKCE
│   ├── storage/      # SQLite library, settings JSON, the OS keychain
│   ├── discord_rpc/  # Rich presence over Discord's local pipe
│   ├── model/        # Shared data types
│   └── ext-internet-archive/  # The Internet Archive extension, an example to copy
├── docs/             # The extension reference
├── extension/        # Browser extension that hands your sessions to the app
├── installer/        # Inno Setup script (Windows)
├── packaging/        # The macOS app bundle and the Linux menu entry and package; built by .github/workflows
├── website/          # skidium.github.io/Anora, published from the gh-pages branch
└── vendor/gpui-pre/  # GPUI with a few patches (smooth wheel scrolling, sub-pixel text, title-bar hit testing)
```

**Playing.** Anora talks to YouTube Music's own InnerTube API, resolves a direct audio stream and plays it through its own engine (Symphonia to decode, cpal to output). Two decks make gapless playback, crossfades and Automix possible.

**Lyrics.** Every enabled provider is asked at once and the best answer by your priority wins. TTML, enhanced LRC, karaoke formats (KRC, QRC, NetEase YRC), PetitLyrics' WSY and Spicy Lyrics' JSON all become one model of lines, words and syllables, which the lyrics view animates.

**Extensions.** An extension is a separate Rust program (`.anp`). Anora starts it and talks to it in JSON lines over stdin and stdout, so a broken extension can't take the app down with it.

**Memory.** Artwork is decoded at the size it's drawn, kept in a 40 MB budget and freed from the GPU when it's evicted. Views that animate redraw on their own, so the page underneath is never rebuilt for a frame.

---

<a id="keys"></a>

## Keys

| Key | Does |
|---|---|
| <kbd>Space</kbd> | Play / pause |
| <kbd>Ctrl</kbd> <kbd>→</kbd> · <kbd>Ctrl</kbd> <kbd>←</kbd> | Next / previous track |
| <kbd>→</kbd> · <kbd>←</kbd> | Forward / back 10 seconds |
| <kbd>Ctrl</kbd> <kbd>↑</kbd> · <kbd>Ctrl</kbd> <kbd>↓</kbd> | Volume |
| <kbd>M</kbd> · <kbd>S</kbd> · <kbd>R</kbd> | Mute · shuffle · repeat |
| <kbd>L</kbd> · <kbd>Q</kbd> | Lyrics · up next |
| <kbd>Ctrl</kbd> <kbd>K</kbd> · <kbd>Ctrl</kbd> <kbd>F</kbd> · <kbd>/</kbd> | Search |
| <kbd>Alt</kbd> <kbd>←</kbd> · <kbd>Alt</kbd> <kbd>→</kbd> | Back / forward |
| <kbd>Ctrl</kbd> <kbd>,</kbd> | Settings |
| <kbd>Esc</kbd> | Close whatever's open |

---

## Known rough edges

- **Soda Music (Qishui) lyrics aren't supported**: its API only answers requests signed by its own app.
- **Spicy Lyrics needs a developer key.** Its API is invite-only; ask at [developers.spicylyrics.org](https://developers.spicylyrics.org) and paste the key in **Settings › Appearance**, under Spicy Lyrics.
- The lyrics font is Apple's SF Pro Display. Apple's licence only covers its own platforms, so swap it for an open font before you distribute builds widely.
- Tests cover parsing, the queue, scrobbling and storage, not the screens.

---

<a id="credits"></a>

## Credits

Anora is a fork of BitChord and its web player, whose design, lyrics model and much of whose logic it ports to Rust. Thanks to the BitChord contributors.

Lyrics come from the community and the services listed above; Anora shows the credit each one sends. The DM Sans typeface is under the SIL Open Font License ([`crates/ui/fonts/DMSans-OFL.txt`](crates/ui/fonts/DMSans-OFL.txt)). The drag-to-install window, the immersive background and the moving covers are based on yourLyrics by nurislamaibekuly https://github.com/nurislamaibekuly/yourLyrics (GPL-3.0), rewritten in Rust and changed for Anora, which its author has no part in. The liquid glass is adapted from [rust-glass](https://github.com/masterkpg/rust-glass) (MIT or Apache-2.0). The UI is built on [gpui-kit](https://github.com/longbridge/gpui-component) and Zed's [GPUI](https://www.gpui.rs).

---

<div align="center">

<h2><a id="disclaimer"></a>Disclaimer</h2>

Anora is an independent, unofficial client. It is **not** associated with YouTube, Google, Spotify, Apple, Last.fm, Discord or any lyrics provider.

It doesn't host or store anyone's music. It plays what your own accounts can already reach, through the same endpoints their websites use, which may be against those services' terms. **You use it at your own risk.**

</div>

---

## License

Anora is free software under the [GNU General Public License v3.0](LICENSE). You may share and change it under the GPL's terms; a build you distribute must come with its source.
