//! Signing in on the service's own page, with nothing to install.
//!
//! Neither Google nor Spotify lets an app send an account name and password,
//! and Google refuses its sign-in page inside another app's window or in a
//! browser under automation. So the page opens in the person's ordinary
//! Chrome, Edge or Brave, with a new, empty profile of Anora's own and nothing
//! attached to it. Once the service's own site opens in it (its files appear
//! in the profile) or the window is closed, it's shut, and the same browser is started
//! unseen on the profile to read the session cookies, and the profile is
//! deleted. The session is then Anora's alone, so no other browser rotates
//! its cookies. The password only ever goes to the service's page.
//!
//! The phone app shows the page itself and hands its cookies to `Service::save`.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    YouTube,
    Spotify,
}

impl Service {
    fn sign_in_url(self) -> &'static str {
        match self {
            // Where music.youtube.com's own Sign In button leads.
            Self::YouTube => "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F",
            Self::Spotify => "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F",
        }
    }

    /// Where a finished sign-in leads.
    fn site(self) -> &'static str {
        match self {
            Self::YouTube => "music.youtube.com",
            Self::Spotify => "open.spotify.com",
        }
    }

    /// Whether the window got past signing in: the site has stored its own
    /// data in the profile, which its sign-in page (another site) doesn't.
    fn arrived(self, profile: &Path) -> bool {
        profile.join(format!("Default/IndexedDB/https_{}_0.indexeddb.leveldb", self.site())).exists()
    }

    /// Keeps the login in `cookies`, each with its `name`, `value`, `domain` and `path`.
    pub fn save(self, cookies: &[Value]) -> Result<()> {
        match self {
            Self::YouTube => crate::google::use_window_cookies(&cookie_header(cookies, self.site())),
            Self::Spotify => {
                let header = cookie_header(cookies, self.site());
                let Some(sp_dc) = crate::google::cookie_value(&header, "sp_dc") else {
                    bail!("{NOT_FINISHED} If Spotify shows \u{201c}Remember me\u{201d}, leave it ticked.")
                };
                crate::spotify_web::use_window_cookie(sp_dc)
            }
        }
    }
}

pub(crate) const NOT_FINISHED: &str = "The sign-in wasn't finished. Try again, and wait until you see your account before closing the window.";

/// How the app ends a sign-in that's waiting for the person.
#[derive(Default)]
pub struct Control(AtomicU8);

const FINISH: u8 = 1;
const CANCEL: u8 = 2;

impl Control {
    /// "I'm signed in": closes the window and reads the session.
    pub fn finish(&self) {
        self.0.store(FINISH, Ordering::Relaxed);
    }

    /// Whether the window is done with and its session is being read.
    pub fn finishing(&self) -> bool {
        self.0.load(Ordering::Relaxed) == FINISH
    }

    pub fn cancel(&self) {
        self.0.store(CANCEL, Ordering::Relaxed);
    }
}

/// Opens the sign-in window (its top left corner `at`), closes it once the person is signed in, and keeps the session.
/// `false` when cancelled. Blocks: for background work only.
pub fn sign_in(service: Service, at: Option<(i32, i32)>, control: &Control) -> Result<bool> {
    let Some(browser) = find_browser() else {
        bail!("Anora needs Chrome, Edge or Brave to open the sign-in page. Install one of them and try again, or use the browser extension in Settings › Account.");
    };
    let profile = Profile::new()?;
    let mut page = command(&browser, &profile.0);
    // A tall window with only the page in it, as other apps' sign-in windows are.
    page.arg(format!("--app={}", service.sign_in_url())).arg("--window-size=480,780");
    if let Some((x, y)) = at {
        page.arg(format!("--window-position={x},{y}"));
    }
    let mut window = Running(
        page.spawn()
            .context("Couldn't open the sign-in window")?,
    );
    while window.0.try_wait()?.is_none() {
        match control.0.load(Ordering::Relaxed) {
            FINISH => {
                close(&mut window.0);
                break;
            }
            CANCEL => return Ok(false),
            _ if service.arrived(&profile.0) => {
                control.finish();
                // A moment for the page to set its last cookies.
                std::thread::sleep(Duration::from_secs(2));
            }
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    }
    if control.0.load(Ordering::Relaxed) == CANCEL {
        return Ok(false);
    }
    let cookies = read_cookies(&browser, &profile.0).context("Couldn't read the sign-in")?;
    service.save(&cookies)?;
    Ok(true)
}

// ---- The browser -----------------------------------------------------------------------

// shortcut: Firefox and Safari can't hand their cookies over this way; people
// with only those use the browser extension. Snap and Flatpak browsers can't
// open a profile outside their sandbox. Add a WebDriver BiDi path if asked for.
fn find_browser() -> Option<PathBuf> {
    candidates().into_iter().find(|p| p.is_file())
}

#[cfg(windows)]
fn candidates() -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].iter().filter_map(|v| std::env::var_os(v)).map(PathBuf::from).collect();
    [r"Google\Chrome\Application\chrome.exe", r"Microsoft\Edge\Application\msedge.exe", r"BraveSoftware\Brave-Browser\Application\brave.exe"]
        .iter()
        .flat_map(|exe| roots.iter().map(move |r| r.join(exe)))
        .collect()
}

#[cfg(target_os = "macos")]
fn candidates() -> Vec<PathBuf> {
    let roots = [Some(PathBuf::from("/Applications")), std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"))];
    ["Google Chrome", "Microsoft Edge", "Brave Browser"]
        .iter()
        .flat_map(|name| roots.iter().flatten().map(move |r| r.join(format!("{name}.app/Contents/MacOS/{name}"))))
        .collect()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn candidates() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    ["google-chrome-stable", "google-chrome", "microsoft-edge-stable", "microsoft-edge", "brave-browser", "chromium", "chromium-browser"]
        .iter()
        .flat_map(|exe| std::env::split_paths(&path).map(move |d| d.join(exe)))
        .collect()
}

fn command(browser: &Path, profile: &Path) -> Command {
    let mut dir = std::ffi::OsString::from("--user-data-dir=");
    dir.push(profile);
    let mut c = Command::new(browser);
    c.arg(dir)
        .args(["--no-first-run", "--no-default-browser-check", "--disable-background-mode"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

/// Asks the browser to quit, as closing its window would, so it writes its
/// cookies out first; ends it only if it doesn't answer.
fn close(child: &mut Child) {
    let pid = child.id().to_string();
    #[cfg(windows)]
    let mut ask = {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut c = Command::new("taskkill");
        c.args(["/PID", &pid]).creation_flags(CREATE_NO_WINDOW);
        c
    };
    #[cfg(not(windows))]
    let mut ask = {
        let mut c = Command::new("kill");
        c.args(["-TERM", &pid]);
        c
    };
    let _ = ask.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    wait(child, Duration::from_secs(10));
}

fn wait(child: &mut Child, limit: Duration) {
    let end = Instant::now() + limit;
    while Instant::now() < end && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A browser Anora started; ended when dropped.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

// ---- The profile -----------------------------------------------------------------------

const PROFILE_PREFIX: &str = "sign-in-";

/// The window's own profile folder; deleted when dropped.
struct Profile(PathBuf);

impl Profile {
    fn new() -> Result<Self> {
        let dir = storage::data_dir().join(format!("{PROFILE_PREFIX}{}", hex::encode(crate::random_bytes::<8>())));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        // The browser's last processes let go of their files a moment after it ends.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        log::warn!("the sign-in window's profile couldn't be deleted yet; it goes at the next start");
    }
}

/// Deletes profiles left by a sign-in that Anora didn't see the end of. Call at start.
pub fn clean_up() {
    for entry in std::fs::read_dir(storage::data_dir()).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(PROFILE_PREFIX) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

// ---- The cookies -----------------------------------------------------------------------

/// Every cookie in a closed profile, over the browser's DevTools connection
/// (Chrome allows it only for a profile that isn't the person's own).
fn read_cookies(browser: &Path, profile: &Path) -> Result<Vec<Value>> {
    let port_file = profile.join("DevToolsActivePort");
    let _ = std::fs::remove_file(&port_file);
    let mut reader = Running(command(browser, profile).args(["--headless=new", "--remote-debugging-port=0", "about:blank"]).spawn()?);
    let end = Instant::now() + Duration::from_secs(30);
    // Two lines: the port it chose, and the connection's path.
    let (port, path) = loop {
        let text = std::fs::read_to_string(&port_file).unwrap_or_default();
        if let Some((port, path)) = text.split_once('\n').and_then(|(a, b)| Some((a.trim().parse::<u16>().ok()?, b.trim().to_string()))).filter(|(_, p)| !p.is_empty()) {
            break (port, path);
        }
        if Instant::now() > end {
            bail!("the browser didn't answer");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let stream = std::net::TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let (mut socket, _) = tungstenite::client(format!("ws://127.0.0.1:{port}{path}"), stream).map_err(|e| anyhow::anyhow!("{e}"))?;
    socket.send(tungstenite::Message::text(json!({ "id": 1, "method": "Storage.getCookies" }).to_string()))?;
    let cookies = loop {
        let message = socket.read()?;
        if !message.is_text() {
            continue;
        }
        let v: Value = serde_json::from_str(message.to_text()?)?;
        if v["id"] == 1 {
            break v["result"]["cookies"].as_array().cloned().context("the browser gave no cookies")?;
        }
    };
    let _ = socket.send(tungstenite::Message::text(json!({ "id": 2, "method": "Browser.close" }).to_string()));
    wait(&mut reader.0, Duration::from_secs(5));
    Ok(cookies)
}

/// The `Cookie` header a browser would send to `https://<host>/`.
fn cookie_header(cookies: &[Value], host: &str) -> String {
    let sent = |c: &&Value| {
        let domain = c["domain"].as_str().unwrap_or_default();
        // A leading dot covers subdomains; without one it's that host only.
        let here = match domain.strip_prefix('.') {
            Some(d) => host == d || host.strip_suffix(d).is_some_and(|sub| sub.ends_with('.')),
            None => host == domain,
        };
        here && c["path"] == "/"
    };
    let pairs: Vec<String> = cookies.iter().filter(sent).filter_map(|c| Some(format!("{}={}", c["name"].as_str()?, c["value"].as_str()?))).collect();
    pairs.join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};

    #[test]
    fn only_the_hosts_own_cookies_are_sent() {
        let c = |name: &str, domain: &str, path: &str| json!({ "name": name, "value": "v", "domain": domain, "path": path });
        let jar = [
            c("SAPISID", ".youtube.com", "/"),
            c("own", "music.youtube.com", "/"),
            c("google", ".google.com", "/"),
            c("www", "www.youtube.com", "/"),
            c("lookalike", ".tube.com", "/"),
            c("deep", ".youtube.com", "/account"),
        ];
        assert_eq!(cookie_header(&jar, "music.youtube.com"), "SAPISID=v; own=v");
    }

    /// The signal that closes the window, on the real sites: their sign-in
    /// pages must not give it, and the sites themselves must.
    #[test]
    #[ignore = "opens four browser windows and needs the internet"]
    fn only_the_site_itself_counts_as_signed_in() {
        let browser = find_browser().expect("Chrome, Edge or Brave");
        let open = |service: Service, url: String| {
            let profile = Profile(std::env::temp_dir().join(format!("anora-test-{}", hex::encode(crate::random_bytes::<8>()))));
            std::fs::create_dir_all(&profile.0).unwrap();
            (service, Running(command(&browser, &profile.0).arg(format!("--app={url}")).spawn().unwrap()), profile)
        };
        let both = [Service::YouTube, Service::Spotify];
        let mut pages = both.map(|s| open(s, s.sign_in_url().into()));
        let mut sites = both.map(|s| open(s, format!("https://{}/", s.site())));
        std::thread::sleep(Duration::from_secs(25));
        let seen = |all: &[(Service, Running, Profile)]| all.iter().map(|(s, _, p)| s.arrived(&p.0)).collect::<Vec<_>>();
        let found = (seen(&pages), seen(&sites));
        pages.iter_mut().chain(&mut sites).for_each(|(_, w, _)| close(&mut w.0));
        assert_eq!(found, (vec![false, false], vec![true, true]));
    }

    /// The whole path with a real browser and a page on this machine in place
    /// of the service: `cargo test -p auth -- --ignored window`.
    #[test]
    #[ignore = "opens a browser window for a few seconds"]
    fn a_closed_windows_cookies_are_read_and_its_profile_deleted() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut s = stream.unwrap();
                let _ = s.read(&mut [0; 4096]);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nSet-Cookie: login=kept; Path=/; Max-Age=86400; HttpOnly\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi");
            }
        });
        let browser = find_browser().expect("Chrome, Edge or Brave");
        let profile = Profile(std::env::temp_dir().join(format!("anora-test-{}", hex::encode(crate::random_bytes::<8>()))));
        std::fs::create_dir_all(&profile.0).unwrap();
        let mut window = Running(command(&browser, &profile.0).arg(format!("--app={url}")).spawn().unwrap());
        std::thread::sleep(Duration::from_secs(5));
        assert!(window.0.try_wait().unwrap().is_none(), "the window's process must last as long as the window");
        let asked = Instant::now();
        close(&mut window.0);
        assert!(asked.elapsed() < Duration::from_secs(9), "the browser quit when asked");
        let cookies = read_cookies(&browser, &profile.0).unwrap();
        assert_eq!(cookie_header(&cookies, "127.0.0.1"), "login=kept");
        let dir = profile.0.clone();
        drop(profile);
        assert!(!dir.exists());
    }
}
