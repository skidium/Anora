//! Generic external plugin host (newline-delimited JSON-RPC over stdio).
//!
//! A plugin is a compiled Rust program shipped as an `.anp` file.
//! Anora knows nothing about the plugin's internals, APIs, or protocols — the
//! plugin advertises its own manifest, providers, qualities and what each
//! provider can do: search, download, stream, lyrics, playlists, song-menu
//! actions, and which player events it wants to hear about.
//! The protocol is documented in `docs/EXTENSIONS.md`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use parking_lot::Mutex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

fn de_null_str<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

fn de_null_vec<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
}

fn de_null_i64<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    Ok(Option::<i64>::deserialize(d)?.unwrap_or(0))
}

fn de_null_bool<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Option::<bool>::deserialize(d)?.unwrap_or(false))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    #[serde(default, deserialize_with = "de_null_str")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub version: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub author: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub description: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub badge: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub cta_label: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub cta_url: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub config_label: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub config_hint: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub default_config_dir: String,
    /// Player events sent to `event` (see `EVENTS`); empty, none.
    #[serde(default, deserialize_with = "de_null_vec")]
    pub events: Vec<String>,
    /// Keeps switches of its own (`settings`, `set_setting`).
    #[serde(default, deserialize_with = "de_null_bool")]
    pub has_settings: bool,
    /// Answers requests as they finish, so several can be under way at once.
    #[serde(default, deserialize_with = "de_null_bool")]
    pub concurrent: bool,
}

/// One of an extension's own switches. The extension stores it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSetting {
    #[serde(default, deserialize_with = "de_null_str")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub label: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub description: String,
    #[serde(default, deserialize_with = "de_null_bool")]
    pub enabled: bool,
}

/// The player events an extension can ask for in its manifest's `events`.
pub const EVENTS: [&str; 5] = ["track_started", "track_paused", "track_resumed", "track_finished", "track_liked"];

/// A command a provider adds to every song's menu (`action`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginAction {
    #[serde(default, deserialize_with = "de_null_str")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub label: String,
}

/// An album, EP, single, or maxi-single returned by `search_albums`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginAlbum {
    #[serde(default, deserialize_with = "de_null_str")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub artists: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub album_type: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub cover_url: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub release_date: String,
    #[serde(default, deserialize_with = "de_null_i64")]
    pub track_count: i64,
    #[serde(default, deserialize_with = "de_null_str")]
    pub provider_id: String,
}

/// One of a provider's playlists (`playlists`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginPlaylist {
    #[serde(default, deserialize_with = "de_null_str")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub description: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub cover_url: String,
    #[serde(default, deserialize_with = "de_null_i64")]
    pub track_count: i64,
}

/// What an action asks Anora to do afterwards: say something, open a page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct PluginActionResult {
    #[serde(default, deserialize_with = "de_null_str")]
    pub message: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub open_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginQualityOption {
    #[serde(default, deserialize_with = "de_null_str")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub label: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub description: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginProvider {
    #[serde(default, deserialize_with = "de_null_str")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub display_name: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub version: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub description: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, deserialize_with = "de_null_str")]
    pub error_message: String,
    #[serde(default)]
    pub has_search: bool,
    #[serde(default)]
    pub has_download: bool,
    /// Plays its songs without downloading them first (`stream`).
    #[serde(default)]
    pub has_stream: bool,
    /// Finds timed lyrics (`lyrics`).
    #[serde(default)]
    pub has_lyrics: bool,
    /// Lists playlists (`playlists`, `playlist_tracks`) Anora can import.
    #[serde(default)]
    pub has_playlists: bool,
    /// Searches and opens albums, EPs, singles, and maxi-singles (`search_albums`, `album_tracks`).
    #[serde(default)]
    pub has_albums: bool,
    /// Commands added to the song menu (`action`).
    #[serde(default, deserialize_with = "de_null_vec")]
    pub actions: Vec<PluginAction>,
    #[serde(default, deserialize_with = "de_null_vec")]
    pub quality_options: Vec<PluginQualityOption>,
}

impl PluginProvider {
    pub fn label(&self) -> &str {
        if self.display_name.is_empty() {
            if self.name.is_empty() { &self.id } else { &self.name }
        } else {
            &self.display_name
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PluginTrack {
    #[serde(default, deserialize_with = "de_null_str")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub artists: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub album_name: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub album_type: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub album_artist: String,
    #[serde(default, deserialize_with = "de_null_i64")]
    pub duration_ms: i64,
    #[serde(default, deserialize_with = "de_null_str")]
    pub cover_url: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub release_date: String,
    #[serde(default, deserialize_with = "de_null_i64")]
    pub track_number: i64,
    #[serde(default, deserialize_with = "de_null_str")]
    pub isrc: String,
    #[serde(default, deserialize_with = "de_null_str")]
    pub provider_id: String,
    #[serde(default, deserialize_with = "de_null_bool")]
    pub explicit: bool,
    #[serde(default)]
    pub extra: Value,
}

#[derive(Clone, Debug)]
pub struct PluginDownloadRequest {
    pub provider_id: String,
    pub quality: String,
    pub output_dir: PathBuf,
    pub embed_metadata: bool,
    pub embed_lyrics: bool,
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub cover_url: String,
    pub duration_ms: i64,
    pub track_number: i64,
    pub release_date: String,
    pub isrc: String,
    pub source_provider: String,
    pub item_id: String,
    pub extra: Value,
}

/// Where an extension's song plays from (`PluginRuntime::stream`).
#[derive(Clone, Debug, PartialEq)]
pub enum PluginStream {
    Url(String),
    File(PathBuf),
}

#[derive(Clone, Debug)]
pub struct PluginDownloadOutcome {
    pub file_path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct VerificationRequired {
    pub plugin_id: String,
    pub provider_id: String,
    pub auth_url: String,
}

impl std::fmt::Display for VerificationRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Verification required for {} ({})", self.provider_id, self.plugin_id)
    }
}

impl std::error::Error for VerificationRequired {}

/// Longest silence before a request is given up on, so a frozen extension
/// can't hold Anora up forever. Starting may fetch what the extension needs,
/// and a download reports progress only as often as it likes.
fn patience(method: &str) -> Duration {
    Duration::from_secs(match method {
        "init" => 10 * 60,
        "download" => 30 * 60,
        _ => 90,
    })
}

/// Requests waiting for their answer, by id; None once the extension exited.
type Waiting = Arc<Mutex<Option<HashMap<u64, Sender<Value>>>>>;

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct PluginRuntime {
    pub path: PathBuf,
    /// The unpacked program that runs (in `plugins/cache`).
    pub program: PathBuf,
    pub manifest: PluginManifest,
    settings: Mutex<Vec<PluginSetting>>,
    stdin: Mutex<ChildStdin>,
    waiting: Waiting,
    /// Held during a request to an extension that takes one at a time.
    turn: Mutex<()>,
    /// Held during a download: progress lines don't say whose they are.
    downloading: Mutex<()>,
    next_id: AtomicU64,
    _process: Process,
}

/// Hands each line the extension writes to the request it answers.
fn read_answers(stdout: impl BufRead, waiting: Waiting) {
    for line in stdout.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(answer) = serde_json::from_str::<Value>(&line) else {
            log::warn!("an extension wrote something other than JSON: {}", line.chars().take(200).collect::<String>());
            continue;
        };
        let mut waiting = waiting.lock();
        let Some(waiting) = waiting.as_mut() else { break };
        match answer["id"].as_u64() {
            // An answer nobody waits for any more is dropped.
            Some(id) => {
                if let Some(tx) = waiting.remove(&id) {
                    let _ = tx.send(answer);
                }
            }
            None => waiting.values().for_each(|tx| {
                let _ = tx.send(answer.clone());
            }),
        }
    }
    *waiting.lock() = None;
}

/// Deletes the unpacked programs in `plugins/cache` that aren't in `used`:
/// every update of an extension leaves its last one there.
pub fn clear_old_programs(data_dir: &Path, used: &[PathBuf]) {
    let Ok(files) = std::fs::read_dir(data_dir.join("plugins").join("cache")) else { return };
    for path in files.flatten().map(|f| f.path()) {
        let ours = path.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()));
        if ours && !used.contains(&path) {
            // One that another Anora runs can't be deleted; it goes next time.
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn prepare_plugin_binary(path: &Path, data_dir: &Path) -> Result<PathBuf> {
    let bytes = std::fs::read(path).with_context(|| format!("reading plugin {}", path.display()))?;
    let payload = bytes.strip_prefix(b"ANP1").unwrap_or(&bytes);
    let hash = format!("{:x}", md5::compute(payload));
    let cache_dir = data_dir.join("plugins").join("cache");
    std::fs::create_dir_all(&cache_dir)?;
    let bin_name = if cfg!(windows) {
        format!("{hash}.exe")
    } else {
        hash
    };
    let cached = cache_dir.join(bin_name);
    if !cached.exists() {
        std::fs::write(&cached, payload)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&cached, std::fs::Permissions::from_mode(0o700));
        }
    }
    Ok(cached)
}

impl PluginRuntime {
    pub fn spawn(path: &Path, data_dir: &Path, config_dir: Option<&str>) -> Result<(Arc<Self>, Vec<PluginProvider>)> {
        if !path.is_file() {
            bail!("Plugin file not found: {}", path.display());
        }
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("anp")) {
            bail!("Extensions are Rust programs packed as .anp files; {} isn't one", path.display());
        }
        let exec_path = prepare_plugin_binary(path, data_dir)?;
        let mut cmd = Command::new(&exec_path);
        cmd.arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd
            .spawn()
            .with_context(|| format!("starting plugin {}", path.display()))?;
        let stdin = child.stdin.take().context("plugin stdin missing")?;
        let stdout = BufReader::new(child.stdout.take().context("plugin stdout missing")?);
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let answers = waiting.clone();
        std::thread::Builder::new().name("extension".into()).spawn(move || read_answers(stdout, answers))?;

        let mut rt = Self {
            path: path.to_path_buf(),
            program: exec_path,
            manifest: PluginManifest::default(),
            settings: Mutex::default(),
            stdin: Mutex::new(stdin),
            waiting,
            turn: Mutex::default(),
            downloading: Mutex::default(),
            next_id: AtomicU64::new(1),
            _process: Process(child),
        };
        let manifest_val = rt.call("manifest", json!({}))?;
        let manifest: PluginManifest =
            serde_json::from_value(manifest_val).context("parsing plugin manifest")?;
        rt.manifest = manifest;

        let effective_config = config_dir
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&rt.manifest.default_config_dir);
        let plugin_data = data_dir.join("plugins").join(&rt.manifest.id);
        std::fs::create_dir_all(&plugin_data)?;
        let providers_val = rt.call(
            "init",
            json!({
                "data_dir": plugin_data.to_string_lossy(),
                "config_dir": effective_config,
            }),
        )?;
        let providers: Vec<PluginProvider> =
            serde_json::from_value(providers_val).context("parsing plugin providers")?;
        if rt.manifest.has_settings {
            // Broken switches are no reason to go without the extension.
            match rt.call("settings", json!({})).and_then(|v| Ok(serde_json::from_value(v)?)) {
                Ok(settings) => *rt.settings.lock() = settings,
                Err(e) => log::warn!("extension {}: its settings didn't load: {e:#}", rt.manifest.id),
            }
        }
        Ok((Arc::new(rt), providers))
    }

    fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.call_with_progress(method, params, |_| {})
    }

    fn call_with_progress(&self, method: &str, params: Value, mut on_progress: impl FnMut(f32)) -> Result<Value> {
        let _download = (method == "download").then(|| self.downloading.lock());
        let _turn = (!self.manifest.concurrent).then(|| self.turn.lock());
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut line = serde_json::to_string(&json!({ "id": id, "method": method, "params": params }))?;
        line.push('\n');

        let (tx, rx) = channel();
        let exited = || anyhow!("Plugin {} exited unexpectedly", self.path.display());
        self.waiting.lock().as_mut().ok_or_else(exited)?.insert(id, tx);
        {
            let mut stdin = self.stdin.lock();
            stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()).context("writing to plugin")?;
        }

        loop {
            let resp = match rx.recv_timeout(patience(method)) {
                Ok(resp) => resp,
                Err(RecvTimeoutError::Disconnected) => return Err(exited()),
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(waiting) = self.waiting.lock().as_mut() {
                        waiting.remove(&id);
                    }
                    bail!("The extension isn't answering. If it keeps happening, turn it off and on in Settings › Extensions");
                }
            };
            if resp["id"].is_null() {
                if let Some(p) = resp["progress"].as_f64() {
                    if method == "download" {
                        on_progress((p as f32).clamp(0.0, 1.0));
                    }
                }
                if resp["error"].is_null() {
                    continue;
                }
            }
            if let Some(err) = resp.get("error").filter(|e| !e.is_null()) {
                let code = err["code"].as_str().unwrap_or("");
                if code == "verification_required" {
                    return Err(anyhow::Error::new(VerificationRequired {
                        plugin_id: self.manifest.id.clone(),
                        provider_id: err["provider_id"].as_str().unwrap_or("").to_string(),
                        auth_url: err["auth_url"].as_str().unwrap_or("").to_string(),
                    }));
                }
                let msg = err["message"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("plugin call failed");
                bail!("{msg}");
            }
            return Ok(resp.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    pub fn list_providers(&self) -> Result<Vec<PluginProvider>> {
        let val = self.call("list_providers", json!({}))?;
        Ok(serde_json::from_value(val)?)
    }

    pub fn set_provider_enabled(&self, provider_id: &str, enabled: bool) -> Result<Vec<PluginProvider>> {
        let val = self.call(
            "set_provider_enabled",
            json!({ "provider_id": provider_id, "enabled": enabled }),
        )?;
        Ok(serde_json::from_value(val)?)
    }

    /// The extension's own switches, as it last gave them.
    pub fn settings(&self) -> Vec<PluginSetting> {
        self.settings.lock().clone()
    }

    pub fn set_setting(&self, id: &str, enabled: bool) -> Result<()> {
        let val = self.call("set_setting", json!({ "id": id, "enabled": enabled }))?;
        *self.settings.lock() = serde_json::from_value(val)?;
        Ok(())
    }

    pub fn search(&self, provider_id: &str, query: &str, limit: isize) -> Result<Vec<PluginTrack>> {
        let val = self.call(
            "search",
            json!({ "provider_id": provider_id, "query": query, "limit": limit }),
        )?;
        let mut tracks: Vec<PluginTrack> = serde_json::from_value(val)?;
        for t in &mut tracks {
            if t.provider_id.is_empty() {
                t.provider_id = provider_id.to_string();
            }
        }
        Ok(tracks)
    }

    pub fn download(&self, req: &PluginDownloadRequest) -> Result<PluginDownloadOutcome> {
        self.download_with_progress(req, |_| {})
    }

    pub fn download_with_progress(&self, req: &PluginDownloadRequest, on_progress: impl FnMut(f32)) -> Result<PluginDownloadOutcome> {
        let val = self.call_with_progress(
            "download",
            json!({
                "provider_id": req.provider_id,
                "quality": req.quality,
                "output_dir": req.output_dir.to_string_lossy(),
                "embed_metadata": req.embed_metadata,
                "embed_lyrics": req.embed_lyrics,
                "track": {
                    "id": req.track_id,
                    "title": req.title,
                    "artist": req.artist,
                    "album": req.album,
                    "album_artist": req.album_artist,
                    "cover_url": req.cover_url,
                    "duration_ms": req.duration_ms,
                    "track_number": req.track_number,
                    "release_date": req.release_date,
                    "isrc": req.isrc,
                    "source_provider": req.source_provider,
                    "item_id": req.item_id,
                    "extra": req.extra,
                }
            }),
            on_progress,
        )?;
        let file_path = val["file_path"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("plugin download returned no file_path")?;
        Ok(PluginDownloadOutcome {
            file_path: PathBuf::from(file_path),
        })
    }

    pub fn search_albums(&self, provider_id: &str, query: &str, limit: isize) -> Result<Vec<PluginAlbum>> {
        let val = self.call(
            "search_albums",
            json!({ "provider_id": provider_id, "query": query, "limit": limit }),
        )?;
        let mut albums: Vec<PluginAlbum> = serde_json::from_value(val)?;
        for a in &mut albums {
            if a.provider_id.is_empty() {
                a.provider_id = provider_id.to_string();
            }
        }
        Ok(albums)
    }

    pub fn album_tracks(&self, provider_id: &str, album_id: &str) -> Result<Vec<PluginTrack>> {
        let val = self.call(
            "album_tracks",
            json!({ "provider_id": provider_id, "album_id": album_id }),
        )?;
        let mut tracks: Vec<PluginTrack> = serde_json::from_value(val)?;
        for t in &mut tracks {
            if t.provider_id.is_empty() {
                t.provider_id = provider_id.to_string();
            }
        }
        Ok(tracks)
    }

    /// Where to play `track` from without downloading it: a link, or a file
    /// the extension made. `{"url": …}` or `{"file_path": …}`.
    pub fn stream(&self, provider_id: &str, track: &PluginTrack) -> Result<PluginStream> {
        let val = self.call("stream", json!({ "provider_id": provider_id, "track": track }))?;
        if let Some(url) = val["url"].as_str().filter(|s| s.starts_with("https://") || s.starts_with("http://")) {
            return Ok(PluginStream::Url(url.to_string()));
        }
        match val["file_path"].as_str().filter(|s| !s.is_empty()) {
            Some(p) => Ok(PluginStream::File(PathBuf::from(p))),
            None => bail!("the extension gave nothing to play"),
        }
    }

    /// Timed lyrics as LRC text, or None when it has none for this song.
    pub fn lyrics(&self, provider_id: &str, title: &str, artist: &str, album: Option<&str>, duration_ms: u64) -> Result<Option<String>> {
        let val = self.call(
            "lyrics",
            json!({ "provider_id": provider_id, "title": title, "artist": artist, "album": album, "duration_ms": duration_ms }),
        )?;
        Ok(val["lrc"].as_str().filter(|s| !s.trim().is_empty()).map(String::from))
    }

    /// The provider's playlists, for importing into Anora.
    pub fn playlists(&self, provider_id: &str) -> Result<Vec<PluginPlaylist>> {
        Ok(serde_json::from_value(self.call("playlists", json!({ "provider_id": provider_id }))?)?)
    }

    /// The songs of one of `playlists`.
    pub fn playlist_tracks(&self, provider_id: &str, playlist_id: &str) -> Result<Vec<PluginTrack>> {
        let val = self.call("playlist_tracks", json!({ "provider_id": provider_id, "playlist_id": playlist_id }))?;
        let mut tracks: Vec<PluginTrack> = serde_json::from_value(val)?;
        for t in &mut tracks {
            if t.provider_id.is_empty() {
                t.provider_id = provider_id.to_string();
            }
        }
        Ok(tracks)
    }

    /// Runs one of the provider's song-menu `actions` on `track` (Anora's
    /// song: `video_id`, `title`, `artist`, `album`, `duration_ms`, `file_path`).
    pub fn action(&self, provider_id: &str, action_id: &str, track: &Value) -> Result<PluginActionResult> {
        let val = self.call("action", json!({ "provider_id": provider_id, "action_id": action_id, "track": track }))?;
        Ok(serde_json::from_value(val).unwrap_or_default())
    }

    /// Tells the extension about a player event it asked for (`manifest.events`).
    /// Its answer is ignored.
    pub fn event(&self, kind: &str, track: &Value) -> Result<()> {
        self.call("event", json!({ "type": kind, "track": track }))?;
        Ok(())
    }

    pub fn complete_verification(&self, provider_id: &str, grant: &str) -> Result<()> {
        self.call(
            "complete_verification",
            json!({ "provider_id": provider_id, "grant": grant }),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_anp_files_load() {
        let dir = std::env::temp_dir().join("anora-only-anp");
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("ext.py");
        std::fs::write(&script, "print()").unwrap();
        let err = PluginRuntime::spawn(&script, &dir, None).err().unwrap().to_string();
        assert!(err.contains(".anp"), "{err}");
    }

    #[test]
    fn answers_reach_the_request_they_belong_to() {
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let ((tx1, one), (tx2, two)) = (channel(), channel());
        waiting.lock().as_mut().unwrap().extend([(1, tx1), (2, tx2)]);
        let written = "{\"progress\":0.5}\nnot json\n{\"id\":9,\"result\":\"late\"}\n{\"id\":2,\"result\":\"b\"}\n{\"id\":1,\"result\":\"a\"}\n";
        read_answers(written.as_bytes(), waiting.clone());
        let results = |rx: std::sync::mpsc::Receiver<Value>| rx.iter().filter_map(|v| v["result"].as_str().map(String::from)).collect::<Vec<_>>();
        assert_eq!((results(one), results(two)), (vec!["a".to_string()], vec!["b".to_string()]));
        // It exited: nobody is left waiting for an answer that can't come.
        assert!(waiting.lock().is_none());
    }

    #[test]
    fn only_unused_programs_are_cleared() {
        let dir = std::env::temp_dir().join(format!("anora-programs-{}", std::process::id()));
        let cache = dir.join("plugins").join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let (used, old, other) = (cache.join(format!("{}.exe", "a1".repeat(16))), cache.join(format!("{}.exe", "b2".repeat(16))), cache.join("notes.txt"));
        [&used, &old, &other].map(|p| std::fs::write(p, "x").unwrap());
        clear_old_programs(&dir, &[used.clone()]);
        assert_eq!([used, old, other].map(|p| p.exists()), [true, false, true]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn new_abilities_parse_and_default_off() {
        let p: PluginProvider = serde_json::from_str(r#"{"id":"a","has_playlists":true,"actions":[{"id":"x","label":"Do X"}]}"#).unwrap();
        assert!(p.has_playlists && p.actions[0].label == "Do X");
        let old: PluginProvider = serde_json::from_str(r#"{"id":"b","actions":null}"#).unwrap();
        assert!(!old.has_playlists && old.actions.is_empty());
        let m: PluginManifest = serde_json::from_str(r#"{"id":"m","events":["track_started"]}"#).unwrap();
        assert_eq!(m.events, ["track_started"]);
        assert!(!m.has_settings);
    }
}
