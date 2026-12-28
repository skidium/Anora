//! The user's own Navidrome server (any Subsonic server works), in the shapes
//! the YouTube Music pages use. Every id starts with [`PREFIX`]; covers are
//! kept as `navidrome:cover:<id>`, so the sign-in never leaves this module.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use model::{AlbumPage, AlbumRef, ArtistPage, ArtistRef, HeaderInfo, HomePage, ItemKind, MusicItem, PlaylistPage, SearchResults, Shelf, ShelfLayout, Track};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::http;

pub const PREFIX: &str = "navidrome:";
const COVER: &str = "navidrome:cover:";

/// What stays on the device: a token made from the password, never the password.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Login {
    pub server: String,
    pub user: String,
    salt: String,
    token: String,
}

impl Login {
    fn new(server: String, user: &str, password: &str, salt: String) -> Self {
        let token = hex::encode(md5::compute(format!("{password}{salt}")).0);
        Self { server, user: user.into(), salt, token }
    }

    fn url(&self, method: &str, params: &[(&str, &str)]) -> Result<String> {
        let mut url = url::Url::parse(&format!("{}/rest/{method}.view", self.server))?;
        url.query_pairs_mut()
            .extend_pairs([("u", self.user.as_str()), ("t", &self.token), ("s", &self.salt), ("v", "1.16.1"), ("c", "Anora"), ("f", "json")])
            .extend_pairs(params);
        Ok(url.into())
    }

    fn ask(&self, method: &str, params: &[(&str, &str)]) -> Result<Value> {
        body(self.answer(method, params)?)
    }

    /// The network's own error names the address with the sign-in token in it, so it is left out.
    fn answer(&self, method: &str, params: &[(&str, &str)]) -> Result<Value> {
        http::get_json(&self.url(method, params)?, &[]).map_err(|_| unreachable())
    }

    fn bytes(&self, method: &str, params: &[(&str, &str)], limit: usize) -> Result<Vec<u8>> {
        http::get_bytes(&self.url(method, params)?, limit as _).map_err(|_| unreachable())
    }
}

fn unreachable() -> anyhow::Error {
    anyhow!("Anora couldn't reach your Navidrome server. Check that it is on, and its address. On a Windows computer its firewall may be blocking other devices.")
}

fn body(mut answer: Value) -> Result<Value> {
    let inner = answer.get_mut("subsonic-response").map(Value::take).ok_or_else(|| anyhow!("That address isn't a Navidrome server"))?;
    if inner["status"] == "ok" {
        return Ok(inner);
    }
    if inner["error"]["code"] == 40 {
        bail!("The username or password is wrong");
    }
    bail!("Navidrome: {}", inner["error"]["message"].as_str().unwrap_or("it refused"))
}

static LOGIN: RwLock<Option<Login>> = RwLock::new(None);

/// Signs in with a kept login, or out.
pub fn set_login(login: Option<Login>) {
    *LOGIN.write() = login;
}

pub fn login() -> Option<Login> {
    LOGIN.read().clone()
}

fn signed_in() -> Result<Login> {
    login().ok_or_else(|| anyhow!("Connect your Navidrome server first"))
}

/// At home, where servers rarely have a certificate.
fn on_home_network(host: &str) -> bool {
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback(),
        Err(_) => !host.contains('.') || host.ends_with(".local") || host.ends_with(".lan"),
    }
}

/// The addresses to try for what was typed. Plain http is only guessed at home.
fn addresses(typed: &str) -> Result<Vec<String>> {
    let typed = typed.trim().trim_end_matches('/');
    let typed = typed.split("/app/").next().unwrap_or(typed).trim_end_matches("/app");
    if typed.contains("://") {
        let url = url::Url::parse(typed).context("That address isn't right")?;
        if !matches!(url.scheme(), "http" | "https") {
            bail!("The address starts with http:// or https://");
        }
        return Ok(vec![typed.to_string()]);
    }
    let url = url::Url::parse(&format!("https://{typed}")).context("That address isn't right")?;
    let mut all = vec![format!("https://{typed}")];
    if on_home_network(url.host_str().unwrap_or_default()) {
        all.insert(0, format!("http://{typed}"));
    }
    Ok(all)
}

/// Checks the sign-in with the server and uses it from now on.
pub fn connect(server: &str, user: &str, password: &str) -> Result<Login> {
    // The system seeds each hasher at random.
    use std::hash::{BuildHasher, Hasher};
    let salt = format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish());
    let mut last = anyhow!("Type your server's address");
    for address in addresses(server)? {
        let login = Login::new(address, user.trim(), password, salt.clone());
        match login.answer("ping", &[]) {
            Ok(answer) => {
                body(answer)?;
                set_login(Some(login.clone()));
                return Ok(login);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn bare(id: &str) -> &str {
    id.strip_prefix(PREFIX).unwrap_or(id)
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

fn id_of(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().filter(|s| !s.is_empty()).map(|s| format!("{PREFIX}{s}"))
}

fn cover_of(v: &Value) -> Option<String> {
    v["coverArt"].as_str().filter(|s| !s.is_empty()).map(|s| format!("{COVER}{s}"))
}

fn list<'a>(v: &'a Value, path: &str) -> &'a [Value] {
    v.pointer(path).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn artists(v: &Value) -> Vec<ArtistRef> {
    let several: Vec<ArtistRef> = list(v, "/artists").iter().map(|a| ArtistRef { name: text(a, "name"), id: id_of(a, "id") }).collect();
    if !several.is_empty() {
        return several;
    }
    let name = text(v, "artist");
    if name.is_empty() { Vec::new() } else { vec![ArtistRef { name, id: id_of(v, "artistId") }] }
}

fn track(v: &Value) -> Option<Track> {
    let album = text(v, "album");
    Some(Track {
        video_id: id_of(v, "id")?,
        title: text(v, "title"),
        artists: artists(v),
        album: (!album.is_empty()).then(|| AlbumRef { name: album, id: id_of(v, "albumId") }),
        duration_sec: v["duration"].as_u64().map(|d| d as u32),
        explicit: v["explicitStatus"] == "explicit",
        thumbnail: cover_of(v),
        index: v["track"].as_u64().map(|n| n as u32),
        plays: None,
        unavailable: None,
        local_path: None,
        video: None,
    })
}

fn song_item(v: &Value) -> Option<MusicItem> {
    let t = track(v)?;
    Some(MusicItem {
        kind: ItemKind::Song,
        subtitle: t.artist_line(),
        id: t.video_id,
        title: t.title,
        artists: t.artists,
        album: t.album,
        thumbnail: t.thumbnail,
        duration_sec: t.duration_sec,
        explicit: t.explicit,
        ..Default::default()
    })
}

fn album_item(v: &Value) -> Option<MusicItem> {
    let by = artists(v);
    Some(MusicItem {
        kind: ItemKind::Album,
        id: id_of(v, "id")?,
        title: text(v, "name"),
        subtitle: model::join_artists(&by),
        artists: by,
        thumbnail: cover_of(v),
        ..Default::default()
    })
}

fn artist_item(v: &Value) -> Option<MusicItem> {
    Some(MusicItem { kind: ItemKind::Artist, id: id_of(v, "id")?, title: text(v, "name"), thumbnail: cover_of(v), ..Default::default() })
}

fn songs_line(v: &Value) -> String {
    match v["songCount"].as_u64().unwrap_or(0) {
        1 => "1 song".into(),
        n => format!("{n} songs"),
    }
}

fn playlist_item(v: &Value) -> Option<MusicItem> {
    Some(MusicItem { kind: ItemKind::Playlist, id: id_of(v, "id")?, title: text(v, "name"), subtitle: songs_line(v), thumbnail: cover_of(v), ..Default::default() })
}

fn shelf(title: &str, layout: ShelfLayout, items: Vec<MusicItem>) -> Option<Shelf> {
    (!items.is_empty()).then(|| Shelf { title: title.into(), strapline: None, layout, items, see_all: None })
}

pub fn home() -> Result<HomePage> {
    let login = signed_in()?;
    let albums = |title: &'static str, kind: &'static str, size: &'static str| {
        let login = login.clone();
        std::thread::spawn(move || -> Result<Option<Shelf>> {
            let v = login.ask("getAlbumList2", &[("type", kind), ("size", size)])?;
            Ok(shelf(title, ShelfLayout::Square, list(&v, "/albumList2/album").iter().filter_map(album_item).collect()))
        })
    };
    // Side by side: a server far away answers each one slowly.
    let asked = [
        albums("Recently Added", "newest", "30"),
        albums("Recently Played", "recent", "30"),
        albums("Most Played", "frequent", "30"),
        albums("Random Albums", "random", "30"),
        albums("Albums", "alphabeticalByName", "500"),
    ];
    let playlists = shelf("Playlists", ShelfLayout::Square, list(&login.ask("getPlaylists", &[])?, "/playlists/playlist").iter().filter_map(playlist_item).collect());
    let everyone = login.ask("getArtists", &[])?;
    let artists = list(&everyone, "/artists/index").iter().flat_map(|i| list(i, "/artist")).filter_map(artist_item).collect();
    let mut shelves = Vec::new();
    for one in asked {
        shelves.push(one.join().map_err(|_| anyhow!("Navidrome didn't answer"))??);
    }
    shelves.insert(1, playlists);
    shelves.push(shelf("Artists", ShelfLayout::Circle, artists));
    let shelves = shelves.into_iter().flatten().collect();
    Ok(HomePage { shelves })
}

pub fn album(id: &str) -> Result<AlbumPage> {
    let v = signed_in()?.ask("getAlbum", &[("id", bare(id))])?;
    let a = &v["album"];
    let year = a["year"].as_u64().filter(|y| *y > 0).map(|y| y.to_string());
    Ok(AlbumPage {
        id: id.into(),
        header: HeaderInfo {
            title: text(a, "name"),
            subtitle: text(a, "genre"),
            meta: year.into_iter().chain([songs_line(a)]).collect::<Vec<_>>().join(" · "),
            thumbnail: cover_of(a),
            artists: artists(a),
            ..Default::default()
        },
        tracks: list(a, "/song").iter().filter_map(track).collect(),
        playlist_id: None,
        more: Vec::new(),
    })
}

pub fn playlist(id: &str) -> Result<PlaylistPage> {
    let v = signed_in()?.ask("getPlaylist", &[("id", bare(id))])?;
    let p = &v["playlist"];
    Ok(PlaylistPage {
        id: id.into(),
        header: HeaderInfo {
            title: text(p, "name"),
            subtitle: text(p, "owner"),
            meta: songs_line(p),
            description: p["comment"].as_str().filter(|c| !c.is_empty()).map(str::to_string),
            thumbnail: cover_of(p),
            ..Default::default()
        },
        tracks: list(p, "/entry").iter().filter_map(track).enumerate().map(|(i, t)| Track { index: Some(i as u32 + 1), ..t }).collect(),
    })
}

pub fn artist(id: &str) -> Result<ArtistPage> {
    let login = signed_in()?;
    let v = login.ask("getArtist", &[("id", bare(id))])?;
    let a = &v["artist"];
    let name = text(a, "name");
    // Top songs come from Last.fm, when the server has it; else the songs it finds by name.
    let top = login.ask("getTopSongs", &[("artist", &name), ("count", "50")]).unwrap_or_default();
    let mut songs: Vec<Track> = list(&top, "/topSongs/song").iter().filter_map(track).collect();
    if songs.is_empty() {
        let found = login.ask("search3", &[("query", &name), ("songCount", "100"), ("albumCount", "0"), ("artistCount", "0")])?;
        songs = list(&found, "/searchResult3/song").iter().filter_map(track).filter(|t| t.artists.iter().any(|x| x.id.as_deref() == Some(id))).collect();
    }
    Ok(ArtistPage {
        id: id.into(),
        name,
        description: None,
        hero_image: cover_of(a),
        audience: None,
        top_songs: songs,
        top_songs_see_all: None,
        shelves: shelf("Albums", ShelfLayout::Square, list(a, "/album").iter().filter_map(album_item).collect()).into_iter().collect(),
    })
}

pub fn search(query: &str) -> Result<SearchResults> {
    let v = signed_in()?.ask("search3", &[("query", query), ("songCount", "50"), ("albumCount", "30"), ("artistCount", "20")])?;
    Ok(SearchResults {
        songs: list(&v, "/searchResult3/song").iter().filter_map(song_item).collect(),
        albums: list(&v, "/searchResult3/album").iter().filter_map(album_item).collect(),
        artists: list(&v, "/searchResult3/artist").iter().filter_map(artist_item).collect(),
        ..Default::default()
    })
}

/// A cover's picture, from its `navidrome:cover:` address.
pub fn cover(address: &str) -> Result<Vec<u8>> {
    let id = address.strip_prefix(COVER).context("not a Navidrome cover")?;
    signed_in()?.bytes("getCoverArt", &[("id", id), ("size", "600")], 16 << 20)
}

pub fn is_cover(address: &str) -> bool {
    address.starts_with(COVER)
}

/// Where a song plays from.
pub enum Source {
    Url(String),
    File(PathBuf),
}

/// The original file, or an MP3 of it kept in `dir` when Anora can't read its kind.
pub fn stream(id: &str, dir: &Path) -> Result<(Source, String)> {
    let login = signed_in()?;
    let id = bare(id);
    let kind = text(&login.ask("getSong", &[("id", id)])?["song"], "suffix").to_lowercase();
    if matches!(kind.as_str(), "mp3" | "flac" | "m4a" | "mp4" | "aac" | "ogg" | "oga" | "wav" | "aif" | "aiff" | "alac") {
        return Ok((Source::Url(login.url("stream", &[("id", id), ("format", "raw")])?), kind));
    }
    std::fs::create_dir_all(dir)?;
    let name = format!("{}.mp3", hex::encode(md5::compute(format!("{}{id}", login.server)).0));
    let file = dir.join(&name);
    if !file.exists() {
        let bytes = login.bytes("stream", &[("id", id), ("format", "mp3"), ("maxBitRate", "320")], 400 << 20)?;
        let part = dir.join(format!("{name}.part"));
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, &file)?;
        forget_old(dir, &file);
    }
    Ok((Source::File(file), "mp3".into()))
}

/// Keeps the few newest of the converted songs.
/// Keeps `new` and the five files before it.
pub fn forget_old(dir: &Path, new: &Path) {
    let mut files: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|f| f.path() != new).filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old) in files.into_iter().skip(5) {
        let _ = std::fs::remove_file(old);
    }
}

/// Counts a listen on the server, which fills its Recently and Most Played.
pub fn played(id: &str) -> Result<()> {
    signed_in()?.ask("scrobble", &[("id", bare(id)), ("submission", "true")]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn signs_as_the_subsonic_docs_do() {
        let l = Login::new("http://h:4533".into(), "joe b", "sesame", "c19b2d".into());
        assert_eq!(l.token, "26719a1196d2a940705a59634eb18eab");
        let url = l.url("ping", &[("id", "a&b")]).unwrap();
        assert!(url.starts_with("http://h:4533/rest/ping.view?u=joe+b&t=26719a") && url.ends_with("id=a%26b") && !url.contains("sesame"));
    }

    #[test]
    fn plain_http_is_only_guessed_at_home() {
        assert_eq!(addresses("192.168.1.5:4533/").unwrap(), ["http://192.168.1.5:4533", "https://192.168.1.5:4533"]);
        assert_eq!(addresses("music.example.com").unwrap(), ["https://music.example.com"]);
        assert_eq!(addresses("https://a.b/music/app/#/album").unwrap(), ["https://a.b/music"]);
        assert!(addresses("ftp://a.b").is_err());
    }

    #[test]
    fn reads_songs_and_refusals() {
        let t = track(&json!({"id": "s1", "title": "T", "artist": "A", "artistId": "a1", "album": "B", "albumId": "b1", "coverArt": "mf-1", "duration": 61, "track": 3})).unwrap();
        assert_eq!((t.video_id.as_str(), t.artist_line().as_str(), t.duration_sec, t.index), ("navidrome:s1", "A", Some(61), Some(3)));
        assert_eq!(t.album.unwrap().id.as_deref(), Some("navidrome:b1"));
        assert_eq!(t.thumbnail.as_deref(), Some("navidrome:cover:mf-1"));
        let wrong = body(json!({"subsonic-response": {"status": "failed", "error": {"code": 40, "message": "no"}}}));
        assert_eq!(wrong.unwrap_err().to_string(), "The username or password is wrong");
        assert!(body(json!({"hello": 1})).is_err());
    }
}
