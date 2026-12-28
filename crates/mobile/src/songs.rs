//! The listener's own songs on the phone: downloads from YouTube Music, the
//! folders they chose, favourites and copied playlists on YouTube Music, and
//! where the player was left.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;

use anyhow::{Context, Result, bail};
use library::{DownloadTo, LocalIndex};
use model::{HeaderInfo, PlaylistPage, Track};
use parking_lot::Mutex;
use providers::artist_art::ArtistArt;
use providers::youtube::{YouTube, is_video_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use state::player::Handoff;
use state::settings::{ArtistArtSource, ContentSettings, DownloadSettings, LibrarySettings, LyricsSettings, ScrobbleSettings};
use storage::Database;

use crate::accounts::{SPOTIFY, use_saved_login};
use crate::player::Core;

const DOWNLOADS_AT_ONCE: usize = 2;
const MATCHES_AT_ONCE: usize = 6;

/// Before the number of a playlist made in Anora.
pub const OWN: &str = "own:";

pub fn own_id(id: &str) -> Result<i64> {
    id.strip_prefix(OWN).and_then(|n| n.parse().ok()).context("That playlist isn't Anora's")
}

/// The app's settings that this side carries out.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Options {
    pub content: ContentSettings,
    pub library: LibrarySettings,
    pub lyrics: LyricsSettings,
    pub scrobble: ScrobbleSettings,
    pub downloads: DownloadSettings,
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "lowercase", tag = "state", content = "detail")]
enum Progress {
    Waiting,
    Running(f32),
    Failed(String),
}

struct Download {
    track: Track,
    progress: Progress,
    cancelled: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Songs {
    db: OnceLock<Arc<Database>>,
    pub options: Mutex<Options>,
    /// Those not finished yet: a finished one is a file of the library.
    downloads: Mutex<Vec<Download>>,
    scanning: AtomicBool,
    /// Goes up with every change to the library or the downloads.
    pub revision: AtomicU64,
}

impl Songs {
    /// Opened when first needed, never by a test.
    pub fn db(&self) -> Result<Arc<Database>> {
        if let Some(db) = self.db.get() {
            return Ok(db.clone());
        }
        let db = Arc::new(Database::open(&storage::data_dir().join("library.db"))?);
        Ok(self.db.get_or_init(|| db).clone())
    }

    fn changed(&self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    fn download_folder(&self) -> PathBuf {
        self.options.lock().downloads.folder.clone().map(PathBuf::from).unwrap_or_else(storage::default_download_dir)
    }

    /// The file `track` plays from: its download, or with that setting on the
    /// listener's own copy of the song.
    pub fn file_of(&self, track: &Track) -> Option<String> {
        let db = self.db().ok()?;
        db.downloaded_path(&track.video_id).or_else(|| {
            let on = self.options.lock().library.local_everywhere;
            on.then(|| LocalIndex::new(&db).find_track(track)?.local_path).flatten().filter(|p| Path::new(p).exists())
        })
    }

    pub fn list(&self) -> Result<Value> {
        let mut files = self.db()?.local_tracks()?;
        storage::sort_local(&mut files, self.options.lock().library.local_sort);
        let folder = self.download_folder();
        let (downloads, own): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| f.source_id.is_some() || Path::new(&f.path).starts_with(&folder));
        let tracks = |list: Vec<storage::LocalTrack>| list.iter().map(|f| f.to_track()).collect::<Vec<_>>();
        Ok(json!({
            "revision": self.revision.load(Ordering::Relaxed),
            "downloads": tracks(downloads),
            "files": tracks(own),
            "scanning": self.scanning.load(Ordering::Relaxed),
            "coming": self.downloads.lock().iter().map(|d| json!({ "track": d.track, "progress": d.progress })).collect::<Vec<_>>(),
        }))
    }

    /// Deletes a song's file from the phone.
    pub fn delete(&self, path: &str) -> Result<()> {
        let db = self.db()?;
        // Only what the library itself listed, whatever is asked for.
        if !db.local_tracks()?.iter().any(|f| f.path == path) {
            bail!("That song isn't in your library");
        }
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).context("The file couldn't be deleted"),
            _ => db.remove_local(path)?,
        }
        self.changed();
        Ok(())
    }

    pub fn cancel(&self, id: &str) {
        self.downloads.lock().retain(|d| {
            if d.track.video_id == id {
                d.cancelled.store(true, Ordering::Relaxed);
            }
            d.track.video_id != id
        });
        self.changed();
    }

    // ---- Where the player was left -------------------------------------------------

    pub fn save_queue(&self, session: &Handoff) {
        let _ = self.db().and_then(|db| db.session_put("player", session));
    }

    pub fn save_position(&self, entry: &str, position: f64) {
        let _ = self.db().and_then(|db| db.session_put("player-position", &(entry, position)));
    }

    pub fn session(&self) -> Option<Handoff> {
        let db = self.db().ok()?;
        let mut session: Handoff = db.session_get("player")?;
        let current = session.queue.get(usize::try_from(session.index).ok()?)?;
        session.position = db.session_get::<(String, f64)>("player-position").filter(|(id, _)| *id == current.entry_id).map_or(0.0, |(_, at)| at);
        Some(session)
    }

    // ---- Playlists made in Anora, and what was played ---------------------------------

    pub fn own_playlists(&self) -> Result<Value> {
        let db = self.db()?;
        let mut lists = Vec::new();
        for list in db.anora_playlists()? {
            let cover = db.anora_playlist(list.id)?.and_then(|(_, songs)| songs.into_iter().find_map(|t| t.thumbnail));
            lists.push(json!({ "id": format!("{OWN}{}", list.id), "name": list.name, "count": list.count, "thumbnail": cover }));
        }
        Ok(lists.into())
    }

    pub fn own_playlist(&self, id: &str) -> Result<PlaylistPage> {
        let (title, tracks) = self.db()?.anora_playlist(own_id(id)?)?.context("That playlist was deleted")?;
        let header = HeaderInfo {
            title,
            meta: format!("{} songs", tracks.len()),
            thumbnail: tracks.iter().find_map(|t| t.thumbnail.clone()),
            ..Default::default()
        };
        Ok(PlaylistPage { id: id.into(), header, tracks })
    }

    pub fn save_playlist(&self, id: Option<&str>, name: Option<&str>, tracks: Option<Vec<Track>>) -> Result<Value> {
        let db = self.db()?;
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        let id = match id {
            Some(id) => {
                let id = own_id(id)?;
                if let Some(name) = name {
                    db.rename_anora_playlist(id, name)?;
                }
                id
            }
            None => db.create_anora_playlist(name.context("A playlist needs a name")?)?,
        };
        if let Some(tracks) = tracks {
            db.set_anora_playlist(id, &tracks)?;
        }
        Ok(format!("{OWN}{id}").into())
    }

    /// How many were added: a song that is there already isn't added again.
    pub fn add_to_playlist(&self, id: &str, tracks: &[Track]) -> Result<Value> {
        let (db, id) = (self.db()?, own_id(id)?);
        let mut added = 0;
        for track in tracks {
            added += db.add_to_anora_playlist(id, track)? as usize;
        }
        Ok(added.into())
    }

    pub fn wrapped(&self, year: i32) -> Result<Value> {
        let (from, to) = storage::wrapped::year_bounds(year);
        let w = storage::wrapped::compute(year, &self.db()?.history_between(from, to)?);
        Ok(json!({
            "plays": w.plays, "minutes": w.minutes, "songs": w.songs, "artists": w.artists, "days": w.days, "streak": w.streak, "months": w.months,
            "top_songs": w.top_songs.iter().map(|s| &s.track).collect::<Vec<_>>(),
            "top_artists": w.top_artists.iter().map(|a| json!({ "name": a.name, "id": a.id, "plays": a.plays, "thumbnail": a.image })).collect::<Vec<_>>(),
            "top_albums": w.top_albums.iter().map(|a| json!({ "name": a.name, "id": a.id, "artist": a.artist, "plays": a.plays, "thumbnail": a.image })).collect::<Vec<_>>(),
        }))
    }

    // ---- Artists -------------------------------------------------------------------

    /// The header art of an artist from the source picked in Settings, kept for a week.
    pub fn artist_art(&self, name: &str) -> Result<Option<ArtistArt>> {
        let source = self.options.lock().content.artist_art;
        let normalized = providers::apple::normalized(name);
        if normalized.is_empty() || source == ArtistArtSource::YouTubeMusic || (source == ArtistArtSource::Spotify && !auth::spotify_web::signed_in()) {
            return Ok(None);
        }
        let (db, key) = (self.db()?, format!("artist-art:{source:?}:{normalized}"));
        if let Some(saved) = db.cache_get(&key).and_then(|v| serde_json::from_str(&v).ok()) {
            return Ok(saved);
        }
        let art = match source {
            ArtistArtSource::AppleMusic => providers::apple::artist_art(name),
            ArtistArtSource::Spotify => providers::artist_art::spotify(name, auth::spotify_web::gql),
            ArtistArtSource::Deezer => providers::artist_art::deezer(name),
            ArtistArtSource::YandexMusic => providers::artist_art::yandex(name),
            ArtistArtSource::YouTubeMusic => Ok(None),
        }?;
        let _ = db.cache_put(&key, &serde_json::to_string(&art)?, if art.is_some() { 7 * 86_400 } else { 86_400 });
        Ok(art)
    }

    pub fn moving_cover(&self, track: &Track) -> Result<Option<String>> {
        let (Some(artist), Some(album)) = (track.artists.first(), &track.album) else { return Ok(None) };
        let (db, key) = (self.db()?, format!("moving-cover:{}:{}", providers::apple::normalized(&artist.name), providers::apple::normalized(&album.name)));
        let address: Option<String> = match db.cache_get(&key).and_then(|v| serde_json::from_str(&v).ok()) {
            Some(saved) => saved,
            None => {
                let found = providers::apple::moving_cover(&artist.name, &album.name)?;
                let _ = db.cache_put(&key, &serde_json::to_string(&found)?, 7 * 86_400);
                found
            }
        };
        let Some(address) = address else { return Ok(None) };
        let dir = storage::cache_dir().join("moving");
        let file = dir.join(address.rsplit('/').next().unwrap_or_default());
        if !file.exists() {
            let bytes = providers::http::get_bytes(&address, 25 << 20)?;
            std::fs::create_dir_all(&dir)?;
            // Never half a file under its own name.
            let part = file.with_extension("part");
            std::fs::write(&part, bytes)?;
            std::fs::rename(&part, &file)?;
            // The 30 newest stay, about 150 MB.
            let mut all: Vec<_> = std::fs::read_dir(&dir)?.flatten().filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
            all.sort();
            for (_, old) in all.iter().rev().skip(30) {
                let _ = std::fs::remove_file(old);
            }
        }
        Ok(Some(file.to_string_lossy().into()))
    }
}

impl Core {
    /// A Navidrome cover or a computer's as a file; the apps can't ask for it without the sign-in.
    pub fn cover(&self, address: &str) -> Result<String> {
        let dir = storage::covers_dir();
        let name: String = address.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let file = dir.join(name);
        if !file.exists() {
            let bytes = if address.starts_with("shared:") {
                self.computers_cover(address)?
            } else if self.computer_shows(address) {
                // Its server may not be this phone's, or this phone has none.
                self.computers_cover(address).or_else(|_| providers::navidrome::cover(address))?
            } else {
                providers::navidrome::cover(address)?
            };
            std::fs::create_dir_all(&dir)?;
            std::fs::write(&file, bytes)?;
        }
        Ok(file.to_string_lossy().into())
    }

    /// A song as YouTube Music has it: a Spotify song's match is remembered.
    pub fn on_youtube(&self, track: &Track) -> Result<Track> {
        library::on_youtube(&self.yt, &*self.songs.db()?, track)
    }

    // ---- Downloads -----------------------------------------------------------------

    pub fn download(self: &Arc<Self>, tracks: Vec<Track>) -> Result<Value> {
        let db = self.songs.db()?;
        let mut list = self.songs.downloads.lock();
        for track in tracks {
            let have = track.local_path.is_some() || db.downloaded_path(&track.video_id).is_some();
            if have || !(is_video_id(&track.video_id) || track.video_id.starts_with(SPOTIFY)) {
                continue;
            }
            // One that failed goes to the end for another try.
            if list.iter().any(|d| d.track.video_id == track.video_id && !matches!(d.progress, Progress::Failed(_))) {
                continue;
            }
            list.retain(|d| d.track.video_id != track.video_id);
            list.push(Download { track, progress: Progress::Waiting, cancelled: Default::default() });
        }
        drop(list);
        self.songs.changed();
        self.start_downloads();
        Ok(Value::Null)
    }

    fn start_downloads(self: &Arc<Self>) {
        let mut list = self.songs.downloads.lock();
        while list.iter().filter(|d| matches!(d.progress, Progress::Running(_))).count() < DOWNLOADS_AT_ONCE {
            let Some(next) = list.iter_mut().find(|d| d.progress == Progress::Waiting) else { return };
            next.progress = Progress::Running(0.0);
            let (core, track, cancelled) = (self.clone(), next.track.clone(), next.cancelled.clone());
            thread::spawn(move || {
                // A panic must not leave the song running for ever.
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| core.fetch(&track, &cancelled)));
                let done = done.unwrap_or_else(|_| Err(anyhow::anyhow!("Something went wrong inside Anora")));
                core.songs.downloads.lock().retain_mut(|d| {
                    if !Arc::ptr_eq(&d.cancelled, &cancelled) {
                        return true;
                    }
                    let Err(e) = &done else { return false };
                    log::warn!("{} not downloaded: {e:#}", track.video_id);
                    d.progress = Progress::Failed(format!("{e:#}"));
                    true
                });
                core.songs.changed();
                core.start_downloads();
            });
        }
    }

    fn fetch(&self, track: &Track, cancelled: &Arc<AtomicBool>) -> Result<()> {
        let options = self.songs.options.lock().clone();
        let to = DownloadTo {
            folder: self.songs.download_folder(),
            artwork: options.downloads.embed_artwork,
            lyrics: options.downloads.embed_lyrics.then(|| options.lyrics.enabled_sources()),
            prefer_syllables: options.lyrics.prefer_syllables,
        };
        let progress = |p: f32| {
            if let Some(d) = self.songs.downloads.lock().iter_mut().find(|d| Arc::ptr_eq(&d.cancelled, cancelled)) {
                d.progress = Progress::Running(p);
            }
            self.songs.changed();
        };
        let db = self.songs.db()?;
        library::download(&self.yt, &db, &self.on_youtube(track)?, &to, progress, || cancelled.load(Ordering::Relaxed))
    }

    /// Looks through the music folders again. Slow the first time.
    pub fn scan(&self) -> Result<Value> {
        if self.songs.scanning.swap(true, Ordering::Relaxed) {
            return Ok(Value::Null);
        }
        self.songs.changed();
        let mut folders: Vec<PathBuf> = self.songs.options.lock().library.folders.iter().map(Into::into).collect();
        let downloads = self.songs.download_folder();
        let _ = std::fs::create_dir_all(&downloads);
        if !folders.iter().any(|f| downloads.starts_with(f)) {
            folders.push(downloads);
        }
        let done = self.songs.db().and_then(|db| library::scan(&db, &folders, None));
        self.songs.scanning.store(false, Ordering::Relaxed);
        self.songs.changed();
        Ok(json!(done?.seen))
    }

    // ---- The YouTube Music account -------------------------------------------------

    /// Puts a song in the account's Liked Music, or takes it out. False when
    /// favourites are kept on the phone only.
    pub fn like(&self, id: &str, liked: bool) -> Result<Value> {
        if !(self.songs.options.lock().library.favourites_on_youtube && self.yt.signed_in() && is_video_id(id)) {
            return Ok(json!(false));
        }
        with_fresh_login(&self.yt, || self.yt.set_liked(id, liked))?;
        Ok(json!(true))
    }

    /// A private YouTube Music playlist of `tracks`; the ones YouTube Music
    /// doesn't have are left out.
    pub fn copy_playlist(&self, name: &str, tracks: &[Track]) -> Result<Value> {
        if !self.yt.signed_in() {
            bail!("Sign in to YouTube Music first");
        }
        let mut found = Vec::new();
        for some in tracks.chunks(MATCHES_AT_ONCE) {
            thread::scope(|scope| {
                let asked: Vec<_> = some.iter().map(|t| scope.spawn(|| self.on_youtube(t).ok())).collect();
                found.extend(asked.into_iter().filter_map(|a| a.join().ok().flatten()));
            });
        }
        let ids = library::youtube_ids(&found);
        if ids.is_empty() {
            bail!("None of these songs are on YouTube Music");
        }
        let id = with_fresh_login(&self.yt, || self.yt.create_playlist(name, &ids))?;
        Ok(json!({ "id": id, "copied": ids.len(), "total": tracks.len() }))
    }
}

/// Makes a change to the YouTube account, once more with a renewed login when
/// the kept one is refused.
fn with_fresh_login<T>(yt: &YouTube, change: impl Fn() -> Result<T>) -> Result<T> {
    let res = change();
    if !res.as_ref().is_err_and(|e| format!("{e:#}").contains("HTTP 401")) || !auth::google::renew_window_session().unwrap_or(false) {
        return res;
    }
    use_saved_login(yt);
    change()
}

/// Takes songs, albums and videos marked explicit out of a page's lists.
pub fn without_explicit(page: &mut Value) {
    match page {
        Value::Array(list) => {
            list.retain(|v| v["explicit"] != json!(true));
            list.iter_mut().for_each(without_explicit);
        }
        Value::Object(fields) => fields.values_mut().for_each(without_explicit),
        _ => {}
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn track(id: &str) -> Track {
        serde_json::from_value(json!({ "video_id": id, "title": id, "artists": [], "explicit": false })).unwrap()
    }

    /// A core that keeps its library in memory.
    pub fn core() -> Arc<Core> {
        let core = Core::default();
        core.songs.db.set(Arc::new(Database::in_memory().unwrap())).ok().unwrap();
        Arc::new(core)
    }

    #[test]
    fn explicit_songs_leave_every_list() {
        let mut page = json!({ "explicit": true, "shelves": [{ "items": [{ "id": "a", "explicit": true }, { "id": "b", "explicit": false }] }], "tracks": [{ "id": "c" }] });
        without_explicit(&mut page);
        assert_eq!(page, json!({ "explicit": true, "shelves": [{ "items": [{ "id": "b", "explicit": false }] }], "tracks": [{ "id": "c" }] }));
    }

    #[test]
    fn a_playlist_keeps_its_songs_once_and_in_order() {
        let songs = &core().songs;
        let id = songs.save_playlist(None, Some(" Mine "), None).unwrap();
        let id = id.as_str().unwrap();
        assert_eq!(songs.add_to_playlist(id, &[track("a"), track("b"), track("a")]).unwrap(), 2);
        songs.save_playlist(Some(id), None, Some(vec![track("b"), track("a")])).unwrap();
        let page = songs.own_playlist(id).unwrap();
        assert_eq!((page.header.title.as_str(), page.tracks[0].video_id.as_str(), page.tracks.len()), ("Mine", "b", 2));
        assert!(songs.save_playlist(None, Some(" "), None).is_err());
        assert!(songs.own_playlist("own:99").is_err());
    }

    #[test]
    fn a_downloaded_song_plays_from_its_file_until_that_is_deleted() {
        let core = core();
        let path = std::env::temp_dir().join(format!("anora-own-{}.m4a", std::process::id()));
        std::fs::write(&path, b"x").unwrap();
        let path = path.to_string_lossy().into_owned();
        let row: storage::LocalTrack = serde_json::from_value(json!({ "path": path, "title": "Song", "artist": "A", "duration_sec": 9, "modified": 1, "source_id": "dQw4w9WgXcQ" })).unwrap();
        core.songs.db().unwrap().upsert_local(&row).unwrap();
        assert_eq!(core.songs.file_of(&track("dQw4w9WgXcQ")), Some(path.clone()));
        // The same song under another id only with the setting on.
        let other = Track { title: "Song".into(), artists: vec![model::ArtistRef { name: "A".into(), id: None }], ..track("x1x1x1x1x1x") };
        assert_eq!(core.songs.file_of(&other), None);
        core.songs.options.lock().library.local_everywhere = true;
        assert_eq!(core.songs.file_of(&other), Some(path.clone()));
        assert!(core.songs.delete("C:/not/listed.mp3").is_err());
        core.songs.delete(&path).unwrap();
        assert!(!Path::new(&path).exists());
        assert_eq!(core.songs.file_of(&other), None);
    }
}
