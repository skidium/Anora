//! Anora for phones: the shared crates behind one C function that takes a
//! JSON command and answers with JSON (`{"ok": …}` or `{"error": "…"}`).
//! Commands block, so the app calls them off its main thread.

mod accounts;
#[cfg(target_os = "android")]
mod android;
mod player;
mod remote;
mod songs;

use std::ffi::{CStr, CString, c_char};
use std::sync::{Arc, LazyLock};

use anyhow::{Context, Result};
use model::{SearchResults, Track};
use providers::lyrics::{Alignment, LyricLine, LyricsTrack, line_end_ms};
use providers::navidrome;
use providers::youtube::{SearchFilter, YouTube};
use serde::Deserialize;
use serde_json::{Value, json};
use state::queue::QueueSource;

use accounts::{Account, SPOTIFY};
use player::Core;
use songs::Options;

static CORE: LazyLock<Arc<Core>> = LazyLock::new(|| {
    let core = Core::default();
    core.accounts.restore(&core.yt);
    Arc::new(core)
});

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum Command {
    // Browsing
    Locale { hl: String, gl: String },
    Home,
    Explore,
    Moods,
    Browse { id: String, params: Option<String> },
    Album { id: String },
    Playlist { id: String },
    Artist { id: String },
    Search { q: String },
    Track { id: String },
    Lyrics { track: Track, sources: Option<Vec<String>>, prefer_syllables: Option<bool> },
    Configure { settings: state::PlaybackSettings },
    SleepGain { gain: f32 },
    /// The other settings, sent when the app starts and whenever one changes.
    Options { options: Box<Options> },
    /// Puts back the queue the last run left, when nothing plays yet.
    Restore,
    ArtistArt { name: String },
    /// The phone moved between Wi-Fi and mobile data.
    NetworkChanged,
    /// The song's album cover as a short video file, when Apple Music has one that moves.
    MovingCover { track: Track },
    /// The listener's Navidrome server; its albums, playlists and artists open by their ids.
    Navidrome,
    NavidromeSearch { q: String },
    NavidromeConnect { server: String, user: String, password: String },
    /// A `navidrome:cover:` or `shared:cover:` picture as a file on the phone.
    Cover { address: String },
    // The listener's songs
    Songs,
    Download { tracks: Vec<Track> },
    CancelDownload { id: String },
    DeleteSong { path: String },
    Scan,
    Like { id: String, liked: bool },
    CopyPlaylist { name: String, tracks: Vec<Track> },
    /// The playlists made in Anora: `playlist` opens one by its id, `own:<number>`.
    OwnPlaylists,
    /// Makes one without an `id`. Only what is given changes.
    SavePlaylist { id: Option<String>, name: Option<String>, tracks: Option<Vec<Track>> },
    AddToPlaylist { id: String, tracks: Vec<Track> },
    DeletePlaylist { id: String },
    /// Notes a listen, for the history and Wrapped.
    Listened { track: Track },
    History,
    ClearHistory,
    Wrapped { year: i32 },
    // Accounts
    Accounts,
    SignIn { account: Account, cookies: Vec<Value> },
    SignOut { account: Account },
    AccountPlaylists { account: Account },
    LastfmStart { key: Option<String>, secret: Option<String> },
    LastfmFinish,
    LastfmSignIn { user: String, password: String },
    ListenbrainzConnect { token: String },
    Private { on: bool },
    // Playing
    PlayTracks { tracks: Vec<Track>, start: usize, source: QueueSource, #[serde(default)] shuffle: Option<bool> },
    PlayTrack { track: Track, source: QueueSource },
    Radio { track: Track },
    Enqueue { tracks: Vec<Track>, next: bool },
    Play,
    Pause,
    Next,
    Back,
    Seek { to: f64 },
    Jump { index: usize },
    Remove { index: usize },
    Move { from: usize, to: usize },
    Shuffle,
    Repeat,
    Autoplay { on: bool },
    /// The system took the audio output away (a call, a media services reset).
    ReopenOutput { play: bool },
    State,
    Queue,
    // A computer on the same Wi-Fi
    RemoteAwake { on: bool, name: String },
    /// The computers known and, with `look`, those found right now.
    Devices { look: bool },
    Pair { id: String },
    ForgetDevice { id: String },
    /// Moves the music to a computer, or to this phone without an `id`.
    PlayOn { id: Option<String> },
    /// The songs the connected computer shares.
    Shared,
    /// The computer's volume, while it plays.
    Volume { #[allow(dead_code)] to: f32 },
}

/// Everything for `q`. YouTube's mixed results can leave out a song's artist,
/// so the songs come from the songs search, asked at the same time.
fn search(yt: &YouTube, q: &str) -> Result<SearchResults> {
    let (all, songs) = std::thread::scope(|scope| {
        let songs = scope.spawn(|| yt.search(q, Some(SearchFilter::Songs)));
        (yt.search(q, None), songs.join())
    });
    let mut all = all?;
    if let Ok(Ok(found)) = songs
        && !found.songs.is_empty()
    {
        all.songs = found.songs;
    }
    for item in &mut all.top {
        if let Some(song) = all.songs.iter().find(|s| s.id == item.id) {
            *item = song.clone();
        }
    }
    Ok(all)
}

fn words_json(l: &LyricLine) -> Vec<Value> {
    l.words.iter().map(|w| json!({ "start": w.start_ms, "end": w.end_ms, "text": w.text })).collect()
}

/// For each line, the first one still lit with it: Apple Music holds the page
/// while singers overlap, until a line starts that the first no longer runs into.
fn lit_from(lines: &[LyricLine]) -> Vec<usize> {
    let mut first = 0;
    lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            // Timings that touch by a hair are no overlap, and three lines still fit the screen.
            let sung = |j: &usize| !lines[*j].is_gap() && line_end_ms(&lines[*j]).is_some_and(|end| end > line.time_ms + 100);
            first = if line.is_gap() { i } else { (first.max(i.saturating_sub(2))..i).find(sung).unwrap_or(i) };
            first
        })
        .collect()
}

fn line_json(l: &LyricLine, lit_from: usize) -> Value {
    json!({
        "start": l.time_ms,
        "end": l.has_known_end().then(|| l.end_ms()),
        "text": l.text,
        "words": words_json(l),
        "background": l.background.as_ref().map(|b| json!({ "text": b.text, "words": words_json(b) })),
        "trailing": l.alignment == Alignment::End,
        "lit_from": lit_from,
    })
}

fn lyrics(core: &Core, track: &Track, sources: Option<Vec<String>>, prefer_syllables: Option<bool>) -> Value {
    let q = LyricsTrack {
        video_id: track.video_id.clone(),
        title: track.title.clone(),
        artist: track.artist_line(),
        duration_ms: track.duration_sec.unwrap_or(0) as u64 * 1000,
        album: track.album.as_ref().map(|a| a.name.clone()),
        local_path: track.local_path.clone(),
    };
    let settings = state::settings::Settings::default().lyrics;
    let sources = sources.unwrap_or_else(|| settings.enabled_sources());
    let look = |q: &LyricsTrack| providers::lyrics::lookup(core.yt.clone(), q, &sources, prefer_syllables.unwrap_or(settings.prefer_syllables), |_, _| {});
    // A download holds only whole lines, so its own are for when there is no internet.
    let downloaded = q.local_path.is_some() && !q.video_id.starts_with("local:");
    let found = downloaded.then(|| look(&LyricsTrack { local_path: None, ..q.clone() })).flatten().or_else(|| look(&q));
    found.map_or(Value::Null, |r| json!({ "label": r.label, "synced": r.synced, "lines": r.lines.iter().zip(lit_from(&r.lines)).map(|(l, first)| line_json(l, first)).collect::<Vec<_>>() }))
}

fn run(core: &Arc<Core>, request: &str) -> Result<Value> {
    let request: Value = serde_json::from_str(request).context("bad request")?;
    if let Some(answer) = core.elsewhere(&request)? {
        return Ok(answer);
    }
    let command = serde_json::from_value(request).context("bad request")?;
    use Command::*;
    let page = matches!(command, Home | Explore | Browse { .. } | Album { .. } | Playlist { .. } | Artist { .. } | Search { .. } | Navidrome | NavidromeSearch { .. });
    let mut answer = carry_out(core, command)?;
    if page && core.songs.options.lock().content.hide_explicit {
        songs::without_explicit(&mut answer);
    }
    Ok(answer)
}

fn carry_out(core: &Arc<Core>, command: Command) -> Result<Value> {
    let yt = &core.yt;
    let spotify_catalogue = core.songs.options.lock().content.catalogue == state::CatalogueSource::Spotify && auth::spotify_web::signed_in();
    Ok(match command {
        Command::Locale { hl, gl } => {
            yt.set_locale(&hl, &gl);
            Value::Null
        }
        Command::Home if spotify_catalogue => serde_json::to_value(providers::spotify::home(&|op, vars| auth::spotify_web::gql(op, vars))?)?,
        Command::Home => serde_json::to_value(yt.home()?)?,
        Command::Explore => serde_json::to_value(library::new_music(yt, core.songs.db()?.as_ref(), || yt.explore())?)?,
        Command::Moods => serde_json::to_value(yt.moods_and_genres()?)?,
        Command::Browse { id, params } => serde_json::to_value(yt.browse_page(&id, params.as_deref())?)?,
        Command::Navidrome => serde_json::to_value(navidrome::home()?)?,
        Command::NavidromeSearch { q } => serde_json::to_value(navidrome::search(&q)?)?,
        Command::NavidromeConnect { server, user, password } => core.accounts.navidrome_connect(&server, &user, &password)?,
        Command::Cover { address } => json!(core.cover(&address)?),
        Command::Album { id } if id.starts_with(navidrome::PREFIX) => serde_json::to_value(navidrome::album(&id)?)?,
        Command::Playlist { id } if id.starts_with(navidrome::PREFIX) => serde_json::to_value(navidrome::playlist(&id)?)?,
        Command::Artist { id } if id.starts_with(navidrome::PREFIX) => serde_json::to_value(navidrome::artist(&id)?)?,
        Command::Album { id } if id.starts_with(SPOTIFY) => serde_json::to_value(providers::spotify::album(&|op, vars| auth::spotify_web::gql(op, vars), &id)?)?,
        Command::Album { id } => serde_json::to_value(yt.album(&id)?)?,
        Command::Playlist { id } if id.starts_with(SPOTIFY) => serde_json::to_value(accounts::spotify_playlist(&id[SPOTIFY.len()..])?)?,
        Command::Playlist { id } if id.starts_with(songs::OWN) => serde_json::to_value(core.songs.own_playlist(&id)?)?,
        Command::Playlist { id } => serde_json::to_value(yt.playlist(&id)?)?,
        Command::Artist { id } if id.starts_with(SPOTIFY) => serde_json::to_value(providers::spotify::artist(&|op, vars| auth::spotify_web::gql(op, vars), &id)?)?,
        Command::Artist { id } => serde_json::to_value(yt.artist(&id)?)?,
        Command::Track { id } => serde_json::to_value(yt.track(&id)?.context("YouTube Music doesn't have this video.")?)?,
        Command::Search { q } if spotify_catalogue => serde_json::to_value(providers::spotify::search(&|op, vars| auth::spotify_web::gql(op, vars), &q, None)?)?,
        Command::Search { q } => serde_json::to_value(search(yt, &q)?)?,
        Command::Lyrics { track, sources, prefer_syllables } => lyrics(core, &track, sources, prefer_syllables),
        Command::Configure { settings } => core.configure(settings),
        Command::SleepGain { gain } => core.sleep_gain(gain),
        Command::Options { options } => {
            core.accounts.set_rules(options.scrobble.clone());
            *core.songs.options.lock() = *options;
            Value::Null
        }
        Command::Restore => core.restore(),
        Command::ArtistArt { name } => serde_json::to_value(core.songs.artist_art(&name)?)?,
        Command::NetworkChanged => {
            providers::http::network_changed();
            audio::source::network_changed();
            Value::Null
        }
        Command::MovingCover { track } => serde_json::to_value(core.songs.moving_cover(&track)?)?,
        Command::Songs => core.songs.list()?,
        Command::Download { tracks } => core.download(tracks)?,
        Command::CancelDownload { id } => {
            core.songs.cancel(&id);
            Value::Null
        }
        Command::DeleteSong { path } => {
            core.songs.delete(&path)?;
            Value::Null
        }
        Command::Scan => core.scan()?,
        Command::Like { id, liked } => core.like(&id, liked)?,
        Command::CopyPlaylist { name, tracks } => core.copy_playlist(&name, &tracks)?,
        Command::OwnPlaylists => core.songs.own_playlists()?,
        Command::SavePlaylist { id, name, tracks } => core.songs.save_playlist(id.as_deref(), name.as_deref(), tracks)?,
        Command::AddToPlaylist { id, tracks } => core.songs.add_to_playlist(&id, &tracks)?,
        Command::DeletePlaylist { id } => {
            core.songs.db()?.delete_anora_playlist(songs::own_id(&id)?)?;
            Value::Null
        }
        Command::Listened { track } => {
            core.songs.db()?.add_history(&track)?;
            if track.video_id.starts_with(navidrome::PREFIX) && !core.accounts.private() {
                std::thread::spawn(move || navidrome::played(&track.video_id));
            }
            Value::Null
        }
        Command::History => json!(core.songs.db()?.history(1000)?.into_iter().map(|row| row.track).collect::<Vec<_>>()),
        Command::ClearHistory => {
            core.songs.db()?.clear_history()?;
            Value::Null
        }
        Command::Wrapped { year } => core.songs.wrapped(year)?,
        Command::Accounts => core.accounts.status(yt),
        Command::SignIn { account, cookies } => {
            core.accounts.sign_in(yt, account, &cookies)?;
            Value::Null
        }
        Command::SignOut { account } => {
            core.accounts.sign_out(yt, account);
            Value::Null
        }
        Command::AccountPlaylists { account } => serde_json::to_value(accounts::playlists(yt, account)?)?,
        Command::LastfmStart { key, secret } => core.accounts.lastfm_start(key, secret)?,
        Command::LastfmFinish => core.accounts.lastfm_finish()?,
        Command::LastfmSignIn { user, password } => core.accounts.lastfm_sign_in(&user, &password)?,
        Command::ListenbrainzConnect { token } => core.accounts.listenbrainz_connect(&token)?,
        Command::Private { on } => {
            core.accounts.set_private(on);
            Value::Null
        }
        Command::PlayTracks { tracks, start, source, shuffle } => core.play_tracks(&tracks, start, source, shuffle)?,
        Command::PlayTrack { track, source } => core.play_track(track, source)?,
        Command::Radio { track } => core.radio(track)?,
        Command::Enqueue { tracks, next } => core.enqueue(&tracks, next)?,
        Command::Play => core.play()?,
        Command::Pause => core.pause(),
        Command::Next => core.next()?,
        Command::Back => core.back()?,
        Command::Seek { to } => core.seek(to)?,
        Command::Jump { index } => core.jump(index)?,
        Command::Remove { index } => core.edit(|p| p.remove_at(index)),
        Command::Move { from, to } => core.edit(|p| p.move_entry(from, to)),
        Command::Shuffle => core.edit(|p| p.toggle_shuffle()),
        Command::Repeat => core.edit(|p| p.cycle_repeat()),
        Command::Autoplay { on } => core.edit(|p| p.set_autoplay(on)),
        Command::ReopenOutput { play } => core.reopen_output(play)?,
        Command::State => core.state(),
        Command::Queue => core.queue(),
        Command::RemoteAwake { on, name } => core.remote_awake(on, &name)?,
        Command::Devices { look } => core.devices(look),
        Command::Pair { id } => core.pair(&id)?,
        Command::ForgetDevice { id } => core.forget_device(&id),
        Command::PlayOn { id } => core.play_on(id.as_deref())?,
        Command::Shared => core.shared()?,
        Command::Volume { .. } => Value::Null,
    })
}

fn answer(request: &str) -> String {
    // A panic must not unwind into Swift.
    let done = std::panic::catch_unwind(|| run(&CORE, request));
    match done {
        Ok(Ok(v)) => json!({ "ok": v }),
        Ok(Err(e)) => json!({ "error": format!("{e:#}") }),
        Err(_) => json!({ "error": "Something went wrong inside Anora" }),
    }
    .to_string()
}

/// Runs one command. The answer is freed with `anora_free`.
///
/// # Safety
/// `request` is null or a valid NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anora_call(request: *const c_char) -> *mut c_char {
    let request = if request.is_null() { "".into() } else { unsafe { CStr::from_ptr(request) }.to_string_lossy() };
    // JSON escapes NUL, so the answer never holds one.
    CString::new(answer(&request)).unwrap_or_default().into_raw()
}

/// # Safety
/// `answer` is null or came from `anora_call`, and is freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anora_free(answer: *mut c_char) {
    if !answer.is_null() {
        drop(unsafe { CString::from_raw(answer) });
    }
}

/// The playing sound's five bands from 0 to 1, low to high.
///
/// # Safety
/// `out` must hold five floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn anora_levels(out: *mut f32) {
    unsafe { out.cast::<[f32; 5]>().write(audio::levels()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_requests_answer_with_an_error() {
        for bad in ["", "{}", r#"{"cmd":"nope"}"#, r#"{"cmd":"seek"}"#] {
            let v: Value = serde_json::from_str(&answer(bad)).unwrap();
            assert!(v["error"].is_string(), "{bad}: {v}");
        }
    }

    /// `Adlib` in ios/Anora/Core.swift reads this.
    #[test]
    fn adlibs_keep_their_timing() {
        use providers::lyrics::LyricWord;
        let adlib = LyricLine::new(900, "(oh)").with_words(vec![LyricWord::new(900, 1200, "(oh)")]);
        let line = LyricLine { background: Some(Box::new(adlib)), ..LyricLine::new(100, "hey").with_words(vec![LyricWord::new(100, 800, "hey")]) };
        assert_eq!(line_json(&line, 0)["background"], json!({ "text": "(oh)", "words": [{ "start": 900, "end": 1200, "text": "(oh)" }] }));
    }

    #[test]
    fn overlapping_lines_stay_lit_together() {
        let line = |start, end| LyricLine { sung_until_ms: Some(end), ..LyricLine::new(start, "la") };
        // The second overlaps the first, the third only the second, the fifth touches the fourth.
        let lines = [line(0, 2000), line(1500, 4000), line(3500, 5000), line(6000, 7050), line(7000, 8000), LyricLine::new(7500, ""), line(9000, 9500)];
        assert_eq!(lit_from(&lines), [0, 0, 1, 3, 4, 5, 6]);
    }

    #[test]
    fn the_c_function_round_trips() {
        let request = CString::new(r#"{"cmd":"locale","hl":"en","gl":"US"}"#).unwrap();
        let out = unsafe { anora_call(request.as_ptr()) };
        assert_eq!(unsafe { CStr::from_ptr(out) }.to_str().unwrap(), r#"{"ok":null}"#);
        unsafe { anora_free(out) };
    }
}
