//! A phone and a computer on the same Wi-Fi. The computer is the [`Host`]; the
//! phone looks for it with [`find`] and talks to it over [`call`]. They pair
//! once, when the computer's owner allows it, and keep a key made then, which
//! every later message is sealed with.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Context, Result, anyhow, bail};
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use ring::agreement::{EphemeralPrivateKey, UnparsedPublicKey, X25519, agree_ephemeral};
use ring::rand::SystemRandom;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;

pub const PORT: u16 = 47326;
/// Both sides send something every two seconds, so this long without a word means gone.
const SILENCE: Duration = Duration::from_secs(8);
const KNOCK: &[u8] = b"anora?";
/// A long queue, with room to spare.
const MAX_MESSAGE: usize = 32 << 20;
/// How long a phone waits for the click on the computer.
const PATIENCE: Duration = Duration::from_secs(120);
/// After a no, nobody is asked about for a while, so a phone can't keep nagging.
const REST: Duration = Duration::from_secs(20);

type Key = [u8; 32];

/// This device, as the other one lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Me {
    pub id: String,
    pub name: String,
}

/// A device paired with this one. Kept with the other secrets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Friend {
    pub id: String,
    pub name: String,
    key: String,
    /// Where the phone last reached it.
    pub address: Option<SocketAddr>,
}

/// A computer that answered on this Wi-Fi.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub address: SocketAddr,
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    bytes
}

pub fn new_id() -> String {
    hex::encode(random::<16>())
}

/// The key two devices agree on from what they show each other: whoever only
/// listens to the Wi-Fi can't work it out.
/// shortcut: someone who takes over the connection while two devices pair isn't
/// noticed; show both the same short number if more than music depends on it.
fn agree(own: EphemeralPrivateKey, theirs: &str, host: &str, phone: &str) -> Result<Key> {
    let theirs = UnparsedPublicKey::new(&X25519, hex::decode(theirs)?);
    agree_ephemeral(own, &theirs, |shared| {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(shared).expect("any length works");
        mac.update(format!("anora pair {host} {phone}").as_bytes());
        mac.finalize().into_bytes().into()
    }).map_err(|_| anyhow!("no key in common"))
}

/// A half of the key to come, and what the other device is shown of it.
fn half() -> Result<(EphemeralPrivateKey, String)> {
    let own = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new()).map_err(|_| anyhow!("no random numbers"))?;
    let shown = hex::encode(own.compute_public_key().map_err(|_| anyhow!("no key"))?);
    Ok((own, shown))
}

/// One direction of one connection.
struct Seal {
    cipher: Aes256Gcm,
    count: u64,
}

impl Seal {
    fn new(key: &Key, way: &str, salts: [&str; 2]) -> Self {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("any length works");
        mac.update(format!("anora {way} {} {}", salts[0], salts[1]).as_bytes());
        Self { cipher: Aes256Gcm::new(&mac.finalize().into_bytes()), count: 0 }
    }

    fn nonce(&mut self) -> [u8; 12] {
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&self.count.to_be_bytes());
        self.count += 1;
        nonce
    }
}

fn write_frame(to: &mut TcpStream, bytes: &[u8]) -> Result<()> {
    let mut frame = (bytes.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(bytes);
    Ok(to.write_all(&frame)?)
}

fn read_frame(from: &mut TcpStream, limit: usize) -> Result<Vec<u8>> {
    let mut len = [0; 4];
    from.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > limit {
        bail!("too long");
    }
    let mut bytes = vec![0; len];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// The sending half.
pub struct Sender(Mutex<(TcpStream, Seal)>);

impl Sender {
    pub fn send(&self, message: &Value) -> Result<()> {
        let mut out = self.0.lock();
        let (stream, seal) = &mut *out;
        let nonce = seal.nonce();
        let sealed = seal.cipher.encrypt(Nonce::from_slice(&nonce), message.to_string().as_bytes()).map_err(|_| anyhow!("can't seal"))?;
        let sent = write_frame(stream, &sealed);
        if sent.is_err() {
            // Half a message leaves the rest unreadable.
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        sent
    }

    pub fn close(&self) {
        let _ = self.0.lock().0.shutdown(std::net::Shutdown::Both);
    }
}

/// The receiving half. An error is the end of the connection.
pub struct Receiver(TcpStream, Seal);

impl Receiver {
    pub fn receive(&mut self) -> Result<Value> {
        self.read(MAX_MESSAGE)
    }

    fn read(&mut self, limit: usize) -> Result<Value> {
        let sealed = read_frame(&mut self.0, limit)?;
        let nonce = self.1.nonce();
        let plain = self.1.cipher.decrypt(Nonce::from_slice(&nonce), &sealed[..]).map_err(|_| anyhow!("not from the paired device"))?;
        Ok(serde_json::from_slice(&plain)?)
    }
}

#[derive(Serialize, Deserialize)]
struct Hello {
    id: String,
    name: String,
    salt: String,
    /// The phone: it asks to be paired.
    #[serde(default)]
    pair: bool,
    /// While pairing: this side's half of the key.
    #[serde(default)]
    half: Option<String>,
    /// The computer: it won't talk to this phone.
    #[serde(default)]
    unknown: bool,
    /// This connection only carries questions about shared songs, see [`Files`].
    /// The computer repeats it, which one before 1.11.0 doesn't.
    #[serde(default)]
    files: bool,
}

fn ready(stream: &TcpStream) -> Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(SILENCE))?;
    Ok(stream.set_write_timeout(Some(SILENCE))?)
}

fn halves(stream: TcpStream, key: &Key, phone: bool, salts: [&str; 2]) -> Result<(Sender, Receiver)> {
    let (out, into) = if phone { ("phone", "host") } else { ("host", "phone") };
    let reading = stream.try_clone()?;
    Ok((Sender(Mutex::new((stream, Seal::new(key, out, salts)))), Receiver(reading, Seal::new(key, into, salts))))
}

fn key_of(friend: &Friend) -> Result<Key> {
    hex::decode(&friend.key)?.try_into().map_err(|_| anyhow!("a damaged key"))
}

// ---- The phone ---------------------------------------------------------------------

/// The computer has forgotten this phone, or never met it.
#[derive(Debug)]
pub struct NotPaired;

impl std::fmt::Display for NotPaired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pair with this computer first")
    }
}

impl std::error::Error for NotPaired {}

/// Connects to a computer as one of `friends`, or asks it to `pair`, which
/// waits until someone there has clicked.
pub fn call(address: SocketAddr, me: &Me, friends: &[Friend], pair: bool) -> Result<(Sender, Receiver, Friend)> {
    connect(address, me, friends, pair, false)
}

/// A connection of its own for the songs a computer shares, so that a large
/// answer never holds up the controls.
pub struct Files(Sender, Receiver);

impl Files {
    pub fn open(me: &Me, computer: &Friend) -> Result<Self> {
        let address = computer.address.ok_or(NotPaired)?;
        let (sender, receiver, _) = connect(address, me, std::slice::from_ref(computer), false, true)?;
        Ok(Self(sender, receiver))
    }

    pub fn ask(&mut self, question: &Value) -> Result<Value> {
        self.0.send(question)?;
        self.1.receive().context("The computer stopped answering")
    }
}

fn connect(address: SocketAddr, me: &Me, friends: &[Friend], pair: bool, files: bool) -> Result<(Sender, Receiver, Friend)> {
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2)).context("That computer doesn't answer")?;
    ready(&stream)?;
    let salt = new_id();
    let (own, shown) = if pair { half().map(|(own, shown)| (Some(own), Some(shown)))? } else { (None, None) };
    write_frame(&mut stream, &serde_json::to_vec(&Hello { id: me.id.clone(), name: me.name.clone(), salt: salt.clone(), pair, half: shown.clone(), unknown: false, files })?)?;
    let host: Hello = serde_json::from_slice(&read_frame(&mut stream, 4096)?)?;
    if files && !host.files && !host.unknown {
        // It would take this for a new remote control and drop the real one.
        bail!("Update Anora on that computer first");
    }
    let key = match (own, shown) {
        (Some(own), Some(shown)) => {
            // Until 1.10.0 a code was typed instead.
            let theirs = host.half.context("Update Anora on that computer first")?;
            agree(own, &theirs, &theirs, &shown)?
        }
        _ if host.unknown => bail!(NotPaired),
        _ => key_of(friends.iter().find(|f| f.id == host.id).ok_or(NotPaired)?)?,
    };
    let (sender, mut receiver) = halves(stream, &key, true, [&salt, &host.salt])?;
    sender.send(&json!({ "hi": true }))?;
    let key = if pair {
        receiver.0.set_read_timeout(Some(PATIENCE + SILENCE))?;
        let answer = receiver.read(4096).context("The computer didn't answer")?;
        receiver.0.set_read_timeout(Some(SILENCE))?;
        answer["key"].as_str().with_context(|| format!("{} didn't allow it", host.name))?.to_string()
    } else {
        receiver.read(4096).map_err(|_| NotPaired)?;
        hex::encode(key)
    };
    Ok((sender, receiver, Friend { id: host.id, name: host.name, key, address: Some(address) }))
}

/// This device's address on its network.
fn own_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    // Sends nothing: it only picks the way out.
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if ip.is_private() || ip.is_link_local() => Some(ip),
        _ => None,
    }
}

/// Knocks on every door of the network. iOS lets only approved apps use the
/// usual announcements, and many routers drop them.
/// shortcut: reaches 254 addresses, look at the real netmask if larger home networks turn up.
pub fn find(wait: Duration) -> Vec<Found> {
    let Some(me) = own_address() else { return Vec::new() };
    let [a, b, c, own] = me.octets();
    knock((1..255).filter(|d| *d != own).map(|d| SocketAddr::from(([a, b, c, d], PORT))), wait)
}

fn knock(doors: impl Iterator<Item = SocketAddr>, wait: Duration) -> Vec<Found> {
    #[derive(Deserialize)]
    struct Answer {
        anora: Me,
    }
    let mut found: Vec<Found> = Vec::new();
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else { return found };
    for door in doors {
        let _ = socket.send_to(KNOCK, door);
    }
    let (until, mut buf) = (Instant::now() + wait, [0; 1024]);
    while let Some(left) = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
        let _ = socket.set_read_timeout(Some(left));
        // A closed door can answer with an error on Windows; the others still count.
        let Ok((n, address)) = socket.recv_from(&mut buf) else { continue };
        if let Ok(Answer { anora }) = serde_json::from_slice(&buf[..n])
            && !found.iter().any(|f| f.id == anora.id)
        {
            found.push(Found { id: anora.id, name: anora.name, address });
        }
    }
    found
}

// ---- The computer ------------------------------------------------------------------

pub enum HostEvent {
    /// The phones to keep, after one was added.
    Friends(Vec<Friend>),
    /// A phone began or stopped waiting for a yes: see [`Host::asking`].
    Asking,
    Here(Me),
    Message(String, Value),
    Gone(String),
}

struct Client {
    phone: Me,
    sender: Sender,
}

pub struct Host {
    me: Me,
    friends: Mutex<Vec<Friend>>,
    clients: Mutex<Vec<Arc<Client>>>,
    /// The phone waiting for a yes or no, and where the answer goes.
    asking: Mutex<Option<(Me, mpsc::Sender<bool>)>>,
    refused: Mutex<Option<Instant>>,
    stopped: AtomicBool,
    on: Box<dyn Fn(HostEvent) + Send + Sync>,
    answers: Box<dyn Fn(&Value) -> Value + Send + Sync>,
}

fn at_home(address: SocketAddr) -> bool {
    match address.ip() {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback(),
    }
}

impl Host {
    /// `answers` replies to what paired phones ask over [`Files`], on their own threads.
    pub fn start(me: Me, friends: Vec<Friend>, on: impl Fn(HostEvent) + Send + Sync + 'static, answers: impl Fn(&Value) -> Value + Send + Sync + 'static) -> Result<Arc<Self>> {
        Self::start_at(SocketAddr::from(([0, 0, 0, 0], PORT)), me, friends, on, answers)
    }

    fn start_at(address: SocketAddr, me: Me, friends: Vec<Friend>, on: impl Fn(HostEvent) + Send + Sync + 'static, answers: impl Fn(&Value) -> Value + Send + Sync + 'static) -> Result<Arc<Self>> {
        let listener = TcpListener::bind(address).context("Another Anora is already listening on this computer")?;
        let doorbell = UdpSocket::bind(address)?;
        listener.set_nonblocking(true)?;
        doorbell.set_read_timeout(Some(Duration::from_millis(500)))?;
        let host = Arc::new(Self {
            me, friends: Mutex::new(friends), clients: Mutex::default(), asking: Mutex::default(), refused: Mutex::default(), stopped: AtomicBool::new(false), on: Box::new(on), answers: Box::new(answers),
        });
        let bell = host.clone();
        thread::Builder::new().name("remote-doorbell".into()).spawn(move || {
            let (answer, mut buf) = (json!({ "anora": bell.me }).to_string(), [0; 64]);
            while !bell.stopped.load(Ordering::Relaxed) {
                if let Ok((n, from)) = doorbell.recv_from(&mut buf)
                    && &buf[..n] == KNOCK
                    && at_home(from)
                {
                    let _ = doorbell.send_to(answer.as_bytes(), from);
                }
            }
        })?;
        let door = host.clone();
        thread::Builder::new().name("remote-host".into()).spawn(move || {
            while !door.stopped.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, from)) if at_home(from) && door.clients.lock().len() < 16 => {
                        let host = door.clone();
                        thread::spawn(move || host.welcome(stream));
                    }
                    Ok(_) => {}
                    Err(_) => thread::sleep(Duration::from_millis(100)),
                }
            }
        })?;
        Ok(host)
    }

    fn welcome(&self, stream: TcpStream) {
        let Ok((client, mut receiver, files)) = self.meet(stream) else { return };
        let id = client.phone.id.clone();
        if files {
            while let Ok(question) = receiver.read(4096) {
                let friend = self.friends.lock().iter().any(|f| f.id == id);
                if self.stopped.load(Ordering::Relaxed) || !friend || client.sender.send(&(self.answers)(&question)).is_err() {
                    break;
                }
            }
            return client.sender.close();
        }
        {
            let mut clients = self.clients.lock();
            // The same phone again: its old connection is dead.
            clients.retain(|c| c.phone.id != id || { c.sender.close(); false });
            clients.push(client.clone());
        }
        (self.on)(HostEvent::Here(client.phone.clone()));
        while let Ok(message) = receiver.receive() {
            if self.stopped.load(Ordering::Relaxed) {
                break;
            }
            (self.on)(HostEvent::Message(id.clone(), message));
        }
        client.sender.close();
        let mut clients = self.clients.lock();
        let ours = clients.iter().any(|c| Arc::ptr_eq(c, &client));
        clients.retain(|c| !Arc::ptr_eq(c, &client));
        drop(clients);
        if ours {
            (self.on)(HostEvent::Gone(id));
        }
    }

    fn meet(&self, mut stream: TcpStream) -> Result<(Arc<Client>, Receiver, bool)> {
        stream.set_nonblocking(false)?;
        ready(&stream)?;
        let hello: Hello = serde_json::from_slice(&read_frame(&mut stream, 4096)?)?;
        let known = self.friends.lock().iter().find(|f| f.id == hello.id).cloned();
        let (mut shown, mut key) = (None, None);
        if let Some(theirs) = hello.half.as_ref().filter(|_| hello.pair) {
            let (own, ours) = half()?;
            key = Some(agree(own, theirs, &ours, theirs)?);
            shown = Some(ours);
        } else if let Some(friend) = known.filter(|_| !hello.pair) {
            key = Some(key_of(&friend)?);
        }
        let salt = new_id();
        write_frame(&mut stream, &serde_json::to_vec(&Hello { id: self.me.id.clone(), name: self.me.name.clone(), salt: salt.clone(), pair: false, half: shown, unknown: key.is_none(), files: hello.files })?)?;
        let key = key.context("not paired")?;
        let (sender, mut receiver) = halves(stream, &key, false, [&hello.salt, &salt])?;
        // Nothing sealed is sent before the phone has shown it knows the key.
        receiver.read(4096)?;
        let phone = Me { id: hello.id, name: hello.name.chars().filter(|c| !c.is_control()).take(60).collect() };
        if hello.pair {
            if !self.ask(&phone) {
                sender.send(&json!({ "no": true }))?;
                bail!("not allowed");
            }
            let key = hex::encode(random::<32>());
            sender.send(&json!({ "key": key }))?;
            let mut friends = self.friends.lock();
            friends.retain(|f| f.id != phone.id);
            friends.push(Friend { id: phone.id.clone(), name: phone.name.clone(), key, address: None });
            let all = friends.clone();
            drop(friends);
            (self.on)(HostEvent::Friends(all));
        } else {
            sender.send(&json!({ "hi": true }))?;
        }
        Ok((Arc::new(Client { phone, sender }), receiver, hello.files))
    }

    /// Waits for the yes or no of someone at the computer. One phone at a time.
    fn ask(&self, phone: &Me) -> bool {
        let (answer, answered) = mpsc::channel();
        {
            let mut asking = self.asking.lock();
            // The same phone may ask anew: it no longer waits on its first try.
            let taken = asking.as_ref().is_some_and(|(other, _)| other != phone);
            if taken || self.refused.lock().is_some_and(|at| at.elapsed() < REST) {
                return false;
            }
            *asking = Some((phone.clone(), answer));
        }
        (self.on)(HostEvent::Asking);
        let yes = match answered.recv_timeout(PATIENCE) {
            Ok(yes) => yes,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.asking.lock().take_if(|(p, _)| p == phone);
                answered.try_recv().unwrap_or(false)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => false,
        };
        (self.on)(HostEvent::Asking);
        yes
    }

    /// The phone waiting for a yes or no.
    pub fn asking(&self) -> Option<Me> {
        self.asking.lock().as_ref().map(|(phone, _)| phone.clone())
    }

    /// Lets `phone` in or not, if it is still the one waiting.
    pub fn answer(&self, phone: &Me, yes: bool) {
        if let Some((_, answer)) = self.asking.lock().take_if(|(p, _)| p == phone) {
            if !yes {
                *self.refused.lock() = Some(Instant::now());
            }
            let _ = answer.send(yes);
        }
    }

    pub fn forget(&self, id: &str) -> Vec<Friend> {
        self.friends.lock().retain(|f| f.id != id);
        for client in self.clients.lock().iter().filter(|c| c.phone.id == id) {
            client.sender.close();
        }
        self.friends.lock().clone()
    }

    pub fn send(&self, id: &str, message: &Value) -> bool {
        let client = self.clients.lock().iter().find(|c| c.phone.id == id).cloned();
        client.is_some_and(|c| c.sender.send(message).is_ok())
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        *self.asking.lock() = None;
        for client in self.clients.lock().drain(..) {
            client.sender.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn me(name: &str) -> Me {
        Me { id: format!("{name}-id"), name: name.into() }
    }

    #[test]
    fn pairs_once_then_knows_the_phone() {
        let (tx, events) = mpsc::channel();
        let address = SocketAddr::from(([127, 0, 0, 1], PORT + 1));
        let host = Host::start_at(address, me("pc"), Vec::new(), move |e| { let _ = tx.send(e); }, |q| json!({ "echo": q })).unwrap();
        let next = || events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(knock([address].into_iter(), Duration::from_millis(400)), [Found { id: "pc-id".into(), name: "pc".into(), address }]);

        // Not as a stranger, only after a yes to this very phone.
        assert!(call(address, &me("phone"), &[], false).err().unwrap().is::<NotPaired>());
        let phone = thread::spawn(move || call(address, &me("phone"), &[], true));
        assert!(matches!(next(), HostEvent::Asking));
        assert_eq!(host.asking(), Some(me("phone")));
        assert!(call(address, &me("other"), &[], true).is_err(), "one at a time");
        host.answer(&me("other"), true);
        assert_eq!(host.asking(), Some(me("phone")));
        host.answer(&me("phone"), true);
        let (_, _, friend) = phone.join().unwrap().unwrap();
        assert!(matches!(next(), HostEvent::Asking));
        assert!(matches!(next(), HostEvent::Friends(f) if f[0].key == friend.key));
        assert!(matches!(next(), HostEvent::Here(p) if p.name == "phone"));

        let (sender, mut receiver, _) = call(address, &me("phone"), &[friend.clone()], false).unwrap();
        while !matches!(next(), HostEvent::Here(_)) {}
        sender.send(&json!({ "cmd": "pause" })).unwrap();
        assert!(matches!(next(), HostEvent::Message(id, m) if id == "phone-id" && m["cmd"] == "pause"));
        assert!(host.send("phone-id", &json!({ "n": 1 })));
        assert_eq!(receiver.receive().unwrap()["n"], 1);

        // Questions about files go beside the controls, not instead of them.
        let mut files = Files::open(&me("phone"), &friend).unwrap();
        assert_eq!(files.ask(&json!({ "list": 1 })).unwrap()["echo"]["list"], 1);
        assert!(host.send("phone-id", &json!({ "n": 2 })));
        assert_eq!(receiver.receive().unwrap()["n"], 2);

        // Someone else with the phone's name but not its key.
        let fake = Friend { key: hex::encode([7; 32]), ..friend.clone() };
        assert!(call(address, &me("phone"), &[fake], false).is_err());

        host.forget("phone-id");
        assert!(receiver.receive().is_err());
        assert!(files.ask(&json!({ "list": 1 })).is_err(), "a forgotten phone gets no more songs");
        assert!(call(address, &me("phone"), &[friend], false).is_err());
        host.stop();
    }

    #[test]
    fn a_refused_phone_is_not_asked_about_again_at_once() {
        let (tx, events) = mpsc::channel();
        let address = SocketAddr::from(([127, 0, 0, 1], PORT + 2));
        let host = Host::start_at(address, me("pc"), Vec::new(), move |e| { let _ = tx.send(e); }, |q| json!({ "echo": q })).unwrap();
        let phone = thread::spawn(move || call(address, &me("thief"), &[], true));
        events.recv_timeout(Duration::from_secs(5)).unwrap();
        host.answer(&me("thief"), false);
        assert_eq!(phone.join().unwrap().err().unwrap().to_string(), "pc didn't allow it");
        assert!(call(address, &me("thief"), &[], true).is_err());
        assert!(host.asking().is_none() && host.friends.lock().is_empty());
        host.stop();
    }
}
