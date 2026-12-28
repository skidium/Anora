//! Start Sharing on On This Computer: paired phones list those songs and play
//! them over the Wi-Fi, until sharing stops or Anora closes. A phone names a
//! song only by the id it was given, so nothing outside that page can be asked for.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use model::Track;
use parking_lot::Mutex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use storage::{Database, LocalTrack};

const SONG: &str = "shared:";
const COVER: &str = "shared:cover:";
/// One answer's worth of a song.
const PIECE: u64 = 1 << 20;

pub struct Shares {
    db: Arc<Database>,
    /// Told apart from another computer's songs by this.
    computer: String,
    /// The songs by the id phones know them by; `None` while nothing is shared.
    songs: Mutex<Option<HashMap<String, LocalTrack>>>,
}

impl Shares {
    pub fn new(db: Arc<Database>, computer: String) -> Self {
        Self { db, computer, songs: Mutex::new(None) }
    }

    pub fn on(&self) -> bool {
        self.songs.lock().is_some()
    }

    pub fn stop(&self) {
        *self.songs.lock() = None;
    }

    pub fn start(&self) -> Result<()> {
        *self.songs.lock() = Some(self.read()?.into_iter().map(|t| (self.id(&t.path), t)).collect());
        Ok(())
    }

    /// What On This Computer lists.
    fn read(&self) -> Result<Vec<LocalTrack>> {
        Ok(self.db.local_tracks()?.into_iter().filter(|t| t.source_id.is_none()).collect())
    }

    fn id(&self, path: &str) -> String {
        let hash = Sha256::digest(format!("{}\n{path}", self.computer));
        hash[..16].iter().map(|b| format!("{b:02x}")).collect()
    }

    fn shown(&self, song: &LocalTrack) -> Track {
        let id = self.id(&song.path);
        Track {
            video_id: format!("{SONG}{id}"),
            thumbnail: song.artwork.is_some().then(|| format!("{COVER}{id}")),
            local_path: None,
            ..song.to_track()
        }
    }

    /// A song of this computer as phones know it, any other as it is.
    pub fn outward(&self, track: &Track) -> Track {
        let songs = self.songs.lock();
        let known = songs.as_ref().zip(track.video_id.strip_prefix("local:")).and_then(|(songs, path)| songs.get(&self.id(path)));
        known.map_or_else(|| track.clone(), |song| self.shown(song))
    }

    /// The song a phone means, when it's one it was shown.
    pub fn inward(&self, track: &Track) -> Option<Track> {
        let songs = self.songs.lock();
        Some(songs.as_ref()?.get(track.video_id.strip_prefix(SONG)?)?.to_track())
    }

    pub fn answer(&self, question: &Value) -> Value {
        self.try_answer(question).unwrap_or_else(|e| json!({ "error": format!("{e:#}") }))
    }

    fn song(&self, id: &str) -> Result<LocalTrack> {
        self.songs.lock().as_ref().context("The computer has stopped sharing its songs")?.get(id).cloned().context("The computer doesn't share this song any more")
    }

    fn try_answer(&self, question: &Value) -> Result<Value> {
        if question.get("list").is_some() {
            if !self.on() {
                return Ok(json!({ "tracks": null }));
            }
            let mut files = self.read()?;
            storage::sort_local(&mut files, Default::default());
            let tracks: Vec<_> = files.iter().map(|t| self.shown(t)).collect();
            // Unless it was stopped meanwhile.
            if let Some(songs) = self.songs.lock().as_mut() {
                *songs = files.into_iter().map(|t| (self.id(&t.path), t)).collect();
            }
            return Ok(json!({ "tracks": tracks }));
        }
        if let Some(id) = question["song"].as_str() {
            let song = self.song(id)?;
            let mut file = File::open(&song.path).context("That file isn't on the computer any more")?;
            let size = file.metadata()?.len();
            file.seek(SeekFrom::Start(question["from"].as_u64().unwrap_or(0)))?;
            let mut bytes = Vec::new();
            file.take(PIECE).read_to_end(&mut bytes)?;
            let kind = Path::new(&song.path).extension().unwrap_or_default().to_string_lossy().to_lowercase();
            return Ok(json!({ "size": size, "kind": kind, "bytes": STANDARD.encode(bytes) }));
        }
        let address = question["cover"].as_str().context("an unknown question")?;
        let bytes = if providers::navidrome::is_cover(address) {
            providers::navidrome::cover(address)?
        } else if let Some(id) = address.strip_prefix(COVER) {
            std::fs::read(self.song(id)?.artwork.context("no cover")?)?
        } else {
            bail!("not a cover of this computer");
        };
        Ok(json!({ "bytes": STANDARD.encode(bytes) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_only_what_the_page_lists_and_only_while_on() {
        let dir = std::env::temp_dir().join(format!("anora-shares-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Song.MP3");
        std::fs::write(&path, vec![7; PIECE as usize + 3]).unwrap();
        let row = |path: &str, source: Option<&str>| serde_json::from_value::<LocalTrack>(json!({
            "path": path, "title": "Song", "artist": "Someone", "duration_sec": 5, "modified": 0, "source_id": source,
        })).unwrap();
        let song = row(&path.to_string_lossy(), None);
        let db = Arc::new(Database::open(&dir.join("test.db")).unwrap());
        db.upsert_local(&song).unwrap();
        db.upsert_local(&row("C:/d.mp3", Some("abc"))).unwrap();
        let shares = Shares::new(db, "pc".into());
        assert!(shares.answer(&json!({ "list": true }))["tracks"].is_null());

        shares.start().unwrap();
        let list = shares.answer(&json!({ "list": true }));
        assert_eq!(list["tracks"].as_array().unwrap().len(), 1, "not the downloads");
        assert!(!list.to_string().contains("Song.MP3"), "no path leaves the computer");
        let shown: Track = serde_json::from_value(list["tracks"][0].clone()).unwrap();
        assert_eq!(shares.outward(&song.to_track()), shown);
        assert_eq!(shares.inward(&shown), Some(song.to_track()));

        let id = shown.video_id.strip_prefix(SONG).unwrap();
        let rest = shares.answer(&json!({ "song": id, "from": PIECE }));
        assert_eq!((rest["size"].as_u64(), rest["kind"].as_str(), rest["bytes"].as_str()), (Some(PIECE + 3), Some("mp3"), Some("BwcH")));
        for other in [json!({ "song": song.path }), json!({ "cover": song.path }), json!({ "song": "../x" }), json!({})] {
            assert!(shares.answer(&other)["error"].is_string(), "{other}");
        }
        shares.stop();
        assert!(shares.answer(&json!({ "song": id }))["error"].is_string());
        assert_eq!(shares.inward(&shown), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
