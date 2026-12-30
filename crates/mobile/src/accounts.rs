//! The listener's own accounts on the phone, as `ui/src/services.rs` does on
//! the desktop: YouTube Music and Spotify signed in on their own pages, Last.fm
//! by the listener's API key. Logins are kept by `storage::Secrets`.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use auth::window::Service;
use model::{HeaderInfo, ItemKind, MusicItem, PlaylistPage, Track};
use parking_lot::Mutex;
use providers::navidrome;
use providers::scrobble::{LastFm, ListenBrainz, Scrobble};
use providers::spotify::{LIKED_SONGS_ID, Library, SpotifyPlaylist, WebLibrary};
use providers::youtube::{Credentials, YouTube};
use serde::Deserialize;
use serde_json::{Value, json};
use state::scrobble::{ScrobbleClock, ScrobbleEvent, primary_artist};
use state::settings::ScrobbleSettings;
use storage::{Database, PendingScrobble, Secrets};

const KEY_LASTFM_API: &str = "lastfm.api";
const KEY_LASTFM_SESSION: &str = "lastfm.session";
const KEY_LISTENBRAINZ: &str = "listenbrainz.account";
const KEY_NAVIDROME: &str = "navidrome.login";
/// How often the YouTube Music login is renewed, as on the desktop.
const RENEW_EVERY: Duration = Duration::from_secs(20 * 60);
/// What a Spotify song or playlist id starts with, among YouTube's.
pub const SPOTIFY: &str = "spotify:";

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Account {
    YouTube,
    Spotify,
    LastFm,
    ListenBrainz,
    Navidrome,
}

#[derive(Default)]
pub struct Accounts {
    /// Seconds since the epoch, which unlike `Instant` runs on while the phone sleeps.
    renewed_at: Mutex<i64>,
    plays: Mutex<Plays>,
    /// Waiting for the listener's yes on last.fm.
    lastfm_token: Mutex<Option<String>>,
}

#[derive(Default)]
struct Plays {
    /// Kept here too: the keychain is closed while the phone is locked.
    lastfm: Option<LastFm>,
    listenbrainz: Option<ListenBrainz>,
    rules: ScrobbleSettings,
    private: bool,
    clock: ScrobbleClock,
    track: Option<Track>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

/// The API key and secret: the listener's own, else the ones this build was made with.
fn lastfm_api() -> Option<(String, String)> {
    if let Some(api) = Secrets.get_json::<Value>(KEY_LASTFM_API) {
        return Some((api["key"].as_str()?.into(), api["secret"].as_str()?.into()));
    }
    let (key, secret) = (option_env!("ANORA_LASTFM_API_KEY")?, option_env!("ANORA_LASTFM_SECRET")?);
    // A build server without the key sets it to nothing.
    (!key.is_empty() && !secret.is_empty()).then(|| (key.into(), secret.into()))
}

fn lastfm() -> Option<LastFm> {
    let (api_key, secret) = lastfm_api()?;
    let session = Secrets.get_json::<Value>(KEY_LASTFM_SESSION);
    Some(LastFm {
        api_key,
        secret,
        session_key: session.and_then(|s| s["key"].as_str().map(String::from)),
    })
}

pub fn use_saved_login(yt: &YouTube) {
    yt.set_credentials(match auth::google::session() {
        auth::google::Session::Cookies { cookie, auth_user } => Some(Credentials::Cookies { cookie, auth_user, page_id: None }),
        _ => None,
    });
}

fn spotify() -> WebLibrary {
    WebLibrary::new(Box::new(auth::spotify_web::gql))
}

impl Accounts {
    /// Takes up the saved logins. Runs before anything is asked of YouTube.
    pub fn restore(&self, yt: &YouTube) {
        use_saved_login(yt);
        navidrome::set_login(Secrets.get_json(KEY_NAVIDROME));
        let mut p = self.plays.lock();
        p.lastfm = lastfm().filter(|f| f.session_key.is_some());
        p.listenbrainz = Secrets.get_json::<Value>(KEY_LISTENBRAINZ).and_then(|a| Some(ListenBrainz::new(a["token"].as_str()?)));
    }

    /// Who is signed in. Asks the services for the names, so it takes a moment.
    pub fn status(&self, yt: &YouTube) -> Value {
        let (youtube, spotify) = std::thread::scope(|scope| {
            let youtube = scope.spawn(|| {
                let used = yt.credentials();
                // After some hours closed, the login is refused until it's renewed.
                let account = || yt.account().or_else(|e| {
                    let _ = auth::google::renew_window_session();
                    use_saved_login(yt);
                    if yt.credentials() == used { Err(e) } else { yt.account() }
                });
                yt.signed_in().then(|| match account() {
                    Ok(a) => json!({ "name": a.name, "expired": false }),
                    Err(_) => json!({ "name": "", "expired": auth::google::session_alive() == Some(false) }),
                })
            });
            let spotify = auth::spotify_web::signed_in().then(|| match spotify().profile() {
                Ok(p) => json!({ "name": p.name, "expired": false }),
                Err(_) => json!({ "name": "", "expired": auth::spotify_web::session_alive() == Some(false) }),
            });
            (youtube.join().ok().flatten(), spotify)
        });
        let lastfm = Secrets.get_json::<Value>(KEY_LASTFM_SESSION).map(|s| json!({ "name": s["name"], "expired": false }));
        let listenbrainz = Secrets.get_json::<Value>(KEY_LISTENBRAINZ).map(|s| json!({ "name": s["name"], "expired": false }));
        let navidrome = navidrome::login().map(|l| json!({ "name": l.user, "expired": false }));
        json!({ "navidrome": navidrome, "youtube": youtube, "spotify": spotify, "lastfm": lastfm, "listenbrainz": listenbrainz, "lastfm_key": lastfm_api().is_some() })
    }

    /// Keeps the login a service's own page left in the app's sign-in screen.
    pub fn sign_in(&self, yt: &YouTube, account: Account, cookies: &[Value]) -> Result<()> {
        match account {
            Account::YouTube => {
                Service::YouTube.save(cookies)?;
                use_saved_login(yt);
            }
            Account::Spotify => Service::Spotify.save(cookies)?,
            Account::LastFm | Account::ListenBrainz | Account::Navidrome => bail!("This account connects with a key"),
        }
        Ok(())
    }

    pub fn sign_out(&self, yt: &YouTube, account: Account) {
        match account {
            Account::YouTube => {
                auth::google::sign_out();
                yt.set_credentials(None);
            }
            Account::Spotify => auth::spotify_web::sign_out(),
            Account::LastFm => {
                Secrets.delete(KEY_LASTFM_SESSION);
                self.plays.lock().lastfm = None;
            }
            Account::ListenBrainz => {
                Secrets.delete(KEY_LISTENBRAINZ);
                self.plays.lock().listenbrainz = None;
            }
            Account::Navidrome => {
                Secrets.delete(KEY_NAVIDROME);
                navidrome::set_login(None);
            }
        }
    }

    /// Keeps the listener's own API key, when one is given, and returns the
    /// last.fm page where they approve Anora.
    pub fn lastfm_start(&self, key: Option<String>, secret: Option<String>) -> Result<Value> {
        if let (Some(key), Some(secret)) = (key, secret) {
            let (key, secret) = (key.trim(), secret.trim());
            if ![key, secret].iter().all(|v| v.len() == 32 && v.chars().all(|c| c.is_ascii_hexdigit())) {
                bail!("A Last.fm API key and shared secret are each 32 letters and digits");
            }
            Secrets.set_json(KEY_LASTFM_API, &json!({ "key": key, "secret": secret }))?;
        }
        let fm = lastfm().context("Add a Last.fm API key first")?;
        let token = fm.get_token()?;
        let url = fm.auth_url(&token);
        *self.lastfm_token.lock() = Some(token);
        Ok(json!(url))
    }

    /// Whether the listener has approved Anora by now.
    pub fn lastfm_finish(&self) -> Result<Value> {
        let token = self.lastfm_token.lock().clone().context("Connect Last.fm again")?;
        let fm = lastfm().context("Add a Last.fm API key first")?;
        let Ok((key, name)) = fm.get_session(&token) else { return Ok(json!(false)) };
        *self.lastfm_token.lock() = None;
        self.lastfm_keep(fm, key, name)
    }

    /// Signs in by name and password. Only the session Last.fm gives back is kept.
    pub fn lastfm_sign_in(&self, user: &str, password: &str) -> Result<Value> {
        let fm = lastfm().context("Add a Last.fm API key first")?;
        let (key, name) = fm.sign_in(user.trim(), password).inspect_err(|e| {
            // Code 10: the listener's own key is no good, so the app asks for one again.
            if format!("{e:#}").contains(r#""error":10"#) {
                Secrets.delete(KEY_LASTFM_API);
            }
        })?;
        self.lastfm_keep(fm, key, name)
    }

    fn lastfm_keep(&self, mut fm: LastFm, key: String, name: String) -> Result<Value> {
        Secrets.set_json(KEY_LASTFM_SESSION, &json!({ "key": key, "name": name }))?;
        fm.session_key = Some(key);
        self.plays.lock().lastfm = Some(fm);
        Ok(json!(true))
    }

    /// Keeps the listener's ListenBrainz token once the service takes it.
    pub fn listenbrainz_connect(&self, token: &str) -> Result<Value> {
        let account = ListenBrainz::new(token.trim());
        let name = account.validate()?;
        Secrets.set_json(KEY_LISTENBRAINZ, &json!({ "token": account.token, "name": name }))?;
        self.plays.lock().listenbrainz = Some(account);
        Ok(json!(name))
    }

    /// Signs in to the listener's server. Only a token made from the password is kept.
    pub fn navidrome_connect(&self, server: &str, user: &str, password: &str) -> Result<Value> {
        let login = navidrome::connect(server, user, password)?;
        Secrets.set_json(KEY_NAVIDROME, &login)?;
        Ok(json!(login.user))
    }

    // ---- Staying signed in ---------------------------------------------------------

    /// Called often while the app runs: renews the login when it's due.
    pub fn renew_when_due(&self, yt: &Arc<YouTube>) {
        let now = storage::now_secs();
        let mut last = self.renewed_at.lock();
        if now - *last < RENEW_EVERY.as_secs() as i64 {
            return;
        }
        *last = now;
        let yt = yt.clone();
        std::thread::spawn(move || match auth::google::renew_window_session() {
            Ok(true) => use_saved_login(&yt),
            Ok(false) => {}
            Err(e) => log::info!("login not renewed: {e:#}"),
        });
    }

    // ---- Scrobbling ----------------------------------------------------------------

    pub fn set_rules(&self, rules: ScrobbleSettings) {
        self.plays.lock().rules = rules;
    }

    pub fn set_private(&self, on: bool) {
        let mut p = self.plays.lock();
        p.private = on;
        p.clock.stop();
    }

    pub fn private(&self) -> bool {
        self.plays.lock().private
    }

    /// Called often: `song` is the current queue entry, its track and its length.
    pub fn heard(&self, song: Option<(&str, &Track, u32)>, playing: bool) {
        let mut p = self.plays.lock();
        if !p.sends() {
            return p.clock.stop();
        }
        let (rules, now) = (p.rules.clone(), now_ms());
        if p.clock.key() != song.map(|(id, ..)| id) {
            p.over(now);
        }
        let Some((id, track, length)) = song else { return };
        if !playing {
            return p.clock.pause(now);
        }
        if p.clock.start(&rules, id, length, now).is_some() {
            p.track = Some(track.clone());
            p.send(false);
        }
        p.clock.set_duration(&rules, length);
        if p.clock.poll(now).is_some() {
            p.send(true);
        }
    }

    /// The song ended and starts over: a play of its own.
    pub fn play_over(&self) {
        self.plays.lock().over(now_ms());
    }
}

impl Plays {
    fn sends(&self) -> bool {
        !self.private && ((self.lastfm.is_some() && self.rules.lastfm_enabled) || (self.listenbrainz.is_some() && self.rules.listenbrainz_enabled))
    }

    fn over(&mut self, now: u64) {
        let started = self.clock.started_at_secs();
        if self.clock.finish(now) == Some(ScrobbleEvent::Scrobble) {
            self.send_from(true, started);
        }
    }

    fn send(&self, scrobble: bool) {
        self.send_from(scrobble, self.clock.started_at_secs());
    }

    fn send_from(&self, scrobble: bool, started_at: i64) {
        let Some(track) = self.track.as_ref() else { return };
        if !scrobble && !self.rules.send_now_playing {
            return;
        }
        let play = play_of(track, started_at);
        if let Some(fm) = self.lastfm.clone().filter(|_| self.rules.lastfm_enabled) {
            let play = play.clone();
            std::thread::spawn(move || if scrobble { deliver("lastfm", play, |p| fm.scrobble(p)) } else { let _ = fm.now_playing(&play); });
        }
        if let Some(lb) = self.listenbrainz.clone().filter(|_| self.rules.listenbrainz_enabled) {
            std::thread::spawn(move || if scrobble { deliver("listenbrainz", play, |p| lb.scrobble(p)) } else { let _ = lb.now_playing(&play); });
        }
    }
}

fn play_of(track: &Track, started_at: i64) -> Scrobble {
    let line = track.artist_line();
    let artist = track.artists.first().map_or_else(|| primary_artist(&line), |a| a.name.as_str());
    Scrobble {
        artist: artist.trim_end_matches(" - Topic").trim().into(),
        title: track.title.clone(),
        album: track.album.as_ref().map(|a| a.name.clone()),
        duration_sec: track.duration_sec.unwrap_or(0),
        started_at,
    }
}

/// Sends the play after any that couldn't be sent before; without a
/// connection it waits with them on the phone.
fn deliver(service: &str, play: Scrobble, send: impl Fn(&Scrobble) -> Result<()>) {
    if let Err(e) = send_waiting(service, play, send) {
        log::warn!("{service}: {e:#}");
    }
}

fn send_waiting(service: &str, play: Scrobble, send: impl Fn(&Scrobble) -> Result<()>) -> Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock();
    let db = Database::open(&storage::data_dir().join("library.db"))?;
    db.queue_scrobble(&PendingScrobble {
        id: 0,
        service: service.into(),
        artist: play.artist,
        title: play.title,
        album: play.album,
        duration_sec: play.duration_sec,
        started_at: play.started_at,
        attempts: 0,
    })?;
    for p in db.pending_scrobbles(service)? {
        match send(&Scrobble { artist: p.artist, title: p.title, album: p.album, duration_sec: p.duration_sec, started_at: p.started_at }) {
            // Turned away for good: sending it again changes nothing.
            Err(e) if !format!("{e:#}").contains("ignored the scrobble") => {
                db.scrobble_failed(p.id)?;
                return Err(e);
            }
            _ => db.scrobble_done(p.id)?,
        }
    }
    Ok(())
}

// ---- Playlists -------------------------------------------------------------------------

/// The listener's own playlists at a service; none when they aren't signed in there.
pub fn playlists(yt: &YouTube, account: Account) -> Result<Option<Vec<MusicItem>>> {
    Ok(match account {
        Account::YouTube if yt.signed_in() => {
            let page = yt.library("FEmusic_liked_playlists")?;
            let mut all: Vec<MusicItem> = page.shelves.into_iter().flat_map(|s| s.items).chain(page.grid).collect();
            all.retain(|i| i.kind == ItemKind::Playlist);
            Some(all)
        }
        Account::Spotify if auth::spotify_web::signed_in() => Some(spotify().playlists()?.iter().map(spotify_item).collect()),
        _ => None,
    })
}

fn spotify_item(p: &SpotifyPlaylist) -> MusicItem {
    MusicItem {
        kind: ItemKind::Playlist,
        id: format!("{SPOTIFY}{}", p.id),
        title: p.name.clone(),
        subtitle: if p.id == LIKED_SONGS_ID { "Spotify".into() } else { p.owner.clone() },
        artists: Vec::new(),
        album: None,
        thumbnail: p.image.clone(),
        wide: false,
        duration_sec: None,
        explicit: false,
    }
}

/// A Spotify playlist as any other. Its songs are looked up on YouTube Music
/// when they play (`library::on_youtube`), so a long one opens at once.
pub fn spotify_playlist(id: &str) -> Result<PlaylistPage> {
    let (list, songs) = spotify().playlist(id)?;
    let tracks = songs.iter().map(|s| Track { unavailable: None, ..s.as_pending_track() }).collect::<Vec<_>>();
    Ok(PlaylistPage {
        id: format!("{SPOTIFY}{id}"),
        header: HeaderInfo { title: list.name, subtitle: list.owner, meta: format!("{} songs", tracks.len()), thumbnail: list.image, ..Default::default() },
        tracks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_name_the_first_artist() {
        let mut track: Track = serde_json::from_value(json!({
            "video_id": "x", "title": "Song", "artists": [{ "name": "Tyler, The Creator - Topic", "id": null }, { "name": "B", "id": null }],
            "album": null, "duration_sec": 200, "explicit": false, "thumbnail": null, "index": null, "plays": null, "unavailable": null, "video": null, "local_path": null
        }))
        .unwrap();
        assert_eq!(play_of(&track, 5).artist, "Tyler, The Creator");
        track.artists.clear();
        assert_eq!(play_of(&track, 5).started_at, 5);
    }

    #[test]
    fn nothing_is_timed_without_an_account_paused_or_in_a_private_session() {
        let accounts = Accounts::default();
        let track = providers::spotify::SpotifyTrack { id: "1".into(), title: "T".into(), artists: vec!["A".into()], album: None, duration_sec: 100, explicit: false, image: None }.as_pending_track();
        accounts.heard(Some(("e", &track, 100)), true);
        assert_eq!(accounts.plays.lock().clock.key(), None);
        // A key that can't reach anyone: only the clock is looked at.
        accounts.plays.lock().lastfm = Some(LastFm { api_key: String::new(), secret: String::new(), session_key: None });
        accounts.heard(Some(("e", &track, 100)), true);
        assert_eq!(accounts.plays.lock().clock.key(), None);
        accounts.set_rules(ScrobbleSettings { lastfm_enabled: true, ..Default::default() });
        accounts.heard(Some(("e", &track, 100)), true);
        assert_eq!(accounts.plays.lock().clock.key(), Some("e"));
        accounts.set_private(true);
        accounts.heard(Some(("e", &track, 100)), true);
        assert_eq!(accounts.plays.lock().clock.key(), None);
    }
}
