//! The listener's own songs, for the desktop and phone apps: finding a song
//! among their files, scanning folders, and downloading from YouTube Music.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use anyhow::{Context, Result};
use model::{ArtistPage, ArtistRef, BrowsePage, ItemKind, MusicItem, Shelf, ShelfLayout, Track};
use providers::youtube::YouTube;
use providers::youtube::player::{ResolvedStream, Unplayable};
use storage::LocalTrack;

// The key's "2": matches made before artists had to agree are dropped.
const MATCH_FOUND_TTL: i64 = 30 * 24 * 3600;
const MATCH_MISSING_TTL: i64 = 24 * 3600;

/// The file of the moving cover Apple Music shows for the track's album,
/// fetched once and kept in the cache. None: it has none.
pub fn moving_cover(db: &storage::Database, track: &Track) -> Result<Option<PathBuf>> {
    let (Some(artist), Some(album)) = (track.artists.first(), &track.album) else { return Ok(None) };
    let key = format!("moving-cover:{}:{}", providers::apple::normalized(&artist.name), providers::apple::normalized(&album.name));
    // The player opened while the song's start is still fetching it: wait for that one.
    static FETCHING: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);
    let one = FETCHING.lock().unwrap().entry(key.clone()).or_default().clone();
    let _one = one.lock().unwrap();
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
        let mut bytes = providers::http::get_bytes(&address, 25 << 20)?;
        start_at_zero(&mut bytes);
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
    Ok(Some(file))
}

/// Apple's clips start counting at 10 s, which a player may wait out before
/// the first picture, on every round. Moves the times of all parts (`tfdt`,
/// in the clip's only track) so the first is at zero.
fn start_at_zero(clip: &mut [u8]) {
    fn times(clip: &[u8], mut at: usize, end: usize, found: &mut Vec<usize>) {
        while at + 8 <= end {
            let size = u32::from_be_bytes(clip[at..at + 4].try_into().unwrap()) as usize;
            if size < 8 || size > end - at {
                return;
            }
            match &clip[at + 4..at + 8] {
                b"moof" | b"traf" => times(clip, at + 8, at + size, found),
                // Version 1: the time has 64 bits, as in all of Apple's.
                b"tfdt" if size == 20 && clip[at + 8] == 1 => found.push(at + 12),
                _ => {}
            }
            at += size;
        }
    }
    let mut found = Vec::new();
    times(clip, 0, clip.len(), &mut found);
    let time = |clip: &[u8], at: usize| u64::from_be_bytes(clip[at..at + 8].try_into().unwrap());
    let Some(first) = found.first().map(|&at| time(clip, at)) else { return };
    for at in found {
        let moved = time(clip, at).saturating_sub(first);
        clip[at..at + 8].copy_from_slice(&moved.to_be_bytes());
    }
}

/// The local library, keyed for finding a Spotify song among the user's files.
#[derive(Default)]
pub struct LocalIndex(Vec<(String, String, u32, Track)>);

impl LocalIndex {
    pub fn new(db: &storage::Database) -> Self {
        let files = db.local_tracks().unwrap_or_default();
        Self(
            files
                .iter()
                .map(|f| (match_title(&f.title), providers::youtube::fold_title(&f.artist), f.duration_sec, f.to_track()))
                .collect(),
        )
    }

    /// The user's file of `t`: the same title, an artist of the song named in
    /// the file's artist, and the same length within 3 s when both are known.
    pub fn find(&self, t: &providers::spotify::SpotifyTrack) -> Option<Track> {
        self.find_by(&t.title, &t.artists, t.duration_sec)
    }

    /// The user's file of a YouTube song.
    pub fn find_track(&self, t: &Track) -> Option<Track> {
        let artists: Vec<String> = t.artists.iter().map(|a| a.name.clone()).collect();
        self.find_by(&t.title, &artists, t.duration_sec.unwrap_or(0))
    }

    fn find_by(&self, title: &str, artists: &[String], duration_sec: u32) -> Option<Track> {
        if self.0.is_empty() {
            return None;
        }
        let title = match_title(title);
        let artists: Vec<String> = artists.iter().map(|a| providers::youtube::fold_title(a)).filter(|a| !a.is_empty()).collect();
        self.0
            .iter()
            .find(|(ft, fa, fd, _)| {
                *ft == title
                    && artists.iter().any(|a| fa.contains(a.as_str()))
                    && (*fd == 0 || duration_sec == 0 || fd.abs_diff(duration_sec) <= 3)
            })
            .map(|(_, _, _, track)| track.clone())
    }
}

/// A title for matching: Spotify's " - Remastered 2011" and labels like
/// "(feat. …)" taken off, look-alike letters folded.
fn match_title(title: &str) -> String {
    let lower = title.to_lowercase();
    let cut = lower.find(" - ").filter(|&i| lower[i..].contains("remaster")).unwrap_or(title.len());
    providers::youtube::song_title_key(&title[..cut])
}

/// A Spotify song's remembered YouTube Music match: `Some(None)` when it was
/// looked up and not found, `None` when it was never looked up.
pub fn remembered_match(db: &storage::Database, spotify_id: &str) -> Option<Option<Track>> {
    let v = db.cache_get(&format!("spotify-match2:{spotify_id}"))?;
    // "no video" since 1.12.0. Older misses are asked again: videos weren't
    // looked through, and the first ones could be empty answers.
    if v == "no video" {
        return Some(None);
    }
    if ["none", "missing", "miss"].contains(&v.as_str()) {
        return None;
    }
    serde_json::from_str::<Track>(&v).ok().map(Some)
}

/// A song as YouTube Music has it, where its sound comes from. A Spotify song's
/// match is remembered.
pub fn on_youtube(yt: &YouTube, db: &storage::Database, track: &Track) -> Result<Track> {
    if providers::youtube::is_video_id(&track.video_id) {
        return Ok(track.clone());
    }
    let id = track.video_id.strip_prefix("spotify:");
    let known = id.and_then(|id| remembered_match(db, id)).flatten();
    let found = match known {
        Some(song) => Some(song),
        None => {
            let found = providers::spotify::match_on_youtube(yt, &providers::spotify::SpotifyTrack::from_track(track))?;
            if let Some(id) = id {
                remember_match(db, id, found.as_ref());
            }
            found
        }
    };
    let mut song = found.with_context(|| format!("“{}” isn't on YouTube Music", track.title))?;
    song.thumbnail = song.thumbnail.or(track.thumbnail.clone());
    Ok(song)
}

/// `track`'s stream. When YouTube refuses `track` itself (blocked in this
/// country, age-restricted), another copy of the same song, returned with it.
pub fn stream(yt: &YouTube, track: &Track, fresh: bool) -> Result<(Option<Track>, ResolvedStream)> {
    let refused = match if fresh { yt.resolve_stream_fresh(&track.video_id) } else { yt.resolve_stream(&track.video_id) } {
        Ok(s) => return Ok((None, s)),
        Err(e) if e.is::<Unplayable>() => e,
        Err(e) => return Err(e),
    };
    for other in providers::spotify::other_uploads(yt, track).into_iter().take(3) {
        if let Ok(s) = yt.resolve_stream(&other.video_id) {
            return Ok((Some(other), s));
        }
    }
    Err(refused)
}

pub fn remember_match(db: &storage::Database, spotify_id: &str, found: Option<&Track>) {
    let key = format!("spotify-match2:{spotify_id}");
    let stored = match found {
        Some(t) => serde_json::to_string(t).ok().map(|v| (v, MATCH_FOUND_TTL)),
        None => Some(("no video".to_string(), MATCH_MISSING_TTL)),
    };
    if let Some((v, ttl)) = stored {
        let _ = db.cache_put(&key, &v, ttl);
    }
}

/// Brings the library up to date with `folders`. Rows elsewhere are dropped
/// unless `keep` holds them; those of a folder that can't be read stay.
pub fn scan(db: &storage::Database, folders: &[PathBuf], keep: Option<&Path>) -> Result<providers::local::ScanReport> {
    let (report, seen, unread) = providers::local::scan(
        folders,
        &storage::covers_dir(),
        |p| db.local_modified(p),
        |f| {
            let _ = db.upsert_local(&local_row(f));
        },
        || false,
    )?;
    let seen: HashSet<String> = seen.into_iter().collect();
    db.prune_local(|p| {
        let path = Path::new(p);
        seen.contains(p) || keep.is_some_and(|k| path.starts_with(k)) || unread.iter().any(|f| path.starts_with(f))
    })?;
    Ok(report)
}

/// Where a download goes and what is written into it.
pub struct DownloadTo {
    pub folder: PathBuf,
    pub artwork: bool,
    /// The lyric sources to ask; `None` leaves the lyrics out.
    pub lyrics: Option<Vec<String>>,
    pub prefer_syllables: bool,
}

/// Saves `track` from YouTube Music as a tagged file and adds it to the library.
/// `progress` goes from 0 to 1.
pub fn download(yt: &Arc<YouTube>, db: &storage::Database, track: &Track, to: &DownloadTo, progress: impl Fn(f32), cancelled: impl Fn() -> bool) -> Result<()> {
    let (_, s) = stream(yt, track, false)?;
    let lyrics = if let Some(sources) = &to.lyrics {
        let q = providers::lyrics::LyricsTrack {
            video_id: track.video_id.clone(),
            title: track.title.clone(),
            artist: track.artist_line(),
            duration_ms: track.duration_sec.unwrap_or(0) as u64 * 1000,
            album: track.album.as_ref().map(|a| a.name.clone()),
            local_path: track.local_path.clone(),
        };
        providers::lyrics::lookup(yt.clone(), &q, sources, to.prefer_syllables, |_, _| {}).map(|r| r.to_lrc())
    } else {
        None
    };
    // A music video has no album of its own: tag it as the album song it's a cut of.
    let song = if track.album.is_none() { yt.song_for_video(track).ok().flatten() } else { None };
    let album_ref = track.album.clone().or_else(|| song.as_ref().and_then(|s| s.album.clone()));
    // The album page gives the year, track number, album artist and the square cover.
    let album = album_ref.as_ref().and_then(|a| a.id.as_deref()).and_then(|id| yt.album(id).ok());
    let on_album = |t: &Track| t.video_id == track.video_id || song.as_ref().is_some_and(|s| s.video_id == t.video_id) || providers::youtube::fold_title(&t.title) == providers::youtube::fold_title(&track.title);
    let track_no = track.index.or_else(|| album.as_ref()?.tracks.iter().position(|t| on_album(t)).map(|i| i as u32 + 1));
    let cover = album.as_ref().and_then(|a| a.header.thumbnail.clone()).or_else(|| track.thumbnail.clone());
    let meta = providers::download::DownloadMeta {
        video_id: track.video_id.clone(),
        title: track.title.clone(),
        artist: track.artist_line(),
        album: album_ref.as_ref().map(|a| a.name.clone()),
        album_artist: album.as_ref().map(|a| a.header.artists.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", ")).filter(|s| !s.is_empty()),
        track_no,
        year: album.as_ref().and_then(|a| year_in(&format!("{} {}", a.header.subtitle, a.header.meta))),
        artwork_url: if to.artwork { cover.as_deref().map(providers::youtube::artwork::highest) } else { None },
        lyrics,
    };
    let mut path = providers::download::target_path(&to.folder, &meta, "m4a");
    // Another song (or the user's own file) already has that name: keep both.
    // shortcut: same-named songs downloading at the same moment aren't noticed, reserve names if it comes up.
    if path.exists() && providers::local::read_file(&path, &storage::covers_dir()).and_then(|f| f.source_id).as_deref() != Some(&track.video_id) {
        path.set_file_name(format!("{} [{}].m4a", path.file_stem().unwrap_or_default().to_string_lossy(), track.video_id));
    }
    // Made whole outside the music folder: Android lets nothing but songs be created there.
    let making = storage::cache_dir().join("downloading").join(format!("{}.m4a", track.video_id));
    let file = providers::download::Windows::open(&s.url)?;
    let total = file.total.or(s.content_length);
    providers::download::save_stream(
        file,
        total,
        &making,
        |got, total| {
            if let Some(t) = total.filter(|t| *t > 0) {
                progress(got as f32 / t as f32);
            }
        },
        cancelled,
    )?;
    providers::download::tag_file(&making, &meta).context("tagging")?;
    move_file(&making, &path)?;
    // Read the finished file back like the library scan does, so the app shows
    // exactly what's in it, cover included (cached on disk, not a web address).
    let file = providers::local::read_file(&path, &storage::covers_dir()).context("reading the finished file")?;
    db.upsert_local(&local_row(providers::local::ScannedFile { source_id: Some(track.video_id.clone()), ..file }))?;
    Ok(())
}

/// Also across drives, which a plain rename can't do.
fn move_file(from: &Path, to: &Path) -> Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    }
    if std::fs::rename(from, to).is_err() {
        if let Err(e) = std::fs::copy(from, to) {
            let _ = std::fs::remove_file(to);
            return Err(e).with_context(|| to.display().to_string());
        }
        let _ = std::fs::remove_file(from);
    }
    Ok(())
}

/// A library row for a file read from disk.
pub fn local_row(f: providers::local::ScannedFile) -> LocalTrack {
    LocalTrack {
        path: f.path,
        title: f.title,
        artist: f.artist,
        album: f.album,
        album_artist: f.album_artist,
        track_no: f.track_no,
        disc_no: f.disc_no,
        year: f.year,
        genre: f.genre,
        duration_sec: f.duration_sec,
        codec: f.codec,
        sample_rate_hz: f.sample_rate_hz,
        bit_depth: f.bit_depth,
        bitrate_kbps: f.bitrate_kbps,
        channels: f.channels,
        artwork: f.artwork,
        modified: f.modified,
        source_id: f.source_id,
    }
}

/// The first year (19xx or 20xx) in an album page's subtitle, e.g. "Album • 2016".
fn year_in(text: &str) -> Option<u32> {
    text.split(|c: char| !c.is_ascii_digit()).filter(|w| w.len() == 4).filter_map(|w| w.parse().ok()).find(|y| (1900..2100).contains(y))
}

/// The YouTube videoIds among `tracks`, in order, once each: matched songs, and
/// downloads (whose rows carry the id they came from).
pub fn youtube_ids(tracks: &[Track]) -> Vec<String> {
    let mut seen = HashSet::new();
    tracks
        .iter()
        .filter(|t| t.playable() && !t.video_id.contains(':') && !t.video_id.is_empty())
        .filter(|t| seen.insert(t.video_id.clone()))
        .map(|t| t.video_id.clone())
        .collect()
}

#[cfg(test)]
mod local_match_tests {
    use super::{LocalIndex, match_title};
    use model::Track;

    fn file(title: &str, artist: &str, secs: u32) -> (String, String, u32, Track) {
        let t = Track {
            video_id: format!("local:{title}"),
            title: title.into(),
            artists: vec![model::ArtistRef { name: artist.into(), id: None }],
            album: None,
            duration_sec: Some(secs),
            explicit: false,
            thumbnail: None,
            index: None,
            plays: None,
            unavailable: None,
            local_path: Some(format!("C:/m/{title}.flac")),
            video: Some(false),
        };
        (match_title(title), providers::youtube::fold_title(artist), secs, t)
    }

    fn song(title: &str, artists: &[&str], secs: u32) -> providers::spotify::SpotifyTrack {
        providers::spotify::SpotifyTrack { id: "x".into(), title: title.into(), artists: artists.iter().map(|a| a.to_string()).collect(), album: None, duration_sec: secs, explicit: false, image: None }
    }

    #[test]
    fn finds_the_users_file() {
        let index = LocalIndex(vec![file("Бетховен", "Платина, Scally Milano", 156), file("Creep", "Radiohead", 238)]);
        assert!(index.find(&song("Бетховен", &["Платина", "Scally Milano"], 157)).is_some());
        assert!(index.find(&song("Creep - Remastered 2008", &["Radiohead"], 239)).is_some());
        // Another artist's song of that name, or another cut of it, is not the file.
        assert!(index.find(&song("Creep", &["Rain Paris"], 238)).is_none());
        assert!(index.find(&song("Creep", &["Radiohead"], 290)).is_none());
        assert!(index.find(&song("Creep (Acoustic)", &["Radiohead"], 238)).is_none());
    }
}

const NEW_MUSIC_TTL: i64 = 24 * 3600;

/// The New page: this and last year's albums and singles by the artists the
/// listener plays most, without what they have already heard. With nothing to
/// go by yet, `general`: YouTube's own page.
pub fn new_music(yt: &YouTube, db: &storage::Database, general: impl FnOnce() -> Result<BrowsePage>) -> Result<BrowsePage> {
    const ARTISTS: usize = 16;
    let played: Vec<Track> = db.history(3000)?.into_iter().map(|h| h.track).collect();
    let artists = most_played(&played, ARTISTS);
    if artists.is_empty() {
        return general();
    }
    let pages = artist_pages(db, &artists, |id| yt.artist_landing(id))?;
    let year = storage::wrapped::civil(storage::now_secs() / 86400).0;
    let found = releases(&artists, &pages, year);
    let (albums, singles): (Vec<_>, Vec<_>) = unheard(found, &played).into_iter().partition(|i| i.subtitle.starts_with("Album"));
    let shelf = |title: &str, items: Vec<MusicItem>| Shelf { title: title.into(), strapline: None, layout: ShelfLayout::Square, items, see_all: None };
    let shelves: Vec<Shelf> = [shelf("New Albums from Your Artists", albums), shelf("New Singles from Your Artists", singles)].into_iter().filter(|s| !s.items.is_empty()).collect();
    if shelves.is_empty() {
        return general();
    }
    Ok(BrowsePage { title: "New".into(), shelves, ..Default::default() })
}

/// Each artist's page, asked for once a day and only a few at a time: Google
/// blocks connections that ask for much at once. When it does, no more are asked.
fn artist_pages(db: &storage::Database, artists: &[ArtistRef], ask: impl Fn(&str) -> Result<ArtistPage> + Sync) -> Result<Vec<Option<ArtistPage>>> {
    let key = |a: &ArtistRef| a.page_id().map(|id| format!("new-music:{id}"));
    let mut pages: Vec<Option<ArtistPage>> = artists.iter().map(|a| serde_json::from_str(&db.cache_get(&key(a)?)?).ok()).collect();
    let missing: Vec<usize> = (0..artists.len()).filter(|i| pages[*i].is_none()).collect();
    for some in missing.chunks(4) {
        let ask = &ask;
        let asked: Vec<_> = std::thread::scope(|scope| {
            let asked: Vec<_> = some.iter().map(|i| scope.spawn(move || artists[*i].page_id().and_then(|id| ask(&id).ok()))).collect();
            asked.into_iter().map(|a| a.join().ok().flatten()).collect()
        });
        if asked.iter().all(Option::is_none) {
            break;
        }
        for (i, page) in some.iter().zip(asked) {
            if let (Some(key), Some(page)) = (key(&artists[*i]), &page) {
                db.cache_put(&key, &serde_json::to_string(page)?, NEW_MUSIC_TTL)?;
            }
            pages[*i] = page;
        }
    }
    Ok(pages)
}

/// The first-named artists of the songs, most played first. One play may be chance.
fn most_played(played: &[Track], count: usize) -> Vec<ArtistRef> {
    let mut plays: Vec<(ArtistRef, usize)> = Vec::new();
    for artist in played.iter().filter_map(|t| t.artists.first()).filter(|a| !a.name.trim().is_empty()) {
        match plays.iter_mut().find(|(a, _)| a.name.eq_ignore_ascii_case(&artist.name)) {
            Some((a, n)) => {
                *n += 1;
                // A song from a file names its artist without a channel.
                if a.id.is_none() {
                    a.id = artist.id.clone();
                }
            }
            None => plays.push((artist.clone(), 1)),
        }
    }
    if plays.iter().any(|(_, n)| *n > 1) {
        plays.retain(|(_, n)| *n > 1);
    }
    plays.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    plays.into_iter().take(count).map(|(a, _)| a).collect()
}

/// The pages' albums and singles of `year` and the year before: this year's
/// first, the artists taking turns so one with many doesn't fill the page.
fn releases(artists: &[ArtistRef], pages: &[Option<ArtistPage>], year: i32) -> Vec<MusicItem> {
    let mut found: Vec<(i32, usize, usize, MusicItem)> = Vec::new();
    for (place, (artist, page)) in artists.iter().zip(pages).enumerate() {
        let mut turn = 0;
        // Only their own: other shelves hold playlists and similar artists.
        for item in page.iter().flat_map(|p| &p.shelves).flat_map(|s| &s.items).filter(|i| i.kind == ItemKind::Album) {
            let Some(out) = year_in(&item.subtitle).map(|y| y as i32).filter(|y| *y >= year - 1) else { continue };
            if found.iter().any(|(.., i)| i.id == item.id) {
                continue;
            }
            let mut item = item.clone();
            if item.artists.is_empty() {
                item.artists = vec![artist.clone()];
            }
            let kind = item.subtitle.split(" • ").next().filter(|k| year_in(k).is_none()).unwrap_or("Album");
            item.subtitle = format!("{kind} • {}", artist.name);
            found.push((year - out, turn, place, item));
            turn += 1;
        }
    }
    found.sort_by_key(|(age, turn, place, _)| (*age, *turn, *place));
    found.into_iter().map(|(.., item)| item).collect()
}

/// Without the releases a song was played from.
fn unheard(found: Vec<MusicItem>, played: &[Track]) -> Vec<MusicItem> {
    let fold = providers::youtube::fold_title;
    let mut heard: HashSet<(String, String)> = HashSet::new();
    for t in played {
        for a in &t.artists {
            heard.extend([Some(&t.title), t.album.as_ref().map(|a| &a.name)].into_iter().flatten().map(|name| (fold(&a.name), fold(name))));
        }
    }
    found.into_iter().filter(|i| !i.artists.iter().any(|a| heard.contains(&(fold(&a.name), fold(&i.title))))).collect()
}

#[cfg(test)]
mod new_music_tests {
    use super::*;

    #[test]
    fn asks_for_an_artist_once_a_day_and_stops_when_refused() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let db = storage::Database::in_memory().unwrap();
        let artists: Vec<_> = (0..12).map(|i| ArtistRef { name: format!("{i}"), id: Some(format!("UC{i}")) }).collect();
        let asked = AtomicUsize::new(0);
        let page = |id: &str| -> Result<ArtistPage> {
            asked.fetch_add(1, Ordering::Relaxed);
            Ok(ArtistPage { id: id.into(), name: String::new(), description: None, hero_image: None, audience: None, top_songs: Vec::new(), top_songs_see_all: None, shelves: Vec::new() })
        };
        assert!(artist_pages(&db, &artists[..4], page).unwrap().iter().all(Option::is_some));
        // The four are remembered; the refusal of the next four spares the last.
        let refused = AtomicUsize::new(0);
        let pages = artist_pages(&db, &artists, |_| {
            refused.fetch_add(1, Ordering::Relaxed);
            anyhow::bail!("refused")
        })
        .unwrap();
        assert_eq!(pages.iter().flatten().count(), 4);
        assert_eq!((asked.into_inner(), refused.into_inner()), (4, 4));
    }

    #[test]
    fn new_releases_of_played_artists_without_the_heard_ones() {
        let artist = |name: &str| ArtistRef { name: name.into(), id: Some(format!("UC{name}")) };
        let song = |title: &str, by: &str| Track { title: title.into(), artists: vec![artist(by)], ..serde_json::from_value(serde_json::json!({ "video_id": title, "title": title, "artists": [], "explicit": false })).unwrap() };
        let played = [song("x", "B"), song("Heard", "A"), song("y", "A"), song("z", "B"), song("w", "A"), song("once", "C")];
        let artists = most_played(&played, 5);
        assert_eq!(artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["A", "B"]);

        let item = |title: &str, subtitle: &str| MusicItem { kind: ItemKind::Album, id: title.into(), title: title.into(), subtitle: subtitle.into(), ..Default::default() };
        let page = |items: Vec<MusicItem>| {
            Some(ArtistPage {
                id: String::new(),
                name: String::new(),
                description: None,
                hero_image: None,
                audience: None,
                top_songs: Vec::new(),
                top_songs_see_all: None,
                shelves: vec![Shelf { title: String::new(), strapline: None, layout: ShelfLayout::Square, items, see_all: None }],
            })
        };
        let pages = [
            page(vec![item("Heard", "Single • 2026"), item("A2", "Single • 2026"), item("Old", "Album • 2019"), item("Last", "Album • 2025")]),
            page(vec![item("B1", "2026")]),
        ];
        let found = unheard(releases(&artists, &pages, 2026), &played);
        assert_eq!(found.iter().map(|i| (i.title.as_str(), i.subtitle.as_str())).collect::<Vec<_>>(), [("B1", "Album • B"), ("A2", "Single • A"), ("Last", "Album • A")]);
    }
}

#[cfg(test)]
mod download_tests {
    #[test]
    fn year_from_album_subtitle() {
        assert_eq!(super::year_in("Album • 2016"), Some(2016));
        assert_eq!(super::year_in("EP • Frank Ocean • 12 songs"), None);
    }
}

#[cfg(test)]
mod match_tests {
    use providers::spotify::SpotifyTrack;

    #[test]
    fn a_spotify_song_becomes_its_remembered_match() {
        let db = storage::Database::in_memory().unwrap();
        let wanted = SpotifyTrack { id: "1".into(), title: "T".into(), artists: vec!["A".into()], album: Some("B".into()), duration_sec: 100, explicit: true, image: Some("cover".into()) };
        let pending = wanted.as_pending_track();
        assert_eq!(SpotifyTrack::from_track(&pending), wanted);
        let match_ = model::Track { video_id: "dQw4w9WgXcQ".into(), thumbnail: None, ..pending.clone() };
        super::remember_match(&db, "1", Some(&match_));
        let song = super::on_youtube(&providers::youtube::YouTube::default(), &db, &pending).unwrap();
        assert_eq!((song.video_id.as_str(), song.thumbnail.as_deref()), ("dQw4w9WgXcQ", Some("cover")));
    }
}

#[cfg(test)]
mod transfer_tests {
    #[test]
    fn only_youtube_songs_are_copied() {
        let song = |id: &str| -> model::Track { serde_json::from_value(serde_json::json!({ "video_id": id, "title": id, "artists": [], "explicit": false })).unwrap() };
        let mut missing = song("abc");
        missing.unavailable = Some(model::Unavailable::Missing);
        let tracks = vec![song("dQw4w9WgXcQ"), song("local:C:/a.flac"), song("spotify:1"), missing, song("dQw4w9WgXcQ"), song("x1")];
        assert_eq!(super::youtube_ids(&tracks), ["dQw4w9WgXcQ", "x1"]);
    }
}

#[cfg(test)]
mod moving_cover_tests {
    #[test]
    fn a_clip_starts_at_zero() {
        let part = |name: &[u8], body: &[u8]| [&(body.len() as u32 + 8).to_be_bytes()[..], name, body].concat();
        let piece = |time: u64| part(b"moof", &part(b"traf", &part(b"tfdt", &[&[1, 0, 0, 0][..], &time.to_be_bytes()].concat())));
        let clip = |times: [u64; 2]| [part(b"ftyp", b"iso5"), piece(times[0]), part(b"mdat", b"tfdt"), piece(times[1])].concat();
        let mut moved = clip([250, 343]);
        super::start_at_zero(&mut moved);
        assert_eq!(moved, clip([0, 93]));
        // A broken file is left alone.
        let mut broken = b"\0\0\xff\xffmoof".to_vec();
        super::start_at_zero(&mut broken);
        assert_eq!(broken, b"\0\0\xff\xffmoof");
    }

    /// Fetches one from Apple into `ANORA_CLIP`, to look at with other tools.
    #[test]
    #[ignore = "goes online"]
    fn a_real_clip_starts_at_zero() {
        let address = providers::apple::moving_cover("The Weeknd", "After Hours").unwrap().unwrap();
        let mut clip = providers::http::get_bytes(&address, 25 << 20).unwrap();
        super::start_at_zero(&mut clip);
        std::fs::write(std::env::var("ANORA_CLIP").unwrap(), clip).unwrap();
    }
}
