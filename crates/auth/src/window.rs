//! Signing in on the service's own page, with nothing to install.
//!
//! Neither Google nor Spotify lets an app send an account name and password,
//! and Google refuses its sign-in page inside another app's window or in a
//! browser under automation. So the page opens in the person's own default
//! browser, with a new, empty profile of Anora's own and nothing attached to
//! it. Once the service's own site opens in it (its files appear in the
//! profile) or the window is closed, it's shut, the session cookies are read
//! from the profile, and the profile is deleted. Any browser built on Chrome's
//! or Firefox's engine works; for others (Safari) Anora uses one that does. The session is then Anora's alone, so no other browser rotates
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
            || profile.join(format!("storage/default/https+++{}/idb", self.site())).exists()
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
    for browser in browsers() {
        let profile = Profile::new()?;
        let opened = Instant::now();
        let mut window = match browser.open(&profile.0, service.sign_in_url(), at) {
            Ok(window) => window,
            Err(e) => {
                log::warn!("{} didn't open: {e:#}", browser.exe.display());
                continue;
            }
        };
        while window.0.try_wait()?.is_none() {
            match control.0.load(Ordering::Relaxed) {
                FINISH | CANCEL => {
                    window.close();
                    break;
                }
                _ if service.arrived(&profile.0) => {
                    control.finish();
                    // A moment for the page to set its last cookies.
                    std::thread::sleep(Duration::from_secs(2));
                }
                _ => std::thread::sleep(Duration::from_millis(200)),
            }
        }
        match control.0.load(Ordering::Relaxed) {
            CANCEL => return Ok(false),
            // Gone before anyone could have closed it: this browser can't do it.
            0 if opened.elapsed() < Duration::from_secs(2) => {
                log::warn!("{} closed at once", browser.exe.display());
                continue;
            }
            _ => {}
        }
        let cookies = browser.cookies(&profile.0).context("Couldn't read the sign-in")?;
        service.save(&cookies)?;
        return Ok(true);
    }
    bail!("Anora couldn't open the sign-in page in your browser. Use the browser extension in Settings › Account, or install Firefox, Chrome, Edge or Brave and try again.")
}

// ---- The browser -----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    /// Chrome's: Edge, Brave, Opera, Vivaldi, …
    Chromium,
    /// Firefox's: LibreWolf, Zen, Waterfox, Floorp, …
    Gecko,
}

#[derive(Debug)]
struct Browser {
    exe: PathBuf,
    engine: Engine,
}

/// The default browser first, then the common ones, for a default Anora can't
/// read a sign-in from.
// shortcut: Safari, and Snap and Flatpak browsers (which can't open a profile
// outside their sandbox), aren't usable; people with only those use the extension.
fn browsers() -> Vec<Browser> {
    let mut found: Vec<Browser> = Vec::new();
    for exe in default_browser().into_iter().chain(candidates()) {
        if let Some(engine) = engine(&exe).filter(|_| !found.iter().any(|b| b.exe == exe)) {
            found.push(Browser { exe, engine });
        }
    }
    found
}

/// Which engine a browser is built on, by the files that come with it.
fn engine(exe: &Path) -> Option<Engine> {
    // The real program, where the one named is a link to it.
    let real = exe.canonicalize().ok().filter(|p| p.is_file())?;
    let home = real.parent()?.to_path_buf();
    let mut dirs = vec![home.clone(), home.join("../Resources")];
    // Chrome's kind keep theirs in a folder named by version (Windows) or a framework (macOS).
    for parent in [home.clone(), home.join("../Frameworks")] {
        for e in std::fs::read_dir(parent).into_iter().flatten().flatten().filter(|e| e.path().is_dir()) {
            dirs.extend([e.path().join("Resources"), e.path()]);
        }
    }
    // Linux often starts them through a script in /usr/bin.
    if let Some(name) = exe.file_name().filter(|_| cfg!(target_os = "linux")) {
        dirs.extend(["/usr/lib", "/usr/lib64", "/opt", "/usr/share"].map(|d| Path::new(d).join(name)));
    }
    let has = |files: &[&str]| dirs.iter().any(|d| files.iter().any(|f| d.join(f).is_file()));
    if has(&["xul.dll", "libxul.so", "XUL"]) {
        Some(Engine::Gecko)
    } else if has(&["icudtl.dat", "chrome_100_percent.pak"]) {
        Some(Engine::Chromium)
    } else {
        None
    }
}

#[cfg(windows)]
fn default_browser() -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, AssocQueryStringW};
    use windows::core::{PWSTR, w};
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    // SAFETY: `path` outlives the call and `len` is its length.
    unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, w!("https"), w!("open"), Some(PWSTR(path.as_mut_ptr())), &mut len) }.ok().ok()?;
    let exe = PathBuf::from(String::from_utf16_lossy(path.split(|c| *c == 0).next()?));
    // Opera's launcher ends as soon as it has started Opera.
    let opera = exe.with_file_name("opera.exe");
    Some(if exe.file_name()?.eq_ignore_ascii_case("launcher.exe") && opera.is_file() { opera } else { exe })
}

#[cfg(target_os = "macos")]
fn default_browser() -> Option<PathBuf> {
    let ask = r#"ObjC.import("AppKit"); $.NSBundle.bundleWithURL($.NSWorkspace.sharedWorkspace.URLForApplicationToOpenURL($.NSURL.URLWithString("https://example.com"))).executablePath.js"#;
    answer(Command::new("osascript").args(["-l", "JavaScript", "-e", ask])).map(PathBuf::from)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn default_browser() -> Option<PathBuf> {
    let entry = answer(Command::new("xdg-settings").args(["get", "default-web-browser"]))?;
    let share = std::env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or("/usr/local/share:/usr/share".into());
    let home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    let text = home.into_iter().chain(std::env::split_paths(&share)).find_map(|d| std::fs::read_to_string(d.join("applications").join(&entry)).ok())?;
    let program = desktop_program(&text)?;
    // `join` keeps a full path as it is.
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).map(|d| d.join(&program)).find(|p| p.is_file())
}

/// The program a Linux `.desktop` entry starts.
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn desktop_program(entry: &str) -> Option<String> {
    let exec = entry.lines().find_map(|l| l.strip_prefix("Exec="))?.trim();
    if let Some(quoted) = exec.strip_prefix('"') {
        return Some(quoted.split('"').next()?.into());
    }
    // `env NAME=value program` is common.
    exec.split_whitespace().find(|word| *word != "env" && !word.contains('=')).map(String::from)
}

#[cfg(not(windows))]
fn answer(command: &mut Command) -> Option<String> {
    let out = command.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    Some(String::from_utf8(out.stdout).ok()?.trim().to_string()).filter(|s| !s.is_empty())
}

#[cfg(windows)]
fn candidates() -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].iter().filter_map(|v| std::env::var_os(v)).map(PathBuf::from).collect();
    [
        r"Google\Chrome\Application\chrome.exe",
        r"Microsoft\Edge\Application\msedge.exe",
        r"BraveSoftware\Brave-Browser\Application\brave.exe",
        r"Mozilla Firefox\firefox.exe",
    ]
    .iter()
    .flat_map(|exe| roots.iter().map(move |r| r.join(exe)))
    .collect()
}

#[cfg(target_os = "macos")]
fn candidates() -> Vec<PathBuf> {
    let roots = [Some(PathBuf::from("/Applications")), std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"))];
    [("Google Chrome", "Google Chrome"), ("Microsoft Edge", "Microsoft Edge"), ("Brave Browser", "Brave Browser"), ("Firefox", "firefox")]
        .iter()
        .flat_map(|(app, exe)| roots.iter().flatten().map(move |r| r.join(format!("{app}.app/Contents/MacOS/{exe}"))))
        .collect()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn candidates() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    ["google-chrome-stable", "google-chrome", "microsoft-edge-stable", "microsoft-edge", "brave-browser", "chromium", "chromium-browser", "firefox"]
        .iter()
        .flat_map(|exe| std::env::split_paths(&path).map(move |d| d.join(exe)))
        .collect()
}

/// What a new Firefox profile would otherwise open or ask first, and keeping
/// the login when it closes (LibreWolf forgets it by default).
const GECKO_PREFS: &str = r#"user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("browser.tabs.warnOnClose", false);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("privacy.sanitize.sanitizeOnShutdown", false);
"#;

impl Browser {
    /// Opens `url` in a tall window, as other apps' sign-in windows are.
    fn open(&self, profile: &Path, url: &str, at: Option<(i32, i32)>) -> Result<Running> {
        let mut c = match self.engine {
            Engine::Chromium => {
                // Only the page, without tabs and an address bar.
                let mut c = command(&self.exe, profile);
                c.arg(format!("--app={url}")).arg("--window-size=480,780");
                if let Some((x, y)) = at {
                    c.arg(format!("--window-position={x},{y}"));
                }
                c
            }
            Engine::Gecko => {
                std::fs::write(profile.join("user.js"), GECKO_PREFS)?;
                let mut place = json!({ "width": "480", "height": "780", "sizemode": "normal" });
                if let Some((x, y)) = at {
                    place["screenX"] = json!(x.to_string());
                    place["screenY"] = json!(y.to_string());
                }
                std::fs::write(profile.join("xulstore.json"), json!({ "chrome://browser/content/browser.xhtml": { "main-window": place } }).to_string())?;
                let mut c = Command::new(&self.exe);
                c.args(["-no-remote", "-profile"]).arg(profile);
                // Without this the program started ends while the browser goes on.
                if cfg!(windows) {
                    c.arg("--wait-for-browser");
                }
                c.arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
                c
            }
        };
        Ok(Running(c.spawn().context("Couldn't open the sign-in window")?, self.engine))
    }

    /// Every cookie in a closed profile.
    fn cookies(&self, profile: &Path) -> Result<Vec<Value>> {
        match self.engine {
            Engine::Chromium => read_cookies(&self.exe, profile),
            Engine::Gecko => {
                let db = rusqlite::Connection::open(profile.join("cookies.sqlite"))?;
                // It may still be letting go of the file.
                db.busy_timeout(Duration::from_secs(5))?;
                let mut all = db.prepare("SELECT name, value, host, path FROM moz_cookies WHERE originAttributes = ''")?;
                let rows = all.query_map([], |r| {
                    Ok(json!({ "name": r.get::<_, String>(0)?, "value": r.get::<_, String>(1)?, "domain": r.get::<_, String>(2)?, "path": r.get::<_, String>(3)? }))
                })?;
                Ok(rows.collect::<Result<_, _>>()?)
            }
        }
    }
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

fn wait(child: &mut Child, limit: Duration) {
    let end = Instant::now() + limit;
    while Instant::now() < end && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A browser Anora started; ended when dropped.
struct Running(Child, Engine);

impl Running {
    /// Asks the browser to quit, as closing its window would, so it writes its
    /// cookies out first; dropping it ends it if it doesn't answer.
    fn close(&mut self) {
        let pid = self.0.id().to_string();
        #[cfg(windows)]
        let mut ask = {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let mut c = Command::new("taskkill");
            c.args(["/PID", &pid]).creation_flags(CREATE_NO_WINDOW);
            // Firefox's window belongs to a second process, which can only be
            // reached by force; its cookies are written as they're set.
            if self.1 == Engine::Gecko {
                c.args(["/T", "/F"]);
            }
            c
        };
        #[cfg(not(windows))]
        let mut ask = {
            let mut c = Command::new("kill");
            c.args(["-TERM", &pid]);
            c
        };
        let _ = ask.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        wait(&mut self.0, Duration::from_secs(10));
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            if self.1 == Engine::Gecko {
                self.close();
            }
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

/// Every cookie in a closed profile of a Chromium browser, over its DevTools connection
/// (Chrome allows it only for a profile that isn't the person's own).
fn read_cookies(browser: &Path, profile: &Path) -> Result<Vec<Value>> {
    let port_file = profile.join("DevToolsActivePort");
    let _ = std::fs::remove_file(&port_file);
    let mut reader = Running(command(browser, profile).args(["--headless=new", "--remote-debugging-port=0", "about:blank"]).spawn()?, Engine::Chromium);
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

    #[test]
    fn a_desktop_entry_names_its_program() {
        let of = |exec: &str| desktop_program(&format!("[Desktop Entry]\nName=B\nExec={exec}\n")).unwrap();
        assert_eq!(of("/usr/bin/vivaldi-stable %U"), "/usr/bin/vivaldi-stable");
        assert_eq!(of("env MOZ_ENABLE_WAYLAND=1 zen %u"), "zen");
        assert_eq!(of("\"/opt/My Browser/browser\" %u"), "/opt/My Browser/browser");
    }

    /// The default browser, or the one at `ANORA_TEST_BROWSER`.
    fn test_browser() -> Browser {
        let browser = match std::env::var_os("ANORA_TEST_BROWSER").map(PathBuf::from) {
            Some(exe) => Browser { engine: engine(&exe).expect("a browser Anora can use"), exe },
            None => browsers().into_iter().next().expect("a browser Anora can use"),
        };
        eprintln!("default: {:?}, testing {browser:?}", default_browser());
        browser
    }

    #[test]
    #[ignore = "opens the default browser for a few seconds"]
    fn cancelling_closes_the_window() {
        let control = std::sync::Arc::new(Control::default());
        let later = control.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(8));
            later.cancel();
        });
        let opened = Instant::now();
        assert!(!sign_in(Service::YouTube, None, &control).unwrap());
        assert!(opened.elapsed() > Duration::from_secs(8), "the window stayed open until then");
    }

    /// The signal that closes the window, on the real sites: their sign-in
    /// pages must not give it, and the sites themselves must.
    #[test]
    #[ignore = "opens four browser windows and needs the internet"]
    fn only_the_site_itself_counts_as_signed_in() {
        let browser = test_browser();
        // One at a time, as in the app: Firefox holds back a second window's page.
        let signals = |service: Service, url: String, limit: u64| {
            let profile = Profile(std::env::temp_dir().join(format!("anora-test-{}", hex::encode(crate::random_bytes::<8>()))));
            std::fs::create_dir_all(&profile.0).unwrap();
            let mut window = browser.open(&profile.0, &url, Some((0, 0))).unwrap();
            let opened = Instant::now();
            while opened.elapsed() < Duration::from_secs(limit) && !service.arrived(&profile.0) {
                std::thread::sleep(Duration::from_millis(500));
            }
            window.close();
            service.arrived(&profile.0)
        };
        for service in [Service::YouTube, Service::Spotify] {
            assert!(signals(service, format!("https://{}/", service.site()), 40), "{service:?}'s site");
            assert!(!signals(service, service.sign_in_url().into(), 20), "{service:?}'s sign-in page");
        }
    }

    /// The whole path with a real browser and a page on this machine in place
    /// of the service: `cargo test -p auth -- --ignored window`.
    #[test]
    #[ignore = "opens a browser window for a few seconds"]
    fn a_closed_windows_cookies_are_read_and_its_profile_deleted() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        let (visited, visit) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut s = stream.unwrap();
                let _ = s.read(&mut [0; 4096]);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nSet-Cookie: login=kept; Path=/; Max-Age=86400; HttpOnly\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi");
                let _ = visited.send(());
            }
        });
        let browser = test_browser();
        let profile = Profile(std::env::temp_dir().join(format!("anora-test-{}", hex::encode(crate::random_bytes::<8>()))));
        std::fs::create_dir_all(&profile.0).unwrap();
        let mut window = browser.open(&profile.0, &url, None).unwrap();
        visit.recv_timeout(Duration::from_secs(30)).expect("the page opened");
        std::thread::sleep(Duration::from_secs(3));
        assert!(window.0.try_wait().unwrap().is_none(), "the window's process must last as long as the window");
        let asked = Instant::now();
        window.close();
        assert!(asked.elapsed() < Duration::from_secs(9), "the browser quit when asked");
        let cookies = browser.cookies(&profile.0).unwrap();
        assert_eq!(cookie_header(&cookies, "127.0.0.1"), "login=kept");
        let dir = profile.0.clone();
        drop(profile);
        assert!(!dir.exists());
    }
}
