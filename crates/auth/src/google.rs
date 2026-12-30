//! YouTube Music sign-in.
//!
//! **Device flow** (default): `begin` returns a short code and a URL; the user
//! approves it in their browser; `poll` waits for Google's answer. Tokens are
//! refreshed by `access_token`.
//!
//! **Browser session**: the `Cookie` header from a signed-in
//! music.youtube.com tab, as the extension used it, kept in the keychain and
//! signed per request by `providers::youtube::Credentials`.

use std::time::Duration;

use anyhow::{Result, bail};
use storage::Secrets;

use crate::{Tokens, post_form};

pub const SCOPE: &str = "https://www.googleapis.com/auth/youtube";
const DEVICE_URL: &str = "https://oauth2.googleapis.com/device/code";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const KEY_TOKENS: &str = "google.tokens";
const KEY_COOKIES: &str = "google.cookies";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientConfig {
    pub client_id: String,
    pub client_secret: String,
}

impl ClientConfig {
    /// From `ANORA_GOOGLE_CLIENT_ID` / `ANORA_GOOGLE_CLIENT_SECRET`, at
    /// run time or baked in at build time.
    pub fn from_env() -> Option<Self> {
        let id = std::env::var("ANORA_GOOGLE_CLIENT_ID").ok().or(option_env!("ANORA_GOOGLE_CLIENT_ID").map(String::from))?;
        let secret = std::env::var("ANORA_GOOGLE_CLIENT_SECRET").ok().or(option_env!("ANORA_GOOGLE_CLIENT_SECRET").map(String::from))?;
        Some(Self { client_id: id, client_secret: secret })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub interval: Duration,
    pub expires_in: Duration,
}

/// What signs requests now: tokens, cookies, or nothing (guest).
#[derive(Clone, Debug, PartialEq)]
pub enum Session {
    Guest,
    OAuth(Tokens),
    Cookies { cookie: String, auth_user: u32 },
}

pub fn begin(config: &ClientConfig) -> Result<DeviceCode> {
    let v = post_form(DEVICE_URL, &[("client_id", &config.client_id), ("scope", SCOPE)])?;
    if let Some(e) = v["error"].as_str() {
        bail!("Google refused the sign-in: {e}");
    }
    Ok(DeviceCode {
        device_code: v["device_code"].as_str().unwrap_or("").into(),
        user_code: v["user_code"].as_str().unwrap_or("").into(),
        verification_url: v["verification_url"].as_str().or(v["verification_uri"].as_str()).unwrap_or("https://www.google.com/device").into(),
        interval: Duration::from_secs(v["interval"].as_u64().unwrap_or(5)),
        expires_in: Duration::from_secs(v["expires_in"].as_u64().unwrap_or(1800)),
    })
}

/// Polls until the user approves (or declines, or the code expires); stores the tokens.
pub fn poll(config: &ClientConfig, code: &DeviceCode, cancelled: impl Fn() -> bool) -> Result<Tokens> {
    let deadline = std::time::Instant::now() + code.expires_in;
    let mut interval = code.interval;
    while std::time::Instant::now() < deadline {
        if cancelled() {
            bail!("cancelled");
        }
        std::thread::sleep(interval);
        let v = post_form(
            TOKEN_URL,
            &[
                ("client_id", &config.client_id),
                ("client_secret", &config.client_secret),
                ("device_code", &code.device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        )?;
        match v["error"].as_str() {
            None => {
                let tokens = Tokens::from_response(&v, None)?;
                Secrets.set_json(KEY_TOKENS, &tokens)?;
                Secrets.delete(KEY_COOKIES);
                return Ok(tokens);
            }
            Some("authorization_pending") => {}
            Some("slow_down") => interval += Duration::from_secs(5),
            Some("access_denied") => bail!("The sign-in was declined"),
            Some("expired_token") => bail!("The code expired; try again"),
            Some(other) => bail!("Google: {other}"),
        }
    }
    bail!("The code expired; try again")
}

/// A fresh access token, refreshing (and re-storing) when needed.
pub fn access_token(config: &ClientConfig) -> Result<Option<String>> {
    let Some(mut tokens) = Secrets.get_json::<Tokens>(KEY_TOKENS) else { return Ok(None) };
    if tokens.needs_refresh() {
        let Some(refresh) = tokens.refresh_token.clone() else { return Ok(None) };
        let v = post_form(
            TOKEN_URL,
            &[("client_id", &config.client_id), ("client_secret", &config.client_secret), ("refresh_token", &refresh), ("grant_type", "refresh_token")],
        )?;
        if v["error"].as_str() == Some("invalid_grant") {
            // Revoked or expired: back to guest.
            sign_out();
            bail!("Your YouTube sign-in expired. Sign in again.");
        }
        tokens = Tokens::from_response(&v, Some(&refresh))?;
        Secrets.set_json(KEY_TOKENS, &tokens)?;
    }
    Ok(Some(tokens.access_token))
}

/// Keeps a browser session's cookies (the web build's way in).
pub fn use_cookies(cookie: &str, auth_user: u32) -> Result<()> {
    let cookie = cookie.trim().trim_start_matches("Cookie:").trim();
    if !cookie.contains("SAPISID=") && !cookie.contains("__Secure-3PAPISID=") {
        bail!("That cookie has no SAPISID: copy it from a signed-in music.youtube.com tab");
    }
    Secrets.set_json(KEY_COOKIES, &serde_json::json!({ "cookie": cookie, "authUser": auth_user }))?;
    Secrets.delete(KEY_TOKENS);
    Ok(())
}

/// Keeps the login made in Anora's own sign-in window. A paired browser's
/// logins are set aside from then on, so it can't swap the account.
pub(crate) fn use_window_cookies(cookie: &str) -> Result<()> {
    if !complete_login(cookie) {
        bail!(crate::window::NOT_FINISHED);
    }
    // One retry, as in `use_browser_cookies`.
    let auth_user = session_index(cookie).or_else(|| session_index(cookie)).unwrap_or(0);
    use_cookies(cookie, auth_user)?;
    Secrets.set_json(KEY_COOKIES, &serde_json::json!({ "cookie": cookie, "authUser": auth_user, "source": "window" }))?;
    if crate::bridge::paired() {
        Secrets.set(KEY_DECLINED, "1")?;
    }
    Ok(())
}

/// A desktop browser's agent, so music.youtube.com answers with its normal page.
const BROWSER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

/// The login YouTube Music itself uses with these cookies (its page's
/// `SESSION_INDEX`), rather than index 0, which may be an expired login.
pub fn session_index(cookie: &str) -> Option<u32> {
    let html = crate::agent()
        .get("https://music.youtube.com/")
        .set("Cookie", cookie)
        .set("User-Agent", BROWSER_AGENT)
        .set("Accept-Language", "en")
        .call()
        .ok()?
        .into_string()
        .ok()?;
    let re = regex::Regex::new(r#""SESSION_INDEX":"?(\d+)"#).expect("static regex");
    re.captures(&html)?[1].parse().ok()
}

/// The value of one cookie in a `Cookie` header.
pub fn cookie_value<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').map(str::trim).find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='))
}

/// Stores a session handed over by the browser extension. Returns whether the
/// signed-in identity changed (cookies such as SIDCC rotate constantly; only
/// SAPISID marks another sign-in). An OAuth sign-in is left alone.
pub fn use_browser_cookies(cookie: &str) -> Result<bool> {
    if Secrets.get(KEY_TOKENS).is_some() {
        return Ok(false);
    }
    if browser_declined() {
        // Signed out in the app: keep the offer for "Use Browser Session", don't sign in.
        Secrets.set(KEY_OFFERED, cookie)?;
        return Ok(false);
    }
    let sapisid = |c: &str| cookie_value(c, "SAPISID").or_else(|| cookie_value(c, "__Secure-3PAPISID")).map(String::from);
    let Some(new_id) = sapisid(cookie) else { bail!("the browser isn't signed in to YouTube") };
    let previous = Secrets.get_json::<serde_json::Value>(KEY_COOKIES);
    let old_id = previous.as_ref().and_then(|v| v["cookie"].as_str()).and_then(sapisid);
    let changed = old_id.as_deref() != Some(new_id.as_str());
    let kept = previous.as_ref().and_then(|v| v["authUser"].as_u64()).map(|n| n as u32);
    let auth_user = if changed {
        // One retry: a dropped request here would pin the wrong Google login.
        session_index(cookie).or_else(|| session_index(cookie)).or(kept).unwrap_or(0)
    } else {
        kept.unwrap_or(0)
    };
    let cookie = cookie.to_string();
    if !complete_login(&cookie) {
        // What's kept stays: leftovers of a browser clearing its jar don't sign in.
        bail!("the browser's YouTube login is incomplete (it may be clearing its cookies)");
    }
    Secrets.set_json(KEY_COOKIES, &serde_json::json!({ "cookie": cookie, "authUser": auth_user, "source": "browser" }))?;
    Ok(changed)
}

const KEY_OFFERED: &str = "google.cookies.offered";
const KEY_DECLINED: &str = "google.browser_declined";

/// The user signed out in the app: the extension's hand-offs are kept aside, not used.
pub fn browser_declined() -> bool {
    Secrets.get(KEY_DECLINED).is_some()
}

/// Signs out and stops following the browser until [`accept_browser`].
pub fn decline_browser() {
    let _ = Secrets.set(KEY_DECLINED, "1");
    sign_out();
}

/// Follows the browser again, using the last session it offered. Returns whether one was there.
pub fn accept_browser() -> Result<bool> {
    Secrets.delete(KEY_DECLINED);
    match Secrets.get(KEY_OFFERED) {
        Some(cookie) => {
            Secrets.delete(KEY_OFFERED);
            use_browser_cookies(&cookie)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Whether the session in use came from the browser extension.
pub fn from_browser() -> bool {
    Secrets.get(KEY_TOKENS).is_none()
        && Secrets.get_json::<serde_json::Value>(KEY_COOKIES).is_some_and(|v| v["source"].as_str() == Some("browser"))
}

pub fn session() -> Session {
    if let Some(t) = Secrets.get_json::<Tokens>(KEY_TOKENS) {
        return Session::OAuth(t);
    }
    if let Some(v) = Secrets.get_json::<serde_json::Value>(KEY_COOKIES) {
        if let Some(cookie) = v["cookie"].as_str() {
            return Session::Cookies { cookie: cookie.into(), auth_user: v["authUser"].as_u64().unwrap_or(0) as u32 };
        }
    }
    Session::Guest
}

// ---- Checking a browser session -------------------------------------------------------
//
// (A login made in Anora's own window has no other browser behind it: see
// `renew_window_session`.) The app keeps an exact copy of the browser's Google
// cookies and never rotates or rewrites them: rotating one session from two places (the app and
// the browser) looks to Google like a stolen cookie, and it ends the session
// everywhere. With the browser closed nothing changes the copy, so it keeps
// working; when the browser runs, the extension hands over its newer cookies.

/// Whether a Cookie header holds a whole Google login: `SAPISID` (to sign
/// requests) and `__Secure-1PSID` or `SID` (the session itself). The
/// third-party copies (`__Secure-3P…`) alone leave YouTube signed out.
pub fn complete_login(cookie: &str) -> bool {
    let has = |name: &str| cookie_value(cookie, name).is_some_and(|v| !v.is_empty());
    has("SAPISID") && (has("__Secure-1PSID") || has("SID"))
}

/// Whether YouTube still accepts the kept browser session, by loading
/// music.youtube.com with it (read-only: nothing it answers is kept).
/// `Some(false)` only when YouTube answers signed out, `None` when it couldn't
/// be reached.
pub fn session_alive() -> Option<bool> {
    let stored = Secrets.get_json::<serde_json::Value>(KEY_COOKIES)?;
    let cookie = stored["cookie"].as_str()?;
    let html = crate::agent()
        .get("https://music.youtube.com/")
        .set("Cookie", cookie)
        .set("User-Agent", BROWSER_AGENT)
        .set("Accept-Language", "en")
        .call()
        .ok()?
        .into_string()
        .ok()?;
    if html.contains("\"LOGGED_IN\":true") {
        Some(true)
    } else if html.contains("\"LOGGED_IN\":false") {
        Some(false)
    } else {
        None
    }
}

/// Renews the login made in Anora's own window, as an open YouTube tab does for
/// its own. Returns whether newer cookies were saved. Blocks.
// shortcut: Google decides which cookies it renews; where Chrome ties the login
// to the PC, `__Secure-1PSIDTS` may stay as it was. Renew inside a kept browser
// profile if such logins turn out to end early.
pub fn renew_window_session() -> Result<bool> {
    // Two at once would renew the same cookies twice, which looks like a stolen login.
    static RENEWING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _held = RENEWING.lock().unwrap_or_else(|e| e.into_inner());
    let kept = || Secrets.get_json::<serde_json::Value>(KEY_COOKIES).filter(|v| v["source"] == "window");
    let Some(mut stored) = kept() else { return Ok(false) };
    let old = stored["cookie"].as_str().unwrap_or_default().to_string();
    let new = renewed(&old)?;
    // Signed out, or in again, while Google was answering: leave that alone.
    if new == old || !complete_login(&new) || kept().as_ref() != Some(&stored) {
        return Ok(false);
    }
    stored["cookie"] = new.into();
    Secrets.set_json(KEY_COOKIES, &stored)?;
    Ok(true)
}

/// The cookies after asking Google for newer ones, the way YouTube's pages do.
fn renewed(cookie: &str) -> Result<String> {
    const PAGE: &str = "https://accounts.youtube.com/RotateCookiesPage?origin=https://music.youtube.com&yt_pid=1";
    let page = crate::agent().get(PAGE).set("Cookie", cookie).set("User-Agent", BROWSER_AGENT).set("Referer", "https://music.youtube.com/").call()?;
    let cookie = with_newer(cookie, &page.all("set-cookie"));
    let html = page.into_string()?;
    let re = regex::Regex::new(r"init\('(-?\d+)'").expect("static regex");
    let Some(token) = re.captures(&html).map(|c| c[1].to_string()) else { bail!("Google's renewal page has changed") };
    let answer = crate::agent()
        .post("https://accounts.youtube.com/RotateCookies")
        .set("Cookie", &cookie)
        .set("User-Agent", BROWSER_AGENT)
        .set("Origin", "https://accounts.youtube.com")
        .set("Referer", PAGE)
        .set("Content-Type", "application/json")
        .send_string(&format!("[null,\"{token}\",1]"))?;
    Ok(with_newer(&cookie, &answer.all("set-cookie")))
}

/// A `Cookie` header with the values some `Set-Cookie` headers give. One that
/// only clears a cookie is passed over, so an answer can't empty the login.
fn with_newer(cookie: &str, set: &[&str]) -> String {
    let mut pairs: Vec<(&str, &str)> = cookie.split(';').filter_map(|kv| kv.trim().split_once('=')).collect();
    for (name, value) in set.iter().filter_map(|h| h.split(';').next()?.trim().split_once('=')) {
        if value.is_empty() || value == "EXPIRED" {
            continue;
        }
        match pairs.iter_mut().find(|(n, _)| *n == name) {
            Some(pair) => pair.1 = value,
            None => pairs.push((name, value)),
        }
    }
    pairs.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; ")
}

/// Stops using the account. The user stays signed in to Google itself.
pub fn sign_out() {
    Secrets.delete(KEY_TOKENS);
    Secrets.delete(KEY_COOKIES);
}

#[cfg(test)]
mod cookie_tests {
    use super::{complete_login, with_newer};

    #[test]
    fn newer_cookies_replace_the_old_and_never_clear_them() {
        let set = ["SIDCC=new=; Domain=.youtube.com; Path=/", "SID=EXPIRED; Max-Age=0", "SAPISID=; Max-Age=0", "__Secure-1PSIDTS=ts; Secure"];
        assert_eq!(with_newer("SID=a; SAPISID=b==; SIDCC=old", &set), "SID=a; SAPISID=b==; SIDCC=new=; __Secure-1PSIDTS=ts");
    }

    /// Against a real sign-in in a test copy: `ANORA_DEV_DATA=<its folder>`.
    #[test]
    #[ignore = "needs a signed-in test copy"]
    fn a_renewed_login_still_works() {
        assert!(std::env::var_os("ANORA_DEV_DATA").is_some(), "never on the real library's account");
        let mut v = storage::Secrets.get_json::<serde_json::Value>(super::KEY_COOKIES).expect("signed in");
        assert_ne!(v["source"], "browser");
        v["source"] = "window".into();
        storage::Secrets.set_json(super::KEY_COOKIES, &v).unwrap();
        assert!(super::renew_window_session().unwrap());
        assert_eq!(super::session_alive(), Some(true));
    }

    #[test]
    fn a_login_needs_its_first_party_cookies() {
        assert!(complete_login("SAPISID=a; __Secure-1PSID=b; __Secure-3PSID=c"));
        assert!(!complete_login("__Secure-3PAPISID=a; __Secure-3PSID=c; __Secure-1PSIDTS=d"));
    }
}
