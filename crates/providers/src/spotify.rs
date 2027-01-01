//! Spotify (web: `data/spotify/*`, extension `lib/spotify.ts`).
//!
//! Two ways in. With the browser's session (the extension hands over `sp_dc`)
//! the library is read through the web player's own GraphQL queries, as the
//! web build does ([`WebLibrary`]). With a developer app's OAuth sign-in it is
//! read through the official Web API ([`Spotify`]). Each row is then matched
//! to YouTube Music to play, as `SpotifyImporter.matchTrack` does.

use anyhow::{Context, Result};
use model::{AlbumPage, AlbumRef, ArtistPage, ArtistRef, HeaderInfo, HomePage, ItemKind, MusicItem, SearchResults, Shelf, ShelfLayout, Track, Unavailable};
use serde_json::{Value, json};

use crate::http;
use crate::matcher::{self, Candidate};
use crate::youtube::{SearchFilter, YouTube};

const API: &str = "https://api.spotify.com/v1";
/// Prefix for Spotify album/artist/track IDs in routes and playback.
pub const PREFIX: &str = "spotify:";
/// Liked Songs has no playlist id; this stands in for it in routes.
pub const LIKED_SONGS_ID: &str = "liked";

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpotifyPlaylist {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub image: Option<String>,
    pub track_count: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpotifyTrack {
    pub id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_sec: u32,
    pub explicit: bool,
    pub image: Option<String>,
}

impl SpotifyTrack {
    /// Any song as one to look for on YouTube Music.
    pub fn from_track(track: &Track) -> Self {
        Self {
            id: track.video_id.trim_start_matches("spotify:").into(),
            title: track.title.clone(),
            artists: track.artists.iter().map(|a| a.name.clone()).collect(),
            album: track.album.as_ref().map(|a| a.name.clone()),
            duration_sec: track.duration_sec.unwrap_or(0),
            explicit: track.explicit,
            image: track.thumbnail.clone(),
        }
    }

    /// The row as the page shows it before a YouTube match is known.
    pub fn as_pending_track(&self) -> Track {
        Track {
            video_id: format!("spotify:{}", self.id),
            title: self.title.clone(),
            artists: self.artists.iter().map(|a| ArtistRef { name: a.clone(), id: None }).collect(),
            album: self.album.as_ref().map(|a| AlbumRef { name: a.clone(), id: None }),
            duration_sec: Some(self.duration_sec),
            explicit: self.explicit,
            thumbnail: self.image.clone(),
            index: None,
            plays: None,
            unavailable: Some(Unavailable::Matching),
            local_path: None,
            video: Some(false),
        }
    }
}

pub struct Spotify {
    token: String,
}

fn image(v: &Value) -> Option<String> {
    v["images"].as_array().and_then(|a| a.first()).and_then(|i| i["url"].as_str()).map(String::from)
}

impl Spotify {
    pub fn new(access_token: impl Into<String>) -> Self {
        Self { token: access_token.into() }
    }

    fn get(&self, url: &str) -> Result<Value> {
        let auth = format!("Bearer {}", self.token);
        http::get_json(url, &[("Authorization", &auth)])
    }

    /// Follows `next` links, up to `cap` items.
    fn paged(&self, first: &str, cap: usize) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        let mut url = Some(first.to_string());
        while let Some(u) = url.take() {
            let page = self.get(&u)?;
            out.extend(page["items"].as_array().cloned().unwrap_or_default());
            if out.len() >= cap {
                break;
            }
            url = page["next"].as_str().map(String::from);
        }
        Ok(out)
    }

    pub fn profile(&self) -> Result<Profile> {
        let v = self.get(&format!("{API}/me"))?;
        Ok(Profile {
            id: v["id"].as_str().context("no profile id")?.into(),
            name: v["display_name"].as_str().or(v["id"].as_str()).unwrap_or("").into(),
            image: image(&v),
        })
    }

    /// The library's playlists, Liked Songs first as on the phone.
    pub fn playlists(&self) -> Result<Vec<SpotifyPlaylist>> {
        let liked_total = self.get(&format!("{API}/me/tracks?limit=1")).ok().and_then(|v| v["total"].as_u64()).unwrap_or(0);
        let mut out = vec![SpotifyPlaylist {
            id: LIKED_SONGS_ID.into(),
            name: "Liked Songs".into(),
            owner: String::new(),
            image: None,
            track_count: liked_total as u32,
        }];
        for p in self.paged(&format!("{API}/me/playlists?limit=50"), 1000)? {
            let Some(id) = p["id"].as_str() else { continue };
            out.push(SpotifyPlaylist {
                id: id.into(),
                name: p["name"].as_str().unwrap_or("").into(),
                owner: p.pointer("/owner/display_name").and_then(Value::as_str).unwrap_or("").into(),
                image: image(&p),
                track_count: p.pointer("/tracks/total").or(p.pointer("/items/total")).and_then(Value::as_u64).unwrap_or(0) as u32,
            });
        }
        Ok(out)
    }

    fn parse_track(item: &Value) -> Option<SpotifyTrack> {
        let t = item.get("track").or(item.get("item")).unwrap_or(item);
        if t["type"].as_str().is_some_and(|k| k != "track") || t["is_local"].as_bool() == Some(true) {
            return None;
        }
        Some(SpotifyTrack {
            id: t["id"].as_str()?.into(),
            title: t["name"].as_str()?.into(),
            artists: t["artists"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(String::from)).collect()).unwrap_or_default(),
            album: t.pointer("/album/name").and_then(Value::as_str).map(String::from),
            duration_sec: (t["duration_ms"].as_u64().unwrap_or(0) / 1000) as u32,
            explicit: t["explicit"].as_bool().unwrap_or(false),
            image: image(&t["album"]),
        })
    }

    /// A playlist's tracks (or Liked Songs for [LIKED_SONGS_ID]) with its name and cover.
    pub fn playlist(&self, id: &str) -> Result<(SpotifyPlaylist, Vec<SpotifyTrack>)> {
        if id == LIKED_SONGS_ID {
            let tracks: Vec<SpotifyTrack> = self.paged(&format!("{API}/me/tracks?limit=50"), 5000)?.iter().filter_map(Self::parse_track).collect();
            let info = SpotifyPlaylist { id: id.into(), name: "Liked Songs".into(), owner: String::new(), image: None, track_count: tracks.len() as u32 };
            return Ok((info, tracks));
        }
        let meta = self.get(&format!("{API}/playlists/{id}?fields=id,name,images,owner(display_name)"))?;
        let tracks: Vec<SpotifyTrack> = self.paged(&format!("{API}/playlists/{id}/tracks?limit=100"), 5000)?.iter().filter_map(Self::parse_track).collect();
        let info = SpotifyPlaylist {
            id: id.into(),
            name: meta["name"].as_str().unwrap_or("").into(),
            owner: meta.pointer("/owner/display_name").and_then(Value::as_str).unwrap_or("").into(),
            image: image(&meta),
            track_count: tracks.len() as u32,
        };
        Ok((info, tracks))
    }
}

// ---- The web player's own queries (web: extension `lib/spotify.ts`) ---------------------
//
// `api.spotify.com/v1` answers the web player's token with 429 almost at once;
// the web player itself reads the library through GraphQL at
// `api-partner.spotify.com/pathfinder`, and so does Anora's extension. The
// request side (token, client token, query hashes) lives in `auth::spotify_web`;
// this side shapes the answers.

/// The library as the app reads it, whichever way it is signed in.
pub trait Library: Send {
    fn profile(&self) -> Result<Profile>;
    fn playlists(&self) -> Result<Vec<SpotifyPlaylist>>;
    fn playlist(&self, id: &str) -> Result<(SpotifyPlaylist, Vec<SpotifyTrack>)>;
}

impl Library for Spotify {
    fn profile(&self) -> Result<Profile> {
        Spotify::profile(self)
    }
    fn playlists(&self) -> Result<Vec<SpotifyPlaylist>> {
        Spotify::playlists(self)
    }
    fn playlist(&self, id: &str) -> Result<(SpotifyPlaylist, Vec<SpotifyTrack>)> {
        Spotify::playlist(self, id)
    }
}

/// Runs one persisted query: (operation name, variables) to the response.
pub type Query = Box<dyn Fn(&str, Value) -> Result<Value> + Send + Sync>;

/// The library through the web player's queries.
pub struct WebLibrary {
    query: Query,
}

pub const LIKED_COVER: &str = "https://misc.scdn.co/liked-songs/liked-songs-640.png";

fn ptr<'a>(v: &'a Value, path: &str) -> &'a Value {
    v.pointer(path).unwrap_or(&Value::Null)
}

/// The widest source (Spotify lists sizes in no fixed order).
fn largest(sources: &Value) -> Option<String> {
    sources.as_array()?.iter().filter_map(|s| Some((s["url"].as_str()?, s["width"].as_u64().unwrap_or(0)))).max_by_key(|(_, w)| *w).map(|(u, _)| u.to_string())
}

/// The smallest source at least `min` wide, else the widest.
fn sized(sources: &Value, min: u64) -> Option<String> {
    let mut list: Vec<(&str, u64)> = sources.as_array()?.iter().filter_map(|s| Some((s["url"].as_str()?, s["width"].as_u64().unwrap_or(0)))).collect();
    list.sort_by_key(|(_, w)| *w);
    list.iter().find(|(_, w)| *w >= min).or(list.last()).map(|(u, _)| u.to_string())
}

fn web_track(data: &Value, uri: Option<&str>) -> Option<SpotifyTrack> {
    let title = data["name"].as_str()?.trim();
    let uri = uri?;
    if title.is_empty() {
        return None;
    }
    let album = &data["albumOfTrack"];
    let ms = ptr(data, "/trackDuration/totalMilliseconds").as_u64().or(ptr(data, "/duration/totalMilliseconds").as_u64()).unwrap_or(0);
    Some(SpotifyTrack {
        id: uri.rsplit(':').next().unwrap_or(uri).to_string(),
        title: title.to_string(),
        artists: ptr(data, "/artists/items").as_array().map(|a| a.iter().filter_map(|x| ptr(x, "/profile/name").as_str()).filter(|n| !n.trim().is_empty()).map(String::from).collect()).unwrap_or_default(),
        album: album["name"].as_str().map(String::from),
        duration_sec: (ms / 1000) as u32,
        explicit: ptr(data, "/contentRating/label").as_str() == Some("EXPLICIT"),
        image: sized(ptr(album, "/coverArt/sources"), 300),
    })
}

/// One page of the library's playlists, and the library's total.
pub fn parse_playlist_page(root: &Value) -> Result<(Vec<SpotifyPlaylist>, usize, usize)> {
    let library = root.pointer("/data/me/libraryV3").filter(|v| v.is_object()).context("Spotify library response was empty")?;
    let raw = library["items"].as_array().cloned().unwrap_or_default();
    let items = raw
        .iter()
        .filter_map(|entry| {
            let wrapper = &entry["item"];
            if !wrapper["__typename"].as_str()?.to_lowercase().contains("playlist") {
                return None;
            }
            let data = &wrapper["data"];
            if data["__typename"].as_str() != Some("Playlist") {
                return None;
            }
            let uri = wrapper["_uri"].as_str()?;
            let name = data["name"].as_str().filter(|n| !n.trim().is_empty())?;
            Some(SpotifyPlaylist {
                id: uri.rsplit(':').next().unwrap_or(uri).to_string(),
                name: name.to_string(),
                owner: ptr(data, "/ownerV2/data/name").as_str().unwrap_or("").to_string(),
                image: largest(ptr(data, "/images/items/0/sources")),
                track_count: 0,
            })
        })
        .collect();
    let total = library["totalCount"].as_u64().map(|n| n as usize).unwrap_or(raw.len());
    Ok((items, total, raw.len()))
}

/// One page of a playlist's tracks, and its total.
pub fn parse_track_page(root: &Value) -> Result<(Vec<SpotifyTrack>, usize, usize)> {
    let content = root.pointer("/data/playlistV2/content").filter(|v| v.is_object()).context("Spotify playlist response was empty")?;
    let raw = content["items"].as_array().cloned().unwrap_or_default();
    let items = raw
        .iter()
        .filter_map(|e| {
            let data = ptr(e, "/itemV2/data");
            web_track(data, data["uri"].as_str().or(data["_uri"].as_str()))
        })
        .collect();
    let total = content["totalCount"].as_u64().map(|n| n as usize).unwrap_or(raw.len());
    Ok((items, total, raw.len()))
}

/// One page of Liked Songs, and its total.
pub fn parse_liked_page(root: &Value) -> Result<(Vec<SpotifyTrack>, usize, usize)> {
    let tracks = root.pointer("/data/me/library/tracks").filter(|v| v.is_object()).context("Spotify liked songs response was empty")?;
    let raw = tracks["items"].as_array().cloned().unwrap_or_default();
    let items = raw
        .iter()
        .filter_map(|e| {
            let wrapper = &e["track"];
            let data = &wrapper["data"];
            web_track(data, wrapper["_uri"].as_str().or(data["uri"].as_str()))
        })
        .collect();
    let total = tracks["totalCount"].as_u64().map(|n| n as usize).unwrap_or(raw.len());
    Ok((items, total, raw.len()))
}

/// Pages stop at this many tracks, as `paged` does for the Web API.
const TRACK_CAP: usize = 5000;
/// Tracks per page, and how many pages are fetched at once.
const PAGE: usize = 100;
const PAGES_AT_ONCE: usize = 8;

impl WebLibrary {
    pub fn new(query: Query) -> Self {
        Self { query }
    }

    fn q(&self, op: &str, vars: Value) -> Result<Value> {
        (self.query)(op, vars)
    }

    /// One page of a playlist (or Liked Songs) as Spotify answers it.
    fn page(&self, id: &str, offset: usize) -> Result<Value> {
        if id == LIKED_SONGS_ID {
            self.q("fetchLibraryTracks", serde_json::json!({ "offset": offset, "limit": PAGE }))
        } else {
            self.q("fetchPlaylist", serde_json::json!({ "uri": format!("spotify:playlist:{id}"), "offset": offset, "limit": PAGE, "enableWatchFeedEntrypoint": false }))
        }
    }

    fn parse_page(id: &str, root: &Value) -> Result<(Vec<SpotifyTrack>, usize, usize)> {
        if id == LIKED_SONGS_ID {
            parse_liked_page(root)
        } else {
            parse_track_page(root)
        }
    }

    /// The first page (which also carries the playlist's name and cover) and
    /// every track. Once the first page gives the total, the other pages are
    /// fetched at the same time, a few at once, instead of one after another.
    fn tracks(&self, id: &str) -> Result<(Value, Vec<SpotifyTrack>)> {
        let first = self.page(id, 0)?;
        let (mut out, total, raw) = Self::parse_page(id, &first)?;
        if raw == 0 || raw >= total {
            return Ok((first, out));
        }
        let offsets: Vec<usize> = (raw..total.min(TRACK_CAP)).step_by(PAGE).collect();
        let mut pages: Vec<Option<Result<Vec<SpotifyTrack>>>> = (0..offsets.len()).map(|_| None).collect();
        for (chunk, slots) in offsets.chunks(PAGES_AT_ONCE).zip(pages.chunks_mut(PAGES_AT_ONCE)) {
            std::thread::scope(|s| {
                let running: Vec<_> = chunk.iter().map(|&offset| s.spawn(move || self.page(id, offset).and_then(|v| Self::parse_page(id, &v)).map(|p| p.0))).collect();
                for (slot, handle) in slots.iter_mut().zip(running) {
                    *slot = Some(handle.join().unwrap_or_else(|_| Err(anyhow::anyhow!("Spotify page request failed"))));
                }
            });
        }
        for page in pages.into_iter().flatten() {
            out.extend(page?);
        }
        out.truncate(TRACK_CAP);
        Ok((first, out))
    }
}

impl Library for WebLibrary {
    fn profile(&self) -> Result<Profile> {
        let v = self.q("profileAttributes", serde_json::json!({}))?;
        let p = ptr(&v, "/data/me/profile");
        Ok(Profile {
            id: p["username"].as_str().unwrap_or("").into(),
            name: p["name"].as_str().or(p["username"].as_str()).unwrap_or("Spotify").into(),
            image: sized(ptr(p, "/avatar/sources"), 64),
        })
    }

    fn playlists(&self) -> Result<Vec<SpotifyPlaylist>> {
        // Liked Songs isn't a playlist to the library query; it always comes first.
        let mut out = vec![SpotifyPlaylist { id: LIKED_SONGS_ID.into(), name: "Liked Songs".into(), owner: String::new(), image: Some(LIKED_COVER.into()), track_count: 0 }];
        let mut offset = 0;
        loop {
            let page = self.q(
                "libraryV3",
                serde_json::json!({
                    "filters": ["Playlists"], "order": null, "textFilter": "",
                    "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "EVENTS"],
                    "limit": 50, "offset": offset, "flatten": true, "expandedFolders": [],
                    "folderUri": null, "includeFoldersWhenFlattening": false
                }),
            )?;
            let (items, total, raw) = parse_playlist_page(&page)?;
            out.extend(items);
            offset += raw;
            if raw == 0 || offset >= total || offset >= 1000 {
                break;
            }
        }
        Ok(out)
    }

    fn playlist(&self, id: &str) -> Result<(SpotifyPlaylist, Vec<SpotifyTrack>)> {
        let (root, tracks) = self.tracks(id)?;
        let info = if id == LIKED_SONGS_ID {
            SpotifyPlaylist { id: id.into(), name: "Liked Songs".into(), owner: String::new(), image: Some(LIKED_COVER.into()), track_count: 0 }
        } else {
            let pl = ptr(&root, "/data/playlistV2");
            SpotifyPlaylist {
                id: id.into(),
                name: pl["name"].as_str().unwrap_or("Playlist").into(),
                owner: ptr(pl, "/ownerV2/data/name").as_str().unwrap_or("").into(),
                image: largest(ptr(pl, "/images/items/0/sources")),
                track_count: ptr(pl, "/content/totalCount").as_u64().unwrap_or(0) as u32,
            }
        };
        Ok((SpotifyPlaylist { track_count: tracks.len() as u32, ..info }, tracks))
    }
}

// ---- Home, Search, Album & Artist catalogue via the web player's GraphQL ----------------

fn best_image(data: &Value) -> Option<String> {
    let candidates = [
        ptr(data, "/coverArt/sources"),
        ptr(data, "/visuals/avatarImage/sources"),
        ptr(data, "/images/items/0/sources"),
        ptr(data, "/avatar/sources"),
        ptr(data, "/image/sources"),
        ptr(data, "/albumOfTrack/coverArt/sources"),
    ];
    for c in candidates {
        if let Some(u) = largest(c) {
            return Some(u);
        }
    }
    None
}

fn artist_refs(data: &Value) -> Vec<ArtistRef> {
    let mut out: Vec<ArtistRef> = ptr(data, "/artists/items")
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|a| {
                    let name = ptr(a, "/profile/name").as_str().filter(|s| !s.trim().is_empty())?;
                    let id = a["uri"].as_str().and_then(|u| u.strip_prefix("spotify:artist:")).map(|s| format!("{PREFIX}{s}"));
                    Some(ArtistRef { name: name.to_string(), id })
                })
                .collect()
        })
        .unwrap_or_default();
    if out.is_empty() {
        if let Some(name) = ptr(data, "/firstArtist/items/0/profile/name").as_str().filter(|s| !s.trim().is_empty()) {
            let id = ptr(data, "/firstArtist/items/0/uri")
                .as_str()
                .and_then(|u| u.strip_prefix("spotify:artist:"))
                .map(|s| format!("{PREFIX}{s}"));
            out.push(ArtistRef { name: name.to_string(), id });
        }
    }
    out
}

fn is_long_form_uri(uri: &str) -> bool {
    uri.starts_with("spotify:show:") || uri.starts_with("spotify:episode:") || uri.starts_with("spotify:audiobook:") || uri.starts_with("spotify:chapter:")
}

fn item_from_card(data: &Value, uri: &str) -> Option<MusicItem> {
    if is_long_form_uri(uri) {
        return None;
    }
    let id = uri.rsplit(':').next().unwrap_or(uri);
    let title = data["name"]
        .as_str()
        .or_else(|| ptr(data, "/profile/name").as_str())
        .or_else(|| data["displayName"].as_str())?
        .trim();
    if title.is_empty() {
        return None;
    }
    let thumbnail = best_image(data);
    if uri.starts_with("spotify:playlist:") {
        let owner = ptr(data, "/ownerV2/data/name").as_str().or_else(|| data["description"].as_str()).unwrap_or("");
        Some(MusicItem {
            kind: ItemKind::SpotifyPlaylist,
            id: id.to_string(),
            title: title.to_string(),
            subtitle: if owner.is_empty() { "Playlist".into() } else { format!("Playlist • {owner}") },
            artists: Vec::new(),
            album: None,
            thumbnail,
            wide: false,
            duration_sec: None,
            explicit: false,
        })
    } else if uri.starts_with("spotify:album:") {
        let artists = artist_refs(data);
        let subtitle = if artists.is_empty() { "Album".into() } else { format!("Album • {}", model::join_artists(&artists)) };
        Some(MusicItem {
            kind: ItemKind::Album,
            id: format!("{PREFIX}{id}"),
            title: title.to_string(),
            subtitle,
            artists,
            album: None,
            thumbnail,
            wide: false,
            duration_sec: None,
            explicit: false,
        })
    } else if uri.starts_with("spotify:artist:") {
        Some(MusicItem {
            kind: ItemKind::Artist,
            id: format!("{PREFIX}{id}"),
            title: title.to_string(),
            subtitle: "Artist".into(),
            artists: Vec::new(),
            album: None,
            thumbnail,
            wide: false,
            duration_sec: None,
            explicit: false,
        })
    } else if uri.starts_with("spotify:track:") {
        let artists = artist_refs(data);
        let album = ptr(data, "/albumOfTrack/name").as_str().map(|name| {
            let alb_id = ptr(data, "/albumOfTrack/uri").as_str().and_then(|u| u.strip_prefix("spotify:album:")).map(|s| format!("{PREFIX}{s}"));
            AlbumRef { name: name.to_string(), id: alb_id }
        });
        let ms = ptr(data, "/trackDuration/totalMilliseconds").as_u64().or_else(|| ptr(data, "/duration/totalMilliseconds").as_u64());
        let explicit = ptr(data, "/contentRating/label").as_str() == Some("EXPLICIT");
        let subtitle = model::join_artists(&artists);
        Some(MusicItem {
            kind: ItemKind::Song,
            id: format!("{PREFIX}{id}"),
            title: title.to_string(),
            subtitle,
            artists,
            album,
            thumbnail,
            wide: false,
            duration_sec: ms.map(|m| (m / 1000) as u32),
            explicit,
        })
    } else {
        None
    }
}

/// Parses Spotify's `home` GraphQL answer into Anora's [`HomePage`].
pub fn parse_home(root: &Value) -> HomePage {
    let home = ptr(root, "/data/home");
    let greeting = ptr(home, "/greeting/transformedLabel")
        .as_str()
        .or_else(|| ptr(home, "/greeting/text").as_str())
        .unwrap_or("Spotify")
        .trim();
    let sections = ptr(home, "/sectionContainer/sections/items").as_array().cloned().unwrap_or_default();
    let mut shelves = Vec::new();
    for section in sections {
        let data = &section["data"];
        let title = ptr(data, "/title/transformedLabel")
            .as_str()
            .or_else(|| ptr(data, "/title/text").as_str())
            .unwrap_or("")
            .trim();
        let strapline = ptr(data, "/subtitle/transformedLabel")
            .as_str()
            .or_else(|| ptr(data, "/subtitle/text").as_str())
            .filter(|s| !s.trim().is_empty())
            .map(String::from);
        let items: Vec<MusicItem> = ptr(&section, "/sectionItems/items")
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let content = &entry["content"];
                let card = &content["data"];
                let uri = card["uri"].as_str().or_else(|| content["uri"].as_str()).or_else(|| entry["uri"].as_str())?;
                item_from_card(card, uri)
            })
            .collect();
        if items.is_empty() {
            continue;
        }
        let all_artists = items.iter().all(|i| i.kind == ItemKind::Artist);
        let all_songs = items.iter().all(|i| i.kind == ItemKind::Song);
        let layout = if all_songs {
            ShelfLayout::Tracks
        } else if all_artists {
            ShelfLayout::Circle
        } else {
            ShelfLayout::Square
        };
        let shelf_title = if title.is_empty() {
            if shelves.is_empty() { greeting.to_string() } else { "Quick picks".into() }
        } else {
            title.to_string()
        };
        shelves.push(Shelf { title: shelf_title, strapline, layout, items, see_all: None });
    }
    HomePage { shelves }
}

/// Fetches Spotify's personalized home feed via the web player's `home` query.
pub fn home(query: &dyn Fn(&str, Value) -> Result<Value>) -> Result<HomePage> {
    let vars = json!({
        "timeZone": "UTC",
        "sp_t": "",
        "facet": "",
        "sectionItemsLimit": 10,
        "homeEndUserIntegration": "INTEGRATION_WEB_PLAYER",
        "includeEpisodeContentRatingsV2": false,
        "includeHomeChapterVideoCards": false,
    });
    let root = query("home", vars)?;
    Ok(parse_home(&root))
}

fn search_entries(section: &Value, key: &str) -> Vec<Value> {
    let sec = &section[key];
    let mut out = sec["items"].as_array().cloned().unwrap_or_default();
    if let Some(v2) = sec["itemsV2"].as_array() {
        out.extend(v2.iter().cloned());
    }
    out
}

fn unwrap_search_entity(entry: &Value) -> Option<(&Value, &str)> {
    let item = entry.get("item").unwrap_or(entry);
    let data = item.get("data").filter(|v| v.is_object()).unwrap_or(item);
    let uri = data["uri"].as_str().or_else(|| item["uri"].as_str()).or_else(|| entry["uri"].as_str())?;
    Some((data, uri))
}

/// Parses a `searchV2` section (from either per-tab search ops or `searchDesktop`).
pub fn parse_search_section(section: &Value, out: &mut SearchResults, filter: Option<SearchFilter>) {
    let want_songs = matches!(filter, None | Some(SearchFilter::Songs));
    let want_albums = matches!(filter, None | Some(SearchFilter::Albums));
    let want_artists = matches!(filter, None | Some(SearchFilter::Artists));
    let want_playlists = matches!(filter, None | Some(SearchFilter::CommunityPlaylists | SearchFilter::FeaturedPlaylists));

    let top_raw = search_entries(section, "topResultsV2");
    let push_matching = |entry: &Value, dest: &mut Vec<MusicItem>, kind: ItemKind| {
        if let Some((data, uri)) = unwrap_search_entity(entry) {
            if let Some(item) = item_from_card(data, uri) {
                if item.kind == kind && !dest.iter().any(|x| x.id == item.id) {
                    dest.push(item);
                }
            }
        }
    };

    if want_songs {
        for e in search_entries(section, "tracksV2").iter().chain(top_raw.iter()) {
            push_matching(e, &mut out.songs, ItemKind::Song);
        }
    }
    if want_albums {
        for e in search_entries(section, "albumsV2").iter().chain(top_raw.iter()) {
            push_matching(e, &mut out.albums, ItemKind::Album);
        }
    }
    if want_artists {
        for e in search_entries(section, "artists").iter().chain(top_raw.iter()) {
            push_matching(e, &mut out.artists, ItemKind::Artist);
        }
    }
    if want_playlists {
        for e in search_entries(section, "playlists").iter().chain(top_raw.iter()) {
            push_matching(e, &mut out.playlists, ItemKind::SpotifyPlaylist);
        }
    }
    if out.top.is_empty() && filter.is_none() {
        for e in &top_raw {
            if let Some((data, uri)) = unwrap_search_entity(e) {
                if let Some(item) = item_from_card(data, uri) {
                    if !out.top.iter().any(|x| x.id == item.id && x.kind == item.kind) {
                        out.top.push(item);
                    }
                }
            }
        }
    }
}

/// Searches Spotify's catalogue through the web player's GraphQL operations.
/// Tracks keep `spotify:<id>` IDs and are matched to YouTube Music when played.
pub fn search(query: &dyn Fn(&str, Value) -> Result<Value>, term: &str, filter: Option<SearchFilter>) -> Result<SearchResults> {
    let mut results = SearchResults::default();
    if term.trim().is_empty() {
        return Ok(results);
    }
    let ops: &[&str] = match filter {
        Some(SearchFilter::Songs) => &["searchTracks"],
        Some(SearchFilter::Albums) => &["searchAlbums"],
        Some(SearchFilter::Artists) => &["searchArtists"],
        Some(SearchFilter::CommunityPlaylists | SearchFilter::FeaturedPlaylists) => &["searchPlaylists"],
        Some(SearchFilter::Videos) => return Ok(results),
        None => &["searchTracks", "searchAlbums", "searchArtists", "searchPlaylists"],
    };
    let limit = if filter.is_none() { 10 } else { 25 };
    let vars = json!({
        "searchTerm": term,
        "offset": 0,
        "limit": limit,
        "numberOfTopResults": 5,
        "includeAudiobooks": false,
        "includeAuthors": false,
        "includePreReleases": false,
        "includeAlbumPreReleases": false,
        "includeEpisodeContentRatingsV2": false,
    });

    let mut answered = false;
    let mut last_err = None;
    for op in ops {
        match query(op, vars.clone()) {
            Ok(root) => {
                let section = root.pointer("/data/searchV2").or_else(|| root.get("data")).unwrap_or(&root);
                parse_search_section(section, &mut results, filter);
                answered = true;
            }
            Err(e) => last_err = Some(e),
        }
    }

    if !answered || results.is_empty() {
        let fallback_vars = json!({
            "searchTerm": term,
            "term": term,
            "offset": 0,
            "limit": limit,
            "numberOfTopResults": 5,
            "includeAudiobooks": false,
            "includeArtistHasConcertsField": false,
            "includePreReleases": false,
            "includeAlbumPreReleases": false,
            "includeAuthors": false,
            "includeEpisodeContentRatingsV2": false,
        });
        match query("searchDesktop", fallback_vars) {
            Ok(root) => {
                let section = root.pointer("/data/searchV2").or_else(|| root.get("data")).unwrap_or(&root);
                parse_search_section(section, &mut results, filter);
                answered = true;
            }
            Err(e) => last_err = Some(e),
        }
    }

    if !answered {
        if let Some(e) = last_err {
            return Err(e);
        }
    }
    Ok(results)
}

/// Fetches a Spotify album page via `getAlbum` (`id` may include [`PREFIX`]).
pub fn album(query: &dyn Fn(&str, Value) -> Result<Value>, id: &str) -> Result<AlbumPage> {
    let bare = id.strip_prefix(PREFIX).unwrap_or(id);
    let root = query(
        "getAlbum",
        json!({ "uri": format!("spotify:album:{bare}"), "locale": "", "offset": 0, "limit": 200 }),
    )?;
    let alb = ptr(&root, "/data/albumUnion");
    if !alb.is_object() {
        anyhow::bail!("Spotify album response was empty");
    }
    let title = alb["name"].as_str().unwrap_or("Album").to_string();
    let artists = artist_refs(alb);
    let thumbnail = best_image(alb);
    let year = ptr(alb, "/date/isoString").as_str().and_then(|s| s.get(..4)).map(String::from);
    let tracks: Vec<Track> = ptr(alb, "/tracksV2/items")
        .as_array()
        .or_else(|| ptr(alb, "/tracks/items").as_array())
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(idx, e)| {
            let t = e.get("track").unwrap_or(e);
            let uri = t["uri"].as_str()?;
            let mut st = web_track(t, Some(uri))?;
            if st.artists.is_empty() && !artists.is_empty() {
                st.artists = artists.iter().map(|a| a.name.clone()).collect();
            }
            if st.album.is_none() {
                st.album = Some(title.clone());
            }
            if st.image.is_none() {
                st.image = thumbnail.clone();
            }
            let mut tr = st.as_pending_track();
            tr.unavailable = None;
            tr.index = Some((idx + 1) as u32);
            Some(tr)
        })
        .collect();
    let subtitle = model::join_artists(&artists);
    let meta = match year {
        Some(y) => format!("{y} • {} songs", tracks.len()),
        None => format!("{} songs", tracks.len()),
    };
    Ok(AlbumPage {
        id: format!("{PREFIX}{bare}"),
        header: HeaderInfo {
            title,
            subtitle,
            meta,
            description: None,
            thumbnail,
            artists,
            explicit: false,
            library: None,
        },
        tracks,
        playlist_id: None,
        more: Vec::new(),
    })
}

/// Fetches a Spotify artist page via `queryArtistOverview` (`id` may include [`PREFIX`]).
pub fn artist(query: &dyn Fn(&str, Value) -> Result<Value>, id: &str) -> Result<ArtistPage> {
    let bare = id.strip_prefix(PREFIX).unwrap_or(id);
    let root = query(
        "queryArtistOverview",
        json!({ "uri": format!("spotify:artist:{bare}"), "locale": "", "includePrerelease": false }),
    )?;
    let a = ptr(&root, "/data/artistUnion");
    if !a.is_object() {
        anyhow::bail!("Spotify artist response was empty");
    }
    let name = ptr(a, "/profile/name").as_str().unwrap_or("Artist").to_string();
    let description = ptr(a, "/profile/biography/text").as_str().filter(|s| !s.trim().is_empty()).map(String::from);
    let hero_image = largest(ptr(a, "/visuals/headerImage/sources")).or_else(|| best_image(a));
    let audience = ptr(a, "/stats/monthlyListeners").as_u64().map(|n| format!("{n} monthly listeners"));
    let top_songs: Vec<Track> = ptr(a, "/discography/topTracks/items")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let t = e.get("track").unwrap_or(e);
            let uri = t["uri"].as_str()?;
            let mut st = web_track(t, Some(uri))?;
            if st.artists.is_empty() {
                st.artists = vec![name.clone()];
            }
            let mut tr = st.as_pending_track();
            tr.unavailable = None;
            Some(tr)
        })
        .collect();

    let mut shelves = Vec::new();
    for (label, path) in [("Albums", "/discography/albums/items"), ("Singles & EPs", "/discography/singles/items")] {
        let items: Vec<MusicItem> = ptr(a, path)
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let rel = ptr(e, "/releases/items/0");
                let uri = rel["uri"].as_str()?;
                item_from_card(rel, uri)
            })
            .collect();
        if !items.is_empty() {
            shelves.push(Shelf { title: label.into(), strapline: None, layout: ShelfLayout::Square, items, see_all: None });
        }
    }

    Ok(ArtistPage {
        id: format!("{PREFIX}{bare}"),
        name,
        description,
        hero_image,
        audience,
        top_songs,
        top_songs_see_all: None,
        shelves,
    })
}

/// A Spotify row's YouTube Music counterpart: the same song by the same
/// artist, never a cover or a namesake. The Songs search for "title artist"
/// is tried first, then one that adds every artist and the album; a song
/// whose artists share none with the Spotify row's is never taken, so a row
/// with no true match stays "Not on YouTube Music" rather than playing a
/// cover. A song nobody released there may still be up as a plain video.
pub fn match_on_youtube(yt: &YouTube, t: &SpotifyTrack) -> Result<Option<Track>> {
    let target = Candidate {
        title: t.title.clone(),
        artist: t.artists.join(", "),
        album: t.album.clone(),
        duration_sec: Some(t.duration_sec).filter(|d| *d > 0),
        explicit: Some(t.explicit),
    };
    let first_artist = t.artists.first().map(String::as_str).unwrap_or("");
    let mut queries = vec![format!("{} {}", t.title, first_artist)];
    let wider = format!("{} {} {}", t.title, t.artists.join(" "), t.album.as_deref().unwrap_or(""));
    if wider.trim() != queries[0].trim() {
        queries.push(wider);
    }
    // Last, the bare title ("Starboy", not "Starboy (feat. Daft Punk)") with
    // the main artist: YouTube Music's search does best with few words.
    let bare = matcher::parse_title(&t.title, first_artist).core;
    let plain = format!("{bare} {first_artist}");
    if !bare.is_empty() && queries.iter().all(|q| q.trim().to_lowercase() != plain.trim()) {
        queries.push(plain);
    }
    let mut last_err = None;
    let mut answered = false;
    for query in queries {
        // YouTube sometimes answers a burst of searches with no songs at all;
        // that's not "not on YouTube Music", so it's asked once more.
        let mut results = None;
        for attempt in 0..2 {
            match yt.search(query.trim(), Some(SearchFilter::Songs)) {
                Ok(r) if !r.songs.is_empty() => {
                    results = Some(r);
                    break;
                }
                Ok(_) => {}
                Err(e) => last_err = Some(e),
            }
            if attempt == 0 {
                std::thread::sleep(std::time::Duration::from_millis(700));
            }
        }
        let Some(results) = results else { continue };
        answered = true;
        let candidates: Vec<Candidate> = results
            .songs
            .iter()
            .map(|s| Candidate {
                title: s.title.clone(),
                artist: model::join_artists(&s.artists),
                album: s.album.as_ref().map(|a| a.name.clone()),
                duration_sec: s.duration_sec,
                explicit: Some(s.explicit),
            })
            .collect();
        // The artist must agree, unless the album and length do: "Vintage" on
        // Spotify is "Винтаж" on YouTube Music.
        let same_release = |c: &Candidate| {
            matches!((&target.album, &c.album), (Some(a), Some(b)) if matcher::normalize(a) == matcher::normalize(b))
                && matches!((target.duration_sec, c.duration_sec), (Some(a), Some(b)) if a.abs_diff(b) <= 3)
        };
        let pick = matcher::ranked(&candidates, &target)
            .into_iter()
            .map(|(i, _)| i)
            .find(|&i| target.artist.trim().is_empty() || matcher::shares_artist(&target.artist, &candidates[i].artist) || same_release(&candidates[i]));
        if let Some(i) = pick {
            return Ok(results.songs[i].as_track());
        }
    }
    // Only searches that returned songs, none of them this one, make a miss.
    match (answered, last_err) {
        (true, _) => {
            let named = format!("{first_artist} {}", t.title);
            let mut found = uploads_of(&yt.search(&named, Some(SearchFilter::Videos))?.videos, &target).next().and_then(MusicItem::as_track);
            if found.is_none() {
                found = uploads_of(&yt.youtube_search(&named)?, &target).next().and_then(MusicItem::as_track);
            }
            Ok(found.map(|found| Track {
                video_id: found.video_id,
                unavailable: None,
                video: found.video,
                thumbnail: t.image.clone().or(found.thumbnail),
                ..t.as_pending_track()
            }))
        }
        (false, Some(e)) => Err(e),
        (false, None) => anyhow::bail!("YouTube Music returned no songs for this search"),
    }
}

/// `track`'s other copies on YouTube, for when it doesn't play: the same song
/// again, then videos of it. Labels block songs in countries where the
/// artist's own video of them still plays.
pub fn other_uploads(yt: &YouTube, track: &Track) -> Vec<Track> {
    let t = SpotifyTrack::from_track(track);
    let target = Candidate { title: t.title.clone(), artist: t.artists.join(", "), album: None, duration_sec: track.duration_sec, explicit: None };
    let named = format!("{} {}", t.artists.first().map(String::as_str).unwrap_or(""), t.title);
    let search = |filter| yt.search(&named, Some(filter)).unwrap_or_default();
    let (songs, videos) = (search(SearchFilter::Songs).songs, search(SearchFilter::Videos).videos);
    uploads_of(&songs, &target)
        .chain(uploads_of(&videos, &target))
        .filter_map(MusicItem::as_track)
        .filter(|found| found.video_id != track.video_id)
        .map(|found| Track { video_id: found.video_id, video: found.video, unavailable: None, ..track.clone() })
        .collect()
}

/// The videos that are `target` as someone uploaded it: named after the
/// artist and the song ("Artist - Title (Lyrics)"), or by the artist, and just
/// as long, which leaves out the slowed and sped up ones.
fn uploads_of<'a>(videos: &'a [MusicItem], target: &Candidate) -> impl Iterator<Item = &'a MusicItem> {
    let main = matcher::artist_names(&target.artist).into_iter().next();
    videos.iter().filter(move |v| {
        let Some(main) = &main else { return false };
        let title = matcher::normalize(&v.title);
        let named = [" - ", " – ", " — ", ": "]
            .iter()
            .filter_map(|dash| title.split_once(dash))
            .find(|(by, _)| matcher::shares_artist(main, by))
            .map(|(_, song)| song)
            .or_else(|| title.strip_prefix(main.as_str()).filter(|song| song.starts_with(' ')));
        let video = Candidate {
            artist: if named.is_some() { target.artist.clone() } else { model::join_artists(&v.artists) },
            title: named.unwrap_or(&title).to_string(),
            album: None,
            duration_sec: v.duration_sec,
            explicit: None,
        };
        matcher::shares_artist(&target.artist, &video.artist)
            && matches!((target.duration_sec, v.duration_sec), (Some(a), Some(b)) if a.abs_diff(b) <= 5)
            && matcher::score(&video, target).is_some()
    })
}

#[cfg(test)]
mod web_tests {
    use super::*;

    #[test]
    #[ignore = "live: searches YouTube Music"]
    fn finds_other_uploads_live() {
        // Blocked in about half the world's countries; the artist's videos play everywhere.
        for (id, title, secs, video) in [("CkbR7lAQNj0", "yu broke me down i built myself up", 148, "tIpTB6vdlPg"), ("M3lj188DQcY", "diablo may weep", 155, "x1K2H-mLdgA")] {
            let song = Track { video_id: id.into(), ..SpotifyTrack { id: "x".into(), title: title.into(), artists: vec!["bleood".into()], album: None, duration_sec: secs, explicit: true, image: None }.as_pending_track() };
            let found = other_uploads(&YouTube::new("en", "US"), &song);
            assert_eq!(found[0].video_id, video, "{found:?}");
            assert!(found.iter().all(|t| t.duration_sec == Some(secs)));
        }
    }

    #[test]
    fn takes_only_the_same_song_from_a_video() {
        let target = Candidate { title: "Tell the Reaper I'm Sorry".into(), artist: "Lil Revive".into(), album: Some("Grim Peaks".into()), duration_sec: Some(161), explicit: Some(true) };
        let taken = |title: &str, by: &str, secs: u32| {
            let video = MusicItem {
                kind: model::ItemKind::Video,
                id: String::new(),
                title: title.into(),
                subtitle: String::new(),
                artists: vec![ArtistRef { name: by.into(), id: None }],
                album: None,
                thumbnail: None,
                wide: true,
                duration_sec: Some(secs),
                explicit: false,
            };
            uploads_of(&[video], &target).next().is_some()
        };
        assert!(taken("Lil Revive - Tell The Reaper I'm Sorry (Lyrics)", "Arcade Motion", 162));
        assert!(taken("Tell The Reaper I'm Sorry", "Lil Revive", 161));
        assert!(!taken("Tell The Reaper I'm Sorry", "Someone Else", 161));
        assert!(!taken("Lil Revive - Tell The Reaper I'm Sorry", "Arcade Motion", 190));
        assert!(!taken("Lil Revive - Tell The Reaper I'm Sorry (Slowed)", "Arcade Motion", 161));
        assert!(taken("Lil Revive & Darko - TELL THE REAPER I'M SORRY Lyrics", "lyrics", 161));
        assert!(taken("Lil Revive   Tell the Reaper I'm Sorry", "Arcade Motion", 161));
        assert!(!taken("Lil Reviver - Tell The Reaper I'm Sorry", "Arcade Motion", 161));
        assert!(!taken("Tell The Reaper I'm Sorry (Lil Revive Cover)", "Someone", 161));
        assert!(!taken("Lil Revive - Grim Peaks", "Arcade Motion", 161));
    }
    use serde_json::json;

    #[test]
    fn reads_a_library_page() {
        let root = json!({"data": {"me": {"libraryV3": {"totalCount": 2, "items": [
            {"item": {"__typename": "PlaylistResponseWrapper", "_uri": "spotify:playlist:abc", "data": {"__typename": "Playlist", "name": "Mix", "ownerV2": {"data": {"name": "me"}}, "images": {"items": [{"sources": [{"url": "s", "width": 60}, {"url": "b", "width": 640}]}]}}}},
            {"item": {"__typename": "FolderResponseWrapper", "_uri": "spotify:folder:x", "data": {"__typename": "Folder", "name": "F"}}}
        ]}}}});
        let (items, total, raw) = parse_playlist_page(&root).unwrap();
        assert_eq!((total, raw), (2, 2));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "abc");
        assert_eq!(items[0].owner, "me");
        assert_eq!(items[0].image.as_deref(), Some("b"));
    }

    #[test]
    fn reads_playlist_and_liked_tracks() {
        let data = json!({"uri": "spotify:track:t1", "name": "Song", "artists": {"items": [{"profile": {"name": "A"}}, {"profile": {"name": "B"}}]},
            "albumOfTrack": {"name": "Alb", "coverArt": {"sources": [{"url": "small", "width": 64}, {"url": "mid", "width": 300}]}},
            "trackDuration": {"totalMilliseconds": 61000}, "contentRating": {"label": "EXPLICIT"}});
        let page = json!({"data": {"playlistV2": {"content": {"totalCount": 1, "items": [{"itemV2": {"data": data.clone()}}]}}}});
        let (tracks, total, _) = parse_track_page(&page).unwrap();
        assert_eq!(total, 1);
        let t = &tracks[0];
        assert_eq!((t.id.as_str(), t.title.as_str(), t.duration_sec, t.explicit), ("t1", "Song", 61, true));
        assert_eq!(t.artists, vec!["A", "B"]);
        assert_eq!(t.image.as_deref(), Some("mid"));
        let liked = json!({"data": {"me": {"library": {"tracks": {"totalCount": 1, "items": [{"track": {"_uri": "spotify:track:t1", "data": data}}]}}}}});
        assert_eq!(parse_liked_page(&liked).unwrap().0.len(), 1);
    }

    #[test]
    fn parses_home_feed_and_skips_shows() {
        let root = json!({
            "data": {
                "home": {
                    "greeting": { "transformedLabel": "Good evening" },
                    "sectionContainer": {
                        "sections": {
                            "items": [
                                {
                                    "data": { "title": { "transformedLabel": "" } },
                                    "sectionItems": {
                                        "items": [
                                            { "content": { "data": {
                                                "uri": "spotify:playlist:mix1",
                                                "name": "Daily Mix 1",
                                                "ownerV2": { "data": { "name": "Spotify" } },
                                                "images": { "items": [{ "sources": [{ "url": "https://img/mix1", "width": 300 }] }] }
                                            }}},
                                            { "content": { "data": {
                                                "uri": "spotify:show:pod1",
                                                "name": "Some Podcast"
                                            }}}
                                        ]
                                    }
                                },
                                {
                                    "data": { "title": { "transformedLabel": "Made For You" } },
                                    "sectionItems": {
                                        "items": [
                                            { "content": { "data": {
                                                "uri": "spotify:album:alb1",
                                                "name": "Blonde",
                                                "artists": { "items": [{ "profile": { "name": "Frank Ocean" }, "uri": "spotify:artist:frank" }] },
                                                "coverArt": { "sources": [{ "url": "https://img/alb1", "width": 640 }] }
                                            }}}
                                        ]
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        });
        let page = parse_home(&root);
        assert_eq!(page.shelves.len(), 2);
        assert_eq!(page.shelves[0].title, "Good evening");
        assert_eq!(page.shelves[0].items.len(), 1);
        assert_eq!(page.shelves[0].items[0].kind, ItemKind::SpotifyPlaylist);
        assert_eq!(page.shelves[0].items[0].id, "mix1");
        assert_eq!(page.shelves[1].title, "Made For You");
        assert_eq!(page.shelves[1].items[0].kind, ItemKind::Album);
        assert_eq!(page.shelves[1].items[0].id, "spotify:alb1");
    }

    #[test]
    fn parses_search_v2_sections() {
        let section = json!({
            "tracksV2": { "items": [{ "item": { "data": {
                "uri": "spotify:track:t42",
                "name": "Nights",
                "artists": { "items": [{ "profile": { "name": "Frank Ocean" } }] },
                "albumOfTrack": { "name": "Blonde", "coverArt": { "sources": [{ "url": "https://img/c", "width": 300 }] } },
                "duration": { "totalMilliseconds": 307000 },
                "contentRating": { "label": "EXPLICIT" }
            }}}]},
            "albumsV2": { "items": [{ "data": {
                "uri": "spotify:album:alb1",
                "name": "Blonde",
                "artists": { "items": [{ "profile": { "name": "Frank Ocean" } }] }
            }}]},
            "artists": { "items": [{ "data": {
                "uri": "spotify:artist:frank",
                "profile": { "name": "Frank Ocean" }
            }}]},
            "playlists": { "items": [{ "data": {
                "uri": "spotify:playlist:pl1",
                "name": "Late Night",
                "ownerV2": { "data": { "name": "Spotify" } }
            }}]}
        });
        let mut results = SearchResults::default();
        parse_search_section(&section, &mut results, None);
        assert_eq!(results.songs.len(), 1);
        assert_eq!(results.songs[0].id, "spotify:t42");
        assert_eq!(results.songs[0].duration_sec, Some(307));
        assert!(results.songs[0].explicit);
        assert_eq!(results.albums.len(), 1);
        assert_eq!(results.albums[0].id, "spotify:alb1");
        assert_eq!(results.artists.len(), 1);
        assert_eq!(results.artists[0].id, "spotify:frank");
        assert_eq!(results.playlists.len(), 1);
        assert_eq!(results.playlists[0].kind, ItemKind::SpotifyPlaylist);
        assert_eq!(results.playlists[0].id, "pl1");
    }
}
