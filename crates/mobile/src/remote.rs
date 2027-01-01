//! Music on a computer of the same Wi-Fi: this phone shows it and controls it,
//! and the music moves from one to the other. The computer's side is in
//! `ui/src/remote.rs`.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use model::Track;
use parking_lot::Mutex;
use remote::{Files, Found, Friend, Me, Sender};
use serde_json::{Value, json};
use state::player::{Handoff, described};
use storage::Secrets;

use crate::player::Core;

const KEY_ME: &str = "remote.me";
const KEY_COMPUTERS: &str = "remote.computers";
/// The computer hears from this phone at least this often.
const BEAT: Duration = Duration::from_secs(2);
/// A computer stays on screen this long while the connection comes back.
const PATIENCE: Duration = Duration::from_secs(6);
const ONLY_HERE: &str = "This song is only on your phone. Switch the music to your phone to play it.";

struct Computer {
    friend: Friend,
    sender: Option<Arc<Sender>>,
    /// Its player as it last told, and when that was.
    state: Value,
    at: Instant,
    queue: Value,
    lost: Instant,
}

#[derive(Default)]
struct Inside {
    me: Option<Me>,
    friends: Vec<Friend>,
    /// Computers that have forgotten this phone.
    refused: Vec<String>,
    found: Vec<Found>,
    computer: Option<Computer>,
    /// The one the listener chose, tried before the others.
    chosen: Option<String>,
    /// The app shows the computer's player, not this phone's.
    controlling: bool,
    awake: bool,
    link: Option<Thread>,
    /// Whether the music that was asked for came, or can't leave the computer.
    came: Option<bool>,
    /// What the app last saw, and the revision it was given for that.
    shown: (Option<String>, u64, u64),
}

#[derive(Default)]
pub struct Remote(Mutex<Inside>);

impl Inside {
    fn controlled(&self) -> Option<&Computer> {
        self.computer.as_ref().filter(|c| self.controlling && (c.sender.is_some() || c.lost.elapsed() < PATIENCE))
    }

    fn keep(&self) {
        if let Err(e) = Secrets.set_json(KEY_COMPUTERS, &self.friends) {
            log::warn!("paired computers not kept: {e:#}");
        }
    }
}

/// The computer's state as it is by now.
fn by_now(state: &Value, passed: Duration) -> Value {
    let mut now = state.clone();
    if now["status"] == "playing" {
        let speed = now["speed"].as_f64().unwrap_or(1.0);
        let position = now["position"].as_f64().unwrap_or(0.0) + passed.as_secs_f64() * speed;
        now["position"] = json!(position.min(now["duration"].as_f64().unwrap_or(f64::MAX)));
    }
    now
}

/// A request for the player as the computer can carry it out.
fn for_computer(mut request: Value) -> Result<Value> {
    if let Some(track) = request.get("track") {
        let track: Track = serde_json::from_value(track.clone())?;
        request["track"] = json!(described(&track).context(ONLY_HERE)?);
    }
    if let Some(tracks) = request.get("tracks") {
        let tracks: Vec<Track> = serde_json::from_value(tracks.clone())?;
        let start = request["start"].as_u64().unwrap_or(0) as usize;
        if request.get("start").is_some() && tracks.get(start).is_some_and(|t| described(t).is_none()) {
            bail!(ONLY_HERE);
        }
        let before = tracks.iter().take(start).filter_map(described).count();
        let list: Vec<Track> = tracks.iter().filter_map(described).collect();
        if list.is_empty() {
            bail!(ONLY_HERE);
        }
        request["tracks"] = json!(list);
        request["start"] = json!(before);
    }
    Ok(request)
}

/// What came back, or why not.
fn ask(files: &mut Files, question: Value) -> Result<Value> {
    let answer = files.ask(&question)?;
    if let Some(e) = answer["error"].as_str() {
        bail!("{e}");
    }
    Ok(answer)
}

fn bytes(answer: &Value) -> Result<Vec<u8>> {
    Ok(STANDARD.decode(answer["bytes"].as_str().context("the computer sent nothing")?)?)
}

// ---- Songs a computer shares ---------------------------------------------------------

impl Core {
    /// A way to ask the connected computer about its files.
    /// shortcut: one computer at a time, list them all if people pair several.
    fn files(&self) -> Result<Files> {
        let (me, friend) = {
            let s = self.remote.0.lock();
            let friend = s.computer.as_ref().filter(|c| c.sender.is_some()).map(|c| c.friend.clone());
            (s.me.clone().context("not ready yet")?, friend.context("Your computer isn't connected. Open Anora on it, on the same Wi-Fi.")?)
        };
        Files::open(&me, &friend)
    }

    /// The songs the connected computer shares, or what to do to see some.
    pub fn shared(&self) -> Result<Value> {
        if self.remote.0.lock().friends.is_empty() {
            bail!("Your phone isn't paired with a computer yet. On the same Wi-Fi, open the player here, tap the devices button and choose your computer.");
        }
        let tracks = ask(&mut self.files()?, json!({ "list": true }))?["tracks"].take();
        if tracks.is_null() {
            bail!("Your computer isn't sharing songs right now. In Anora on it, open On This Computer and click Start Sharing.");
        }
        Ok(tracks)
    }

    /// A shared song as a file on this phone.
    /// shortcut: plays once the whole song is here, stream it if long recordings take too long.
    pub fn shared_song(&self, id: &str) -> Result<PathBuf> {
        static PART: AtomicU32 = AtomicU32::new(0);
        let dir = storage::cache_dir().join("shared");
        let plain = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).take(40).collect::<String>();
        let id = plain(id);
        let kept = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path());
        if let Some(path) = kept.into_iter().find(|p| p.file_stem().is_some_and(|s| s == id.as_str())) {
            return Ok(path);
        }
        std::fs::create_dir_all(&dir)?;
        let mut files = self.files()?;
        // The same song can be on its way twice, when it is next and then chosen.
        let part = dir.join(format!("{}-part", PART.fetch_add(1, Ordering::Relaxed)));
        let fetched = (|| {
            let mut out = std::fs::File::create(&part)?;
            let mut from = 0;
            loop {
                let answer = ask(&mut files, json!({ "song": id, "from": from }))?;
                let piece = bytes(&answer)?;
                std::io::Write::write_all(&mut out, &piece)?;
                from += piece.len() as u64;
                if from >= answer["size"].as_u64().unwrap_or(0) {
                    return anyhow::Ok(dir.join(format!("{id}.{}", plain(answer["kind"].as_str().unwrap_or_default()))));
                }
                if piece.is_empty() {
                    bail!("The song didn't arrive whole");
                }
            }
        })();
        let moved = fetched.and_then(|song| Ok(std::fs::rename(&part, &song).map(|()| song)?));
        match &moved {
            Ok(song) => providers::navidrome::forget_old(&dir, song),
            Err(_) => drop(std::fs::remove_file(&part)),
        }
        moved
    }

    pub fn computers_cover(&self, address: &str) -> Result<Vec<u8>> {
        bytes(&ask(&mut self.files()?, json!({ "cover": address }))?)
    }

    /// Whether the player on screen is the computer's and has this cover.
    pub fn computer_shows(&self, address: &str) -> bool {
        let s = self.remote.0.lock();
        s.controlled().is_some_and(|c| {
            c.state["track"]["thumbnail"] == address || c.queue["entries"].as_array().is_some_and(|q| q.iter().any(|e| e["track"]["thumbnail"] == address))
        })
    }
}

impl Core {
    /// The answer to a request about the player while a computer plays, else `None`.
    pub fn elsewhere(self: &Arc<Self>, request: &Value) -> Result<Option<Value>> {
        let cmd = request["cmd"].as_str().unwrap_or_default();
        let ours = ["play_tracks", "play_track", "radio", "enqueue", "play", "pause", "next", "back", "seek", "jump", "remove", "move", "shuffle", "repeat", "autoplay", "volume", "reopen_output", "queue"];
        if !ours.contains(&cmd) {
            return Ok(None);
        }
        let mut s = self.remote.0.lock();
        let Some(computer) = s.controlled() else { return Ok(None) };
        match cmd {
            "queue" => return Ok(Some(computer.queue.clone())),
            // Headphones coming and going are this phone's business.
            "reopen_output" => return Ok(Some(Value::Null)),
            _ => {}
        }
        let name = computer.friend.name.clone();
        let sender = computer.sender.clone().with_context(|| format!("Reconnecting to {name}…"))?;
        let request = for_computer(request.clone())?;
        // Shown at once; the computer's own word follows.
        if let Some(c) = s.computer.as_mut() {
            c.state = by_now(&c.state, c.at.elapsed());
            c.at = Instant::now();
            match cmd {
                "seek" => c.state["position"] = request["to"].clone(),
                "volume" => c.state["volume"] = request["to"].clone(),
                "pause" => (c.state["status"], c.state["want_play"]) = (json!("paused"), json!(false)),
                "play" => c.state["want_play"] = json!(true),
                _ => {}
            }
        }
        drop(s);
        sender.send(&json!({ "do": request })).with_context(|| format!("{name} can't be reached"))?;
        Ok(Some(Value::Null))
    }

    /// The player the app shows: this phone's, or the computer's.
    pub fn state(&self) -> Value {
        let mut now = self.here();
        let mut s = self.remote.0.lock();
        let device = s.controlled().map(|c| {
            let songs = now["songs"].take();
            now = by_now(&c.state, c.at.elapsed());
            now["songs"] = songs;
            now["device"] = json!(c.friend.name);
            c.friend.id.clone()
        });
        let revision = now["revision"].as_u64().unwrap_or(0);
        if (&s.shown.0, s.shown.1) != (&device, revision) {
            s.shown = (device, revision, s.shown.2 + 1);
        }
        now["revision"] = json!(s.shown.2);
        now
    }

    /// The app comes to the front or leaves it. `name` is what computers call this phone.
    pub fn remote_awake(self: &Arc<Self>, on: bool, name: &str) -> Result<Value> {
        let mut s = self.remote.0.lock();
        if s.me.is_none() {
            let id = match Secrets.get(KEY_ME) {
                Some(id) => id,
                None => {
                    let id = remote::new_id();
                    Secrets.set(KEY_ME, &id)?;
                    id
                }
            };
            s.me = Some(Me { id, name: name.into() });
            s.friends = Secrets.get_json(KEY_COMPUTERS).unwrap_or_default();
        }
        s.awake = on;
        if on && let Some(c) = s.computer.as_mut().filter(|c| c.sender.is_none()) {
            c.lost = Instant::now();
        }
        self.wake(&mut s)?;
        Ok(Value::Null)
    }

    /// Starts the thread that keeps the connection, once there is a computer to connect to.
    fn wake(self: &Arc<Self>, s: &mut Inside) -> Result<()> {
        if let Some(link) = &s.link {
            link.unpark();
        } else if !s.friends.is_empty() {
            let core = self.clone();
            s.link = Some(thread::Builder::new().name("remote-link".into()).spawn(move || core.keep_linked())?.thread().clone());
        }
        Ok(())
    }

    fn keep_linked(self: Arc<Self>) {
        let mut wait = Duration::from_secs(2);
        loop {
            let wanted = {
                let s = self.remote.0.lock();
                s.awake && s.friends.iter().any(|f| !s.refused.contains(&f.id))
            };
            // Playing here with the screen off, the computer still sees what plays.
            if !wanted && !self.wants() {
                thread::park();
                wait = Duration::from_secs(2);
                continue;
            }
            match self.connect() {
                Some((friend, sender, receiver)) => {
                    wait = Duration::from_secs(2);
                    self.talk(friend, sender, receiver);
                }
                None => {
                    thread::park_timeout(wait);
                    wait = (wait * 2).min(Duration::from_secs(20));
                }
            }
        }
    }

    fn connect(&self) -> Option<(Friend, Sender, remote::Receiver)> {
        let (me, friends) = {
            let s = self.remote.0.lock();
            let mut friends: Vec<Friend> = s.friends.iter().filter(|f| !s.refused.contains(&f.id)).cloned().collect();
            friends.sort_by_key(|f| s.chosen.as_ref() != Some(&f.id));
            (s.me.clone()?, friends)
        };
        // Where each was last time, then wherever they are now.
        let known = friends.iter().filter_map(|f| f.address).find_map(|a| remote::call(a, &me, &friends, false).ok());
        let (sender, receiver, friend) = known.or_else(|| {
            let found = remote::find(Duration::from_millis(1200));
            let mut link = None;
            for friend in &friends {
                let Some(at) = found.iter().find(|f| f.id == friend.id) else { continue };
                match remote::call(at.address, &me, &friends, false) {
                    Ok(l) => { link = Some(l); break }
                    Err(e) if e.is::<remote::NotPaired>() => self.remote.0.lock().refused.push(friend.id.clone()),
                    Err(e) => log::info!("{} can't be reached: {e:#}", friend.name),
                }
            }
            self.remote.0.lock().found = found;
            link
        })?;
        Some((friend, sender, receiver))
    }

    /// Stays with one computer until either side leaves.
    fn talk(self: &Arc<Self>, friend: Friend, sender: Sender, mut receiver: remote::Receiver) {
        let sender = Arc::new(sender);
        {
            let mut s = self.remote.0.lock();
            if let Some(f) = s.friends.iter_mut().find(|f| f.id == friend.id && **f != friend) {
                *f = friend.clone();
                s.keep();
            }
            // The one shown before a short break stays as it was.
            match s.computer.as_mut().filter(|c| c.friend.id == friend.id) {
                Some(c) => (c.friend, c.sender) = (friend, Some(sender.clone())),
                None => {
                    s.controlling = false;
                    s.computer = Some(Computer {
                        friend, sender: Some(sender.clone()), at: Instant::now(), queue: json!({ "index": -1, "entries": [] }), lost: Instant::now(),
                        state: json!({ "status": "idle", "want_play": false, "position": 0.0, "shuffle": false, "repeat": "off", "autoplay": true, "revision": 0 }),
                    });
                }
            }
        }
        let (core, out) = (self.clone(), sender.clone());
        let _ = thread::Builder::new().name("remote-beat".into()).spawn(move || core.beat(&out));
        while let Ok(message) = receiver.receive() {
            self.hear(&message, |answer| sender.send(answer).is_ok());
        }
        sender.close();
        if let Some(c) = self.remote.0.lock().computer.as_mut() {
            c.state = by_now(&c.state, c.at.elapsed());
            (c.sender, c.at, c.lost) = (None, Instant::now(), Instant::now());
        }
    }

    /// Tells the computer what this phone plays, until the connection ends.
    fn beat(&self, out: &Arc<Sender>) {
        let (mut told, mut at) = (Value::Null, Instant::now());
        loop {
            let mut now = self.here();
            let key = json!([now["status"], now["entry_id"], now["revision"]]);
            if key != told || at.elapsed() >= BEAT {
                if let Ok(track) = serde_json::from_value::<Track>(now["track"].take()) {
                    now["track"] = json!(state::player::elsewhere(&track));
                }
                if out.send(&json!({ "state": now })).is_err() {
                    return;
                }
                (told, at) = (key, Instant::now());
            }
            if !self.remote.0.lock().awake && !self.wants() {
                return out.close();
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    fn hear(self: &Arc<Self>, message: &Value, answer: impl Fn(&Value) -> bool) {
        if let Some(state) = message.get("state") {
            let quiet = !self.wants();
            let mut s = self.remote.0.lock();
            if state["want_play"] == true && quiet {
                s.controlling = true;
            }
            if let Some(c) = s.computer.as_mut() {
                (c.state, c.at) = (state.clone(), Instant::now());
            }
        } else if let Some(queue) = message.get("queue") {
            if let Some(c) = self.remote.0.lock().computer.as_mut() {
                c.queue = queue.clone();
            }
        } else if message.get("take").is_some() {
            let hand = self.hand_over();
            if answer(&json!({ "hand": hand })) && hand.is_some() {
                self.pause();
            }
        } else if let Some(order) = message["do"]["cmd"].as_str() {
            if let Err(e) = self.obey(order, message["do"]["to"].as_f64()) {
                log::info!("the computer's {order} didn't work: {e:#}");
            }
        } else if let Some(hand) = message.get("hand") {
            let hand = serde_json::from_value::<Option<Handoff>>(hand.clone()).ok().flatten();
            let mut s = self.remote.0.lock();
            s.came = Some(hand.is_some());
            if hand.is_some() {
                s.controlling = false;
            }
            drop(s);
            if let Some(hand) = hand {
                self.take_over(&hand);
            }
        }
    }

    // ---- The list of devices ---------------------------------------------------------

    pub fn devices(&self, look: bool) -> Value {
        let found = look.then(|| remote::find(Duration::from_millis(1200)));
        let mut s = self.remote.0.lock();
        if let Some(found) = found {
            s.found = found;
        }
        let mut list: Vec<Value> = Vec::new();
        for f in &s.friends {
            let here = s.computer.as_ref().filter(|c| c.friend.id == f.id && c.sender.is_some());
            list.push(json!({
                "id": f.id, "name": f.name, "paired": !s.refused.contains(&f.id),
                "near": here.is_some() || s.found.iter().any(|n| n.id == f.id),
                "active": here.is_some() && s.controlling,
                "playing": here.filter(|c| c.state["want_play"] == true).map(|c| &c.state["track"]["title"]),
            }));
        }
        for f in s.found.iter().filter(|n| !s.friends.iter().any(|f| f.id == n.id)) {
            list.push(json!({ "id": f.id, "name": f.name, "paired": false, "near": true, "active": false, "playing": null }));
        }
        json!(list)
    }

    /// Waits until someone has clicked Allow on the computer. `id` is one in the
    /// list, or its address typed by hand.
    pub fn pair(self: &Arc<Self>, id: &str) -> Result<Value> {
        let (me, address) = {
            let s = self.remote.0.lock();
            let address = s.found.iter().find(|f| f.id == id).map(|f| f.address)
                .or_else(|| s.friends.iter().find(|f| f.id == id)?.address)
                .or_else(|| Some(SocketAddr::new(id.trim().parse().ok()?, remote::PORT)));
            (s.me.clone().context("not ready yet")?, address.context("That computer isn't on this Wi-Fi any more")?)
        };
        let (sender, _, friend) = remote::call(address, &me, &[], true)?;
        // The usual connection takes over from here.
        sender.close();
        let mut s = self.remote.0.lock();
        s.refused.retain(|r| *r != friend.id);
        s.friends.retain(|f| f.id != friend.id);
        s.chosen = Some(friend.id.clone());
        s.friends.push(friend);
        s.keep();
        self.wake(&mut s)?;
        Ok(Value::Null)
    }

    pub fn forget_device(&self, id: &str) -> Value {
        let mut s = self.remote.0.lock();
        s.friends.retain(|f| f.id != id);
        s.keep();
        if let Some(c) = s.computer.take_if(|c| c.friend.id == id) {
            s.controlling = false;
            if let Some(sender) = c.sender {
                sender.close();
            }
        }
        Value::Null
    }

    /// Moves the music to a computer, or to this phone with no `id`.
    pub fn play_on(self: &Arc<Self>, id: Option<&str>) -> Result<Value> {
        let Some(id) = id else { return self.play_here() };
        {
            let mut s = self.remote.0.lock();
            if s.chosen.as_deref() != Some(id) {
                s.chosen = Some(id.into());
                if let Some(c) = s.computer.take_if(|c| c.friend.id != id) {
                    s.controlling = false;
                    if let Some(sender) = c.sender {
                        sender.close();
                    }
                }
            }
            self.wake(&mut s)?;
        }
        let until = Instant::now() + Duration::from_secs(6);
        let (sender, name, busy) = loop {
            {
                let s = self.remote.0.lock();
                // A new connection hasn't told yet whether it plays.
                if let Some(c) = s.computer.as_ref().filter(|c| c.friend.id == id && c.state.get("entry_id").is_some())
                    && let Some(sender) = c.sender.clone()
                {
                    break (sender, c.friend.name.clone(), c.state["want_play"] == true);
                }
            }
            if Instant::now() > until {
                bail!("That computer doesn't answer. Is Anora open on it?");
            }
            thread::sleep(Duration::from_millis(50));
        };
        if self.has_song() && (!busy || self.wants()) {
            let hand = self.hand_over().context("This song is only on your phone")?;
            sender.send(&json!({ "hand": hand })).with_context(|| format!("{name} can't be reached"))?;
            let mut now = self.here();
            self.pause();
            // Shown until the computer tells its own.
            now["position"] = json!(hand.position);
            now["status"] = json!("loading");
            let mut s = self.remote.0.lock();
            if let Some(c) = s.computer.as_mut() {
                (c.state, c.at) = (now, Instant::now());
                c.queue = json!({ "index": hand.index, "entries": hand.queue });
            }
        }
        self.remote.0.lock().controlling = true;
        Ok(Value::Null)
    }

    fn play_here(&self) -> Result<Value> {
        let sender = {
            let mut s = self.remote.0.lock();
            let Some(c) = s.controlled() else { return Ok(Value::Null) };
            let sender = c.sender.clone().filter(|_| !c.state["track"].is_null());
            let Some(sender) = sender else {
                s.controlling = false;
                return Ok(Value::Null);
            };
            s.came = None;
            sender
        };
        sender.send(&json!({ "take": true })).context("The computer can't be reached")?;
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            match self.remote.0.lock().came {
                Some(true) => return Ok(Value::Null),
                Some(false) => bail!("This song is only on the computer"),
                None => {}
            }
            thread::sleep(Duration::from_millis(30));
        }
        bail!("The computer didn't answer")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::songs::tests::{core, track};

    #[test]
    fn asks_the_computer_only_for_what_it_can_play() {
        let list = ["module:a", "b", "module:c", "d"].map(track);
        let sent = for_computer(json!({ "cmd": "play_tracks", "tracks": list, "start": 3 })).unwrap();
        assert_eq!((sent["tracks"].as_array().unwrap().len(), &sent["start"]), (2, &json!(1)));
        assert!(for_computer(json!({ "cmd": "play_tracks", "tracks": list, "start": 0 })).is_err());
        let file = for_computer(json!({ "cmd": "play_track", "track": track("local:/a.flac") })).unwrap();
        assert!(file["track"]["video_id"].as_str().unwrap().starts_with(state::player::OTHERS_FILE));
    }

    #[test]
    fn shows_the_computer_while_it_plays_and_the_phone_after() {
        let core = core();
        let here = core.state();
        core.remote.0.lock().computer = Some(Computer {
            friend: serde_json::from_value(json!({ "id": "pc", "name": "PC", "key": "", "address": null })).unwrap(),
            sender: None, state: Value::Null, at: Instant::now(), queue: json!({ "index": 0, "entries": [] }), lost: Instant::now(),
        });
        core.hear(&json!({ "state": { "status": "playing", "want_play": true, "position": 10.0, "duration": 200.0, "revision": here["revision"] } }), |_| true);
        thread::sleep(Duration::from_millis(60));
        let there = core.state();
        assert_eq!(there["device"], "PC");
        assert!(there["position"].as_f64().unwrap() > 10.05 && there["revision"] != here["revision"], "{there}");
        assert!(core.elsewhere(&json!({ "cmd": "queue" })).unwrap().is_some());

        core.hear(&json!({ "do": { "cmd": "play" } }), |_| true);
        assert!(core.here()["resume"] == false, "nothing to play yet");

        let source = state::queue::QueueSource { title: "Test".into(), kind: state::queue::SourceType::Search, id: None };
        let mut player = state::player::PlayerState::default();
        player.play_tracks(&["a", "b"].map(track), 1, source);
        player.index = 1;
        core.hear(&json!({ "hand": player.hand_over(33.0, true, state::player::portable) }), |_| true);
        let back = core.state();
        assert_eq!((&back["track"]["video_id"], &back["position"], &back["resume"]), (&json!("b"), &json!(33.0), &json!(true)));
        assert!(back.get("device").is_none() && core.elsewhere(&json!({ "cmd": "pause" })).unwrap().is_none());
        core.hear(&json!({ "do": { "cmd": "pause" } }), |_| true);
        assert_eq!(core.here()["resume"], false);
        core.hear(&json!({ "do": { "cmd": "play" } }), |_| true);
        assert_eq!(core.here()["resume"], true);
    }
}
