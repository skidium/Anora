//! Carries out the shared player's decisions on the audio engine, as
//! `ui/src/playback.rs` does on the desktop.

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use audio::{Dsp, Engine, Event, Media, TrackSpec};
use model::{AlbumRef, Track};
use parking_lot::Mutex;
use providers::navidrome;
use providers::youtube::player::Unplayable;
use providers::youtube::{YouTube, is_video_id};
use serde_json::{Value, json};
use state::player::{BackPlan, Handoff, NextPlan, PlayerState, described};
use state::queue::{QueueEntry, QueueSource, Tier};
use state::settings::PlaybackSettings;

use crate::accounts::{Accounts, SPOTIFY};
use crate::remote::Remote;
use crate::songs::Songs;

/// Songs in a row that may fail before playback stops trying the next one.
const MAX_FAILURES: u32 = 3;

#[derive(Default)]
struct Inner {
    player: PlayerState,
    /// Whether the listener wants sound, also while a song still loads.
    want_play: bool,
    loading: bool,
    error: Option<String>,
    /// Where the current song starts, until the engine plays it.
    start_sec: f64,
    /// Counts loads, so a slow one can't replace a newer one.
    seq: u64,
    prepared: Option<String>,
    /// The entry whose stream was refused or cut off, and how many retries it had.
    retry: Option<(String, usize)>,
    failures: u32,
    /// Goes up whenever the queue changes, so the app knows to fetch it.
    revision: u64,
    /// Music came from another device: the app asks for the sound, then plays.
    resume: bool,
}

#[derive(Default)]
pub struct Core {
    pub yt: Arc<YouTube>,
    pub accounts: Accounts,
    pub songs: Songs,
    /// Opened by the first song: iOS wants the audio session active first.
    pub(crate) engine: Mutex<Option<Arc<Engine>>>,
    inner: Mutex<Inner>,
    settings: Mutex<PlaybackSettings>,
    /// The revision and the second last kept for the next run.
    kept: Mutex<(u64, i64)>,
    pub remote: Remote,
}

impl Core {
    pub(crate) fn engine(self: &Arc<Self>) -> Result<Arc<Engine>> {
        let mut slot = self.engine.lock();
        if let Some(e) = slot.as_ref() {
            return Ok(e.clone());
        }
        let engine = Arc::new(Engine::new(None)?);
        Self::apply_settings(&engine, &self.settings.lock());
        *slot = Some(engine.clone());
        let (core, events) = (self.clone(), engine.events().clone());
        thread::Builder::new().name("player-events".into()).spawn(move || {
            while let Ok(ev) = events.recv() {
                core.on_event(ev);
            }
        })?;
        Ok(engine)
    }

    fn apply_settings(engine: &Engine, p: &PlaybackSettings) {
        engine.set_volume(if p.muted { 0.0 } else { p.volume.clamp(0.0, 1.0) });
        engine.set_dsp(Dsp {
            speed: p.speed.clamp(0.5, 2.0), keep_pitch: p.keep_pitch,
            skip_silence: p.skip_silence, normalize: p.normalize,
        });
        engine.set_transition(if p.automix {
            audio::Transition::Automix { bars: p.automix_bars, fallback_sec: if p.crossfade_sec > 0.0 { p.crossfade_sec } else { 6.0 } }
        } else if p.crossfade_sec > 0.0 {
            audio::Transition::Crossfade(p.crossfade_sec.clamp(0.0, 12.0))
        } else { audio::Transition::Gapless });
        engine.set_equalizer(p.equalizer.enabled, &state::EQ_BANDS_HZ, &p.equalizer.bands_db, p.equalizer.preamp_db);
    }

    pub fn configure(&self, settings: PlaybackSettings) -> Value {
        *self.settings.lock() = settings.clone();
        if let Some(engine) = self.engine.lock().as_ref() { Self::apply_settings(engine, &settings); }
        Value::Null
    }

    pub fn sleep_gain(&self, gain: f32) -> Value {
        if let Some(engine) = self.engine.lock().as_ref() { engine.set_sleep_gain(gain); }
        Value::Null
    }

    // ---- Commands ------------------------------------------------------------------

    pub fn play_tracks(self: &Arc<Self>, tracks: &[Track], start: usize, source: QueueSource, shuffle: Option<bool>) -> Result<Value> {
        self.engine()?;
        let mut s = self.inner.lock();
        if let Some(on) = shuffle {
            s.player.shuffle = on;
        }
        let at = s.player.play_tracks(tracks, start, source).ok_or_else(|| anyhow!("There are no songs here"))?;
        self.begin(&mut s, at, true)
    }

    pub fn play_track(self: &Arc<Self>, track: Track, source: QueueSource) -> Result<Value> {
        self.engine()?;
        let mut s = self.inner.lock();
        let at = s.player.play_track(track, source);
        self.begin(&mut s, at, true)
    }

    pub fn radio(self: &Arc<Self>, track: Track) -> Result<Value> {
        self.engine()?;
        let track = self.on_youtube(&track)?;
        let mut s = self.inner.lock();
        if s.player.start_radio(&track) {
            s.revision += 1;
        } else {
            self.begin(&mut s, 0, true)?;
        }
        drop(s);
        let list = self.allowed(self.yt.radio(&track.video_id)?);
        let mut s = self.inner.lock();
        s.player.append_radio(&track, list, Tier::Context);
        s.revision += 1;
        s.prepared = None;
        self.prepare_next(&mut s);
        Ok(Value::Null)
    }

    pub fn enqueue(self: &Arc<Self>, tracks: &[Track], next: bool) -> Result<Value> {
        let mut s = self.inner.lock();
        s.player.insert_user(tracks, None, next);
        s.revision += 1;
        if s.player.index < 0 && !s.player.queue.is_empty() {
            drop(s);
            self.engine()?;
            return self.begin(&mut self.inner.lock(), 0, true);
        }
        self.prepare_next(&mut s);
        Ok(Value::Null)
    }

    /// A change to the queue or its modes that leaves the current song playing.
    pub fn edit(self: &Arc<Self>, change: impl FnOnce(&mut PlayerState)) -> Value {
        let mut s = self.inner.lock();
        change(&mut s.player);
        s.revision += 1;
        self.prepare_next(&mut s);
        self.top_up(&mut s, false);
        Value::Null
    }

    pub fn play(self: &Arc<Self>) -> Result<Value> {
        let engine = self.engine()?;
        let mut s = self.inner.lock();
        (s.want_play, s.resume) = (true, false);
        engine.run_output(true);
        if s.loading || s.player.current().is_none() {
            return Ok(Value::Null);
        }
        // Finished or failed: the engine holds nothing to resume.
        let ours = engine.snapshot().key.as_deref() == s.player.current().map(|e| e.entry_id.as_str());
        if s.error.is_some() || !ours {
            let at = s.start_sec;
            s.failures = 0;
            self.load(&mut s, at);
        } else {
            engine.play();
        }
        Ok(Value::Null)
    }

    pub fn pause(&self) -> Value {
        let mut s = self.inner.lock();
        (s.want_play, s.resume) = (false, false);
        drop(s);
        if let Some(e) = self.engine.lock().as_ref() {
            e.pause();
            e.run_output(false);
        }
        Value::Null
    }

    pub fn next(self: &Arc<Self>) -> Result<Value> {
        self.engine()?;
        let mut s = self.inner.lock();
        s.failures = 0;
        self.advance(&mut s, false)
    }

    pub fn back(self: &Arc<Self>) -> Result<Value> {
        let engine = self.engine()?;
        let mut s = self.inner.lock();
        s.failures = 0;
        match s.player.plan_back(self.position(&s)) {
            BackPlan::Index(i) => self.begin(&mut s, i, true),
            BackPlan::Restart if s.loading => Ok(Value::Null),
            BackPlan::Restart => {
                engine.seek(0.0);
                Ok(Value::Null)
            }
        }
    }

    pub fn seek(self: &Arc<Self>, to: f64) -> Result<Value> {
        let mut s = self.inner.lock();
        let engine = self.engine.lock().clone();
        // The song a new run starts with isn't in the engine until it plays.
        let ours = engine.filter(|e| e.snapshot().key.as_deref() == s.player.current().map(|c| c.entry_id.as_str()));
        match ours {
            Some(engine) if !s.loading && s.error.is_none() => engine.seek(to),
            _ => s.start_sec = to,
        }
        Ok(Value::Null)
    }

    pub fn restore(&self) -> Value {
        let mut s = self.inner.lock();
        if s.player.current().is_none()
            && let Some(left) = self.songs.session()
        {
            s.player.take_over(&left);
            s.start_sec = left.position;
            s.revision += 1;
        }
        Value::Null
    }

    // ---- The music on its way to or from a computer ----------------------------------

    pub fn wants(&self) -> bool {
        self.inner.lock().want_play
    }

    pub fn has_song(&self) -> bool {
        self.inner.lock().player.current().is_some()
    }

    pub fn hand_over(&self) -> Option<Handoff> {
        let s = self.inner.lock();
        s.player.hand_over(self.position(&s), s.want_play, described)
    }

    /// A computer's buttons for the music on this phone.
    pub fn obey(self: &Arc<Self>, order: &str, to: Option<f64>) -> Result<()> {
        let playing = self.wants();
        match order {
            "pause" => drop(self.pause()),
            "next" => drop(self.next()?),
            "back" => drop(self.back()?),
            "play" => {}
            "seek" => return to.filter(|t| t.is_finite()).map_or(Ok(()), |t| self.seek(t.max(0.0)).map(drop)),
            "shuffle" => return Ok(drop(self.edit(|p| p.toggle_shuffle()))),
            "repeat" => return Ok(drop(self.edit(|p| p.cycle_repeat()))),
            _ => return Ok(()),
        }
        // The app has to ask for the sound before anything starts.
        if order != "pause" && !playing && self.has_song() {
            self.inner.lock().resume = true;
        }
        Ok(())
    }

    pub fn take_over(&self, from: &Handoff) {
        let mut s = self.inner.lock();
        if let Some(e) = self.engine.lock().as_ref() {
            e.stop();
        }
        s.player.take_over(from);
        s.seq += 1;
        s.revision += 1;
        (s.want_play, s.loading, s.error, s.prepared) = (false, false, None, None);
        (s.start_sec, s.resume) = (from.position, from.play);
    }

    /// Keeps the queue when it changed, and the place in the song every five seconds.
    fn keep(&self, s: &Inner, position: f64) {
        let Some(current) = s.player.current() else { return };
        let (now, mut kept) = ((s.revision, position as i64 / 5), self.kept.lock());
        if kept.0 != now.0 {
            self.songs.save_queue(&Handoff {
                queue: s.player.queue.clone(), index: s.player.index,
                shuffle: s.player.shuffle, repeat: s.player.repeat, autoplay: s.player.autoplay,
                position: 0.0, play: false,
            });
        }
        if *kept != now {
            self.songs.save_position(&current.entry_id, position);
        }
        *kept = now;
    }

    pub fn jump(self: &Arc<Self>, index: usize) -> Result<Value> {
        self.engine()?;
        let mut s = self.inner.lock();
        s.failures = 0;
        match s.player.jump_to(index) {
            Some(i) => self.begin(&mut s, i, true),
            None => Ok(Value::Null),
        }
    }

    pub fn reopen_output(self: &Arc<Self>, play: bool) -> Result<Value> {
        let engine = self.engine()?;
        let mut s = self.inner.lock();
        let at = self.position(&s);
        engine.set_device(None)?;
        s.want_play = play;
        if s.player.current().is_some() {
            self.load(&mut s, at);
        }
        Ok(Value::Null)
    }

    /// What this phone plays; `state` in `remote.rs` is what the app shows.
    pub fn here(&self) -> Value {
        let s = self.inner.lock();
        let snap = self.engine.lock().as_ref().map(|e| e.snapshot()).unwrap_or_default();
        let current = s.player.current();
        let ours = current.is_some_and(|e| snap.key.as_ref() == Some(&e.entry_id));
        let status = if current.is_none() {
            "idle"
        } else if s.error.is_some() {
            "error"
        } else if s.loading || (ours && snap.playing && snap.buffering) {
            "loading"
        } else if ours && snap.playing {
            "playing"
        } else {
            "paused"
        };
        let duration = current.and_then(|e| e.track.duration_sec).map(f64::from).or(snap.duration_sec.filter(|_| ours));
        self.accounts.heard(current.map(|e| (e.entry_id.as_str(), &e.track, duration.unwrap_or(0.0) as u32)), status == "playing");
        self.accounts.renew_when_due(&self.yt);
        let position = if ours { snap.position_sec } else { s.start_sec };
        self.keep(&s, position);
        json!({
            "status": status,
            "want_play": s.want_play,
            "resume": s.resume,
            "error": s.error,
            "entry_id": current.map(|e| &e.entry_id),
            "track": current.map(|e| &e.track),
            "position": position,
            // YouTube's own figure: the container of a fragmented file can claim more.
            "duration": duration,
            "shuffle": s.player.shuffle,
            "repeat": s.player.repeat,
            "autoplay": s.player.autoplay,
            "revision": s.revision,
            "songs": self.songs.revision.load(std::sync::atomic::Ordering::Relaxed),
        })
    }

    pub fn queue(&self) -> Value {
        let s = self.inner.lock();
        json!({ "index": s.player.index, "entries": s.player.queue })
    }

    // ---- Playing -------------------------------------------------------------------

    fn position(&self, s: &Inner) -> f64 {
        let snap = self.engine.lock().as_ref().map(|e| e.snapshot()).unwrap_or_default();
        let ours = snap.key.is_some() && snap.key.as_deref() == s.player.current().map(|e| e.entry_id.as_str());
        if ours { snap.position_sec } else { s.start_sec }
    }

    fn begin(self: &Arc<Self>, s: &mut Inner, index: usize, play: bool) -> Result<Value> {
        s.player.started(index);
        s.revision += 1;
        (s.want_play, s.resume) = (play, false);
        self.load(s, 0.0);
        self.top_up(s, false);
        self.find_album(s);
        Ok(Value::Null)
    }

    fn advance(self: &Arc<Self>, s: &mut Inner, auto: bool) -> Result<Value> {
        match s.player.plan_next(auto) {
            NextPlan::RepeatOne => {
                self.accounts.play_over();
                self.load(s, 0.0)
            }
            plan @ NextPlan::Index(_) => {
                if let Some(i) = s.player.apply_next(&plan) {
                    return self.begin(s, i, true);
                }
            }
            NextPlan::End => {
                if auto {
                    // Play starts the last song over, not at its end.
                    s.want_play = false;
                    s.start_sec = 0.0;
                    if let Some(e) = self.engine.lock().as_ref() {
                        e.stop();
                        e.run_output(false);
                    }
                }
                self.top_up(s, true);
            }
        }
        Ok(Value::Null)
    }

    /// Finds the current song's stream and hands it to the engine.
    fn load(self: &Arc<Self>, s: &mut Inner, start_sec: f64) {
        let Some(entry) = s.player.current().cloned() else { return };
        let Some(engine) = self.engine.lock().clone() else { return };
        s.seq += 1;
        s.error = None;
        s.start_sec = start_sec;
        s.prepared = None;
        if s.want_play {
            engine.run_output(true);
        }
        if start_sec == 0.0 && engine.promote_queued(&entry.entry_id, s.want_play) {
            s.loading = false;
            return self.prepare_next(s);
        }
        s.loading = true;
        engine.stop();
        let seq = s.seq;
        let attempt = s.retry.as_ref().filter(|(id, _)| *id == entry.entry_id).map_or(0, |(_, n)| *n);
        let core = self.clone();
        thread::spawn(move || {
            let found = core.resolve(&entry.track, attempt);
            let mut s = core.inner.lock();
            if s.seq != seq {
                return;
            }
            match found {
                Ok((song, mut spec)) => {
                    if song.is_some() {
                        core.swap_in(&mut s, &entry.entry_id, song);
                        core.find_album(&mut s);
                    }
                    spec.key = entry.entry_id;
                    spec.start_sec = s.start_sec;
                    s.loading = false;
                    engine.load(spec, s.want_play);
                }
                Err(e) => {
                    drop(s);
                    core.failed(seq, format!("{e:#}"));
                }
            }
        });
    }

    /// The song's stream, and the song itself when the track was its video.
    fn resolve(&self, track: &Track, attempt: usize) -> Result<(Option<Track>, TrackSpec)> {
        let file = |path: String| TrackSpec {
            key: String::new(), media: Media::File(path.into()), start_sec: 0.0,
            loudness_db: None, duration_hint: track.duration_sec.map(f64::from),
        };
        if let Some(path) = track.local_path.clone().filter(|p| std::path::Path::new(p).exists()) {
            return Ok((None, file(path)));
        }
        // Before YouTube Music, which may not have the song, or be out of reach.
        if let Some(path) = self.songs.file_of(track) {
            return Ok((None, file(path)));
        }
        let matched = track.video_id.starts_with(SPOTIFY).then(|| self.on_youtube(track)).transpose()?;
        if let Some(path) = matched.as_ref().and_then(|m| self.songs.file_of(m)) {
            return Ok((matched, file(path)));
        }
        if track.video_id.starts_with("local:") {
            bail!("This file isn't on the phone any more");
        }
        if let Some(id) = track.video_id.strip_prefix("shared:") {
            return Ok((None, file(self.shared_song(id)?.to_string_lossy().into())));
        }
        if track.video_id.starts_with(navidrome::PREFIX) {
            let (source, _) = navidrome::stream(&track.video_id, &storage::cache_dir().join("navidrome"))?;
            return Ok((None, match source {
                navidrome::Source::File(path) => file(path.to_string_lossy().into()),
                navidrome::Source::Url(url) => TrackSpec { media: Media::Http { url, length: None }, ..file(String::new()) },
            }));
        }
        let song = if matched.is_some() { matched } else if track.video == Some(false) { None } else { self.yt.song_for_video(track).ok().flatten() };
        // A label can block its song in a country where the video of it still plays.
        let song = song.filter(|song| track.video_id.starts_with(SPOTIFY) || !self.yt.resolve_stream(&song.video_id).is_err_and(|e| e.is::<Unplayable>()));
        let (other, r) = library::stream(&self.yt, song.as_ref().unwrap_or(track), attempt > 0)?;
        let song = other.or(song);
        let spec = TrackSpec {
            key: String::new(),
            media: Media::Http { url: r.url, length: r.content_length },
            start_sec: 0.0,
            loudness_db: r.loudness_db,
            duration_hint: r.duration_sec.or(track.duration_sec.map(f64::from)),
        };
        Ok((song, spec))
    }

    fn swap_in(&self, s: &mut Inner, entry_id: &str, song: Option<Track>) {
        let Some(song) = song else { return };
        if let Some(e) = s.player.queue.iter_mut().find(|e| e.entry_id == entry_id) {
            e.swap(song);
            s.revision += 1;
        }
    }

    /// Finds the playing song's album when the track came without it.
    fn find_album(self: &Arc<Self>, s: &mut Inner) {
        let Some(entry) = s.player.current().filter(|e| e.track.album.is_none()).cloned() else { return };
        if let Some(album) = entry.source_album() {
            return Self::set_album(s, &entry, album);
        }
        // A Spotify song is asked for once its YouTube song is in its place.
        if entry.track.local_path.is_some() || !is_video_id(&entry.track.video_id) {
            return;
        }
        let core = self.clone();
        thread::spawn(move || {
            if let Ok(Some(album)) = core.yt.album_for(&entry.track) {
                Self::set_album(&mut core.inner.lock(), &entry, album);
            }
        });
    }

    fn set_album(s: &mut Inner, entry: &QueueEntry, album: AlbumRef) {
        let same = |e: &&mut QueueEntry| e.entry_id == entry.entry_id && e.track.video_id == entry.track.video_id;
        if let Some(e) = s.player.queue.iter_mut().find(same) {
            e.track.album = Some(album);
            s.revision += 1;
        }
    }

    /// Loads the song that follows, so it starts with no gap.
    fn prepare_next(self: &Arc<Self>, s: &mut Inner) {
        let Some(engine) = self.engine.lock().clone() else { return };
        let next = match s.player.plan_next(true) {
            NextPlan::Index(i) if i as isize == s.player.index + 1 => s.player.queue.get(i).cloned(),
            _ => None,
        };
        let Some(entry) = next else {
            s.prepared = None;
            return engine.queue_next(None);
        };
        if s.prepared.as_ref() == Some(&entry.entry_id) {
            return;
        }
        s.prepared = Some(entry.entry_id.clone());
        engine.queue_next(None);
        let core = self.clone();
        thread::spawn(move || {
            let found = core.resolve(&entry.track, 0);
            let mut s = core.inner.lock();
            if s.prepared.as_ref() != Some(&entry.entry_id) {
                return;
            }
            match found {
                Ok((song, mut spec)) => {
                    core.swap_in(&mut s, &entry.entry_id, song);
                    spec.key = entry.entry_id;
                    engine.queue_next(Some(spec));
                }
                Err(e) => {
                    log::info!("next song not prepared: {e:#}");
                    s.prepared = None;
                }
            }
        });
    }

    fn allowed(&self, mut list: Vec<Track>) -> Vec<Track> {
        let hide = self.songs.options.lock().content.hide_explicit;
        list.retain(|t| !(hide && t.explicit));
        list
    }

    /// Autoplay: more songs like this one once the queue runs low. `start`
    /// plays the first of them, when the queue has already ended.
    fn top_up(self: &Arc<Self>, s: &mut Inner, start: bool) {
        if !start && s.player.upcoming().len() > 2 {
            return;
        }
        let Some(seed) = s.player.autoplay_seed_needed(start) else { return };
        let (core, seq) = (self.clone(), s.seq);
        thread::spawn(move || {
            let Ok(list) = core.on_youtube(&seed).and_then(|song| core.yt.radio(&song.video_id)) else { return };
            let list = core.allowed(list);
            let mut s = core.inner.lock();
            if s.player.append_radio(&seed, list, Tier::Autoplay) == 0 {
                return;
            }
            s.revision += 1;
            if start && s.seq == seq {
                let _ = core.advance(&mut s, false);
            } else if !s.loading {
                core.prepare_next(&mut s);
            }
        });
    }

    fn on_event(self: &Arc<Self>, ev: Event) {
        let mut s = self.inner.lock();
        let current = s.player.current().map(|e| e.entry_id.clone());
        match ev {
            Event::Loaded { key, .. } if Some(&key) == current.as_ref() => {
                s.retry = None;
                s.failures = 0;
                self.prepare_next(&mut s);
            }
            Event::Advanced { key } => {
                let Some(i) = s.player.queue.iter().position(|e| e.entry_id == key) else { return };
                s.player.started(i);
                s.revision += 1;
                s.start_sec = 0.0;
                s.prepared = None;
                self.prepare_next(&mut s);
                self.top_up(&mut s, false);
                self.find_album(&mut s);
            }
            Event::Ended { key } if Some(&key) == current.as_ref() => {
                let _ = self.advance(&mut s, true);
            }
            Event::Error { key, message } => {
                if Some(&key) == current.as_ref() {
                    let seq = s.seq;
                    s.start_sec = self.position(&s);
                    drop(s);
                    self.failed(seq, message);
                } else if s.prepared.as_ref() == Some(&key) {
                    s.prepared = None;
                    // Not the broken one: it's found again when its turn comes.
                    if let Some(e) = self.engine.lock().as_ref() {
                        e.queue_next(None);
                    }
                }
            }
            _ => {}
        }
    }

    /// The current song can't play: another try from where it was if YouTube
    /// refused the stream or the connection changed under it, else the next
    /// song, unless it's the connection that is gone.
    fn failed(self: &Arc<Self>, seq: u64, message: String) {
        let refused = message.contains("status 403") || message.contains("status 401");
        let online = refused || providers::http::online();
        let mut s = self.inner.lock();
        if s.seq != seq {
            return;
        }
        let Some(entry) = s.player.current().cloned() else { return };
        let tries = s.retry.as_ref().filter(|(id, _)| *id == entry.entry_id).map_or(0, |(_, n)| *n);
        let lost = online && providers::http::connection_lost(&message);
        if (refused || lost) && tries < providers::http::MAX_TRIES as usize {
            s.retry = Some((entry.entry_id, tries + 1));
            if refused {
                self.yt.renew_player_visitor();
            } else {
                s.loading = true;
                drop(s);
                thread::sleep(Duration::from_secs(1));
                s = self.inner.lock();
                if s.seq != seq {
                    return;
                }
            }
            let at = s.start_sec;
            return self.load(&mut s, at);
        }
        log::warn!("{} can't play: {message}", entry.track.video_id);
        if let Some(e) = self.engine.lock().as_ref() {
            e.stop();
        }
        s.loading = false;
        s.failures += 1;
        s.error = Some(if lost { "The connection keeps dropping.".into() } else if online { message } else { "You're offline. Press play once your connection is back.".into() });
        if online && s.want_play && s.failures < MAX_FAILURES && matches!(s.player.plan_next(false), NextPlan::Index(_)) {
            let _ = self.advance(&mut s, false);
        } else if let Some(e) = self.engine.lock().as_ref() {
            e.run_output(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn wait(core: &Arc<Core>, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + Duration::from_secs(25);
        loop {
            let v = core.state();
            if ok(&v) {
                return v;
            }
            assert!(Instant::now() < until, "timed out waiting for {what}: {v}");
            thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn the_next_run_starts_where_this_one_was_left() {
        let source = QueueSource { title: "Test".into(), kind: state::queue::SourceType::Search, id: None };
        let core = crate::songs::tests::core();
        let tracks = ["a", "b", "c"].map(crate::songs::tests::track);
        core.inner.lock().player.play_tracks(&tracks, 1, source);
        {
            let mut s = core.inner.lock();
            s.player.started(1);
            s.revision += 1;
        }
        core.seek(42.0).unwrap();
        let left = core.state();
        *core.inner.lock() = Inner::default();
        assert_eq!(core.state()["status"], "idle");
        core.restore();
        let back = core.state();
        assert_eq!((&back["track"], &back["entry_id"], &back["position"]), (&left["track"], &left["entry_id"], &json!(42.0)));
        assert_eq!(core.queue()["entries"].as_array().unwrap().len(), 3);
    }

    /// The engine alone, on a silent file: run in the iPhone simulator, where
    /// YouTube refuses GitHub's network.
    #[test]
    #[ignore = "needs an audio output"]
    fn sound_output_runs() {
        const RATE: u32 = 44_100;
        let bytes = RATE * 2 * 5;
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1u16, 1].map(u16::to_le_bytes).concat());
        wav.extend([RATE, RATE * 2].map(u32::to_le_bytes).concat());
        wav.extend([2u16, 16].map(u16::to_le_bytes).concat());
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        wav.resize(44 + bytes as usize, 0);
        let path = std::env::temp_dir().join(format!("anora-silence-{}.wav", std::process::id()));
        std::fs::write(&path, wav).unwrap();
        let engine = Engine::new(None).unwrap();
        engine.load(TrackSpec { key: "a".into(), media: Media::File(path.clone()), start_sec: 0.0, loudness_db: None, duration_hint: None }, true);
        let until = Instant::now() + Duration::from_secs(10);
        while engine.snapshot().position_sec < 1.0 {
            assert!(Instant::now() < until, "no sound was drawn: {:?}", engine.snapshot());
            thread::sleep(Duration::from_millis(50));
        }
        // At rest nothing is drawn, and it goes on where it was.
        engine.run_output(false);
        thread::sleep(Duration::from_millis(400));
        let rested = engine.snapshot().position_sec;
        thread::sleep(Duration::from_millis(400));
        assert_eq!(engine.snapshot().position_sec, rested, "the output ran on");
        engine.run_output(true);
        let until = Instant::now() + Duration::from_secs(5);
        while engine.snapshot().position_sec < rested + 0.5 {
            assert!(Instant::now() < until, "the output didn't come back: {:?}", engine.snapshot());
            thread::sleep(Duration::from_millis(50));
        }
        engine.stop();
        let _ = std::fs::remove_file(path);
    }

    /// Plays from YouTube, silently: `cargo test -p mobile -- --ignored`.
    #[test]
    #[ignore = "needs the internet and an audio output"]
    fn plays_skips_seeks_and_advances() {
        let core = Arc::new(Core::default());
        core.engine().unwrap().set_volume(0.0);
        let songs = core.yt.search("let down radiohead", Some(providers::youtube::SearchFilter::Songs)).unwrap().songs;
        let tracks: Vec<Track> = songs.iter().filter_map(|i| i.as_track()).take(3).collect();
        assert_eq!(tracks.len(), 3);
        let source = QueueSource { title: "Test".into(), kind: state::queue::SourceType::Search, id: None };
        let playing = |v: &Value| v["status"] == "playing" && v["position"].as_f64().unwrap() > 0.5;

        core.play_tracks(&tracks, 0, source, None).unwrap();
        let first = wait(&core, "the first song", playing);
        core.pause();
        wait(&core, "the pause", |v| v["status"] == "paused");
        core.play().unwrap();
        core.next().unwrap();
        let second = wait(&core, "the second song", |v| playing(v) && v["entry_id"] != first["entry_id"]);
        // Near its end the next song takes over by itself.
        core.seek(second["duration"].as_f64().unwrap() - 4.0).unwrap();
        wait(&core, "the third song", |v| playing(v) && v["entry_id"] != second["entry_id"] && v["entry_id"] != first["entry_id"]);
        // After an interruption it carries on from the same place.
        core.seek(60.0).unwrap();
        wait(&core, "the seek", |v| playing(v) && v["position"].as_f64().unwrap() > 60.0);
        core.reopen_output(true).unwrap();
        let v = wait(&core, "the new output", playing);
        assert!(v["position"].as_f64().unwrap() > 59.5, "{v}");
        // A connection cut by a VPN or another network: the same song, from there.
        let key = v["entry_id"].as_str().unwrap().to_string();
        let message = "the audio couldn't be fetched (os error 10053)".into();
        core.on_event(Event::Error { key, message });
        let again = wait(&core, "the reconnection", playing);
        assert!(again["entry_id"] == v["entry_id"] && again["position"].as_f64().unwrap() > 59.5, "{again}");
        // The last song ends the queue; Play starts it over.
        core.edit(|p| {
            p.set_autoplay(false);
            p.queue.truncate(p.index as usize + 1);
        });
        core.seek(v["duration"].as_f64().unwrap() - 2.0).unwrap();
        wait(&core, "the end", |v| v["status"] == "paused" && v["position"] == 0.0);
        core.play().unwrap();
        let v = wait(&core, "the last song again", playing);
        assert!(v["position"].as_f64().unwrap() < 10.0, "{v}");
        core.edit(|p| p.set_autoplay(true));
        wait(&core, "autoplay", |_| core.queue()["entries"].as_array().unwrap().len() > 3);
        core.pause();
    }
}
