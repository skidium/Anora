//! Phones on the same Wi-Fi: they show and control what plays here, and the
//! music moves between them and this computer. The phone's side is in
//! `mobile/src/remote.rs`.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use model::Track;
use remote::{Friend, Host, HostEvent, Me};
use serde::Deserialize;
use serde_json::{Value, json};
use state::RepeatMode;
use state::player::{Handoff, OTHERS_FILE, PlayerState, PlayerStatus, described, elsewhere};
use state::queue::QueueSource;
use storage::{Database, Secrets};

use crate::app::Anora;
use crate::sharing::Shares;
use crate::views::dialogs::DialogRequest;

const KEY_ME: &str = "remote.me";
const KEY_PHONES: &str = "remote.phones";
/// A phone hears from this computer at least this often.
const BEAT: Duration = Duration::from_secs(2);

/// What a phone may ask for, written as its own engine takes it.
#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum Order {
    PlayTracks { tracks: Vec<Track>, start: usize, source: QueueSource, #[serde(default)] shuffle: Option<bool> },
    PlayTrack { track: Track, source: QueueSource },
    Radio { track: Track },
    Enqueue { tracks: Vec<Track>, next: bool },
    Play,
    Pause,
    Next,
    Back,
    Seek { to: f64 },
    Jump { index: usize },
    Remove { index: usize },
    Move { from: usize, to: usize },
    Shuffle,
    Repeat,
    Autoplay { on: bool },
    Volume { to: f32 },
}

pub struct Phone {
    pub me: Me,
    state: Value,
    /// The song it plays or paused.
    pub track: Option<Track>,
    heard: Instant,
}

impl Phone {
    pub fn is_playing(&self) -> bool {
        self.state["want_play"] == true
    }

    fn hear(&mut self, state: Value) {
        self.track = serde_json::from_value(state["track"].clone()).ok();
        (self.state, self.heard) = (state, Instant::now());
    }

    pub fn loading(&self) -> bool {
        self.state["status"] == "loading"
    }

    /// None on a phone whose Anora only takes play, pause and skips.
    pub fn shuffle(&self) -> Option<bool> {
        self.state["shuffle"].as_bool()
    }

    pub fn repeat(&self) -> RepeatMode {
        serde_json::from_value(self.state["repeat"].clone()).unwrap_or_default()
    }

    pub fn duration(&self) -> f64 {
        let known = self.state["duration"].as_f64().filter(|d| *d > 0.0);
        known.or_else(|| self.track.as_ref()?.duration_sec.map(f64::from)).unwrap_or(0.0)
    }

    /// Where its song is now: the last word from it, carried forward.
    pub fn position(&self) -> f64 {
        let told = self.state["position"].as_f64().unwrap_or(0.0);
        if self.state["status"] != "playing" {
            return told;
        }
        let now = told + self.heard.elapsed().as_secs_f64();
        if self.duration() > 0.0 { now.min(self.duration()) } else { now }
    }

    /// Shows what a button does before the phone has answered.
    fn expect(&mut self, order: &Value) {
        let position = self.position();
        match order["cmd"].as_str() {
            Some("play") => self.state["want_play"] = json!(true),
            Some("pause") => {
                self.state["want_play"] = json!(false);
                self.state["status"] = json!("paused");
            }
            Some("shuffle") => self.state["shuffle"] = json!(self.shuffle() != Some(true)),
            Some("repeat") => self.state["repeat"] = json!(self.repeat().cycled()),
            _ => {}
        }
        self.state["position"] = if order["cmd"] == "seek" { order["to"].clone() } else { json!(position) };
        self.heard = Instant::now();
    }
}

#[derive(Default)]
pub struct Remote {
    host: Option<Arc<Host>>,
    events: Option<mpsc::Receiver<HostEvent>>,
    out: Option<mpsc::Sender<(String, Value)>>,
    pub paired: Vec<Friend>,
    pub near: Vec<Phone>,
    /// The phone the player bar shows and controls.
    shown: Option<String>,
    /// The bar was turned back to this computer, until a phone starts playing.
    stay_here: bool,
    /// The Add a Phone window is open.
    pub adding: bool,
    told: Told,
    /// The songs of On This Computer that phones may play.
    shares: Option<Arc<Shares>>,
}

/// What the phones were last told.
#[derive(Default)]
struct Told {
    key: Value,
    queue: Option<u64>,
    revision: u64,
    position: f64,
    at: Option<Instant>,
}

impl Remote {
    /// The phone that waits to be let in.
    pub fn asking(&self) -> Option<Me> {
        self.host.as_ref()?.asking()
    }

    pub fn answer(&self, phone: &Me, yes: bool) {
        if let Some(host) = &self.host {
            host.answer(phone, yes);
        }
    }

    pub fn active(&self) -> bool {
        self.near.iter().any(|p| p.is_playing())
    }

    pub fn sharing(&self) -> bool {
        self.shares.as_ref().is_some_and(|s| s.on())
    }

    /// A song as the phones get it.
    fn outward(&self, track: &Track) -> Track {
        elsewhere(&self.shares.as_ref().map_or_else(|| track.clone(), |s| s.outward(track)))
    }

    /// Songs a phone asked for. Whatever it sends, no file of this computer is opened by its path.
    fn inward(&self, db: &Database, tracks: &[Track]) -> Vec<Track> {
        let files = tracks.iter().any(|t| t.video_id.starts_with(OTHERS_FILE)).then(|| library::LocalIndex::new(db));
        tracks.iter().map(|t| self.shares.as_ref().and_then(|s| s.inward(t)).unwrap_or_else(|| own_file(files.as_ref(), elsewhere(t)))).collect()
    }

    fn hand_over(&self, player: &PlayerState, position: f64, play: bool) -> Option<Handoff> {
        player.hand_over(position, play, |t| described(&self.outward(t)).or_else(|| described(t)))
    }

    fn send(&self, phone: &str, message: Value) {
        if let Some(out) = &self.out {
            let _ = out.send((phone.into(), message));
        }
    }
}

/// A phone's own file as this computer's file of the same song, any other song as it is.
/// It keeps the phone's id, so the phone recognises the song it sent.
fn own_file(files: Option<&library::LocalIndex>, track: Track) -> Track {
    files.filter(|_| track.video_id.starts_with(OTHERS_FILE)).and_then(|f| f.find_track(&track)).map(|found| Track { video_id: track.video_id.clone(), ..found }).unwrap_or(track)
}

fn computer_name() -> String {
    let named = std::env::var("COMPUTERNAME").ok().or_else(|| {
        let out = std::process::Command::new("hostname").output().ok()?;
        String::from_utf8(out.stdout).ok()
    });
    named.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Computer".into())
}

fn listen(db: Arc<Database>) -> anyhow::Result<Remote> {
    let id = match Secrets.get(KEY_ME) {
        Some(id) => id,
        None => {
            let id = remote::new_id();
            Secrets.set(KEY_ME, &id)?;
            id
        }
    };
    let paired: Vec<Friend> = Secrets.get_json(KEY_PHONES).unwrap_or_default();
    let (tx, events) = mpsc::channel();
    let shares = Arc::new(Shares::new(db, id.clone()));
    let shared = shares.clone();
    let host = Host::start(Me { id, name: computer_name() }, paired.clone(), move |e| {
        let _ = tx.send(e);
    }, move |question| shared.answer(question))?;
    // A phone that stops reading must not hold up the window.
    let (out, letters) = mpsc::channel::<(String, Value)>();
    let post = host.clone();
    std::thread::Builder::new().name("remote-post".into()).spawn(move || {
        for (phone, message) in letters {
            post.send(&phone, &message);
        }
    })?;
    Ok(Remote { host: Some(host), events: Some(events), out: Some(out), paired, shares: Some(shares), ..Default::default() })
}

impl Anora {
    /// Listens for phones, if the listener turned that on.
    pub fn start_remote(&mut self) {
        if !self.settings.desktop.phone_control || self.remote.host.is_some() {
            return;
        }
        match listen(self.db.clone()) {
            Ok(remote) => self.remote = remote,
            Err(e) => self.toast_error(format!("Phones can't connect: {e:#}")),
        }
    }

    fn add_phone(&mut self, cx: &mut Context<Self>) {
        self.update_settings(cx, |s| s.desktop.phone_control = true);
        self.start_remote();
        if self.remote.host.is_some() {
            self.show_adding();
        }
    }

    /// Lets paired phones play the songs of On This Computer, or stops that.
    pub fn toggle_sharing(&mut self, cx: &mut Context<Self>) {
        if let Some(shares) = self.remote.shares.as_ref().filter(|s| s.on()) {
            shares.stop();
            self.toast("Your phone can't play these songs any more");
        } else {
            self.update_settings(cx, |s| s.desktop.phone_control = true);
            self.start_remote();
            // Without one, the reason is already on screen.
            let Some(shares) = &self.remote.shares else { return };
            if let Err(e) = shares.start() {
                return self.toast_error(format!("Sharing didn't start: {e:#}"));
            }
            if self.remote.paired.is_empty() {
                self.show_adding();
            } else {
                self.toast("Open Library, then Shared Files, on your phone");
            }
        }
        // The queue on the phones gains or loses these songs.
        self.remote.told.queue = None;
        cx.notify();
    }

    /// The Add a Phone window closes, with a word for the phone it asked about.
    pub fn answer_phone(&mut self, phone: Option<&Me>, yes: bool) {
        self.remote.adding = false;
        if let Some(phone) = phone {
            self.remote.answer(phone, yes);
        }
    }

    fn show_adding(&mut self) {
        if !std::mem::replace(&mut self.remote.adding, true) {
            self.dialog = Some(DialogRequest::AddPhone);
        }
    }

    fn stop_remote(&mut self, cx: &mut Context<Self>) {
        self.update_settings(cx, |s| s.desktop.phone_control = false);
        if let Some(host) = std::mem::take(&mut self.remote).host {
            host.stop();
        }
    }

    /// Called from the ticker: does what the phones ask and tells them what plays.
    pub fn poll_remote(&mut self, cx: &mut Context<Self>) {
        let events: Vec<_> = self.remote.events.iter().flat_map(|e| e.try_iter()).collect();
        for event in events {
            match event {
                HostEvent::Friends(friends) => {
                    if let Err(e) = Secrets.set_json(KEY_PHONES, &friends) {
                        self.toast_error(format!("The phone couldn't be kept: {e:#}"));
                    }
                    if let Some(phone) = friends.last() {
                        self.toast(format!("{} can now control Anora", phone.name));
                    }
                    self.remote.paired = friends;
                }
                HostEvent::Asking if self.remote.asking().is_some() => self.show_adding(),
                HostEvent::Asking => {}
                HostEvent::Here(me) => {
                    self.remote.near.retain(|p| p.me.id != me.id);
                    self.remote.near.push(Phone { me, state: Value::Null, track: None, heard: Instant::now() });
                    self.remote.told = Told { revision: self.remote.told.revision, ..Default::default() };
                }
                HostEvent::Gone(id) => self.remote.near.retain(|p| p.me.id != id),
                HostEvent::Message(id, message) => self.hear_phone(&id, message, cx),
            }
            cx.notify();
        }
        self.choose_shown(cx);
        self.tell_phones();
    }

    /// The bar follows a phone that plays while nothing plays here, and keeps it when it pauses.
    fn choose_shown(&mut self, cx: &mut Context<Self>) {
        let playing_here = self.is_playing();
        let r = &mut self.remote;
        let shown = if playing_here || r.stay_here {
            None
        } else {
            let kept = r.near.iter().find(|p| p.track.is_some() && Some(&p.me.id) == r.shown.as_ref());
            kept.or_else(|| r.near.iter().find(|p| p.track.is_some() && p.is_playing())).map(|p| p.me.id.clone())
        };
        if shown != r.shown {
            r.shown = shown;
            cx.notify();
        }
        // Its seek line moves between its reports.
        let Some(phone) = self.phone_shown().filter(|p| p.is_playing()) else { return };
        let (at, d) = (phone.position(), phone.duration());
        let drawn = (at as u64, if d > 0.0 { (at / d * 1600.0) as u32 } else { 0 });
        if drawn != self.playhead_drawn {
            self.playhead_drawn = drawn;
            self.notify_playhead(cx);
        }
    }

    /// The phone the player bar shows. Full screen is always this computer's music.
    pub fn phone_shown(&self) -> Option<&Phone> {
        let id = self.remote.shown.as_ref().filter(|_| self.full_screen.is_none())?;
        self.remote.near.iter().find(|p| p.me.id == *id)
    }

    /// Sends a button to the phone the bar shows; false when the bar shows this computer.
    fn order_phone(&mut self, order: Value, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.phone_shown().map(|p| p.me.id.clone()) else { return false };
        if let Some(phone) = self.remote.near.iter_mut().find(|p| p.me.id == id) {
            phone.expect(&order);
        }
        self.remote.send(&id, json!({ "do": order }));
        cx.notify();
        true
    }

    // The buttons of the player bar, the media keys and the tray: for the phone
    // the bar shows, else for this computer.

    pub fn press_play_pause(&mut self, cx: &mut Context<Self>) {
        let cmd = if self.phone_shown().is_some_and(|p| p.is_playing()) { "pause" } else { "play" };
        if !self.order_phone(json!({ "cmd": cmd }), cx) {
            self.play_pause(cx);
        }
    }

    pub fn press_next(&mut self, cx: &mut Context<Self>) {
        if self.order_phone(json!({ "cmd": "next" }), cx) { self.pulses.next += 1 } else { self.next(cx) }
    }

    pub fn press_previous(&mut self, cx: &mut Context<Self>) {
        if self.order_phone(json!({ "cmd": "back" }), cx) { self.pulses.prev += 1 } else { self.previous(cx) }
    }

    pub fn press_shuffle(&mut self, cx: &mut Context<Self>) {
        if self.order_phone(json!({ "cmd": "shuffle" }), cx) { self.pulses.shuffle += 1 } else { self.toggle_shuffle(cx) }
    }

    pub fn press_repeat(&mut self, cx: &mut Context<Self>) {
        if self.order_phone(json!({ "cmd": "repeat" }), cx) { self.pulses.repeat += 1 } else { self.cycle_repeat(cx) }
    }

    pub fn press_seek(&mut self, to: f64, cx: &mut Context<Self>) {
        if !self.order_phone(json!({ "cmd": "seek", "to": to.max(0.0) }), cx) {
            self.seek(to, cx);
        }
    }

    /// Position and length of the song the bar shows.
    pub fn bar_time(&self) -> (f64, f64) {
        self.phone_shown().map_or_else(|| (self.playhead(), self.duration()), |p| (p.position(), p.duration()))
    }

    fn hear_phone(&mut self, id: &str, mut message: Value, cx: &mut Context<Self>) {
        if let Some(state) = message.get_mut("state") {
            if let Some(phone) = self.remote.near.iter_mut().find(|p| p.me.id == id) {
                let was_playing = phone.is_playing();
                phone.hear(state.take());
                if phone.is_playing() && !was_playing {
                    self.remote.stay_here = false;
                }
            }
        } else if let Some(order) = message.get_mut("do") {
            match serde_json::from_value(order.take()) {
                Ok(order) => self.carry_out(order, cx),
                Err(e) => log::info!("a phone asked for something unknown: {e}"),
            }
        } else if message.get("take").is_some() {
            let hand = self.remote.hand_over(&self.player, self.position(), self.is_playing());
            if hand.is_some() && self.is_playing() {
                self.play_pause(cx);
            }
            self.remote.send(id, json!({ "hand": hand }));
        } else if let Some(hand) = message.get_mut("hand") {
            match serde_json::from_value::<Handoff>(hand.take()) {
                Ok(mut hand) => {
                    let tracks: Vec<Track> = hand.queue.iter().map(|e| e.track.clone()).collect();
                    for (entry, track) in hand.queue.iter_mut().zip(self.remote.inward(&self.db, &tracks)) {
                        entry.track = track;
                    }
                    self.player.take_over(&hand);
                    self.remote.stay_here = true;
                    self.load_current(hand.play, hand.position, cx);
                    self.on_track_started(cx);
                }
                Err(_) => self.toast("That song is only on the phone"),
            }
        }
    }

    fn carry_out(&mut self, order: Order, cx: &mut Context<Self>) {
        let safe = |this: &Self, list: Vec<Track>| this.remote.inward(&this.db, &list);
        let safe_one = |this: &Self, track: Track| safe(this, vec![track]).remove(0);
        let requeued = |this: &mut Self, cx: &mut Context<Self>| {
            this.prepared_next = None;
            this.prepare_next(cx);
        };
        match order {
            Order::PlayTracks { tracks, start, source, shuffle } => {
                if let Some(on) = shuffle.filter(|on| *on != self.player.shuffle) {
                    self.player.shuffle = on;
                    self.update_settings(cx, |s| s.playback.shuffle = on);
                }
                self.play_list(&safe(self, tracks), start, source, cx);
            }
            Order::PlayTrack { track, source } => {
                let at = self.player.play_track(safe_one(self, track), source);
                self.begin(at, true, cx);
            }
            Order::Radio { track } => self.start_radio(safe_one(self, track), cx),
            Order::Enqueue { tracks, next } => {
                let first = self.player.current().is_none();
                self.player.insert_user(&safe(self, tracks), None, next);
                if first && !self.player.queue.is_empty() { self.begin(0, true, cx) } else { requeued(self, cx) }
            }
            Order::Play if !self.is_playing() => self.play_pause(cx),
            Order::Pause if self.is_playing() => self.play_pause(cx),
            Order::Play | Order::Pause => {}
            Order::Next => self.next(cx),
            Order::Back => self.previous(cx),
            Order::Seek { to } if to.is_finite() => self.seek(to, cx),
            Order::Seek { .. } => {}
            Order::Jump { index } => self.jump_to(index, cx),
            Order::Remove { index } => {
                self.player.remove_at(index);
                requeued(self, cx);
            }
            Order::Move { from, to } => {
                self.player.move_entry(from, to);
                requeued(self, cx);
            }
            Order::Shuffle => self.toggle_shuffle(cx),
            Order::Repeat => self.cycle_repeat(cx),
            Order::Autoplay { on } => {
                self.player.set_autoplay(on);
                self.update_settings(cx, |s| s.playback.autoplay = on);
                requeued(self, cx);
            }
            Order::Volume { to } if to.is_finite() => self.set_volume(to.clamp(0.0, 1.0), cx),
            Order::Volume { .. } => {}
        }
    }

    fn tell_phones(&mut self) {
        if self.remote.near.is_empty() {
            return;
        }
        let mut hash = DefaultHasher::new();
        self.player.index.hash(&mut hash);
        for e in &self.player.queue {
            (&e.entry_id, &e.track.video_id, e.track.album.is_some()).hash(&mut hash);
        }
        let queue = hash.finish();
        let new_queue = self.remote.told.queue != Some(queue);
        if new_queue {
            self.remote.told.queue = Some(queue);
            self.remote.told.revision += 1;
        }
        let status = match self.player.status {
            PlayerStatus::Idle => "idle",
            PlayerStatus::Loading | PlayerStatus::Buffering => "loading",
            PlayerStatus::Playing => "playing",
            PlayerStatus::Paused => "paused",
            PlayerStatus::Error => "error",
        };
        let playback = &self.settings.playback;
        let (speed, volume) = (playback.speed, if playback.muted { 0.0 } else { playback.volume });
        let current = self.player.current();
        let key = json!([status, current.map(|e| &e.entry_id), self.remote.told.revision, self.player.shuffle, self.player.repeat, self.player.autoplay, volume, speed]);
        let (position, told) = (self.position(), &self.remote.told);
        let passed = told.at.map_or(Duration::MAX, |at| at.elapsed());
        let expected = told.position + if status == "playing" { passed.as_secs_f64().min(3.0) * speed as f64 } else { 0.0 };
        // A jump in the song, or the drift of a slow start: told at once, so the seek bar follows.
        if key == told.key && passed < BEAT && (position - expected).abs() < 0.25 {
            return;
        }
        let state = json!({ "state": {
            "status": status, "want_play": self.is_playing(), "error": self.player.error,
            "entry_id": current.map(|e| &e.entry_id), "track": current.map(|e| self.remote.outward(&e.track)),
            "position": position, "duration": Some(self.duration()).filter(|d| *d > 0.0),
            "shuffle": self.player.shuffle, "repeat": self.player.repeat, "autoplay": self.player.autoplay,
            "revision": told.revision, "volume": volume, "speed": speed,
        } });
        let entries = new_queue.then(|| {
            let mut entries = self.player.queue.clone();
            entries.iter_mut().for_each(|e| e.track = self.remote.outward(&e.track));
            json!({ "queue": { "index": self.player.index, "entries": entries } })
        });
        for phone in &self.remote.near {
            // First, so the new revision never shows the old queue.
            if let Some(entries) = &entries {
                self.remote.send(&phone.me.id, entries.clone());
            }
            self.remote.send(&phone.me.id, state.clone());
        }
        let told = &mut self.remote.told;
        (told.key, told.position, told.at) = (key, position, Some(Instant::now()));
    }
}

/// The devices button's menu in the player bar.
pub fn devices_menu(menu: PopupMenu, weak: WeakEntity<Anora>, cx: &App) -> PopupMenu {
    let Some(app) = weak.upgrade() else { return menu };
    let a = app.read(cx);
    let act = |label: String, f: Box<dyn Fn(&mut Anora, &mut Context<Anora>)>| {
        let w = weak.clone();
        PopupMenuItem::new(label).on_click(move |_, _, cx| {
            let _ = w.update(cx, |this, cx| {
                f(this, cx);
                cx.notify();
            });
        })
    };
    let mut m = menu;
    for phone in &a.remote.near {
        let id = phone.me.id.clone();
        let playing = phone.is_playing();
        if phone.track.is_some() {
            m = m.label(format!("{} {}", if playing { "Playing on" } else { "Paused on" }, phone.me.name));
        }
        if a.remote.shown.as_ref() == Some(&id) {
            m = m.item(act("Control This Computer".into(), Box::new(|a, _| a.remote.stay_here = true)));
        } else if phone.track.is_some() && !a.is_playing() {
            let id = id.clone();
            m = m.item(act(format!("Control {}", phone.me.name), Box::new(move |a, _| {
                a.remote.stay_here = false;
                a.remote.shown = Some(id.clone());
            })));
        }
        if playing {
            m = m.item(act("Play Here".into(), Box::new(move |a, _| a.remote.send(&id, json!({ "take": true })))));
        } else if a.player.current().is_some() {
            if phone.track.is_none() {
                m = m.label(format!("{} is connected", phone.me.name));
            }
            m = m.item(act(format!("Play on {}", phone.me.name), Box::new(move |a, cx| {
                match a.remote.hand_over(&a.player, a.position(), a.is_playing()) {
                    Some(mut hand) => {
                        hand.play = true;
                        if a.is_playing() {
                            a.play_pause(cx);
                        }
                        a.remote.send(&id, json!({ "hand": hand }));
                    }
                    None => a.toast("This song is only on this computer"),
                }
            })));
        } else if phone.track.is_none() {
            m = m.label(format!("{} is connected", phone.me.name));
        }
        m = m.separator();
    }
    if a.remote.near.is_empty() {
        m = m.label(if a.remote.paired.is_empty() { "Control the music here from your phone" } else { "No phone is connected. Open Anora on it." }).separator();
    }
    m = m.item(act("Add a Phone…".into(), Box::new(|a, cx| a.add_phone(cx))));
    for phone in &a.remote.paired {
        let id = phone.id.clone();
        m = m.item(act(format!("Forget {}", phone.name), Box::new(move |a, _| {
            if let Some(host) = &a.remote.host {
                a.remote.paired = host.forget(&id);
                let _ = Secrets.set_json(KEY_PHONES, &a.remote.paired);
            }
        })));
    }
    if a.remote.host.is_some() {
        m = m.item(act("Turn Off Phone Control".into(), Box::new(|a, cx| a.stop_remote(cx))));
    }
    m
}

#[cfg(test)]
mod tests {
    use super::{Order, Track, json, own_file};

    #[test]
    fn plays_its_own_file_of_a_phones_file() {
        let db = storage::Database::open(&std::env::temp_dir().join(format!("anora-own-file-{}.db", std::process::id()))).unwrap();
        db.upsert_local(&serde_json::from_value(json!({ "path": "C:/song.flac", "title": "Song", "artist": "Someone", "duration_sec": 180, "modified": 0 })).unwrap()).unwrap();
        let files = library::LocalIndex::new(&db);
        let asked = |id: &str, title: &str| -> Track { serde_json::from_value(json!({ "video_id": id, "title": title, "artists": [{ "name": "Someone" }], "duration_sec": 181, "explicit": false })).unwrap() };
        let played = |t| own_file(Some(&files), t);
        let found = played(asked("spotify:file:1", "Song"));
        assert_eq!((found.video_id.as_str(), found.local_path.as_deref()), ("spotify:file:1", Some("C:/song.flac")));
        assert_eq!(played(asked("spotify:file:2", "Other")).video_id, "spotify:file:2", "YouTube Music has it instead");
        assert!(played(asked("dQw4w9WgXcQ", "Song")).local_path.is_none());
    }

    #[test]
    fn understands_what_the_phone_asks() {
        let track = json!({ "video_id": "a", "title": "A", "artists": [], "explicit": false });
        let source = json!({ "title": "T", "kind": state::queue::SourceType::Search, "id": null });
        for order in [
            json!({ "cmd": "play_tracks", "tracks": [track], "start": 0, "source": source, "shuffle": true }),
            json!({ "cmd": "play_track", "track": track, "source": source, "start": 0 }),
            json!({ "cmd": "enqueue", "tracks": [track], "start": 0, "next": true }),
            json!({ "cmd": "seek", "to": 12.5 }),
            json!({ "cmd": "move", "from": 2, "to": 1 }),
            json!({ "cmd": "shuffle" }),
            json!({ "cmd": "volume", "to": 0.4 }),
        ] {
            assert!(serde_json::from_value::<Order>(order.clone()).is_ok(), "{order}");
        }
    }
}
