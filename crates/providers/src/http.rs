//! One shared HTTP agent: connection reuse, sane timeouts, a desktop UA.

use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::Value;

pub const CHROME_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36";

static AGENT: Mutex<Option<ureq::Agent>> = Mutex::new(None);

pub fn agent() -> ureq::Agent {
    let new = || {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(30))
            .user_agent(CHROME_UA)
            .build()
    };
    AGENT.lock().unwrap().get_or_insert_with(new).clone()
}

/// The phone moved to another network: the connections kept for reuse belong to
/// the old one, and a request on one of them fails or hangs.
pub fn network_changed() {
    *AGENT.lock().unwrap() = None;
    crate::lyrics::providers::network_changed();
}

/// Turns a ureq error into one that says what the server answered.
pub fn describe(err: ureq::Error) -> anyhow::Error {
    match err {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            // Google's "Sorry…" page: it's the connection it refuses, not the request.
            if body.contains("automated queries") {
                return anyhow::anyhow!("HTTP {code}: Google is refusing requests from this internet connection for now. Try again later or on another connection.");
            }
            let snippet: String = body.chars().take(300).collect();
            anyhow::anyhow!("HTTP {code}: {snippet}")
        }
        other => anyhow::anyhow!(other),
    }
}

/// For trying what happens offline: `ANORA_DEV_OFFLINE` names a file, and
/// songs can't be reached while it exists.
pub fn dev_offline() -> bool {
    std::env::var_os("ANORA_DEV_OFFLINE").is_some_and(|f| std::path::Path::new(&f).exists())
}

/// Tries in a row at one song before it counts as unplayable.
pub const MAX_TRIES: u32 = 5;

/// Whether a song failed for its connection rather than for itself (worded by
/// `audio::source` and ureq).
pub fn connection_lost(message: &str) -> bool {
    ["couldn't be fetched", "Network Error", "Connection Failed", "Dns Failed", "os error"].iter().any(|m| message.contains(m))
}

/// Whether the internet can be reached at all (blocks up to a few seconds).
pub fn online() -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    if dev_offline() {
        return false;
    }
    let Ok(addrs) = ("music.youtube.com", 443).to_socket_addrs() else { return false };
    addrs.take(3).any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok())
}

pub fn get_json(url: &str, headers: &[(&str, &str)]) -> Result<Value> {
    let mut req = agent().get(url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = req.call().map_err(describe).with_context(|| redact(url))?;
    resp.into_json().context("reading JSON")
}

pub fn get_text(url: &str, headers: &[(&str, &str)]) -> Result<String> {
    let mut req = agent().get(url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = req.call().map_err(describe).with_context(|| redact(url))?;
    resp.into_string().context("reading body")
}

pub fn post_json(url: &str, headers: &[(&str, &str)], body: &Value) -> Result<Value> {
    let mut req = agent().post(url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = req.send_json(body.clone()).map_err(describe).with_context(|| redact(url))?;
    resp.into_json().context("reading JSON")
}

pub fn post_form(url: &str, headers: &[(&str, &str)], form: &[(&str, &str)]) -> Result<Value> {
    let mut req = agent().post(url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = req.send_form(form).map_err(describe).with_context(|| redact(url))?;
    let text = resp.into_string()?;
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).with_context(|| format!("not JSON: {}", text.chars().take(200).collect::<String>()))
}

pub fn get_bytes(url: &str, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let resp = agent().get(url).call().map_err(describe).with_context(|| redact(url))?;
    let mut out = Vec::new();
    resp.into_reader().take(limit).read_to_end(&mut out)?;
    if out.is_empty() {
        bail!("empty response");
    }
    Ok(out)
}

/// A URL with its path and query hidden, for logs: both can carry a private token.
pub fn redact(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(u) => format!("{}://{}/…", u.scheme(), u.host_str().unwrap_or("?")),
        Err(_) => "<url>".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_network_gets_new_connections() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let opened = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let count = opened.clone();
        std::thread::spawn(move || {
            use std::io::{BufRead, Write};
            for socket in listener.incoming().flatten() {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                std::thread::spawn(move || {
                    for line in std::io::BufReader::new(socket.try_clone().unwrap()).lines().map_while(|l| l.ok()) {
                        if line.is_empty() {
                            (&socket).write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
                        }
                    }
                });
            }
        });
        let get = || {
            get_text(&url, &[]).unwrap();
            opened.load(std::sync::atomic::Ordering::SeqCst)
        };
        assert_eq!((get(), get()), (1, 1), "a connection is used again");
        network_changed();
        assert_eq!(get(), 2);
    }

    #[test]
    fn a_dropped_connection_is_not_a_bad_song() {
        assert!(connection_lost("https://music.youtube.com/…: Network Error: An established connection was aborted (os error 10053)"));
        assert!(connection_lost("the audio couldn't be fetched (Connection Failed)"));
        assert!(!connection_lost("This track is private") && !connection_lost("the server refused the audio (status 403)"));
    }
}
