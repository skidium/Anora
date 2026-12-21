//! An artist's header art from the service the listener picked: Apple Music
//! (photograph, title logo, colours; see `apple`), Spotify (its wide header
//! and colour, through the browser session), Deezer or Yandex Music (the
//! artist's photograph). All give the same `ArtistArt`.

use anyhow::Result;
use serde_json::{Value, json};

pub use crate::apple::AppleArtistArt as ArtistArt;
use crate::apple::normalized;
use crate::http;

fn photo(url: String) -> ArtistArt {
    ArtistArt { hero_url: url, hero_aspect: 1.0, logo_url: None, logo_aspect: 1.0, background: None, accent: 0xffffff, key_color: None }
}

/// Deezer's public search: the photograph (1000 px square) of the artist of exactly that name.
pub fn deezer(name: &str) -> Result<Option<ArtistArt>> {
    let key = normalized(name);
    let mut url = url::Url::parse("https://api.deezer.com/search/artist")?;
    url.query_pairs_mut().append_pair("q", name).append_pair("limit", "10");
    let found = http::get_json(url.as_str(), &[])?;
    Ok(pick_deezer(&found, &key))
}

fn pick_deezer(found: &Value, key: &str) -> Option<ArtistArt> {
    let hit = found["data"].as_array()?.iter().find(|a| a["name"].as_str().map(normalized).as_deref() == Some(key))?;
    let url = hit["picture_xl"].as_str().filter(|u| !u.is_empty() && !u.contains("/artist//"))?;
    Some(photo(url.to_string()))
}

/// Yandex Music's public search: the artist's photograph at 1000 px.
pub fn yandex(name: &str) -> Result<Option<ArtistArt>> {
    let key = normalized(name);
    let mut url = url::Url::parse("https://api.music.yandex.net/search")?;
    url.query_pairs_mut().append_pair("text", name).append_pair("type", "artist").append_pair("page", "0");
    let found = http::get_json(url.as_str(), &[])?;
    Ok(pick_yandex(&found, &key))
}

fn pick_yandex(found: &Value, key: &str) -> Option<ArtistArt> {
    let hit = found.pointer("/result/artists/results")?.as_array()?.iter().find(|a| a["name"].as_str().map(normalized).as_deref() == Some(key))?;
    let uri = hit.pointer("/cover/uri").or_else(|| hit.get("ogImage")).and_then(Value::as_str)?;
    Some(photo(format!("https://{}", uri.replace("%%", "1000x1000"))))
}

/// Spotify, through the web player's queries (`gql`, with the listener's
/// browser session): the wide header when the artist has one, else the
/// profile photograph, tinted with Spotify's own colour.
pub fn spotify(name: &str, gql: impl Fn(&str, Value) -> Result<Value>) -> Result<Option<ArtistArt>> {
    let key = normalized(name);
    let found = gql("searchSuggestions", json!({ "query": name, "limit": 10, "numberOfTopResults": 10, "offset": 0, "includeAuthors": false, "includeEpisodeContentRatingsV2": false, "includeAudiobook": false }))?;
    let Some(uri) = spotify_artist_uri(&found, &key) else { return Ok(None) };
    let overview = gql("queryArtistOverview", json!({ "uri": uri, "locale": "", "preReleaseV2": false }))?;
    Ok(spotify_art(&overview["data"]["artistUnion"]))
}

fn spotify_artist_uri(found: &Value, key: &str) -> Option<String> {
    found.pointer("/data/searchV2/topResultsV2/itemsV2")?.as_array()?.iter().find_map(|hit| {
        let data = hit.pointer("/item/data")?;
        let artist = data["__typename"] == "Artist" && data.pointer("/profile/name").and_then(Value::as_str).map(normalized).as_deref() == Some(key);
        artist.then(|| data["uri"].as_str().map(String::from)).flatten()
    })
}

fn spotify_art(a: &Value) -> Option<ArtistArt> {
    let rgb = |c: &Value| Some(((c["red"].as_u64()? as u32) << 16) | ((c["green"].as_u64()? as u32) << 8) | c["blue"].as_u64()? as u32);
    // The widest header source no larger than the desktop needs.
    let header = a.pointer("/headerImage/data/sources").and_then(Value::as_array).and_then(|s| {
        s.iter()
            .filter_map(|x| Some((x["url"].as_str()?, x["maxWidth"].as_f64()?, x["maxHeight"].as_f64()?)))
            .filter(|(_, w, h)| *w > 0.0 && *h > 0.0 && *w <= 2560.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    });
    let background = a
        .pointer("/visualIdentity/wideFullBleedImage/extractedColorSet/highContrast/backgroundBase")
        .and_then(rgb)
        .or_else(|| a.pointer("/visuals/avatarImage/extractedColors/colorRaw/hex").and_then(Value::as_str).and_then(|h| u32::from_str_radix(h.trim_start_matches('#'), 16).ok()));
    let mut art = match header {
        Some((url, w, h)) => ArtistArt { hero_aspect: (w / h) as f32, ..photo(url.to_string()) },
        None => {
            let avatar = a.pointer("/visuals/avatarImage/sources")?.as_array()?.iter().max_by_key(|x| x["width"].as_u64().unwrap_or(0))?;
            photo(avatar["url"].as_str()?.to_string())
        }
    };
    art.background = background;
    Some(art)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_artist_of_that_name() {
        let deezer = json!({"data": [{"name": "Travis Scott", "picture_xl": "https://x/t.jpg"}, {"name": "Playboi Carti", "picture_xl": "https://x/p.jpg"}]});
        assert_eq!(pick_deezer(&deezer, &normalized("Playboi Carti")).unwrap().hero_url, "https://x/p.jpg");
        assert!(pick_deezer(&deezer, &normalized("Drake")).is_none());

        let yandex = json!({"result": {"artists": {"results": [{"name": "Playboi Carti", "cover": {"uri": "avatars.yandex.net/get-music-content/1/a/%%"}}]}}});
        assert_eq!(pick_yandex(&yandex, &normalized("playboi carti")).unwrap().hero_url, "https://avatars.yandex.net/get-music-content/1/a/1000x1000");
    }

    #[test]
    fn spotify_prefers_the_wide_header() {
        let search = json!({"data": {"searchV2": {"topResultsV2": {"itemsV2": [
            {"item": {"data": {"__typename": "SearchAutoCompleteEntity", "uri": "spotify:search:x"}}},
            {"item": {"data": {"__typename": "Artist", "profile": {"name": "Travis Scott"}, "uri": "spotify:artist:T"}}}
        ]}}}});
        assert_eq!(spotify_artist_uri(&search, &normalized("Travis Scott")).as_deref(), Some("spotify:artist:T"));
        let a = json!({
            "headerImage": {"data": {"sources": [{"url": "https://h/small", "maxWidth": 1494, "maxHeight": 640}, {"url": "https://h/big", "maxWidth": 1920, "maxHeight": 1080}, {"url": "https://h/huge", "maxWidth": 2660, "maxHeight": 1140}]}},
            "visualIdentity": {"wideFullBleedImage": {"extractedColorSet": {"highContrast": {"backgroundBase": {"red": 137, "green": 57, "blue": 44}}}}},
            "visuals": {"avatarImage": {"sources": [{"url": "https://a/640", "width": 640}]}}
        });
        let art = spotify_art(&a).unwrap();
        assert_eq!(art.hero_url, "https://h/big");
        assert!((art.hero_aspect - 1920.0 / 1080.0).abs() < 1e-3);
        assert_eq!(art.background, Some(0x89392c));
        // No header: the photograph.
        let art = spotify_art(&json!({"visuals": {"avatarImage": {"sources": [{"url": "https://a/640", "width": 640}]}}})).unwrap();
        assert_eq!((art.hero_url.as_str(), art.hero_aspect, art.background), ("https://a/640", 1.0, None));
    }
}
