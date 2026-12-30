//! Apple Music's artist header art, as the web's `data/apple/artistArt.ts`
//! and `artistPage.ts` read it: the artist found by exact name through the
//! iTunes search, then the header in the music.apple.com page's hydration
//! JSON (photograph, title logo, Apple's colours). When the page has no
//! header, the catalog record (through Apple's own web-player token) stands in.
//!
//! The motion header is an HLS video; the desktop app shows the still.

use std::sync::Mutex;

use anyhow::Result;
use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;

use crate::http;

/// What Apple Music's artist page shows at the top.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AppleArtistArt {
    pub hero_url: String,
    /// Width over height of the photograph.
    pub hero_aspect: f32,
    /// A transparent PNG; most artists have none.
    pub logo_url: Option<String>,
    pub logo_aspect: f32,
    /// Apple's `bgColor`, 0xRRGGBB: what the page is tinted with (None: the
    /// photograph's own colour).
    pub background: Option<u32>,
    /// Apple's `textColor1`.
    pub accent: u32,
    /// The colour Apple fills the artist's Play button with.
    pub key_color: Option<u32>,
}

/// The desktop app asks for at most this wide (the web asks for 4320; a
/// window never shows that much and the decoded image would take 50 MB).
const HERO_MAX_WIDTH: f64 = 2560.0;
const LOGO_MAX_WIDTH: f64 = 1600.0;
const STOREFRONT: &str = "us";

const EDITORIAL_ARTWORK_KEYS: [&str; 8] =
    ["bannerUber", "storeFlowcase", "artistBanner", "superHeroWide", "centeredFullscreenBackground", "subscriptionHero", "heroPlaceholder", "vip"];

/// Case, accents and punctuation don't make two names different.
pub fn normalized(name: &str) -> String {
    name.to_lowercase().nfd().filter(|c| c.is_alphanumeric()).collect()
}

fn hex(v: Option<&Value>) -> Option<u32> {
    let s = v?.as_str()?;
    (s.len() == 6).then(|| u32::from_str_radix(s, 16).ok()).flatten()
}

fn num(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.0)
}

/// Fills Apple's image URL template (`{w}x{h}{c}.{f}`).
fn fill(template: Option<&Value>, w: f64, h: f64, format: &str) -> Option<String> {
    let url = template?.as_str()?;
    url.contains("{w}").then(|| {
        url.replace("{w}", &(w.round() as i64).to_string())
            .replace("{h}", &(h.round() as i64).to_string())
            .replace("{c}", "bb")
            .replace("{f}", format)
    })
}

/// The first object anywhere with an `artistLogo` key: the artist page's header.
fn find_header(node: &Value) -> Option<&Map<String, Value>> {
    match node {
        Value::Array(items) => items.iter().find_map(find_header),
        Value::Object(o) => {
            if o.contains_key("artistLogo") {
                return Some(o);
            }
            o.values().find_map(find_header)
        }
        _ => None,
    }
}

fn dictionary<'a>(o: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    o.get(key)?.get("dictionary")?.as_object()
}

fn build(hero: &Map<String, Value>, logo: Option<&Map<String, Value>>, key_color: Option<u32>) -> Option<AppleArtistArt> {
    let (hw, hh) = (num(hero.get("width")), num(hero.get("height")));
    if hw <= 0.0 || hh <= 0.0 {
        return None;
    }
    let tw = hw.min(HERO_MAX_WIDTH);
    let hero_url = fill(hero.get("url"), tw, tw * hh / hw, "jpg")?;
    let (lw, lh) = logo.map(|l| (num(l.get("width")), num(l.get("height")))).unwrap_or((0.0, 0.0));
    let logo_url = logo.filter(|_| lw > 0.0 && lh > 0.0).and_then(|l| {
        let tw = lw.min(LOGO_MAX_WIDTH);
        fill(l.get("url"), tw, tw * lh / lw, "png")
    });
    let background = hex(hero.get("bgColor"))?;
    Some(AppleArtistArt {
        hero_url,
        hero_aspect: (hw / hh) as f32,
        logo_aspect: if logo_url.is_some() { (lw / lh) as f32 } else { 1.0 },
        logo_url,
        background: Some(background),
        accent: hex(hero.get("textColor1")).unwrap_or(background),
        key_color,
    })
}

/// The header art in an artist page's hydration JSON.
pub fn parse_artist_page(html: &str) -> Option<AppleArtistArt> {
    let marker = html.find("id=\"serialized-server-data\"")?;
    let start = marker + html[marker..].find('>')? + 1;
    let end = start + html[start..].find("</script>")?;
    let root: Value = serde_json::from_str(&html[start..end]).ok()?;
    let header = find_header(&root)?;
    let logo = dictionary(header, "artistLogo");
    let hero = dictionary(header, "artwork").or_else(|| dictionary(header, "colorBackdropArtwork"))?;
    build(hero, logo, hex(header.get("keyColor")))
}

/// An Apple catalog artist record (`?extend=editorialArtwork`).
pub fn parse_catalog_artist(root: &Value) -> Option<AppleArtistArt> {
    let attributes = root.get("data")?.get(0)?.get("attributes")?.as_object()?;
    let editorial = attributes.get("editorialArtwork").and_then(Value::as_object);
    let hero = editorial
        .and_then(|e| {
            EDITORIAL_ARTWORK_KEYS.iter().find_map(|k| e.get(*k).and_then(Value::as_object).filter(|c| num(c.get("width")) > 0.0 && num(c.get("height")) > 0.0))
        })
        .or_else(|| attributes.get("artwork").and_then(Value::as_object))?;
    build(hero, None, None)
}

/// Apple's web-player token, read from its own script; kept once found.
fn web_token() -> Option<String> {
    static TOKEN: Mutex<Option<String>> = Mutex::new(None);
    if let Some(t) = TOKEN.lock().ok()?.clone() {
        return Some(t);
    }
    let page = http::get_text("https://music.apple.com/us/new", &[]).ok()?;
    let script = regex::Regex::new(r"/assets/index~[^\x22]+\.js").ok()?.find(&page)?.as_str().to_string();
    let source = http::get_text(&format!("https://music.apple.com{script}"), &[]).ok()?;
    let token = regex::Regex::new(r"eyJ[A-Za-z0-9_-]+\.eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+").ok()?.find(&source)?.as_str().to_string();
    *TOKEN.lock().ok()? = Some(token.clone());
    Some(token)
}

fn catalog_art(artist_id: &str) -> Option<AppleArtistArt> {
    let token = web_token()?;
    let url = format!("https://amp-api.music.apple.com/v1/catalog/{STOREFRONT}/artists/{artist_id}?extend=editorialArtwork");
    let auth = format!("Bearer {token}");
    let body = http::get_json(&url, &[("Authorization", &auth), ("Origin", "https://music.apple.com")]).ok()?;
    parse_catalog_artist(&body)
}

/// The square moving cover among an Apple catalogue search's albums. Only the
/// same album by the same artist counts; another edition may look different.
fn moving_cover_of(found: &Value, artist: &str, album: &str) -> Option<String> {
    let (artist, album) = (normalized(artist), normalized(album));
    if artist.is_empty() || album.is_empty() {
        return None;
    }
    found.pointer("/results/albums/data")?.as_array()?.iter().filter_map(|a| a.get("attributes")).find_map(|a| {
        let name = |key: &str| a.get(key).and_then(Value::as_str).map(normalized).unwrap_or_default();
        let videos = a.get("editorialVideo").filter(|_| name("name") == album && name("artistName").contains(&artist))?;
        let video = videos.get("motionDetailSquare").or_else(|| videos.get("motionSquareVideo1x1"))?;
        Some(video.get("video")?.as_str()?.to_string())
    })
}

/// The best H.264 version at most `width` wide in an HLS list of versions.
fn best_version(list: &str, width: u32) -> Option<&str> {
    let lines: Vec<&str> = list.lines().collect();
    let number = |line: &str, key: &str| -> Option<u32> {
        let rest = &line[line.find(key)? + key.len()..];
        rest[..rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())].parse().ok()
    };
    lines
        .windows(2)
        .filter(|w| w[0].starts_with("#EXT-X-STREAM-INF:") && w[0].contains("avc1") && number(w[0], "RESOLUTION=").is_some_and(|n| n <= width))
        .max_by_key(|w| number(w[0], ",BANDWIDTH=").or_else(|| number(w[0], ":BANDWIDTH=")))
        .map(|w| w[1])
}

/// The address of the moving cover Apple Music shows for `album`: one short
/// MP4 without sound, meant to be repeated. Most albums have none.
pub fn moving_cover(artist: &str, album: &str) -> Result<Option<String>> {
    let Some(token) = web_token() else { anyhow::bail!("Apple Music couldn't be reached.") };
    let mut search = url::Url::parse(&format!("https://amp-api.music.apple.com/v1/catalog/{STOREFRONT}/search"))?;
    search.query_pairs_mut().append_pair("term", &format!("{artist} {album}")).append_pair("types", "albums").append_pair("limit", "10").append_pair("extend", "editorialVideo");
    let auth = format!("Bearer {token}");
    let found = http::get_json(search.as_str(), &[("Authorization", &auth), ("Origin", "https://music.apple.com")])?;
    let Some(versions) = moving_cover_of(&found, artist, album) else { return Ok(None) };
    let list = http::get_text(&versions, &[])?;
    let Some(version) = best_version(&list, 800) else { return Ok(None) };
    let version = url::Url::parse(&versions)?.join(version)?;
    // Each version is one file, which its list only cuts into parts.
    let parts = http::get_text(version.as_str(), &[])?;
    let file = parts.lines().find(|l| !l.starts_with('#') && l.ends_with(".mp4"));
    Ok(file.map(|f| version.join(f)).transpose()?.map(Into::into))
}

/// The cover of `album` by `artist` in Apple's catalogue (else the cover of
/// the song `title`), 600 px, for a file whose tags name it. Only a result
/// whose artist and album (or title) agree with the tags counts.
pub fn album_cover(artist: &str, album: Option<&str>, title: &str) -> Result<Option<String>> {
    let artist_key = normalized(artist);
    if artist_key.is_empty() {
        return Ok(None);
    }
    let searches: Vec<(&str, String, &str, &str)> = [
        album.filter(|a| !a.trim().is_empty()).map(|a| ("album", format!("{artist} {a}"), "collectionName", a)),
        Some(("song", format!("{artist} {title}"), "trackName", title)),
    ]
    .into_iter()
    .flatten()
    .collect();
    for (entity, term, field, want) in searches {
        let mut search = url::Url::parse("https://itunes.apple.com/search")?;
        search.query_pairs_mut().append_pair("term", &term).append_pair("entity", entity).append_pair("media", "music").append_pair("limit", "10");
        let found = http::get_json(search.as_str(), &[])?;
        let want = normalized(want);
        let hit = found.get("results").and_then(Value::as_array).and_then(|r| {
            r.iter().find(|r| {
                let artist_ok = r.get("artistName").and_then(Value::as_str).map(normalized).is_some_and(|a| a.contains(&artist_key) || artist_key.contains(&a));
                let name_ok = r.get(field).and_then(Value::as_str).map(normalized).is_some_and(|n| n == want || n.starts_with(&want));
                artist_ok && name_ok
            })
        });
        if let Some(url) = hit.and_then(|h| h.get("artworkUrl100")).and_then(Value::as_str) {
            return Ok(Some(url.replace("100x100bb", "600x600bb")));
        }
    }
    Ok(None)
}

/// Apple's header art for the artist named `name`, or None when Apple has
/// no artist by exactly that name (or nothing to show for them).
pub fn artist_art(name: &str) -> Result<Option<AppleArtistArt>> {
    let key = normalized(name);
    if key.is_empty() {
        return Ok(None);
    }
    let mut search = url::Url::parse("https://itunes.apple.com/search")?;
    search.query_pairs_mut().append_pair("term", name).append_pair("entity", "musicArtist").append_pair("limit", "5");
    let found = http::get_json(search.as_str(), &[])?;
    let hit = found
        .get("results")
        .and_then(Value::as_array)
        .and_then(|r| r.iter().find(|r| r.get("artistName").and_then(Value::as_str).map(normalized).as_deref() == Some(&key)));
    let Some(hit) = hit else { return Ok(None) };
    let id = hit.get("artistId").and_then(Value::as_u64).map(|n| n.to_string());
    let link = hit.get("artistLinkUrl").and_then(Value::as_str).map(|l| l.split('?').next().unwrap_or(l).to_string()).filter(|l| !l.is_empty());
    let Some(page_url) = link.or_else(|| id.as_ref().map(|id| format!("https://music.apple.com/{STOREFRONT}/artist/{id}"))) else {
        return Ok(None);
    };
    let page = http::get_text(&page_url, &[]).ok().and_then(|html| parse_artist_page(&html));
    if page.is_some() {
        return Ok(page);
    }
    Ok(id.and_then(|id| catalog_art(&id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_moving_cover() {
        let album = |name: &str, artist: &str, video: &str| serde_json::json!({ "attributes": { "name": name, "artistName": artist, "editorialVideo": { "motionDetailSquare": { "video": video } } } });
        let found = serde_json::json!({ "results": { "albums": { "data": [
            { "attributes": { "name": "After Hours", "artistName": "The Weeknd" } },
            album("After Hours", "Somebody Else", "a"), album("After Hours (Deluxe)", "The Weeknd", "b"), album("After Hours", "The Weeknd", "c"),
        ] } } });
        assert_eq!(moving_cover_of(&found, "The Weeknd", "After Hours").as_deref(), Some("c"));
        assert_eq!(moving_cover_of(&found, "The Weeknd", "Starboy"), None);
        assert_eq!(moving_cover_of(&found, "", "After Hours"), None);
        let list = "#EXTM3U\n#EXT-X-STREAM-INF:AVERAGE-BANDWIDTH=9,BANDWIDTH=20,CODECS=\"avc1.64\",RESOLUTION=360x360\nsmall\n\
            #EXT-X-STREAM-INF:AVERAGE-BANDWIDTH=1,BANDWIDTH=30,CODECS=\"avc1.64\",RESOLUTION=768x768\nright\n\
            #EXT-X-STREAM-INF:BANDWIDTH=90,CODECS=\"hvc1.2\",RESOLUTION=768x768\nother\n\
            #EXT-X-STREAM-INF:BANDWIDTH=99,CODECS=\"avc1.64\",RESOLUTION=1080x1080\nlarge\n";
        assert_eq!(best_version(list, 800), Some("right"));
    }

    #[test]
    #[ignore = "asks Apple"]
    fn moving_cover_from_apple() {
        assert!(moving_cover("The Weeknd", "After Hours").unwrap().unwrap().ends_with(".mp4"));
        assert_eq!(moving_cover("Playboi Carti", "MUSIC").unwrap(), None);
    }

    #[test]
    fn reads_the_header_from_the_page() {
        let html = r#"<html><script type="application/json" id="serialized-server-data">[{"data":{"sections":[{"items":[{"artistLogo":{"dictionary":{"url":"https://a/{w}x{h}{c}.{f}","width":2000,"height":500}},"artwork":{"dictionary":{"url":"https://h/{w}x{h}{c}.{f}","width":4000,"height":2000,"bgColor":"1a2b3c","textColor1":"ffffff"}},"keyColor":"ff0000"}]}]}}]</script></html>"#;
        let art = parse_artist_page(html).unwrap();
        assert_eq!(art.hero_url, "https://h/2560x1280bb.jpg");
        assert_eq!(art.hero_aspect, 2.0);
        assert_eq!(art.logo_url.as_deref(), Some("https://a/1600x400bb.png"));
        assert_eq!(art.logo_aspect, 4.0);
        assert_eq!(art.background, Some(0x1a2b3c));
        assert_eq!(art.accent, 0xffffff);
        assert_eq!(art.key_color, Some(0xff0000));
    }

    #[test]
    fn a_null_logo_is_no_logo() {
        let html = r#"<script id="serialized-server-data">{"artistLogo":null,"artwork":{"dictionary":{"url":"https://h/{w}x{h}{c}.{f}","width":1000,"height":500,"bgColor":"000000"}}}</script>"#;
        let art = parse_artist_page(html).unwrap();
        assert!(art.logo_url.is_none());
        assert_eq!(art.key_color, None);
    }

    #[test]
    fn names_match_without_case_or_accents() {
        assert_eq!(normalized("Beyoncé"), normalized("BEYONCE"));
        assert_eq!(normalized("AC/DC"), "acdc");
    }
}

/// A title without its bracketed or dashed tail ("Song (Remastered 2009)",
/// "Song - 2009 Remaster" → "Song").
fn plain_title(title: &str) -> &str {
    let cut = [title.find(['(', '[']), title.find(" - ")].into_iter().flatten().filter(|&i| i > 0).min().unwrap_or(title.len());
    title[..cut].trim()
}

fn base_title(title: &str) -> String {
    normalized(plain_title(title))
}

/// Which disc each of an album's songs is on, from Apple Music's copy of the
/// album (YouTube Music lists every disc as one run). `titles` are the album's
/// songs in order; the answer has one disc number per song, or `None` when
/// Apple doesn't have the album, matched too few songs, or it has one disc.
pub fn album_discs(artist: &str, album: &str, titles: &[String]) -> Result<Option<Vec<u32>>> {
    let (artist_key, album_key) = (normalized(artist), base_title(album));
    if titles.is_empty() || album_key.is_empty() {
        return Ok(None);
    }
    // The artist's name as Apple has it may carry or drop "The" ("Smashing Pumpkins").
    let same_artist = |name: &str| {
        let n = normalized(name);
        n == artist_key || n.strip_prefix("the") == Some(artist_key.as_str()) || artist_key.strip_prefix("the") == Some(n.as_str())
    };
    let search = |term: String| -> Result<Value> {
        let mut url = url::Url::parse("https://itunes.apple.com/search")?;
        url.query_pairs_mut().append_pair("term", &term).append_pair("entity", "album").append_pair("limit", "25");
        http::get_json(url.as_str(), &[])
    };
    let mut found = search(format!("{artist} {}", plain_title(album)))?;
    if found["resultCount"].as_u64() == Some(0) {
        found = search(plain_title(album).to_string())?;
    }
    let candidates: Vec<u64> = found["results"]
        .as_array()
        .map(|r| {
            r.iter()
                .filter(|a| a["artistName"].as_str().is_some_and(same_artist))
                .filter(|a| a["collectionName"].as_str().map(base_title).is_some_and(|t| !t.is_empty() && (t == album_key || t.contains(&album_key) || album_key.contains(&t))))
                .filter_map(|a| a["collectionId"].as_u64())
                .take(3)
                .collect()
        })
        .unwrap_or_default();
    for id in candidates {
        let songs = http::get_json(&format!("https://itunes.apple.com/lookup?id={id}&entity=song&limit=200"), &[])?;
        let apple: Vec<(String, u32)> = songs["results"]
            .as_array()
            .map(|r| r.iter().filter(|s| s["wrapperType"] == "track").filter_map(|s| Some((base_title(s["trackName"].as_str()?), s["discNumber"].as_u64()? as u32))).collect())
            .unwrap_or_default();
        if let Some(discs) = discs_by_title(titles, &apple) {
            return Ok(Some(discs));
        }
    }
    Ok(None)
}

/// Gives each title the disc of the same-titled song on Apple's copy (each
/// used once); a song Apple lacks takes the disc of the one before it.
fn discs_by_title(titles: &[String], apple: &[(String, u32)]) -> Option<Vec<u32>> {
    let mut used = vec![false; apple.len()];
    let mut matched = 0;
    let mut last = 1;
    let mut discs = Vec::with_capacity(titles.len());
    for t in titles {
        let key = base_title(t);
        let hit = apple.iter().enumerate().find(|(i, (name, _))| !used[*i] && *name == key);
        if let Some((i, (_, disc))) = hit {
            used[i] = true;
            matched += 1;
            last = *disc;
        }
        discs.push(last);
    }
    let in_order = discs.windows(2).all(|w| w[0] <= w[1]);
    let several = discs.first() != discs.last();
    (matched * 5 >= titles.len() * 4 && in_order && several).then_some(discs)
}

#[cfg(test)]
mod disc_tests {
    use super::discs_by_title;

    #[test]
    fn splits_by_apples_discs() {
        let titles: Vec<String> = ["Back in the U.S.S.R. (Remastered 2009)", "Dear Prudence", "Birthday", "Yer Blues", "Bonus Demo"].map(String::from).to_vec();
        let apple = vec![("backintheussr".into(), 1), ("dearprudence".into(), 1), ("birthday".into(), 2), ("yerblues".into(), 2)];
        assert_eq!(discs_by_title(&titles, &apple), Some(vec![1, 1, 2, 2, 2]));
        // One disc, or too few songs matched: no split.
        assert_eq!(discs_by_title(&titles[..2], &apple), None);
        assert_eq!(discs_by_title(&titles, &[("birthday".into(), 2)]), None);
    }
}
