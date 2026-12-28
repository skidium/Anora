//! The listener's own songs, for the desktop and phone apps: finding a song
//! among their files, scanning folders, and downloading from YouTube Music.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use model::Track;
use providers::youtube::YouTube;
use storage::LocalTrack;

// The key's "2": matches made before artists had to agree are dropped.
const MATCH_FOUND_TTL: i64 = 30 * 24 * 3600;
const MATCH_MISSING_TTL: i64 = 24 * 3600;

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
    // "none" since 1.0.10. Older misses ("missing", "miss") are asked again:
    // many were empty answers to a burst of searches, or searches made as the
    // signed-in account, which YouTube Music answers with fewer songs.
    if v == "none" {
        return Some(None);
    }
    if v == "missing" || v == "miss" {
        return None;
    }
    serde_json::from_str::<Track>(&v).ok().map(Some)
}

pub fn remember_match(db: &storage::Database, spotify_id: &str, found: Option<&Track>) {
    let key = format!("spotify-match2:{spotify_id}");
    let stored = match found {
        Some(t) => serde_json::to_string(t).ok().map(|v| (v, MATCH_FOUND_TTL)),
        None => Some(("none".to_string(), MATCH_MISSING_TTL)),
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
    let s = yt.resolve_stream(&track.video_id)?;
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

#[cfg(test)]
mod download_tests {
    #[test]
    fn year_from_album_subtitle() {
        assert_eq!(super::year_in("Album • 2016"), Some(2016));
        assert_eq!(super::year_in("EP • Frank Ocean • 12 songs"), None);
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
