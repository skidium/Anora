//! Where bytes come from: a local file, an HTTP file read with range
//! requests (googlevideo, module files), or a list of segments (DASH / HLS
//! from modules). All three are symphonia `MediaSource`s.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use parking_lot::Mutex;
use symphonia::core::io::MediaSource;

/// What to play.
#[derive(Clone, Debug, PartialEq)]
pub enum Media {
    File(PathBuf),
    Http { url: String, length: Option<u64> },
    /// An init segment (duration 0) and media segments, in order.
    Segments { urls: Vec<String>, durations: Vec<f64> },
}

static AGENT: Mutex<Option<ureq::Agent>> = Mutex::new(None);

/// Shared keep-alive HTTP client so opening a track or advancing a window
/// reuses existing TCP/TLS connections instead of handshaking every time.
fn agent() -> ureq::Agent {
    let mut slot = AGENT.lock();
    slot.get_or_insert_with(|| {
        ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout_read(Duration::from_secs(20)).build()
    })
    .clone()
}

/// Drops pooled connections after the phone moves between Wi-Fi and mobile data.
pub fn network_changed() {
    *AGENT.lock() = None;
}

/// Worded without the URL: a stream address is long and only means
/// something to YouTube.
fn http_err(e: ureq::Error) -> io::Error {
    match e {
        ureq::Error::Status(code, _) => io::Error::other(format!("the server refused the audio (status {code})")),
        ureq::Error::Transport(t) => io::Error::other(format!("the audio couldn't be fetched ({})", t.kind())),
    }
}

/// A connection that broke off. Never `UnexpectedEof`, which TLS reports for a
/// cut connection and the decoder takes for the end of the song.
fn cut_off(e: io::Error) -> io::Error {
    io::Error::other(format!("the audio couldn't be fetched ({e})"))
}

/// googlevideo throttles long single reads; 1 MiB windows stream at line rate.
const CHUNK: u64 = 1 << 20;
/// Forward seeks within this distance inside an open window drain the stream
/// instead of opening a new HTTP request.
const DRAIN_LIMIT: u64 = 64 << 10;
/// Max bytes inspected at the start of an HTTP file for fragmented MP4 (`moov`/`sidx`).
const PROBE_BYTES: usize = 16 << 10;

#[derive(Clone, Debug)]
struct SidxEntry {
    start_sec: f64,
    end_sec: f64,
    offset: u64,
}

#[derive(Clone, Debug)]
struct FragIndex {
    /// Raw `ftyp` + `moov` bytes (everything before `sidx`).
    init: Vec<u8>,
    entries: Vec<SidxEntry>,
}

/// Remembers `ftyp+moov+sidx` for the last few URLs so seeking inside a
/// playing song skips re-fetching the header.
fn frag_cache() -> &'static Mutex<VecDeque<(String, FragIndex)>> {
    static CACHE: OnceLock<Mutex<VecDeque<(String, FragIndex)>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn cache_get_frag(url: &str) -> Option<FragIndex> {
    frag_cache().lock().iter().find(|(u, _)| u == url).map(|(_, f)| f.clone())
}

fn cache_put_frag(url: &str, frag: FragIndex) {
    let mut c = frag_cache().lock();
    c.retain(|(u, _)| u != url);
    c.push_back((url.to_string(), frag));
    while c.len() > 8 {
        c.pop_front();
    }
}

/// Larger files than this are only read as they play.
const LOAD_MAX: u64 = 64 << 20;

/// The parts of one HTTP file already here, by `CHUNK` number.
struct Loaded {
    url: String,
    len: u64,
    parts: Mutex<HashMap<u64, Arc<Vec<u8>>>>,
}

impl Loaded {
    /// The parts of `url`, kept for the last few songs so a seek or a repeat
    /// doesn't fetch them again.
    fn of(url: &str, len: u64) -> Arc<Self> {
        static RECENT: OnceLock<Mutex<VecDeque<Arc<Loaded>>>> = OnceLock::new();
        let mut recent = RECENT.get_or_init(Default::default).lock();
        let found = recent.iter().position(|l| l.url == url && l.len == len).and_then(|i| recent.remove(i));
        let song = found.unwrap_or_else(|| Arc::new(Self { url: url.into(), len, parts: Default::default() }));
        recent.push_back(song.clone());
        while recent.len() > 3 {
            recent.pop_front();
        }
        song
    }

    fn part(&self, pos: u64) -> Option<Arc<Vec<u8>>> {
        self.parts.lock().get(&(pos / CHUNK)).cloned()
    }

    fn keep(&self, part: u64, bytes: Vec<u8>) {
        if self.len <= LOAD_MAX {
            self.parts.lock().insert(part, Arc::new(bytes));
        }
    }

    /// Fetches the rest of the file in the background, from `pos` on and then
    /// what is before it, waiting out a lost connection. Stops once `reader` is gone.
    fn fetch_rest(self: Arc<Self>, pos: u64, reader: Weak<()>) {
        let count = self.len.div_ceil(CHUNK);
        if self.len > LOAD_MAX || self.parts.lock().len() as u64 == count {
            return;
        }
        let _ = std::thread::Builder::new().name("song-loader".into()).spawn(move || {
            // The reader's own first bytes come first.
            std::thread::sleep(Duration::from_millis(500));
            let first = pos / CHUNK + 1;
            for part in (first..count).chain(0..first.min(count)) {
                while !self.parts.lock().contains_key(&part) {
                    if reader.strong_count() == 0 {
                        return;
                    }
                    match self.fetch(part) {
                        Ok(Some(bytes)) => self.keep(part, bytes),
                        // Refused: the reader finds out when it gets there.
                        Ok(None) => return,
                        Err(_) => std::thread::sleep(Duration::from_secs(2)),
                    }
                }
            }
        });
    }

    /// One part; `None` if the server won't give it.
    fn fetch(&self, part: u64) -> io::Result<Option<Vec<u8>>> {
        let start = part * CHUNK;
        let end = (start + CHUNK).min(self.len) - 1;
        let resp = match agent().get(&self.url).set("Range", &format!("bytes={start}-{end}")).call() {
            Ok(r) if r.status() == 206 => r,
            Ok(_) | Err(ureq::Error::Status(400..=499, _)) => return Ok(None),
            Err(e) => return Err(http_err(e)),
        };
        let mut bytes = Vec::with_capacity((end - start + 1) as usize);
        resp.into_reader().take(end - start + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != end - start + 1 {
            return Err(io::Error::other("cut short"));
        }
        Ok(Some(bytes))
    }
}

fn be_u16(b: &[u8], off: usize) -> Option<u16> {
    b.get(off..off + 2).map(|s| u16::from_be_bytes([s[0], s[1]]))
}

fn be_u32(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be_u64(b: &[u8], off: usize) -> Option<u64> {
    b.get(off..off + 8).map(|s| u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

/// Parses `ftyp` + `moov` (with `mvex`) + `sidx` at the start of a fragmented
/// MP4 (such as YouTube's `audio/mp4` streams). Returns `None` for non-fMP4
/// files or if the boxes don't fit in `buf`.
fn parse_fmp4_index(buf: &[u8]) -> Option<FragIndex> {
    let mut off = 0usize;
    let mut init_end: Option<usize> = None;
    let mut has_mvex = false;
    while off + 8 <= buf.len() {
        let size32 = be_u32(buf, off)? as u64;
        let kind = buf.get(off + 4..off + 8)?;
        let (header, size) = if size32 == 1 {
            (16usize, be_u64(buf, off + 8)? as usize)
        } else if size32 == 0 {
            (8usize, buf.len() - off)
        } else {
            (8usize, size32 as usize)
        };
        if size < header || off + size > buf.len() {
            return None;
        }
        let end = off + size;
        match kind {
            b"ftyp" => {}
            b"moov" => {
                // Check for a direct child `mvex` box inside `moov`.
                let mut child = off + header;
                while child + 8 <= end {
                    let cs = be_u32(buf, child)? as usize;
                    let ck = buf.get(child + 4..child + 8)?;
                    if cs < 8 || child + cs > end {
                        break;
                    }
                    if ck == b"mvex" {
                        has_mvex = true;
                        break;
                    }
                    child += cs;
                }
                init_end = Some(end);
            }
            b"sidx" => {
                let init_end = init_end?;
                if !has_mvex {
                    return None;
                }
                let p = off + header;
                let version = *buf.get(p)?;
                let timescale = be_u32(buf, p + 8)? as f64;
                if timescale <= 0.0 {
                    return None;
                }
                let (mut cur_time, first_offset, count_off) = if version == 0 {
                    (be_u32(buf, p + 12)? as u64, be_u32(buf, p + 16)? as u64, p + 22)
                } else if version == 1 {
                    (be_u64(buf, p + 12)?, be_u64(buf, p + 20)?, p + 30)
                } else {
                    return None;
                };
                let count = be_u16(buf, count_off)? as usize;
                let mut ref_off = count_off + 2;
                if count == 0 || ref_off + count * 12 > end {
                    return None;
                }
                let mut cur_offset = end as u64 + first_offset;
                let mut entries = Vec::with_capacity(count);
                for _ in 0..count {
                    let w0 = be_u32(buf, ref_off)?;
                    let dur = be_u32(buf, ref_off + 4)? as u64;
                    let ref_size = (w0 & 0x7FFF_FFFF) as u64;
                    let start_sec = cur_time as f64 / timescale;
                    cur_time += dur;
                    let end_sec = cur_time as f64 / timescale;
                    entries.push(SidxEntry { start_sec, end_sec, offset: cur_offset });
                    cur_offset += ref_size;
                    ref_off += 12;
                }
                return Some(FragIndex { init: buf[..init_end].to_vec(), entries });
            }
            _ => return None,
        }
        off = end;
    }
    None
}

/// A seekable HTTP file over `Range` requests, streamed progressively inside
/// one cached window so decoding begins as soon as the first bytes arrive.
///
/// For fragmented MP4 streams (`ftyp` + `moov`/`mvex` + `sidx`, like YouTube's
/// `audio/mp4`), `is_seekable()` reports `false` so symphonia doesn't walk
/// every `moof` box in the file over 20+ HTTP requests before playing frame 0.
/// Seeks instead reopen directly at the target `sidx` fragment offset with the
/// cached init bytes spliced in front.
pub struct HttpSource {
    agent: ureq::Agent,
    url: String,
    len: u64,
    pos: u64,
    window_start: u64,
    window_end: u64,
    window: Vec<u8>,
    active: Option<Box<dyn Read + Send + Sync>>,
    seekable: bool,
    /// When starting mid-file on a fragmented MP4, serves cached `ftyp+moov`
    /// bytes before reading from `active` at the target fragment's byte offset.
    prefix: Vec<u8>,
    prefix_pos: usize,
    /// Media timestamp (seconds) of the first byte returned by this source.
    start_offset: f64,
    loaded: Arc<Loaded>,
    /// Dropped with this source, which stops its background loading.
    alive: Arc<()>,
}

impl HttpSource {
    pub fn open(url: &str, length: Option<u64>, start_sec: f64) -> io::Result<Self> {
        let src = Self::open_at(url, length, start_sec)?;
        src.loaded.clone().fetch_rest(src.pos, Arc::downgrade(&src.alive));
        Ok(src)
    }

    fn open_at(url: &str, length: Option<u64>, start_sec: f64) -> io::Result<Self> {
        let agent = agent();
        let len = match length {
            Some(l) => l,
            None => {
                // A one-byte range tells the total in Content-Range.
                let resp = agent.get(url).set("Range", "bytes=0-0").call().map_err(http_err)?;
                resp.header("Content-Range")
                    .and_then(|r| r.rsplit('/').next())
                    .and_then(|n| n.parse().ok())
                    .or_else(|| resp.header("Content-Length").and_then(|n| n.parse().ok()))
                    .ok_or_else(|| io::Error::other("the server didn't say how long the file is"))?
            }
        };
        let mut src = Self {
            agent,
            url: url.into(),
            len,
            pos: 0,
            window_start: 0,
            window_end: 0,
            window: Vec::new(),
            active: None,
            seekable: true,
            prefix: Vec::new(),
            prefix_pos: 0,
            start_offset: 0.0,
            loaded: Loaded::of(url, len),
            alive: Arc::new(()),
        };
        if len == 0 {
            return Ok(src);
        }

        // Fast path: seeking into a cached fragmented MP4 skips reading from 0.
        if let Some(frag) = cache_get_frag(url) {
            if start_sec > 0.05 {
                return src.start_at_fragment(frag, start_sec);
            }
            if src.loaded.part(0).is_some() {
                src.seekable = false;
                return Ok(src);
            }
        }

        // Open the first window and peek up to PROBE_BYTES (already in memory)
        // to detect fragmented MP4s with a `sidx` index.
        src.open_window(0)?;
        let mut want = (len as usize).min(PROBE_BYTES);
        let mut scratch = [0u8; 4096];
        while src.window.len() < want {
            let n = want.min(src.window.len() + scratch.len()) - src.window.len();
            let got = match src.active.as_mut() {
                Some(r) => r.read(&mut scratch[..n]).map_err(cut_off)?,
                None => 0,
            };
            if got == 0 {
                break;
            }
            src.window.extend_from_slice(&scratch[..got]);
            // Stop peeking as soon as we have parsed `sidx` or ruled out fMP4.
            if src.window.len() >= 8 {
                let first = &src.window[4..8];
                if first != b"ftyp" {
                    break;
                }
                if parse_fmp4_index(&src.window).is_some() {
                    break;
                }
                // Don't keep reading past 16 KiB if it wasn't fMP4.
                want = (len as usize).min(PROBE_BYTES);
            }
        }

        if let Some(frag) = parse_fmp4_index(&src.window) {
            cache_put_frag(url, frag.clone());
            if start_sec > 0.05 {
                return src.start_at_fragment(frag, start_sec);
            }
            // Sequential fMP4 read from byte 0: 1 HTTP request, zero moof walking.
            src.seekable = false;
        }
        Ok(src)
    }

    fn start_at_fragment(mut self, frag: FragIndex, start_sec: f64) -> io::Result<Self> {
        let entry = frag
            .entries
            .iter()
            .find(|e| e.end_sec > start_sec)
            .or_else(|| frag.entries.last());
        let Some(entry) = entry else {
            return Ok(self);
        };
        self.start_offset = entry.start_sec;
        self.seekable = false;
        self.prefix = frag.init;
        self.prefix_pos = 0;
        self.pos = entry.offset;
        self.window.clear();
        self.window_start = entry.offset;
        self.window_end = entry.offset;
        self.active = None;
        if self.loaded.part(entry.offset).is_none() {
            self.open_window(entry.offset)?;
        }
        Ok(self)
    }

    fn open_window(&mut self, start: u64) -> io::Result<()> {
        // Up to the end of its part, so whole parts can be kept.
        let end = ((start / CHUNK + 1) * CHUNK).min(self.len) - 1;
        let mut attempt = 0;
        loop {
            let result = self.agent.get(&self.url).set("Range", &format!("bytes={start}-{end}")).call();
            match result {
                Ok(resp) => {
                    let span = (end - start + 1) as usize;
                    self.window_start = start;
                    self.window_end = end + 1;
                    self.window.clear();
                    if self.window.capacity() < span.min(64 << 10) {
                        self.window.reserve(span.min(64 << 10));
                    }
                    self.active = Some(Box::new(resp.into_reader().take(end - start + 1)));
                    return Ok(());
                }
                Err(e) if attempt < 3 && !matches!(e, ureq::Error::Status(401 | 403 | 404 | 410, _)) => {
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(300 * attempt));
                }
                Err(e) => {
                    self.active = None;
                    return Err(http_err(e));
                }
            }
        }
    }
}

impl Read for HttpSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // Serve cached `ftyp+moov` prefix first when resuming mid-file.
        if self.prefix_pos < self.prefix.len() {
            let n = buf.len().min(self.prefix.len() - self.prefix_pos);
            buf[..n].copy_from_slice(&self.prefix[self.prefix_pos..self.prefix_pos + n]);
            self.prefix_pos += n;
            return Ok(n);
        }
        if self.pos >= self.len {
            return Ok(0);
        }
        // Serve straight from bytes already downloaded in this window.
        let buffered_end = self.window_start + self.window.len() as u64;
        if self.pos >= self.window_start && self.pos < buffered_end {
            let offset = (self.pos - self.window_start) as usize;
            let n = buf.len().min(self.window.len() - offset);
            buf[..n].copy_from_slice(&self.window[offset..offset + n]);
            self.pos += n as u64;
            return Ok(n);
        }

        if let Some(part) = self.loaded.part(self.pos) {
            let at = (self.pos % CHUNK) as usize;
            let n = buf.len().min(part.len() - at);
            buf[..n].copy_from_slice(&part[at..at + n]);
            self.pos += n as u64;
            self.active = None;
            return Ok(n);
        }

        let mut retries = 0u32;
        loop {
            let buffered_end = self.window_start + self.window.len() as u64;
            let can_continue = self.active.is_some()
                && self.pos >= buffered_end
                && self.pos < self.window_end
                && self.pos <= buffered_end + DRAIN_LIMIT;
            if !can_continue {
                self.open_window(self.pos)?;
            }

            // Small forward seek within the open window: drain and cache the gap.
            let buffered_end = self.window_start + self.window.len() as u64;
            if self.pos > buffered_end {
                let mut left = (self.pos - buffered_end) as usize;
                let mut scratch = [0u8; 8192];
                let mut failed = None;
                while left > 0 {
                    let want = left.min(scratch.len());
                    let res = self.active.as_mut().unwrap().read(&mut scratch[..want]);
                    match res {
                        Ok(0) => {
                            self.active = None;
                            break;
                        }
                        Ok(n) => {
                            self.window.extend_from_slice(&scratch[..n]);
                            left -= n;
                        }
                        Err(e) => {
                            failed = Some(e);
                            break;
                        }
                    }
                }
                if let Some(e) = failed {
                    self.active = None;
                    if retries < 3 {
                        retries += 1;
                        std::thread::sleep(Duration::from_millis(200 * retries as u64));
                        continue;
                    }
                    return Err(cut_off(e));
                }
                if self.active.is_none() {
                    continue;
                }
            }

            let res = self.active.as_mut().unwrap().read(buf);
            match res {
                Ok(0) => {
                    self.active = None;
                    // End of current window, or server closed early: reopen if more file remains.
                    if self.pos >= self.len {
                        return Ok(0);
                    }
                    if self.pos < self.window_end && retries >= 3 {
                        return Err(cut_off(io::Error::other("cut short")));
                    }
                    if self.pos < self.window_end {
                        retries += 1;
                    }
                }
                Ok(n) => {
                    self.window.extend_from_slice(&buf[..n]);
                    self.pos += n as u64;
                    if self.window_start % CHUNK == 0 && self.window_start + self.window.len() as u64 == self.window_end {
                        self.loaded.keep(self.window_start / CHUNK, self.window.clone());
                    }
                    return Ok(n);
                }
                Err(e) => {
                    self.active = None;
                    if retries < 3 {
                        retries += 1;
                        std::thread::sleep(Duration::from_millis(200 * retries as u64));
                        continue;
                    }
                    return Err(cut_off(e));
                }
            }
        }
    }
}

impl Seek for HttpSource {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        if !self.seekable {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "fragmented stream"));
        }
        let target = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::End(d) => self.len as i64 + d,
            SeekFrom::Current(d) => self.pos as i64 + d,
        };
        if target < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before start"));
        }
        self.pos = (target as u64).min(self.len);
        Ok(self.pos)
    }
}

impl MediaSource for HttpSource {
    fn is_seekable(&self) -> bool {
        self.seekable
    }
    fn byte_len(&self) -> Option<u64> {
        if self.seekable { Some(self.len) } else { None }
    }
}

/// Segments read one after another as one stream. Not byte-seekable; the
/// decoder seeks by reopening from the segment that holds the time.
pub struct SegmentSource {
    agent: ureq::Agent,
    urls: Vec<String>,
    next: usize,
    current: Option<Box<dyn Read + Send + Sync>>,
}

impl SegmentSource {
    /// Starts with the init segment (if any), then media segment `from`.
    pub fn open(urls: Vec<String>, has_init: bool, from: usize) -> Self {
        let mut order: Vec<String> = Vec::new();
        if has_init {
            order.push(urls[0].clone());
        }
        let first_media = if has_init { 1 } else { 0 };
        order.extend(urls.into_iter().skip(first_media + from));
        Self { agent: agent(), urls: order, next: 0, current: None }
    }
}

impl Read for SegmentSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if let Some(r) = self.current.as_mut() {
                let n = r.read(buf).map_err(cut_off)?;
                if n > 0 {
                    return Ok(n);
                }
                self.current = None;
            }
            let Some(url) = self.urls.get(self.next) else { return Ok(0) };
            self.next += 1;
            let resp = self.agent.get(url).call().map_err(http_err)?;
            let mut bytes = Vec::new();
            resp.into_reader().read_to_end(&mut bytes).map_err(cut_off)?;
            self.current = Some(Box::new(io::Cursor::new(bytes)));
        }
    }
}

impl Seek for SegmentSource {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "segmented stream"))
    }
}

impl MediaSource for SegmentSource {
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        None
    }
}

/// Opens `media` from `start_sec`. Returns the source, a hint extension, and
/// the time the source actually starts at (segments start on a boundary).
pub fn open(media: &Media, start_sec: f64) -> io::Result<(Box<dyn MediaSource>, Option<String>, f64)> {
    match media {
        Media::File(path) => {
            let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
            Ok((Box::new(std::fs::File::open(path)?), ext, 0.0))
        }
        Media::Http { url, length } => {
            let ext = url::Url::parse(url).ok().and_then(|u| u.path().rsplit('.').next().filter(|e| e.len() <= 4).map(str::to_ascii_lowercase));
            let src = HttpSource::open(url, *length, start_sec)?;
            let offset = src.start_offset;
            Ok((Box::new(src), ext, offset))
        }
        Media::Segments { urls, durations } => {
            let has_init = durations.first() == Some(&0.0);
            let media_durs: &[f64] = if has_init { &durations[1..] } else { durations };
            let mut t = 0.0;
            let mut from = 0;
            for (i, d) in media_durs.iter().enumerate() {
                if t + d > start_sec {
                    from = i;
                    break;
                }
                t += d;
                from = i + 1;
            }
            from = from.min(media_durs.len().saturating_sub(1));
            let offset: f64 = media_durs[..from].iter().sum();
            let ext = urls.last().and_then(|u| u.split('?').next()).and_then(|u| u.rsplit('.').next()).map(str::to_ascii_lowercase);
            Ok((Box::new(SegmentSource::open(urls.clone(), has_init, from)), ext, offset))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serves `len` bytes (each its position mod 251) by range, for `answers`
    /// requests; `cut` closes every connection halfway through its body.
    fn serve(len: u64, answers: usize, cut: bool) -> String {
        use std::io::Write;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/song", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for conn in server.incoming().take(answers) {
                let mut conn = conn.unwrap();
                let (mut head, mut b) = (Vec::new(), [0u8; 1]);
                while !head.ends_with(b"\r\n\r\n") && conn.read(&mut b).unwrap_or(0) == 1 {
                    head.push(b[0]);
                }
                let head = String::from_utf8_lossy(&head).to_lowercase();
                let range = head.split("bytes=").nth(1).and_then(|r| r.lines().next()).unwrap();
                let (from, to) = range.split_once('-').unwrap();
                let (from, to): (u64, u64) = (from.parse().unwrap(), to.parse().unwrap());
                let body: Vec<u8> = (from..=to).map(|i| (i % 251) as u8).collect();
                let sent = if cut { body.len() / 2 } else { body.len() };
                let _ = write!(conn, "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{to}/{len}\r\nConnection: close\r\n\r\n", body.len());
                let _ = conn.write_all(&body[..sent]);
            }
        });
        url
    }

    #[test]
    fn a_cut_connection_is_an_error_not_the_end() {
        let url = serve(1000, usize::MAX, true);
        let mut src = HttpSource::open(&url, Some(1000), 0.0).unwrap();
        // Each new request still brings half of what is left, until too little comes.
        let e = src.read_to_end(&mut Vec::new());
        assert!(e.as_ref().is_err_and(|e| e.kind() != io::ErrorKind::UnexpectedEof), "{e:?}");
    }

    #[test]
    fn the_rest_loads_while_the_start_plays() {
        let len = 3 * CHUNK + 500;
        // One request for the reader, one for each part after the first.
        let url = serve(len, 4, false);
        let mut src = HttpSource::open(&url, Some(len), 0.0).unwrap();
        let mut start = [0u8; 100];
        src.read_exact(&mut start).unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while src.loaded.parts.lock().len() < 3 {
            assert!(std::time::Instant::now() < until, "the rest didn't load");
            std::thread::sleep(Duration::from_millis(20));
        }
        // The server is gone by now: a reader further on needs nothing from it.
        src.pos = 2 * CHUNK;
        let mut rest = Vec::new();
        src.read_to_end(&mut rest).unwrap();
        assert_eq!(rest.len() as u64, len - 2 * CHUNK);
        assert!(rest.iter().enumerate().all(|(i, b)| *b as u64 == (2 * CHUNK + i as u64) % 251));
    }

    fn box_of(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn parses_fmp4_sidx_v0() {
        let ftyp = box_of(b"ftyp", b"dash\0\0\0\0iso6");
        let mvex = box_of(b"mvex", &[0; 4]);
        let moov = box_of(b"moov", &mvex);
        let mut sidx_body = Vec::new();
        sidx_body.extend_from_slice(&[0, 0, 0, 0]); // version 0 + flags
        sidx_body.extend_from_slice(&1u32.to_be_bytes()); // ref id
        sidx_body.extend_from_slice(&1000u32.to_be_bytes()); // timescale 1 kHz
        sidx_body.extend_from_slice(&0u32.to_be_bytes()); // earliest pts
        sidx_body.extend_from_slice(&0u32.to_be_bytes()); // first offset
        sidx_body.extend_from_slice(&0u16.to_be_bytes()); // reserved
        sidx_body.extend_from_slice(&2u16.to_be_bytes()); // 2 entries
        // entry 1: 100 bytes, 10.0 s
        sidx_body.extend_from_slice(&100u32.to_be_bytes());
        sidx_body.extend_from_slice(&10_000u32.to_be_bytes());
        sidx_body.extend_from_slice(&0u32.to_be_bytes());
        // entry 2: 200 bytes, 12.5 s
        sidx_body.extend_from_slice(&200u32.to_be_bytes());
        sidx_body.extend_from_slice(&12_500u32.to_be_bytes());
        sidx_body.extend_from_slice(&0u32.to_be_bytes());
        let sidx = box_of(b"sidx", &sidx_body);

        let mut data = Vec::new();
        data.extend_from_slice(&ftyp);
        data.extend_from_slice(&moov);
        let init_end = data.len();
        data.extend_from_slice(&sidx);
        let base = data.len() as u64;

        let idx = parse_fmp4_index(&data).unwrap();
        assert_eq!(idx.init.len(), init_end);
        assert_eq!(idx.entries.len(), 2);
        assert_eq!(idx.entries[0].offset, base);
        assert!((idx.entries[0].start_sec - 0.0).abs() < 1e-6);
        assert!((idx.entries[0].end_sec - 10.0).abs() < 1e-6);
        assert_eq!(idx.entries[1].offset, base + 100);
        assert!((idx.entries[1].start_sec - 10.0).abs() < 1e-6);
        assert!((idx.entries[1].end_sec - 22.5).abs() < 1e-6);
    }

    #[test]
    fn ignores_non_fmp4() {
        assert!(parse_fmp4_index(b"ID3\x04\x00\x00\x00\x00\x00\x00").is_none());
        let ftyp = box_of(b"ftyp", b"isom\0\0\0\0");
        let moov = box_of(b"moov", &box_of(b"mvhd", &[0; 4])); // no mvex
        let mut data = Vec::new();
        data.extend_from_slice(&ftyp);
        data.extend_from_slice(&moov);
        assert!(parse_fmp4_index(&data).is_none());
    }
}
