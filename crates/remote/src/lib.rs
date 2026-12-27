//! A phone and a computer on the same Wi-Fi. The computer is the [`Host`]; the
//! phone looks for it with [`find`] and talks to it over [`call`]. They pair
//! once with a code shown on the computer and keep a key made then, which every
//! later message is sealed with.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Context, Result, anyhow, bail};
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;

pub const PORT: u16 = 47326;
/// Both sides send something every two seconds, so this long without a word means gone.
const SILENCE: Duration = Duration::from_secs(8);
const KNOCK: &[u8] = b"anora?";
/// A long queue, with room to spare.
const MAX_MESSAGE: usize = 32 << 20;
const MAX_GUESSES: u32 = 5;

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

/// Eight letters and digits that can't be mistaken for each other.
fn new_code() -> String {
    const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    random::<8>().iter().map(|b| LETTERS[*b as usize % 32] as char).collect()
}

/// shortcut: someone recording the Wi-Fi while two devices pair could try codes
/// offline, which the slow hash makes costly; use a PAKE if more than music depends on it.
fn code_key(code: &str, host: &str) -> Key {
    let code: String = code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect();
    pbkdf2::pbkdf2_hmac_array::<Sha256, 32>(code.as_bytes(), host.as_bytes(), 200_000)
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
    /// The phone: it has a code to pair with.
    #[serde(default)]
    pair: bool,
    /// The computer: it won't talk to this phone.
    #[serde(default)]
    unknown: bool,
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

/// Connects to a computer: with `code` to pair, else as one of `friends`.
pub fn call(address: SocketAddr, me: &Me, friends: &[Friend], code: Option<&str>) -> Result<(Sender, Receiver, Friend)> {
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2)).context("That computer doesn't answer")?;
    ready(&stream)?;
    let salt = new_id();
    write_frame(&mut stream, &serde_json::to_vec(&Hello { id: me.id.clone(), name: me.name.clone(), salt: salt.clone(), pair: code.is_some(), unknown: false })?)?;
    let host: Hello = serde_json::from_slice(&read_frame(&mut stream, 4096)?)?;
    if host.unknown {
        bail!(NotPaired);
    }
    let known = friends.iter().find(|f| f.id == host.id);
    let key = match code {
        Some(code) => code_key(code, &host.id),
        None => key_of(known.ok_or(NotPaired)?)?,
    };
    let (sender, mut receiver) = halves(stream, &key, true, [&salt, &host.salt])?;
    sender.send(&json!({ "hi": true }))?;
    let answer = receiver.read(4096).map_err(|_| if code.is_some() { anyhow!("That code isn't right") } else { NotPaired.into() })?;
    let key = match code {
        Some(_) => answer["key"].as_str().context("the computer sent no key")?.to_string(),
        None => hex::encode(key),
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
            // A computer can answer from an address that takes no connections.
            && TcpStream::connect_timeout(&address, Duration::from_millis(400)).is_ok()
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
    /// The code on screen, and the wrong guesses so far.
    code: Mutex<Option<(String, u32)>>,
    stopped: AtomicBool,
    on: Box<dyn Fn(HostEvent) + Send + Sync>,
}

fn at_home(address: SocketAddr) -> bool {
    match address.ip() {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback(),
    }
}

impl Host {
    pub fn start(me: Me, friends: Vec<Friend>, on: impl Fn(HostEvent) + Send + Sync + 'static) -> Result<Arc<Self>> {
        Self::start_at(SocketAddr::from(([0, 0, 0, 0], PORT)), me, friends, on)
    }

    fn start_at(address: SocketAddr, me: Me, friends: Vec<Friend>, on: impl Fn(HostEvent) + Send + Sync + 'static) -> Result<Arc<Self>> {
        let listener = TcpListener::bind(address).context("Another Anora is already listening on this computer")?;
        let doorbell = UdpSocket::bind(address)?;
        listener.set_nonblocking(true)?;
        doorbell.set_read_timeout(Some(Duration::from_millis(500)))?;
        let host = Arc::new(Self {
            me, friends: Mutex::new(friends), clients: Mutex::default(), code: Mutex::default(), stopped: AtomicBool::new(false), on: Box::new(on),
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
        let Ok((client, mut receiver)) = self.meet(stream) else { return };
        let id = client.phone.id.clone();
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

    fn meet(&self, mut stream: TcpStream) -> Result<(Arc<Client>, Receiver)> {
        stream.set_nonblocking(false)?;
        ready(&stream)?;
        let hello: Hello = serde_json::from_slice(&read_frame(&mut stream, 4096)?)?;
        let known = self.friends.lock().iter().find(|f| f.id == hello.id).cloned();
        let code = self.code.lock().as_ref().map(|(code, _)| code.clone());
        let key = match (hello.pair, code, &known) {
            (true, Some(code), _) => Some(code_key(&code, &self.me.id)),
            (false, _, Some(friend)) => Some(key_of(friend)?),
            _ => None,
        };
        let salt = new_id();
        write_frame(&mut stream, &serde_json::to_vec(&Hello { id: self.me.id.clone(), name: self.me.name.clone(), salt: salt.clone(), pair: false, unknown: key.is_none() })?)?;
        let key = key.context("not paired")?;
        let (sender, mut receiver) = halves(stream, &key, false, [&hello.salt, &salt])?;
        // Nothing sealed is sent before the phone has shown it knows the key.
        if let Err(e) = receiver.read(4096) {
            let mut code = self.code.lock();
            if hello.pair && let Some((code, wrong)) = code.as_mut() {
                *wrong += 1;
                if *wrong >= MAX_GUESSES {
                    (*code, *wrong) = (new_code(), 0);
                }
            }
            return Err(e);
        }
        let phone = Me { id: hello.id, name: hello.name.chars().take(60).collect() };
        if hello.pair {
            let key = hex::encode(random::<32>());
            sender.send(&json!({ "key": key }))?;
            *self.code.lock() = None;
            let mut friends = self.friends.lock();
            friends.retain(|f| f.id != phone.id);
            friends.push(Friend { id: phone.id.clone(), name: phone.name.clone(), key, address: None });
            let all = friends.clone();
            drop(friends);
            (self.on)(HostEvent::Friends(all));
        } else {
            sender.send(&json!({ "hi": true }))?;
        }
        Ok((Arc::new(Client { phone, sender }), receiver))
    }

    /// Shows a code to pair a phone with, or puts it away.
    pub fn pair(&self, on: bool) {
        *self.code.lock() = on.then(|| (new_code(), 0));
    }

    /// The code to show now: it changes after wrong guesses and goes once used.
    pub fn code(&self) -> Option<String> {
        self.code.lock().as_ref().map(|(code, _)| code.clone())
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
        let host = Host::start_at(address, me("pc"), Vec::new(), move |e| { let _ = tx.send(e); }).unwrap();
        let next = || events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(knock([address].into_iter(), Duration::from_millis(400)), [Found { id: "pc-id".into(), name: "pc".into(), address }]);

        // Not before a code is shown, not with a wrong one, not as a stranger.
        assert!(call(address, &me("phone"), &[], Some("ABCD2345")).is_err());
        host.pair(true);
        assert_eq!(call(address, &me("phone"), &[], Some("0000-0000")).err().unwrap().to_string(), "That code isn't right");
        assert!(call(address, &me("phone"), &[], None).err().unwrap().is::<NotPaired>());

        let code = host.code().unwrap();
        let typed = format!("{} {}", code[..4].to_lowercase(), &code[4..]);
        let (_, _, friend) = call(address, &me("phone"), &[], Some(&typed)).unwrap();
        assert!(host.code().is_none(), "a code works once");
        assert!(matches!(next(), HostEvent::Friends(f) if f[0].key == friend.key));
        assert!(matches!(next(), HostEvent::Here(p) if p.name == "phone"));

        let (sender, mut receiver, _) = call(address, &me("phone"), &[friend.clone()], None).unwrap();
        while !matches!(next(), HostEvent::Here(_)) {}
        sender.send(&json!({ "cmd": "pause" })).unwrap();
        assert!(matches!(next(), HostEvent::Message(id, m) if id == "phone-id" && m["cmd"] == "pause"));
        assert!(host.send("phone-id", &json!({ "n": 1 })));
        assert_eq!(receiver.receive().unwrap()["n"], 1);

        // Someone else with the phone's name but not its key.
        let fake = Friend { key: hex::encode([7; 32]), ..friend.clone() };
        assert!(call(address, &me("phone"), &[fake], None).is_err());

        host.forget("phone-id");
        assert!(receiver.receive().is_err());
        assert!(call(address, &me("phone"), &[friend], None).is_err());
        host.stop();
    }

    #[test]
    fn the_code_changes_after_wrong_guesses() {
        let address = SocketAddr::from(([127, 0, 0, 1], PORT + 2));
        let host = Host::start_at(address, me("pc"), Vec::new(), |_| {}).unwrap();
        host.pair(true);
        let first = host.code().unwrap();
        for _ in 0..MAX_GUESSES {
            assert!(call(address, &me("thief"), &[], Some("00000000")).is_err());
        }
        assert_ne!(host.code().unwrap(), first);
        host.stop();
    }
}
