//! The player: PlayerState ↔ audio::Engine, stream resolution, gapless
//! prefetch, AutoPlay top-ups, the sleep timer, scrobbling, history, lyrics
//! and Discord Rich Presence (web: `player/*.ts`, `useDiscordPresence.ts`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use gpui_kit::*;

use audio::{Event, Media, TrackSpec};
use model::{AlbumRef, StreamStats, Track};
use providers::http::{MAX_TRIES, connection_lost};
use providers::modules::{ModuleEntry, ModuleTrack, Transport};
use providers::navidrome;
use providers::youtube::YouTube;
use state::queue::{QueueEntry, Tier};
use state::scrobble::ScrobbleEvent;
use state::sleep::SleepTick;
use state::{BackPlan, NextPlan, PlayerStatus};
use storage::Database;

use crate::app::{Anora, LyricsState, now_ms};

/// What playing one track needs, worked out off the UI thread.
struct Resolved {
    media: Media,
    loudness_db: Option<f32>,
    duration: Option<f64>,
    stats: StreamStats,
    /// The song played in place of a music video (see `song_for_video`).
    song: Option<Track>,
}

/// An extension song that can play without being downloaded: its extension and its details.
type PluginSource = (Arc<providers::plugins::PluginRuntime>, providers::plugins::PluginTrack);
/// Extension providers that play songs: the last place an age-restricted song is looked for.
type Streamers = Vec<(Arc<providers::plugins::PluginRuntime>, String)>;

fn resolve(yt: &YouTube, db: &Database, modules: &[ModuleEntry], module: Option<(ModuleEntry, ModuleTrack)>, plugin: Option<PluginSource>, streamers: Streamers, track: &Track, local_everywhere: bool, stream_retry: u32) -> Result<Resolved> {
    if let Some(path) = &track.local_path {
        if std::path::Path::new(path).exists() {
            return Ok(local_file(path, track.duration_sec));
        }
        // Moved or renamed since this list was loaded: the rescanned library's copy.
        return match library::LocalIndex::new(db).find_track(track).and_then(|f| f.local_path).filter(|p| std::path::Path::new(p).exists()) {
            Some(p) => Ok(local_file(&p, track.duration_sec)),
            None => bail!("This file isn't there any more. Rescan your folders in Local Files."),
        };
    }
    // "Play my local files everywhere": the user's own file of this song.
    if local_everywhere && module.is_none() {
        if let Some(path) = library::LocalIndex::new(db).find_track(track).and_then(|f| f.local_path) {
            log::info!("{} plays from your file of it", track.video_id);
            return Ok(local_file(&path, track.duration_sec));
        }
    }
    if let Some((entry, mt)) = module {
        return resolve_module(entry, &mt);
    }
    if track.video_id.starts_with(navidrome::PREFIX) {
        let (source, codec) = navidrome::stream(&track.video_id, &storage::cache_dir().join("navidrome"))?;
        let media = match source {
            navidrome::Source::File(path) => Media::File(path),
            navidrome::Source::Url(url) => Media::Http { url, length: None },
        };
        return Ok(Resolved {
            media,
            loudness_db: None,
            duration: track.duration_sec.map(f64::from),
            stats: StreamStats { codec: Some(codec), source: "Navidrome".into(), ..Default::default() },
            song: None,
        });
    }
    resolve_youtube(yt, db, modules, plugin, streamers, track, stream_retry)
}

fn local_file(path: &str, duration_sec: Option<u32>) -> Resolved {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    Resolved {
        media: Media::File(path.into()),
        loudness_db: None,
        duration: duration_sec.map(f64::from),
        stats: StreamStats { codec: Some(ext), source: "Local file".into(), ..Default::default() },
        song: None,
    }
}

fn resolve_module(entry: ModuleEntry, mt: &ModuleTrack) -> Result<Resolved> {
    {
        let m = providers::modules::Module::connect(entry)?;
        let s = m.stream(mt)?;
        if let Some(err) = s.error {
            bail!(err);
        }
        if s.encrypted {
            bail!("This module's stream is encrypted, which Anora can't play");
        }
        let media = match s.transport {
            Transport::File => Media::Http { url: s.url.clone(), length: None },
            Transport::Dash => {
                let mpd = providers::http::get_text(&s.url, &[])?;
                let (urls, durations) = providers::modules::dash_segments(&s.url, &mpd)?;
                Media::Segments { urls, durations }
            }
            Transport::Hls => {
                let (urls, durations) = providers::modules::hls_segments(&s.url)?;
                Media::Segments { urls, durations }
            }
        };
        Ok(Resolved {
            media,
            loudness_db: None,
            duration: mt.duration_sec.map(f64::from),
            stats: StreamStats {
                codec: s.codec.clone(),
                bitrate_kbps: s.kbps,
                sample_rate_hz: s.sample_rate_hz,
                bit_depth: s.bit_depth,
                source: s.provider.clone().unwrap_or_else(|| m.manifest.display_name().to_string()),
                ..Default::default()
            },
            song: None,
        })
    }
}

fn resolve_youtube(yt: &YouTube, db: &Database, modules: &[ModuleEntry], plugin: Option<PluginSource>, streamers: Streamers, track: &Track, stream_retry: u32) -> Result<Resolved> {
    if track.video_id.starts_with("spotify:") {
        let song = library::on_youtube(yt, db, track)?;
        let mut found = resolve_youtube(yt, db, modules, plugin, streamers, &song, stream_retry)?;
        found.song.get_or_insert(song);
        return Ok(found);
    }
    if let Some(path) = db.downloaded_path(&track.video_id) {
        if std::path::Path::new(&path).exists() {
            let ext = std::path::Path::new(&path).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            return Ok(Resolved {
                media: Media::File(path.into()),
                loudness_db: None,
                duration: track.duration_sec.map(f64::from),
                stats: StreamStats { codec: Some(ext), source: "Downloaded".into(), ..Default::default() },
                song: None,
            });
        }
    }
    if providers::http::dev_offline() {
        bail!("no connection (ANORA_DEV_OFFLINE)");
    }
    if let Some((rt, pt)) = plugin {
        return plugin_resolved(&rt, &pt, track.duration_sec);
    }
    let search_yt = if track.video_id.starts_with("plugin:") {
        let q = format!("{} {}", track.title, track.artist_line());
        let res = yt.search(&q, Some(providers::youtube::SearchFilter::Songs))?;
        res.songs
            .into_iter()
            .chain(res.top)
            .find_map(|item| item.as_track())
            .ok_or_else(|| anyhow::anyhow!("Could not find “{}” on YouTube Music", track.title))?
    } else {
        track.clone()
    };
    let resolve_id = |id: &str| {
        if stream_retry == 0 {
            yt.resolve_stream(id)
        } else {
            yt.resolve_stream_fresh(id)
        }
    };
    // Known audio songs (`video == Some(false)`) skip the `/next` round-trip
    // entirely. For unknown/video entries, hit the cache first; on a miss,
    // look up the song version in parallel with resolving the stream.
    let song = if search_yt.video == Some(false) {
        None
    } else if let Some(cached) = cached_song_for_video(db, &search_yt.video_id) {
        cached
    } else {
        std::thread::scope(|scope| {
            // Its answer waits in the stream cache.
            scope.spawn(|| resolve_id(&search_yt.video_id));
            song_for_video(yt, db, &search_yt)
        })
    };
    let refused = |e: &anyhow::Error| e.is::<providers::youtube::player::Unplayable>();
    // A video's song can be blocked in a country where the video itself plays.
    let song = match song {
        Some(s) => match resolve_id(&s.video_id) {
            Err(e) if refused(&e) && resolve_id(&search_yt.video_id).is_ok() => {
                log::info!("{} doesn't play ({e}); keeping its video {}", s.video_id, search_yt.video_id);
                None
            }
            _ => Some(s),
        },
        None => None,
    };
    let playing = song.as_ref().unwrap_or(&search_yt);
    let e = match library::stream(yt, playing, stream_retry > 0 && song.is_none()) {
        Ok((other, s)) => {
            let mut r = youtube_resolved(s, playing);
            r.song = other.or(song);
            return Ok(r);
        }
        Err(e) if refused(&e) => e,
        Err(e) => return Err(e),
    };
    // YouTube has no copy that plays: the user's own file of it does instead.
    let local = library::LocalIndex::new(db);
    if let Some(path) = [playing, track].into_iter().find_map(|t| local.find_track(t)).and_then(|f| f.local_path) {
        log::info!("{} doesn't play ({e}); playing your file of it", playing.video_id);
        let mut r = local_file(&path, playing.duration_sec);
        r.song = song.clone();
        return Ok(r);
    }
    if let Some((entry, mt)) = module_stand_in(modules, playing) {
        let mut r = resolve_module(entry, &mt)?;
        r.song = song;
        return Ok(r);
    }
    if let Some(r) = extension_stand_in(&streamers, playing) {
        return Ok(r);
    }
    let age_gated = e.downcast_ref::<providers::youtube::player::Unplayable>().is_some_and(|u| u.age_gated);
    bail!(
        "{}, and it isn't in your local music{}",
        if age_gated { "This song is age-restricted".to_string() } else { format!("{e}") },
        if modules.is_empty() && streamers.is_empty() { "" } else { " or your modules and extensions" }
    )
}

fn youtube_resolved(s: providers::youtube::player::ResolvedStream, playing: &Track) -> Resolved {
    let duration = s.duration_sec.or(playing.duration_sec.map(f64::from));
    Resolved {
        song: None,
        media: Media::Http { url: s.url.clone(), length: s.content_length },
        loudness_db: s.loudness_db,
        duration,
        stats: StreamStats {
            codec: Some(s.codec.clone()),
            itag: Some(s.itag.to_string()),
            bitrate_kbps: Some(s.bitrate_kbps),
            sample_rate_hz: s.sample_rate_hz,
            bit_depth: None,
            channels: s.channels,
            source: format!("YouTube ({})", s.client),
            loudness_db: s.loudness_db,
        },
    }
}

fn same_song(t: &Track, title: &str, artist: &str, duration_sec: Option<u32>) -> bool {
    use providers::youtube::{fold_title, song_title_key};
    song_title_key(&t.title) == title
        && fold_title(&t.artist_line()).contains(artist)
        && match (t.duration_sec, duration_sec) {
            (Some(a), Some(b)) => a.abs_diff(b) <= 3,
            _ => true,
        }
}


fn plugin_resolved(rt: &providers::plugins::PluginRuntime, pt: &providers::plugins::PluginTrack, duration_sec: Option<u32>) -> Result<Resolved> {
    let media = match rt.stream(&pt.provider_id, pt)? {
        providers::plugins::PluginStream::Url(url) => Media::Http { url, length: None },
        providers::plugins::PluginStream::File(path) => Media::File(path),
    };
    Ok(Resolved {
        media,
        loudness_db: None,
        duration: duration_sec.map(f64::from),
        stats: StreamStats { source: format!("Extension ({})", rt.manifest.name), ..Default::default() },
        song: None,
    })
}

/// The song from an extension that plays songs, for one YouTube won't play:
/// same title, artist and length (within 3 s), from each provider's search.
fn extension_stand_in(streamers: &Streamers, track: &Track) -> Option<Resolved> {
    use providers::youtube::{fold_title, song_title_key};
    let title = song_title_key(&track.title);
    let artist = track.artists.first().map(|a| fold_title(&a.name)).unwrap_or_default();
    let query = format!("{} {}", track.title, track.artist_line());
    for (rt, provider) in streamers {
        let Ok(found) = rt.search(provider, &query, 10) else { continue };
        for pt in found {
            let candidate = Track {
                title: pt.name.clone(),
                artists: vec![model::ArtistRef { name: pt.artists.clone(), id: None }],
                duration_sec: (pt.duration_ms > 0).then(|| (pt.duration_ms / 1000) as u32),
                ..track.clone()
            };
            if !same_song(&candidate, &title, &artist, track.duration_sec) {
                continue;
            }
            match plugin_resolved(rt, &pt, track.duration_sec) {
                Ok(r) => {
                    log::info!("{} doesn't play on YouTube; playing it from extension {}", track.video_id, rt.manifest.id);
                    return Some(r);
                }
                Err(e) => log::info!("extension {} couldn't play {}: {e:#}", rt.manifest.id, pt.id),
            }
        }
    }
    None
}

/// The song from one of the user's modules, for a track YouTube age-gates
/// (it serves those only to its own signed-in web player, with an anti-bot
/// token Anora can't make). Same title, artist and length within 2 s.
fn module_stand_in(modules: &[ModuleEntry], track: &Track) -> Option<(ModuleEntry, ModuleTrack)> {
    let title = providers::youtube::song_title_key(&track.title);
    let artist = track.artists.first().map(|a| providers::youtube::fold_title(&a.name)).unwrap_or_default();
    for entry in modules {
        let Ok(m) = providers::modules::Module::connect(entry.clone()) else { continue };
        let Ok(found) = m.search(&format!("{} {}", track.title, track.artist_line())) else { continue };
        let same = |mt: &ModuleTrack| {
            providers::youtube::song_title_key(&mt.title) == title
                && providers::youtube::fold_title(&mt.artist).contains(&artist)
                && match (mt.duration_sec, track.duration_sec) {
                    (Some(a), Some(b)) => a.abs_diff(b) <= 2,
                    _ => false,
                }
        };
        if let Some(mt) = found.into_iter().find(same) {
            log::info!("{} doesn't play on YouTube; playing it from a module", track.video_id);
            return Some((entry.clone(), mt));
        }
    }
    None
}

/// Cached lookup result for `song_for_video`: `Some(Some(song))` when a
/// video maps to an album song, `Some(None)` when cached as having no swap,
/// and `None` on a cache miss.
fn cached_song_for_video(db: &Database, video_id: &str) -> Option<Option<Track>> {
    let key = format!("song-for-video-v2:{video_id}");
    db.cache_get(&key).and_then(|saved| serde_json::from_str::<Option<Track>>(&saved).ok())
}

/// The song to play for a music video, so lyrics timed to the song line up.
/// Remembered: a video's song for 30 days, "no song" for a day.
fn song_for_video(yt: &YouTube, db: &Database, track: &Track) -> Option<Track> {
    // v2: titles now match without their punctuation, so earlier misses are asked again.
    let key = format!("song-for-video-v2:{}", track.video_id);
    if let Some(cached) = cached_song_for_video(db, &track.video_id) {
        return cached;
    }
    match yt.song_for_video(track) {
        Ok(song) => {
            let ttl = if song.is_some() { 30 * 86_400 } else { 86_400 };
            let _ = db.cache_put(&key, &serde_json::to_string(&song).unwrap_or_default(), ttl);
            if let Some(s) = &song {
                log::info!("music video {} plays as its song {}", track.video_id, s.video_id);
            }
            song
        }
        Err(e) => {
            log::info!("couldn't look for {}'s song: {e:#}", track.video_id);
            None
        }
    }
}

/// The album of a song that came without one. Remembered like `song_for_video`.
fn album_for(yt: &YouTube, db: &Database, track: &Track) -> Option<AlbumRef> {
    let key = format!("album-for:{}", track.video_id);
    if let Some(album) = db.cache_get(&key).and_then(|saved| serde_json::from_str(&saved).ok()) {
        return album;
    }
    match yt.album_for(track) {
        Ok(album) => {
            let ttl = if album.is_some() { 30 * 86_400 } else { 86_400 };
            let _ = db.cache_put(&key, &serde_json::to_string(&album).unwrap_or_default(), ttl);
            album
        }
        Err(e) => {
            log::info!("couldn't look for {}'s album: {e:#}", track.video_id);
            None
        }
    }
}

impl Anora {
    /// Finds the playing song's album when the track came without it.
    pub(crate) fn find_album(&mut self, cx: &mut Context<Self>) {
        self.fetch_moving_cover(self.player.current().map(|e| e.track.clone()), cx);
        let Some(entry) = self.player.current().filter(|e| e.track.album.is_none()).cloned() else { return };
        if let Some(album) = entry.source_album() {
            return self.set_album(&entry, album, cx);
        }
        if entry.track.local_path.is_some() || entry.track.video_id.starts_with(navidrome::PREFIX) {
            return;
        }
        let (yt, db, track) = (self.yt.clone(), self.db.clone(), entry.track.clone());
        self.bg(cx, move || album_for(&yt, &db, &track), move |this, album, cx| {
            if let Some(album) = album {
                this.set_album(&entry, album, cx);
            }
        });
    }

    fn set_album(&mut self, entry: &QueueEntry, album: AlbumRef, cx: &mut Context<Self>) {
        let same = |e: &&mut QueueEntry| e.entry_id == entry.entry_id && e.track.video_id == entry.track.video_id && e.track.album.is_none();
        let Some(e) = self.player.queue.iter_mut().find(same) else { return };
        e.track.album = Some(album.clone());
        let track = e.track.clone();
        if let Some((_, t)) = self.scrobble_track.as_mut().filter(|(id, _)| *id == entry.entry_id) {
            t.album = Some(album.clone());
        }
        if self.player.current().is_some_and(|e| e.entry_id == entry.entry_id) {
            if let Some(np) = self.player.now_playing.as_mut() {
                np.album = Some(album.name);
            }
            let _ = self.db.replace_last_history(&track.video_id, &track);
            self.presence_sent = None;
            self.fetch_moving_cover(Some(track), cx);
        }
        self.save_session();
        cx.notify();
    }

    /// Puts the song in a music video's place in the queue; if it is playing,
    /// the cover, lyrics, history, scrobble and Discord status follow.
    pub(crate) fn swap_in_song(&mut self, entry_id: &str, song: Track, cx: &mut Context<Self>) {
        let song = self.edited(song);
        let Some(entry) = self.player.queue.iter_mut().find(|e| e.entry_id == entry_id) else { return };
        let video = entry.swap(song.clone());
        if !self.player.current().is_some_and(|e| e.entry_id == entry_id) {
            return;
        }
        let stats = self.player.now_playing.as_ref().and_then(|n| n.stats.clone());
        let mut np = state::NowPlaying::from_track(&song);
        np.stats = stats;
        self.player.now_playing = Some(np);
        if video.video_id.starts_with("spotify:") {
            // Not kept when it started: it was no song that can be played again.
            let _ = self.db.add_history(&song);
            self.pages.retain(|k, _| !k.starts_with("Wrapped"));
        } else {
            let _ = self.db.replace_last_history(&video.video_id, &song);
        }
        if self.scrobble_track.as_ref().is_some_and(|(id, _)| id == entry_id) {
            self.scrobble_track = Some((entry_id.to_string(), song.clone()));
            if self.settings.scrobble.send_now_playing {
                self.send_scrobble(&song, false, cx);
            }
        }
        if self.settings.lyrics.enabled {
            self.fetch_lyrics(&song, cx);
        }
        self.presence_sent = None;
        self.save_session();
        self.find_album(cx);
        cx.notify();
    }

    fn module_for(&self, track: &Track) -> Option<(ModuleEntry, ModuleTrack)> {
        self.module_tracks.get(&track.video_id).cloned()
    }

    /// Starts queue entry `index` (already arranged by PlayerState).
    pub fn begin(&mut self, index: usize, play: bool, cx: &mut Context<Self>) {
        self.player.started(index);
        self.load_current(play, 0.0, cx);
        self.on_track_started(cx);
    }

    /// Resolves the current entry and hands it to the engine.
    pub fn load_current(&mut self, play: bool, start_sec: f64, cx: &mut Context<Self>) {
        let Some(entry) = self.player.current().cloned() else { return };
        self.seek_epoch += 1;
        self.load_seq += 1;
        let seq = self.load_seq;
        self.prepared_next = None;
        self.resolving = None;
        self.stats = None;
        // Until the engine reports this song, it's at its start (see `engine_on_current`).
        self.player.position_sec = start_sec;
        self.position_at = Instant::now();
        self.player.status = PlayerStatus::Loading;
        self.player.error = None;
        // An unavailable song can still be in the user's own files.
        if !entry.track.playable() && !self.settings.library.local_everywhere && entry.track.local_path.is_none() && !entry.track.video_id.starts_with("module:") {
            self.player.status = PlayerStatus::Error;
            self.player.error = Some("This song isn't available".into());
            return;
        }
        // Skipping to the song already loaded behind this one: hand it over as it is.
        if start_sec == 0.0 && self.engine.as_ref().is_some_and(|e| e.promote_queued(&entry.entry_id, play)) {
            log::info!("skipped to the preloaded next song");
            self.player.status = if play { PlayerStatus::Buffering } else { PlayerStatus::Paused };
            self.refresh_stats(cx);
            self.prepare_next(cx);
            cx.notify();
            return;
        }
        let (yt, db, module, modules) = (self.yt.clone(), self.db.clone(), self.module_for(&entry.track), self.modules.clone());
        let plugin = self.plugin_stream_for(&entry.track);
        let streamers = self.plugin_streamers();
        let everywhere = self.settings.library.local_everywhere;
        let stream_retry = self.stream_retry.as_ref().filter(|(id, _)| *id == entry.entry_id).map(|(_, n)| *n).unwrap_or(0);
        let track = entry.track.clone();
        self.resolving = Some(play);
        self.bg(cx, move || resolve(&yt, &db, &modules, module, plugin, streamers, &track, everywhere, stream_retry), move |this, res, cx| {
            if this.load_seq != seq {
                return;
            }
            // Pause may have been pressed while it was being found.
            let play = this.resolving.take().unwrap_or(play);
            match res {
                Ok(mut r) => {
                    if let Some(song) = r.song.take() {
                        this.swap_in_song(&entry.entry_id, song, cx);
                    }
                    this.stats = Some(r.stats.clone());
                    if let Some(np) = this.player.now_playing.as_mut() {
                        np.stats = Some(r.stats);
                        if let Some(d) = r.duration {
                            np.duration_sec = d;
                        }
                    }
                    match &this.engine {
                        Some(engine) => engine.load(
                            TrackSpec { key: entry.entry_id.clone(), media: r.media, start_sec, loudness_db: r.loudness_db, duration_hint: r.duration },
                            play,
                        ),
                        None => {
                            this.player.status = PlayerStatus::Error;
                            this.player.error = Some(format!("No audio output: {}", this.engine_error.clone().unwrap_or_default()));
                            return;
                        }
                    }
                    this.player.status = if play { PlayerStatus::Buffering } else { PlayerStatus::Paused };
                }
                Err(e) => this.on_unplayable(format!("{e:#}"), play, cx),
            }
        });
    }

    fn on_unplayable(&mut self, message: String, play: bool, cx: &mut Context<Self>) {
        // YouTube refusing a stream is about this session's visitor id,
        // not the song (or a new network's address): retry with a fresh one.
        if message.contains("status 403") || message.contains("status 401") {
            if let Some(entry) = self.player.current().cloned() {
                let attempts = self.stream_retry.as_ref().filter(|(id, _)| *id == entry.entry_id).map(|(_, n)| *n).unwrap_or(0);
                if attempts < MAX_TRIES {
                    let next = attempts + 1;
                    log::warn!("stream refused while playing; retry {next}/{MAX_TRIES} for {} with a new visitor id", entry.track.video_id);
                    self.stream_retry = Some((entry.entry_id, next));
                    self.yt.invalidate_stream(&entry.track.video_id);
                    self.yt.renew_player_visitor();
                    let at = self.player.position_sec;
                    self.load_current(play, at, cx);
                    return;
                }
            }
        }
        // The song before may still be sounding if this one was skipped to.
        if let Some(engine) = &self.engine {
            engine.stop();
        }
        // Not why yet: a phone would show it for every song that is skipped.
        self.player.status = PlayerStatus::Error;
        if self.player.current().is_some_and(|e| e.track.local_path.is_some()) {
            return self.give_up(message, play, cx);
        }
        // With no connection every song after this one would fail as well: wait for it.
        let seq = self.load_seq;
        let at = self.player.position_sec;
        self.bg(cx, providers::http::online, move |this, online, cx| {
            if this.load_seq != seq {
                return;
            }
            if online {
                if !(connection_lost(&message) && this.reconnect(play, at, cx)) {
                    this.give_up(message, play, cx);
                }
            } else {
                this.wait_for_connection(play, cx);
            }
        });
    }

    /// The connection changed under the song (another network, a VPN switched):
    /// finds it again and goes on from `at`. False after `MAX_TRIES` in a row.
    fn reconnect(&mut self, play: bool, at: f64, cx: &mut Context<Self>) -> bool {
        let Some(entry) = self.player.current().cloned() else { return false };
        let tries = self.stream_retry.as_ref().filter(|(id, _)| *id == entry.entry_id).map_or(0, |(_, n)| *n);
        if tries >= MAX_TRIES {
            return false;
        }
        log::info!("the connection dropped at {at:.1} s; trying again ({}/{MAX_TRIES})", tries + 1);
        self.stream_retry = Some((entry.entry_id, tries + 1));
        self.player.status = PlayerStatus::Loading;
        self.player.error = None;
        let seq = self.load_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = this.update(cx, |this, cx| {
                if this.load_seq == seq {
                    // Pause may have been pressed meanwhile.
                    let play = play && this.player.status == PlayerStatus::Loading;
                    this.load_current(play, at, cx);
                }
            });
        })
        .detach();
        cx.notify();
        true
    }

    /// Plays the current song from where it was once the internet is back,
    /// unless something else is played first.
    fn wait_for_connection(&mut self, play: bool, cx: &mut Context<Self>) {
        self.player.error = Some("You're offline. This continues when your connection is back.".into());
        self.toast_error("You're offline. The music continues when your connection is back.");
        let seq = self.load_seq;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let online = cx.background_executor().spawn(async { providers::http::online() }).await;
                let waiting = this.update(cx, |this, cx| {
                    if this.load_seq != seq {
                        return false;
                    }
                    if online {
                        this.retry_failed(cx);
                        this.load_current(play, this.player.position_sec, cx);
                    }
                    !online
                });
                if !waiting.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Asks again for the covers, lyrics and page that didn't load.
    fn retry_failed(&mut self, cx: &mut Context<Self>) {
        self.art.forget_failed();
        providers::lyrics::forget();
        self.lyrics.retain(|_, l| !matches!(l, LyricsState::Ready(None)));
        self.ensure_page(cx);
        cx.notify();
    }

    /// Follows the sound output: moves to the new default device, back to the
    /// chosen one, or off one that was unplugged.
    pub fn watch_output(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let Ok((engine, wanted)) = this.update(cx, |this, _| (this.engine.clone(), this.settings.playback.output_device.clone())) else { break };
                let work = move || {
                    let working = engine.as_ref().and_then(|e| e.working_device());
                    // Listing devices opens every one of them there.
                    if cfg!(target_os = "linux") && wanted.is_some() && working.is_some() {
                        return None;
                    }
                    let target = audio::output_for(wanted.as_deref())?;
                    if working.as_ref() == Some(&target) {
                        return None;
                    }
                    log::info!("sound output: {} -> {target}", working.as_deref().unwrap_or("none"));
                    let engine = match engine {
                        Some(e) => e.set_device(wanted).map(|_| e),
                        None => audio::Engine::new(wanted).map(Arc::new),
                    };
                    engine.inspect_err(|e| log::warn!("sound output: {e:#}")).ok()
                };
                if let Some(engine) = cx.background_executor().spawn(async move { work() }).await {
                    let _ = this.update(cx, |this, cx| {
                        this.engine = Some(engine);
                        this.output_changed(cx);
                    });
                }
            }
        })
        .detach();
    }

    /// The engine has a new output with nothing loaded: carries on from here.
    pub fn output_changed(&mut self, cx: &mut Context<Self>) {
        self.devices = audio::output_devices();
        self.apply_engine_settings();
        self.prepared_next = None;
        if self.resolving.is_none() && matches!(self.player.status, PlayerStatus::Playing | PlayerStatus::Buffering) {
            self.load_current(true, self.player.position_sec, cx);
        }
        cx.notify();
    }

    fn give_up(&mut self, message: String, play: bool, cx: &mut Context<Self>) {
        let title = self.player.current().map(|e| e.track.title.clone()).unwrap_or_default();
        log::warn!("gave up on “{title}”: {message}");
        let why = if connection_lost(&message) { "the connection keeps dropping" } else { message.as_str() };
        self.toast_error(format!("Couldn't play “{title}”: {why}"));
        self.player.error = Some(message.clone());
        self.failures += 1;
        if !play || self.failures >= MAX_TRIES {
            self.failures = 0;
            return;
        }
        // As the web player does: move on rather than stop the queue.
        if let NextPlan::Index(i) = self.player.plan_next(false) {
            if (i as isize) > self.player.index {
                if let Some(i) = self.player.apply_next(&NextPlan::Index(i)) {
                    self.begin(i, true, cx);
                }
            }
        }
    }

    /// Resolves the next entry early and queues it for a gapless/crossfaded handover.
    pub fn prepare_next(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = self.engine.clone() else { return };
        // Preloading off: only near the end (see `tick_inner`).
        if !self.settings.playback.preload_next && !self.near_end() {
            return;
        }
        // What plays when this song ends is queued for a gapless handover;
        // with repeat-one that's this song again, so the song a skip would go
        // to is only loaded on standby (preloading on).
        let following = |plan: NextPlan| match plan {
            NextPlan::Index(i) if (i as isize) == self.player.index + 1 => Some(i),
            _ => None,
        };
        let (i, standby) = match following(self.player.plan_next(true)) {
            Some(i) => (i, false),
            None => match following(self.player.plan_next(false)).filter(|_| self.settings.playback.preload_next) {
                Some(i) => (i, true),
                None => {
                    engine.queue_next(None);
                    engine.standby(None);
                    return;
                }
            },
        };
        let Some(entry) = self.player.queue.get(i).cloned() else { return };
        if self.prepared_next.as_deref() == Some(entry.entry_id.as_str()) {
            return;
        }
        self.prepared_next = Some(entry.entry_id.clone());
        let (yt, db, module, modules) = (self.yt.clone(), self.db.clone(), self.module_for(&entry.track), self.modules.clone());
        let plugin = self.plugin_stream_for(&entry.track);
        let streamers = self.plugin_streamers();
        let everywhere = self.settings.library.local_everywhere;
        let track = entry.track.clone();
        self.bg(cx, move || resolve(&yt, &db, &modules, module, plugin, streamers, &track, everywhere, 0), move |this, res, cx| {
            if this.prepared_next.as_deref() != Some(entry.entry_id.as_str()) {
                return;
            }
            match res {
                Ok(mut r) => {
                    if let Some(song) = r.song.take() {
                        this.swap_in_song(&entry.entry_id, song, cx);
                    }
                    log::info!("next song loaded ahead{}", if standby { " (for a skip)" } else { "" });
                    let spec = TrackSpec {
                        key: entry.entry_id.clone(),
                        media: r.media,
                        start_sec: 0.0,
                        loudness_db: r.loudness_db,
                        duration_hint: r.duration,
                    };
                    if standby {
                        engine.queue_next(None);
                        engine.standby(Some(spec));
                    } else {
                        engine.standby(None);
                        engine.queue_next(Some(spec));
                    }
                }
                Err(e) => {
                    log::info!("next track not prepared: {e:#}");
                    this.prepared_next = None;
                }
            }
        });
    }

    /// Bookkeeping when a track becomes current.
    pub fn on_track_started(&mut self, cx: &mut Context<Self>) {
        // The listener's edit of this song's info, before anything shows or scrobbles it.
        if let Some(edit) = self.player.current().and_then(|e| self.song_edit(&e.track.video_id)) {
            let i = self.player.index as usize;
            let t = edit.apply(&self.player.queue[i].track);
            if let Some(np) = self.player.now_playing.as_mut() {
                let stats = np.stats.take();
                *np = state::NowPlaying::from_track(&t);
                np.stats = stats;
            }
            self.player.queue[i].track = t;
        }
        let Some(entry) = self.player.current().cloned() else { return };
        let track = entry.track;
        self.notify_extensions("track_started", &track);
        if track.local_path.is_some() {
            self.find_local_cover(&track, cx);
        }
        if !track.video_id.starts_with("spotify:") {
            let _ = self.db.add_history(&track);
            self.pages.retain(|k, _| !k.starts_with("Wrapped"));
        }
        if track.video_id.starts_with(navidrome::PREFIX) && !self.private_session {
            let id = track.video_id.clone();
            self.bg(cx, move || navidrome::played(&id), |this, _, _| this.pages.retain(|k, _| !k.starts_with("Navidrome")));
        }
        self.start_scrobble(&entry.entry_id, &track, cx);
        if self.settings.lyrics.enabled {
            self.fetch_lyrics(&track, cx);
        }
        self.presence_sent = None;
        self.save_session();
        self.top_up_autoplay(false, cx);
        self.find_album(cx);
        cx.notify();
    }

    pub fn top_up_autoplay(&mut self, force: bool, cx: &mut Context<Self>) {
        let upcoming = self.player.upcoming().len();
        if !force && upcoming > 2 {
            return;
        }
        let Some(seed) = self.player.autoplay_seed_needed(force) else { return };
        let (yt, db, from) = (self.yt.clone(), self.db.clone(), seed.clone());
        self.bg(cx, move || yt.radio(&library::on_youtube(&yt, &db, &from)?.video_id), move |this, res, cx| {
            if let Ok(list) = res {
                let added = this.player.append_radio(&seed, list, Tier::Autoplay);
                if added > 0 {
                    this.prepare_next(cx);
                    if force && this.player.status == PlayerStatus::Idle {
                        if let NextPlan::Index(i) = this.player.plan_next(false) {
                            this.begin(i, true, cx);
                        }
                    }
                }
            }
        });
    }

    pub fn fetch_lyrics(&mut self, track: &Track, cx: &mut Context<Self>) {
        let key = self.lyrics_key(&track.video_id);
        // Lyrics that weren't found are looked for again: it may have been the connection.
        if matches!(self.lyrics.get(&key), Some(LyricsState::Loading | LyricsState::Ready(Some(_)))) {
            return;
        }
        self.lyrics.insert(key.clone(), LyricsState::Loading);
        let yt = self.yt.clone();
        let sequence = match self.lyric_picked.get(&track.video_id) {
            Some(id) => vec![id.clone()],
            None => self.settings.lyrics.enabled_sources(),
        };
        let states = self.lyric_source_states.clone();
        let video = track.video_id.clone();
        let prefer = self.settings.lyrics.prefer_syllables;
        let extensions = self.plugin_lyrics_sources();
        let q = providers::lyrics::LyricsTrack {
            video_id: track.video_id.clone(),
            title: track.title.clone(),
            artist: track.artist_line(),
            duration_ms: track.duration_sec.unwrap_or(0) as u64 * 1000,
            album: track.album.as_ref().map(|a| a.name.clone()),
            local_path: track.local_path.clone().or_else(|| self.db.downloaded_path(&track.video_id)),
        };
        self.bg(
            cx,
            move || {
                let found = providers::lyrics::lookup(yt, &q, &sequence, prefer, move |source, state| {
                    states.lock().entry(video.clone()).or_default().insert(source.to_string(), state);
                });
                // Extensions' lyrics, when the built-in sources have none.
                Ok(found.or_else(|| {
                    extensions.iter().find_map(|(rt, provider)| {
                        let lrc = rt.lyrics(provider, &q.title, &q.artist, q.album.as_deref(), q.duration_ms).ok().flatten()?;
                        let lines = providers::lyrics::parse_lrc(&lrc);
                        (!lines.is_empty()).then(|| providers::lyrics::LyricsResult {
                            source: format!("plugin:{}:{provider}", rt.manifest.id),
                            label: rt.manifest.name.clone(),
                            lines,
                            word_synced: false,
                            synced: true,
                            credits: Vec::new(),
                        })
                    })
                }))
            },
            move |this, found: anyhow::Result<Option<providers::lyrics::LyricsResult>>, _| {
                if let Ok(Some(r)) = &found {
                    log::info!("lyrics from {} ({})", r.label, if r.word_synced { "word-synced" } else if r.synced { "line-synced" } else { "plain" });
                }
                this.lyrics.insert(key, LyricsState::Ready(found.ok().flatten()));
            },
        );
    }

    // ---- transport -------------------------------------------------------------------

    pub fn is_playing(&self) -> bool {
        matches!(self.player.status, PlayerStatus::Playing | PlayerStatus::Buffering | PlayerStatus::Loading)
    }

    /// Opens and plays audio files passed on the command line (or forwarded
    /// from Explorer / another app to the running window).
    fn open_external_files(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        let covers = storage::covers_dir();
        let mut tracks = Vec::with_capacity(paths.len());
        for path in paths {
            let track = if let Some(scanned) = providers::local::read_file(&path, &covers) {
                library::local_row(scanned).to_track()
            } else {
                let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Unknown").to_string();
                let path_str = path.to_string_lossy().into_owned();
                Track {
                    video_id: format!("local:{path_str}"),
                    title,
                    artists: vec![model::ArtistRef { name: "Unknown Artist".into(), id: None }],
                    album: None,
                    duration_sec: None,
                    explicit: false,
                    thumbnail: None,
                    index: None,
                    plays: None,
                    unavailable: None,
                    local_path: Some(path_str),
                    video: Some(false),
                }
            };
            tracks.push(track);
        }
        if !tracks.is_empty() {
            let title = if tracks.len() == 1 { tracks[0].title.clone() } else { "Opened Files".into() };
            let source = state::queue::QueueSource { title, kind: state::queue::SourceType::Local, id: None };
            self.play_list(&tracks, 0, source, cx);
            cx.notify();
        }
    }

    /// Presses of the media keys and the taskbar buttons, and what those
    /// controls show. Also plays audio files opened from Explorer / other apps.
    fn poll_media_controls(&mut self, cx: &mut Context<Self>) {
        let opened = crate::tray::take_pending_files();
        if !opened.is_empty() {
            self.open_external_files(opened, cx);
        }
        use crate::media_controls::MediaCommand;
        for command in crate::media_controls::take_commands() {
            let playing = self.phone_shown().map_or_else(|| self.is_playing(), |p| p.is_playing());
            match command {
                MediaCommand::PlayPause => self.press_play_pause(cx),
                MediaCommand::Play if !playing => self.press_play_pause(cx),
                MediaCommand::Pause if playing => self.press_play_pause(cx),
                MediaCommand::Next => self.press_next(cx),
                MediaCommand::Previous => self.press_previous(cx),
                MediaCommand::Play | MediaCommand::Pause => {}
                MediaCommand::Seek(to) => self.press_seek(to, cx),
                MediaCommand::PlayItem(id) => {
                    // The phone's own queue isn't shown there.
                    if self.phone_shown().is_none() && let Some(i) = self.player.queue.iter().position(|e| e.entry_id == id) {
                        self.jump_to(i, cx);
                    }
                }
            }
            cx.notify();
        }
        let phone = self.phone_shown().and_then(|p| Some((state::NowPlaying::from_track(p.track.as_ref()?), p.is_playing())));
        let on_phone = phone.is_some();
        let entry = self.player.current().map(|e| e.entry_id.clone());
        let here = self.player.now_playing.clone().filter(|_| entry.is_some()).map(|np| (np, self.is_playing()));
        // Not while the seek line is dragged: `duration` and the engine's
        // position are the song's, `position` the hand's.
        let (position, duration) = self.phone_shown().map_or_else(|| (self.player.position_sec, self.duration()), |p| (p.position(), p.duration()));
        let info = match phone.or(here) {
            Some((np, playing)) => crate::media_controls::MediaInfo {
                id: entry.filter(|_| !on_phone).unwrap_or(np.video_id),
                title: np.title,
                artist: np.artist,
                album: np.album,
                cover: np.artwork_url,
                playing,
                has_track: true,
                duration_sec: duration.round() as u32,
            },
            None => Default::default(),
        };
        #[cfg(target_os = "macos")]
        {
            let speed = if on_phone { 1.0 } else { self.settings.playback.speed as f64 };
            let upcoming = if on_phone { &[] } else { self.player.upcoming() };
            self.media_controls.update_playhead(&info, crate::media_controls::Playhead { position_sec: position, speed }, upcoming);
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = position;
            self.media_controls.update(info);
        }
    }

    pub fn play_pause(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = self.engine.clone() else {
            self.toast_error("No audio output device");
            return;
        };
        // The song is still being found: only whether it starts changes.
        if let Some(play) = self.resolving.as_mut() {
            *play = !*play;
            self.player.status = if *play { PlayerStatus::Loading } else { PlayerStatus::Paused };
            engine.pause();
            cx.notify();
            return;
        }
        match self.player.status {
            PlayerStatus::Playing | PlayerStatus::Buffering | PlayerStatus::Loading => {
                engine.pause();
                self.player.status = PlayerStatus::Paused;
                self.scrobble.pause(now_ms());
                if let Some(e) = self.player.current() {
                    self.notify_extensions("track_paused", &e.track.clone());
                }
            }
            PlayerStatus::Paused if self.snapshot.key.is_some() => {
                engine.play();
                self.player.status = PlayerStatus::Playing;
                self.scrobble.resume(now_ms());
                if let Some(e) = self.player.current() {
                    self.notify_extensions("track_resumed", &e.track.clone());
                }
            }
            PlayerStatus::Paused | PlayerStatus::Idle | PlayerStatus::Error => {
                if self.player.current().is_some() {
                    let at = self.player.position_sec;
                    self.load_current(true, at, cx);
                }
            }
        }
        self.presence_sent = None;
        cx.notify();
    }

    pub fn next(&mut self, cx: &mut Context<Self>) {
        self.pulses.next += 1;
        match self.player.plan_next(false) {
            NextPlan::Index(i) => {
                if let Some(i) = self.player.apply_next(&NextPlan::Index(i)) {
                    self.begin(i, true, cx);
                }
            }
            _ => self.top_up_autoplay(true, cx),
        }
        cx.notify();
    }

    pub fn previous(&mut self, cx: &mut Context<Self>) {
        self.pulses.prev += 1;
        let pos = self.snapshot.position_sec;
        match self.player.plan_back(pos) {
            BackPlan::Restart => self.seek(0.0, cx),
            BackPlan::Index(i) => self.begin(i, true, cx),
        }
        cx.notify();
    }

    pub fn jump_to(&mut self, target: usize, cx: &mut Context<Self>) {
        if let Some(i) = self.player.jump_to(target) {
            self.begin(i, true, cx);
        }
    }

    pub fn seek(&mut self, seconds: f64, cx: &mut Context<Self>) {
        self.seek_epoch += 1;
        // Show the new place at once; the engine's next readings catch up (see `tick`).
        let seconds = seconds.max(0.0);
        self.pending_seek = Some((seconds, Instant::now()));
        self.snapshot.position_sec = seconds;
        self.player.position_sec = seconds;
        self.position_at = Instant::now();
        if let Some(e) = &self.engine {
            if self.snapshot.key.is_some() {
                e.seek(seconds.max(0.0));
            } else {
                self.player.position_sec = seconds;
            }
        }
        self.presence_sent = None;
        cx.notify();
    }

    pub fn toggle_shuffle(&mut self, cx: &mut Context<Self>) {
        self.pulses.shuffle += 1;
        self.player.toggle_shuffle();
        let on = self.player.shuffle;
        self.update_settings(cx, |s| s.playback.shuffle = on);
        self.prepared_next = None;
        self.prepare_next(cx);
    }

    pub fn cycle_repeat(&mut self, cx: &mut Context<Self>) {
        self.pulses.repeat += 1;
        self.player.cycle_repeat();
        let r = self.player.repeat;
        self.update_settings(cx, |s| s.playback.repeat = r);
        self.prepared_next = None;
        self.prepare_next(cx);
    }

    pub fn set_volume(&mut self, v: f32, cx: &mut Context<Self>) {
        self.update_settings(cx, |s| {
            s.playback.set_volume(v);
            s.playback.muted = false;
        });
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.update_settings(cx, |s| s.playback.muted = !s.playback.muted);
    }

    /// Where the seek line is drawn: the last reading carried forward to this
    /// frame at the playback speed, so it glides instead of stepping each tick.
    pub fn playhead(&self) -> f64 {
        let base = self.position();
        if self.drag.is_some() || !matches!(self.player.status, PlayerStatus::Playing) {
            return base;
        }
        let ahead = self.position_at.elapsed().as_secs_f64().min(0.3) * self.settings.playback.speed as f64;
        let d = self.duration();
        if d > 0.0 { (base + ahead).min(d) } else { base + ahead }
    }

    pub fn position(&self) -> f64 {
        if let Some((crate::app::Knob::Seek | crate::app::Knob::FullSeek, v)) = self.drag.filter(|_| self.phone_shown().is_none()) {
            return v as f64 * self.duration();
        }
        if self.engine_on_current() { self.snapshot.position_sec } else { self.player.position_sec }
    }

    /// The engine's readings are this song's: right after a song change they
    /// are still the last one's (its position, its length) for a moment, and
    /// the lyrics would start from there.
    fn engine_on_current(&self) -> bool {
        self.snapshot.key.is_some() && self.snapshot.key.as_deref() == self.player.current().map(|e| e.entry_id.as_str())
    }

    pub fn duration(&self) -> f64 {
        self.snapshot
            .duration_sec
            .filter(|d| *d > 0.0 && self.engine_on_current())
            .or_else(|| self.player.now_playing.as_ref().map(|n| n.duration_sec).filter(|d| *d > 0.0))
            .unwrap_or(0.0)
    }

    // ---- the 100 ms tick -------------------------------------------------------------

    pub fn tick(&mut self, cx: &mut Context<Self>) {
        let started = Instant::now();
        self.tick_inner(cx);
        crate::views::hosts::meter::slow("playback tick", started.elapsed());
    }

    /// The last 30 s of the song, when the next one is got ready even with
    /// preloading off.
    fn near_end(&self) -> bool {
        let d = self.duration();
        d > 0.0 && d - self.position() <= 30.0
    }

    fn tick_inner(&mut self, cx: &mut Context<Self>) {
        let t = Instant::now();
        if !self.settings.playback.preload_next && self.prepared_next.is_none() && self.near_end() {
            let current = self.player.current().map(|e| e.entry_id.clone());
            if current.is_some() && self.late_prepared != current {
                self.late_prepared = current;
                self.prepare_next(cx);
            }
        }
        self.poll_bridge(cx);
        self.poll_remote(cx);
        self.poll_media_controls(cx);
        crate::views::hosts::meter::slow("bridge poll", t.elapsed());
        let Some(engine) = self.engine.clone() else { return };
        let mut changed = false;
        while let Ok(ev) = engine.events().try_recv() {
            changed = true;
            self.on_engine_event(ev, cx);
        }
        let mut snap = engine.snapshot();
        // Until the engine has landed a seek, keep showing where it was sent.
        if let Some((target, at)) = self.pending_seek {
            let expect = target + if snap.playing { at.elapsed().as_secs_f64() * self.settings.playback.speed as f64 } else { 0.0 };
            if (snap.position_sec - expect).abs() < 0.75 || at.elapsed() > Duration::from_secs(2) {
                self.pending_seek = None;
            } else {
                snap.position_sec = expect;
            }
        }
        let mut only_moved = !changed;
        if snap != self.snapshot {
            changed = true;
            let mut same = snap.clone();
            // Fields that move on their own every tick don't need the page redrawn.
            same.position_sec = self.snapshot.position_sec;
            same.buffered_ahead_sec = self.snapshot.buffered_ahead_sec;
            if same.blending.as_ref().map(|b| &b.0) == self.snapshot.blending.as_ref().map(|b| &b.0) {
                same.blending = self.snapshot.blending.clone();
            }
            if same != self.snapshot {
                only_moved = false;
            }
        }
        if snap.position_sec != self.snapshot.position_sec {
            self.position_at = Instant::now();
        }
        self.snapshot = snap;
        let current_key = self.player.current().map(|e| e.entry_id.clone());
        if self.snapshot.key.is_some() && self.snapshot.key == current_key {
            self.player.position_sec = self.snapshot.position_sec;
            let status = if self.snapshot.buffering && self.snapshot.playing {
                PlayerStatus::Buffering
            } else if self.snapshot.playing {
                PlayerStatus::Playing
            } else {
                PlayerStatus::Paused
            };
            if self.player.status != PlayerStatus::Error && self.player.status != status {
                self.player.status = status;
                self.presence_sent = None;
                only_moved = false;
            }
        }

        // Sleep timer.
        let remaining_ms = (self.duration() > 0.0).then(|| ((self.duration() - self.position()) * 1000.0) as i64);
        match self.sleep.tick(now_ms(), remaining_ms) {
            SleepTick::Idle => {}
            SleepTick::Gain(g) => engine.set_sleep_gain(g),
            SleepTick::Pause => {
                engine.pause();
                engine.set_sleep_gain(1.0);
                self.resolving = self.resolving.map(|_| false);
                self.player.status = PlayerStatus::Paused;
                self.toast("Sleep timer ended");
                changed = true;
                only_moved = false;
            }
        }

        // Scrobbling.
        // The clock follows what's audibly playing, however it started or
        // stopped (the play button, media keys, a reload after a long pause,
        // a session restored at launch): only heard time counts.
        let heard = self.player.status == PlayerStatus::Playing && self.snapshot.key.is_some() && self.snapshot.key == self.player.current().map(|e| e.entry_id.clone());
        if heard {
            if let Some(e) = self.player.current().cloned() {
                if self.scrobble.key() != Some(e.entry_id.as_str()) {
                    self.start_scrobble(&e.entry_id, &e.track, cx);
                }
            }
            self.scrobble.resume(now_ms());
            // Back from a real pause (not a buffering blip): Last.fm may have
            // dropped "now playing" meanwhile, so say it again.
            if let Some(at) = self.scrobble_paused_at.take() {
                if at.elapsed() >= Duration::from_secs(10) && self.settings.scrobble.send_now_playing {
                    if let Some((_, t)) = self.scrobble_track.clone() {
                        self.send_scrobble(&t, false, cx);
                    }
                }
            }
        } else {
            self.scrobble.pause(now_ms());
            if self.player.status == PlayerStatus::Paused && self.scrobble.key().is_some() && self.scrobble_paused_at.is_none() {
                self.scrobble_paused_at = Some(Instant::now());
            }
        }
        if heard {
            if self.scrobble.needs_duration() {
                let d = self.duration().round() as u32;
                self.scrobble.set_duration(&self.settings.scrobble.clone(), d);
            }
            // A track that came without a length (home mixes, radio) gets the
            // one the player measured, so the scrobble carries it.
            let measured = self.duration().round() as u32;
            if measured > 0 {
                if let Some((id, t)) = self.scrobble_track.as_mut() {
                    if Some(id.as_str()) == self.scrobble.key() && t.duration_sec.unwrap_or(0) == 0 {
                        t.duration_sec = Some(measured);
                    }
                }
            }
            if let Some(ScrobbleEvent::Scrobble) = self.scrobble.poll(now_ms()) {
                if let Some((_, t)) = self.scrobble_track.clone() {
                    self.send_scrobble(&t, true, cx);
                }
            }
        }

        let t = Instant::now();
        self.publish_presence();
        crate::views::hosts::meter::slow("presence", t.elapsed());
        if changed && !only_moved {
            cx.notify();
        } else if changed || self.player.status == PlayerStatus::Playing {
            // Only the playhead moved: redraw the player, not the page, and only
            // when what it shows changes (the time's second, or the seek line by
            // a step finer than a pixel of the widest bar).
            let at = self.playhead().max(0.0);
            let d = self.duration();
            let drawn = (at as u64, if d > 0.0 { (at / d * 1600.0) as u32 } else { 0 });
            if drawn != self.playhead_drawn || !only_moved {
                self.playhead_drawn = drawn;
                self.notify_playhead(cx);
            }
        }
    }

    fn on_engine_event(&mut self, ev: Event, cx: &mut Context<Self>) {
        let current = self.player.current().map(|e| e.entry_id.clone());
        match ev {
            Event::Loaded { key, info } => {
                if Some(&key) == current.as_ref() {
                    self.failures = 0;
                    if self.stream_retry.as_ref().is_some_and(|(id, _)| *id == key) {
                        self.stream_retry = None;
                    }
                    if let Some(stats) = self.stats.as_mut() {
                        stats.sample_rate_hz = Some(info.sample_rate_hz);
                        if info.bit_depth.is_some() {
                            stats.bit_depth = info.bit_depth;
                        }
                        stats.channels = Some(info.channels);
                        if stats.codec.as_deref().is_none_or(|c| c.is_empty()) {
                            stats.codec = Some(info.codec.clone());
                        }
                        if let Some(np) = self.player.now_playing.as_mut() {
                            np.stats = Some(stats.clone());
                            if let Some(d) = info.duration_sec {
                                np.duration_sec = d;
                            }
                        }
                    }
                    self.prepare_next(cx);
                }
            }
            Event::Advanced { key } => {
                let plan = self.player.plan_next(true);
                let next = match plan {
                    NextPlan::Index(i) if self.player.queue.get(i).map(|e| e.entry_id == key).unwrap_or(false) => self.player.apply_next(&plan),
                    _ => self.player.queue.iter().position(|e| e.entry_id == key),
                };
                if let Some(i) = next {
                    let prepared = self.stats.clone();
                    self.player.started(i);
                    self.prepared_next = None;
                    self.stats = None;
                    let _ = prepared;
                    self.on_track_started(cx);
                    // Stats for the new track arrive with its own resolution; re-resolve cheaply for display.
                    self.refresh_stats(cx);
                    // The song after this one, loaded ahead too: without it only a
                    // song started by hand had its follower ready.
                    self.prepare_next(cx);
                }
                if self.sleep.after_track && self.sleep.on_track_ended() {
                    if let Some(e) = &self.engine {
                        e.pause();
                    }
                    self.player.status = PlayerStatus::Paused;
                }
            }
            Event::Ended { key } => {
                if Some(&key) != current.as_ref() {
                    return;
                }
                if let Some(e) = self.player.current() {
                    self.notify_extensions("track_finished", &e.track.clone());
                }
                self.finish_scrobble(cx);
                if self.sleep.on_track_ended() {
                    self.player.status = PlayerStatus::Paused;
                    self.toast("Sleep timer ended");
                    return;
                }
                match self.player.plan_next(true) {
                    NextPlan::RepeatOne => self.load_current(true, 0.0, cx),
                    plan @ NextPlan::Index(_) => {
                        if let Some(i) = self.player.apply_next(&plan) {
                            self.begin(i, true, cx);
                        }
                    }
                    NextPlan::End => {
                        self.player.status = PlayerStatus::Idle;
                        self.top_up_autoplay(true, cx);
                    }
                }
            }
            Event::Error { key, message } => {
                if Some(&key) == current.as_ref() {
                    let play = matches!(self.player.status, PlayerStatus::Playing | PlayerStatus::Buffering | PlayerStatus::Loading);
                    self.on_unplayable(message, play, cx);
                } else if self.prepared_next.as_deref() == Some(key.as_str()) {
                    self.prepared_next = None;
                    // Not the broken one: it's found again when its turn comes.
                    if let Some(e) = &self.engine {
                        e.queue_next(None);
                        e.standby(None);
                    }
                }
            }
            Event::Buffering { buffering: true, .. } if self.snapshot.position_sec > 1.0 => {
                log::info!("the song ran out of loaded sound at {:.1} s", self.snapshot.position_sec);
            }
            Event::Buffering { .. } | Event::Analysed { .. } => {}
        }
    }

    /// Stats for a track the engine advanced to by itself (the prepared one).
    fn refresh_stats(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.player.current().cloned() else { return };
        let (yt, db, module, modules) = (self.yt.clone(), self.db.clone(), self.module_for(&entry.track), self.modules.clone());
        let plugin = self.plugin_stream_for(&entry.track);
        let streamers = self.plugin_streamers();
        let everywhere = self.settings.library.local_everywhere;
        let id = entry.entry_id.clone();
        self.bg(cx, move || resolve(&yt, &db, &modules, module, plugin, streamers, &entry.track, everywhere, 0).map(|r| (r.stats, r.duration)), move |this, res, _| {
            if this.player.current().map(|e| e.entry_id == id).unwrap_or(false) {
                if let Ok((mut stats, duration)) = res {
                    if let Some(info) = &this.snapshot.info {
                        stats.sample_rate_hz = Some(info.sample_rate_hz);
                        stats.channels = Some(info.channels);
                        if info.bit_depth.is_some() {
                            stats.bit_depth = info.bit_depth;
                        }
                    }
                    this.stats = Some(stats.clone());
                    if let Some(np) = this.player.now_playing.as_mut() {
                        np.stats = Some(stats);
                        if let Some(d) = duration {
                            np.duration_sec = d;
                        }
                    }
                }
            }
        });
    }

    // ---- scrobbling ------------------------------------------------------------------

    /// Times a play of queue entry `entry_id` (a no-op if it's the one being timed).
    fn start_scrobble(&mut self, entry_id: &str, track: &Track, cx: &mut Context<Self>) {
        if self.scrobble.key() != Some(entry_id) {
            self.scrobble_paused_at = None;
        }
        if self.scrobble_track.as_ref().is_some_and(|(id, _)| id != entry_id) {
            // The last play is over: if it was heard long enough, it counts now.
            self.finish_scrobble(cx);
        }
        let duration = track.duration_sec.unwrap_or(0);
        if let Some(ScrobbleEvent::NowPlaying) = self.scrobble.start(&self.settings.scrobble.clone(), entry_id, duration, now_ms()) {
            self.scrobble_track = Some((entry_id.to_string(), track.clone()));
            if self.settings.scrobble.send_now_playing {
                self.send_scrobble(track, false, cx);
            }
        }
    }

    /// The timed play is over: scrobble it if it earned one that hasn't gone out.
    fn finish_scrobble(&mut self, cx: &mut Context<Self>) {
        let started = self.scrobble.started_at_secs();
        let due = self.scrobble.finish(now_ms());
        if let (Some(ScrobbleEvent::Scrobble), Some((_, t))) = (due, self.scrobble_track.take()) {
            self.send_scrobble_at(&t, true, started, cx);
        }
    }

    fn send_scrobble(&mut self, track: &Track, submit: bool, cx: &mut Context<Self>) {
        let started = self.scrobble.started_at_secs();
        self.send_scrobble_at(track, submit, started, cx);
    }

    fn send_scrobble_at(&mut self, track: &Track, submit: bool, started_at: i64, cx: &mut Context<Self>) {
        if self.private_session {
            log::info!("private session: {} not sent", if submit { "scrobble" } else { "now playing" });
            return;
        }
        let s = &self.settings.scrobble;
        let artist = main_artist(track);
        let item = providers::scrobble::Scrobble {
            artist,
            title: track.title.clone(),
            album: track.album.as_ref().map(|a| a.name.clone()),
            duration_sec: track.duration_sec.unwrap_or(0),
            started_at: if started_at > 0 { started_at } else { storage::now_secs() - self.position() as i64 },
        };
        log::info!(
            "{}: {} — {} (album {:?}, duration {} s, started {})",
            if submit { "scrobble" } else { "now playing" },
            item.artist,
            item.title,
            item.album,
            item.duration_sec,
            item.started_at
        );
        // `ANORA_SCROBBLE_DRY=1`: log what would be sent, send nothing (for testing).
        if std::env::var_os("ANORA_SCROBBLE_DRY").is_some() {
            return;
        }
        let lastfm = (s.lastfm_enabled).then(crate::services::lastfm_client).flatten();
        let lb = (s.listenbrainz_enabled).then(|| storage::Secrets.get("listenbrainz.token")).flatten();
        if lastfm.is_none() && lb.is_none() {
            return;
        }
        let db = self.db.clone();
        self.bg(
            cx,
            move || {
                let outbox = |service: &str| {
                    let _ = db.queue_scrobble(&storage::PendingScrobble {
                        id: 0,
                        service: service.into(),
                        artist: item.artist.clone(),
                        title: item.title.clone(),
                        album: item.album.clone(),
                        duration_sec: item.duration_sec,
                        started_at: item.started_at,
                        attempts: 0,
                    });
                };
                let mut refused: Option<String> = None;
                if let Some(fm) = lastfm.filter(|f| f.session_key.is_some()) {
                    let r = if submit { fm.scrobble(&item) } else { fm.now_playing(&item) };
                    match &r {
                        Ok(()) if submit => log::info!("Last.fm took the scrobble"),
                        Err(e) => {
                            log::warn!("Last.fm {}: {e:#}", if submit { "scrobble" } else { "now playing" });
                            if submit {
                                refused = Some(format!("{e:#}"));
                            }
                        }
                        _ => {}
                    }
                    // Retry later only what didn't get through; an ignored one
                    // would only be ignored again.
                    if r.as_ref().is_err_and(|e| !format!("{e:#}").contains("ignored")) && submit {
                        outbox("lastfm");
                    }
                    if submit {
                        crate::services::flush_outbox(&db, "lastfm", |p| fm.scrobble(p));
                    }
                }
                if let Some(token) = lb {
                    let client = providers::scrobble::ListenBrainz::new(token);
                    let r = if submit { client.scrobble(&item) } else { client.now_playing(&item) };
                    if let Err(e) = &r {
                        log::warn!("ListenBrainz {}: {e:#}", if submit { "scrobble" } else { "now playing" });
                    }
                    if r.is_err() && submit {
                        outbox("listenbrainz");
                    }
                    if submit {
                        crate::services::flush_outbox(&db, "listenbrainz", |p| client.scrobble(p));
                    }
                }
                refused.map(|why| (item.title.clone(), why))
            },
            |this, refused, _| {
                if let Some((title, why)) = refused {
                    this.toast_error(format!("Last.fm didn't count “{title}”: {why}"));
                }
            },
        );
    }

    // ---- Discord ---------------------------------------------------------------------

    /// Turns the private session on or off: while on, no scrobbles, no "now
    /// playing" and no Discord status.
    pub fn set_private_session(&mut self, on: bool, cx: &mut Context<Self>) {
        self.private_session = on;
        self.sync_presence_worker();
        self.presence_sent = None;
        cx.notify();
    }

    pub fn sync_presence_worker(&mut self) {
        if self.settings.discord.enabled && !self.private_session {
            if self.presence.is_none() {
                self.presence = Some(discord_rpc::Presence::start(discord_rpc::DISCORD_CLIENT_ID));
                self.presence_sent = None;
            }
        } else if let Some(p) = self.presence.take() {
            p.clear();
        }
    }

    /// Sends the card when what it shows changed (track, play state, seek, options); clears it when paused.
    /// Looks up a local file's album cover online once, for Discord.
    fn find_local_cover(&mut self, track: &Track, cx: &mut Context<Self>) {
        let album = track.album.as_ref().map(|a| a.name.clone());
        let key = cover_key(&track.artist_line(), album.as_deref(), &track.title);
        if self.local_covers.contains_key(&key) {
            return;
        }
        self.local_covers.insert(key.clone(), None);
        let (artist, title) = (track.artists.first().map(|a| a.name.clone()).unwrap_or_default(), track.title.clone());
        let yt = self.yt.clone();
        self.bg(
            cx,
            move || {
                youtube_cover(&yt, &artist, &title)
                    .or_else(|| album.as_deref().and_then(|a| youtube_album_cover(&yt, &artist, a)))
                    .or_else(|| providers::apple::album_cover(&artist, album.as_deref(), &title).ok().flatten())
            },
            move |this, url, _| {
                log::info!("Discord cover for a local file: {}", if url.is_some() { "found online" } else { "none found" });
                if url.is_some() {
                    this.local_covers.insert(key, url);
                    this.presence_sent = None;
                    this.publish_presence();
                }
            },
        );
    }

    fn publish_presence(&mut self) {
        if self.presence.is_none() {
            return;
        }
        let playing = self.player.status == PlayerStatus::Playing;
        let np = self.player.now_playing.clone();
        let signature = match (&np, playing) {
            (Some(np), true) => format!("{}|{}", np.video_id, (self.position() / 5.0).round()),
            _ => "clear".to_string(),
        };
        let now = now_ms();
        // Re-send on change; a seek shifts the 5 s bucket by more than one step.
        let unchanged = self.presence_sent.as_deref().is_some_and(|sent| {
            sent == signature || (sent.split('|').next() == signature.split('|').next() && {
                let a: f64 = sent.split('|').nth(1).and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let b: f64 = signature.split('|').nth(1).and_then(|v| v.parse().ok()).unwrap_or(0.0);
                (b - a).abs() <= 1.0 + 5.0 * (now.saturating_sub(self.last_presence_publish) as f64 / 5000.0)
            })
        });
        if unchanged || now.saturating_sub(self.last_presence_publish) < 400 {
            return;
        }
        self.last_presence_publish = now;
        self.presence_sent = Some(signature);
        let Some(presence) = &self.presence else { return };
        match np.filter(|_| playing) {
            None => presence.clear(),
            Some(np) => {
                let d = &self.settings.discord;
                let kind = match d.activity {
                    state::ActivityKind::Listening => discord_rpc::ActivityType::Listening,
                    state::ActivityKind::Playing => discord_rpc::ActivityType::Playing,
                    state::ActivityKind::Watching => discord_rpc::ActivityType::Watching,
                };
                let buttons = if d.show_buttons {
                    d.buttons.iter().filter(|b| b.shown).map(|b| discord_rpc::Button { label: b.label.clone(), url: b.url.clone() }).collect()
                } else {
                    Vec::new()
                };
                let card = discord_rpc::NowPlaying {
                    video_id: np.video_id.clone(),
                    title: np.title.clone(),
                    artist: np.artist.clone(),
                    album: np.album.clone(),
                    // Discord shows only web images: a local file's cover is
                    // the one found online for its tags, if any.
                    artwork_url: match np.artwork_url.as_deref() {
                        Some(u) if u.starts_with("http") => Some(providers::youtube::artwork::highest(u)),
                        _ => self.local_covers.get(&cover_key(&np.artist, np.album.as_deref(), &np.title)).cloned().flatten(),
                    },
                    position_ms: (self.position() * 1000.0) as i64,
                    duration_ms: (self.duration() * 1000.0) as i64,
                    playback_rate: self.settings.playback.speed,
                };
                let options = discord_rpc::CardOptions { kind, lead_with_song: d.lead_with_song, buttons };
                presence.set(discord_rpc::Activity::for_track(&card, &options, now as i64));
            }
        }
    }

    pub fn presence_status(&self) -> String {
        match &self.presence {
            None => "Off".into(),
            Some(p) => match p.status() {
                discord_rpc::Status::Connected => "Connected to Discord".into(),
                discord_rpc::Status::Disconnected(why) => format!("Waiting for Discord — {why}"),
            },
        }
    }
}

/// Keeps `Arc` import used for engine clones in closures.
#[allow(dead_code)]
fn _assert_send(_: Arc<audio::Engine>) {}

/// The artist a scrobble goes under: the first one YouTube credits. A single
/// credit is one act ("Simon & Garfunkel"), cut only at a featuring; without
/// separate credits (some local files), "A, B & C" counts as "A".
pub fn main_artist(track: &Track) -> String {
    let named = match track.artists.as_slice() {
        [first, ..] => {
            let name = first.name.as_str();
            let lower = name.to_lowercase();
            let cut = [" feat. ", " feat ", " ft. ", " featuring ", " (feat", " (ft"].iter().filter_map(|sep| lower.find(sep)).min().unwrap_or(name.len());
            name.get(..cut).unwrap_or(name).trim().to_string()
        }
        [] => state::scrobble::primary_artist(&track.artist_line()).to_string(),
    };
    named.trim_end_matches(" - Topic").trim().to_string()
}

#[cfg(test)]
mod scrobble_artist_tests {
    use super::main_artist;
    use model::{ArtistRef, Track};

    fn track(artists: &[&str]) -> Track {
        Track {
            video_id: "v".into(),
            title: "Song".into(),
            artists: artists.iter().map(|n| ArtistRef { name: n.to_string(), id: None }).collect(),
            album: None,
            duration_sec: Some(200),
            explicit: false,
            thumbnail: None,
            index: None,
            plays: None,
            unavailable: None,
            local_path: None,
            video: None,
        }
    }

    #[test]
    fn scrobbles_the_main_artist() {
        assert_eq!(main_artist(&track(&["9mice", "Kai Angel"])), "9mice");
        assert_eq!(main_artist(&track(&["Simon & Garfunkel"])), "Simon & Garfunkel");
        assert_eq!(main_artist(&track(&["Travis Scott feat. Drake"])), "Travis Scott");
        assert_eq!(main_artist(&track(&["Платина - Topic"])), "Платина");
    }
}

fn cover_key(artist: &str, album: Option<&str>, title: &str) -> String {
    format!("{artist}|{}|{title}", album.unwrap_or(""))
}

/// The cover of the album `album` by `artist` on YouTube Music, for a song
/// whose own title YouTube writes differently ("Та самая.." / "Та самая").
fn youtube_album_cover(yt: &YouTube, artist: &str, album: &str) -> Option<String> {
    let found = yt.search(&format!("{album} {artist}"), Some(providers::youtube::SearchFilter::Albums)).ok()?;
    let (want_album, want_artist) = (providers::youtube::song_title_key(album), providers::youtube::fold_title(artist));
    found
        .albums
        .iter()
        .find(|a| {
            providers::youtube::song_title_key(&a.title) == want_album
                && (a.artists.iter().any(|x| {
                    let x = providers::youtube::fold_title(&x.name);
                    !x.is_empty() && (want_artist.contains(&x) || x.contains(&want_artist))
                }) || providers::youtube::fold_title(&a.subtitle).contains(&want_artist))
        })
        .and_then(|a| a.thumbnail.as_deref())
        .map(providers::youtube::artwork::highest)
}

/// The cover YouTube Music shows for the song `title` by `artist`: the same
/// title and a shared artist (look-alike letters folded).
fn youtube_cover(yt: &YouTube, artist: &str, title: &str) -> Option<String> {
    let found = yt.search(&format!("{title} {artist}"), Some(providers::youtube::SearchFilter::Songs)).ok()?;
    let (want_title, want_artist) = (providers::youtube::song_title_key(title), providers::youtube::fold_title(artist));
    found
        .songs
        .iter()
        .find(|s| {
            providers::youtube::song_title_key(&s.title) == want_title
                && s.artists.iter().any(|a| {
                    let a = providers::youtube::fold_title(&a.name);
                    !a.is_empty() && (want_artist.contains(&a) || a.contains(&want_artist))
                })
        })
        .and_then(|s| s.thumbnail.as_deref())
        .map(providers::youtube::artwork::highest)
}

#[cfg(test)]
mod tests {
    use super::{Track, same_song};

    fn t(title: &str, artist: &str, secs: u32) -> Track {
        Track {
            video_id: "x".into(),
            title: title.into(),
            artists: vec![model::ArtistRef { name: artist.into(), id: None }],
            album: None,
            duration_sec: Some(secs),
            explicit: false,
            thumbnail: None,
            index: None,
            plays: None,
            unavailable: None,
            local_path: None,
            video: None,
        }
    }

    #[test]
    fn other_upload_must_be_the_same_song() {
        let want = t("Creep", "Radiohead", 238);
        let (title, artist) = (providers::youtube::song_title_key(&want.title), providers::youtube::fold_title("Radiohead"));
        assert!(same_song(&t("Creep", "Radiohead", 240), &title, &artist, want.duration_sec));
        assert!(!same_song(&t("Creep", "Scala & Kolacny Brothers", 238), &title, &artist, want.duration_sec));
        assert!(!same_song(&t("Creep", "Radiohead", 260), &title, &artist, want.duration_sec));
        assert!(!same_song(&t("Karma Police", "Radiohead", 238), &title, &artist, want.duration_sec));
    }
}
