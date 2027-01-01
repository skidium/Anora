//! Playback from outside the window: Windows' media controls (the keyboard's
//! media keys, the media card by the volume flyout and on the lock screen)
//! and the ⏮ ⏯ ⏭ buttons under the taskbar preview; on a Mac, Now Playing
//! (Control Center, the media keys and notch apps), which also seeks and
//! shows the upcoming songs.
//!
//! Presses from either land in a queue that the playback tick drains
//! (`take_commands`); the tick also hands over what's playing (`update`).

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Where a media command came from (for cross-source deduplication on Windows,
/// where both SMTC and global hotkeys may fire for the same physical key).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum MediaSource {
    Smtc,
    HotKey,
    Taskbar,
    Mac,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum MediaCommand {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    /// To this many seconds into the song.
    Seek(f64),
    /// The upcoming song with this entry id.
    PlayItem(String),
}

const DEDUP_WINDOW: Duration = Duration::from_millis(200);

fn same_action(a: &MediaCommand, b: &MediaCommand) -> bool {
    use MediaCommand::*;
    matches!(
        (a, b),
        (Next, Next)
            | (Previous, Previous)
            | (Play | Pause | PlayPause, Play | Pause | PlayPause)
    )
}

#[derive(Default)]
struct CommandQueue {
    items: Vec<MediaCommand>,
    last: Option<(MediaSource, MediaCommand, Instant)>,
}

impl CommandQueue {
    fn push_from(&mut self, source: MediaSource, command: MediaCommand, now: Instant) {
        if let Some((prev_src, prev_cmd, prev_at)) = &self.last {
            if *prev_src != source && now.duration_since(*prev_at) < DEDUP_WINDOW && same_action(prev_cmd, &command) {
                return;
            }
        }
        self.last = Some((source, command.clone(), now));
        self.items.push(command);
    }
}

static PENDING: Mutex<CommandQueue> = Mutex::new(CommandQueue { items: Vec::new(), last: None });

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn push(command: MediaCommand) {
    push_from(MediaSource::Mac, command);
}

fn push_from(source: MediaSource, command: MediaCommand) {
    if let Ok(mut q) = PENDING.lock() {
        q.push_from(source, command, Instant::now());
    }
}

/// The presses since the last call, oldest first.
pub fn take_commands() -> Vec<MediaCommand> {
    PENDING.lock().map(|mut q| std::mem::take(&mut q.items)).unwrap_or_default()
}

/// What the controls show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaInfo {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    /// An image URL or a file path.
    pub cover: Option<String>,
    pub playing: bool,
    pub has_track: bool,
    /// Tells the same song played twice apart.
    pub id: String,
    /// Whole seconds: the engine refines the length a little as it loads.
    pub duration_sec: u32,
}

/// Where the song is, and how fast it moves.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Playhead {
    pub position_sec: f64,
    pub speed: f64,
}

/// An upcoming song.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct UpcomingSong {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover: Option<String>,
    pub duration_sec: u32,
}

pub struct MediaControls {
    #[cfg(not(target_os = "macos"))]
    last: Option<MediaInfo>,
    #[cfg(windows)]
    inner: Option<win::Controls>,
    #[cfg(target_os = "macos")]
    inner: Option<mac::Controls>,
}

impl MediaControls {
    pub fn install(window: crate::tray::WindowRef) -> Self {
        #[cfg(windows)]
        {
            let inner = win::Controls::install(window.hwnd());
            Self { last: None, inner }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = window;
            let inner = mac::Controls::install();
            Self { inner }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = window;
            Self { last: None }
        }
    }

    /// Shows where the song is and what comes after it, where the system has
    /// a place for them; does nothing while the song just plays on.
    #[cfg(target_os = "macos")]
    pub fn update_playhead(&mut self, info: &MediaInfo, head: Playhead, upcoming: &[state::queue::QueueEntry]) {
        if let Some(inner) = &mut self.inner {
            inner.update(info, head, upcoming);
        }
    }

    /// Shows `info`; does nothing when it hasn't changed.
    #[cfg(not(target_os = "macos"))]
    pub fn update(&mut self, info: MediaInfo) {
        if self.last.as_ref() == Some(&info) {
            return;
        }
        #[cfg(windows)]
        if let Some(inner) = &self.inner {
            inner.update(self.last.as_ref(), &info);
        }
        self.last = Some(info);
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{MediaInfo, Playhead, UpcomingSong, push};
    use state::queue::QueueEntry;
    use std::ffi::{CStr, c_char, c_int};
    use std::time::Instant;

    /// As many as a notch app asks for, and a few to spare.
    const UPCOMING: usize = 30;
    /// A position this far from where the system thinks it is gets told.
    const DRIFT_SEC: f64 = 1.0;

    unsafe extern "C" {
        fn anora_now_playing_install(command: extern "C" fn(c_int, f64, *const c_char));
        fn anora_now_playing_update(json: *const u8, length: usize);
    }

    extern "C" fn on_command(command: c_int, value: f64, item: *const c_char) {
        let item = (!item.is_null()).then(|| unsafe { CStr::from_ptr(item) }.to_string_lossy().into_owned());
        if let Some(c) = super::mac_command(command, value, item) {
            push(c);
        }
    }

    /// What the system was last told.
    struct Told {
        info: MediaInfo,
        head: Playhead,
        at: Instant,
        upcoming: Vec<UpcomingSong>,
    }

    pub struct Controls {
        told: Option<Told>,
    }

    impl Controls {
        pub fn install() -> Option<Self> {
            unsafe { anora_now_playing_install(on_command) };
            Some(Self { told: None })
        }

        pub fn update(&mut self, info: &MediaInfo, head: Playhead, upcoming: &[QueueEntry]) {
            let upcoming = &upcoming[..upcoming.len().min(UPCOMING)];
            if let Some(t) = &self.told {
                let moved = if t.info.playing { t.at.elapsed().as_secs_f64() * t.head.speed } else { 0.0 };
                let in_place = !info.has_track || ((t.head.position_sec + moved - head.position_sec).abs() < DRIFT_SEC && t.head.speed == head.speed);
                if t.info == *info && in_place && super::same_songs(&t.upcoming, upcoming) {
                    return;
                }
            }
            let upcoming: Vec<UpcomingSong> = upcoming.iter().map(super::upcoming_song).collect();
            let json = super::now_playing_json(info, head, &upcoming).to_string();
            unsafe { anora_now_playing_update(json.as_ptr(), json.len()) };
            self.told = Some(Told { info: info.clone(), head, at: Instant::now(), upcoming });
        }
    }
}

/// The numbers `now_playing_macos.m` sends.
#[cfg(target_os = "macos")]
fn mac_command(command: i32, value: f64, item: Option<String>) -> Option<MediaCommand> {
    Some(match command {
        0 => MediaCommand::PlayPause,
        1 => MediaCommand::Play,
        2 => MediaCommand::Pause,
        3 => MediaCommand::Next,
        4 => MediaCommand::Previous,
        5 if value.is_finite() => MediaCommand::Seek(value.max(0.0)),
        6 => MediaCommand::PlayItem(item?),
        _ => return None,
    })
}

#[cfg(target_os = "macos")]
fn upcoming_song(e: &state::queue::QueueEntry) -> UpcomingSong {
    UpcomingSong {
        id: e.entry_id.clone(),
        title: e.track.title.clone(),
        artist: e.track.artist_line(),
        album: e.track.album.as_ref().map(|a| a.name.clone()),
        cover: e.track.thumbnail.clone(),
        duration_sec: e.track.duration_sec.unwrap_or(0),
    }
}

/// Checked every tick, so it compares without building anything.
#[cfg(target_os = "macos")]
fn same_songs(told: &[UpcomingSong], now: &[state::queue::QueueEntry]) -> bool {
    told.len() == now.len() && told.iter().zip(now).all(|(t, e)| t.id == e.entry_id && t.title == e.track.title && t.cover == e.track.thumbnail)
}

#[cfg(target_os = "macos")]
fn now_playing_json(info: &MediaInfo, head: Playhead, upcoming: &[UpcomingSong]) -> serde_json::Value {
    use serde_json::json;
    let song = |id: &str, title: &str, artist: &str, album: &Option<String>, cover: &Option<String>, duration: u32| {
        json!({ "id": id, "title": title, "artist": artist, "album": album.as_deref().unwrap_or(""), "cover": cover.as_deref().unwrap_or(""), "duration": duration })
    };
    let mut songs = Vec::new();
    if info.has_track {
        songs.push(song(&info.id, &info.title, &info.artist, &info.album, &info.cover, info.duration_sec));
        songs.extend(upcoming.iter().map(|u| song(&u.id, &u.title, &u.artist, &u.album, &u.cover, u.duration_sec)));
    }
    json!({ "songs": songs, "playing": info.playing, "position": head.position_sec, "rate": head.speed })
}

#[cfg(all(test, target_os = "macos"))]
mod mac_tests {
    use super::*;

    #[test]
    fn commands_carry_their_values() {
        assert_eq!(mac_command(5, 42.5, None), Some(MediaCommand::Seek(42.5)));
        assert_eq!(mac_command(5, -3.0, None), Some(MediaCommand::Seek(0.0)));
        assert_eq!(mac_command(5, f64::NAN, None), None);
        assert_eq!(mac_command(6, 0.0, Some("a-1".into())), Some(MediaCommand::PlayItem("a-1".into())));
        assert_eq!(mac_command(6, 0.0, None), None);
    }

    #[test]
    fn the_playing_song_comes_first() {
        let info = MediaInfo { id: "a".into(), title: "One".into(), has_track: true, playing: true, duration_sec: 187, ..Default::default() };
        let next = UpcomingSong { id: "b".into(), title: "Two".into(), artist: String::new(), album: None, cover: None, duration_sec: 90 };
        let head = Playhead { position_sec: 12.0, speed: 1.0 };
        let v = now_playing_json(&info, head, std::slice::from_ref(&next));
        assert_eq!((v["songs"][0]["id"].as_str(), v["songs"][1]["id"].as_str()), (Some("a"), Some("b")));
        assert_eq!((v["songs"][0]["duration"].as_u64(), v["position"].as_f64()), (Some(187), Some(12.0)));
        // Nothing playing shows nothing, whatever is queued.
        assert_eq!(now_playing_json(&MediaInfo::default(), head, &[next])["songs"].as_array().map(Vec::len), Some(0));
    }
}

#[cfg(test)]
mod dedup_tests {
    use super::*;

    #[test]
    fn suppresses_duplicate_from_different_source() {
        let mut q = CommandQueue::default();
        let t0 = Instant::now();
        q.push_from(MediaSource::HotKey, MediaCommand::Next, t0);
        q.push_from(MediaSource::Smtc, MediaCommand::Next, t0 + Duration::from_millis(40));
        assert_eq!(q.items, vec![MediaCommand::Next]);

        // PlayPause and Play/Pause share a group across sources.
        q.push_from(MediaSource::HotKey, MediaCommand::PlayPause, t0 + Duration::from_millis(500));
        q.push_from(MediaSource::Smtc, MediaCommand::Pause, t0 + Duration::from_millis(550));
        assert_eq!(q.items.len(), 2);
    }

    #[test]
    fn allows_rapid_taps_from_same_source_and_after_window() {
        let mut q = CommandQueue::default();
        let t0 = Instant::now();
        q.push_from(MediaSource::HotKey, MediaCommand::Next, t0);
        q.push_from(MediaSource::HotKey, MediaCommand::Next, t0 + Duration::from_millis(30));
        assert_eq!(q.items.len(), 2);

        q.push_from(MediaSource::Smtc, MediaCommand::Next, t0 + Duration::from_millis(300));
        assert_eq!(q.items.len(), 3);
    }
}

#[cfg(windows)]
mod win {
    use super::{MediaCommand, MediaInfo, MediaSource, push_from};
    use std::cell::{Cell, RefCell};
    use std::sync::mpsc;
    use windows::Foundation::{TypedEventHandler, Uri};
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls, SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
    };
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::RandomAccessStreamReference;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject};
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
    use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows::Win32::UI::Shell::{
        DefSubclassProc, ITaskbarList3, SetWindowSubclass, TaskbarList, THB_FLAGS, THB_ICON, THB_TOOLTIP, THBF_DISABLED, THBF_ENABLED, THBN_CLICKED, THUMBBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO, RegisterWindowMessageW, SM_CXSMICON, WM_COMMAND};
    use windows::core::{HSTRING, w};

    const ID_PREVIOUS: u32 = 1;
    const ID_PLAY_PAUSE: u32 = 2;
    const ID_NEXT: u32 = 3;

    const WM_HOTKEY: u32 = 0x0312;
    const WM_COPYDATA: u32 = 0x004A;
    const MOD_NOREPEAT: u32 = 0x4000;

    const VK_MEDIA_NEXT_TRACK: u32 = 0xB0;
    const VK_MEDIA_PREV_TRACK: u32 = 0xB1;
    const VK_MEDIA_STOP: u32 = 0xB2;
    const VK_MEDIA_PLAY_PAUSE: u32 = 0xB3;

    const HK_NEXT: i32 = 0x4101;
    const HK_PREV: i32 = 0x4102;
    const HK_PLAY_PAUSE: i32 = 0x4103;
    const HK_STOP: i32 = 0x4104;

    const HOTKEYS: [(i32, u32, &str); 4] = [
        (HK_NEXT, VK_MEDIA_NEXT_TRACK, "next"),
        (HK_PREV, VK_MEDIA_PREV_TRACK, "previous"),
        (HK_PLAY_PAUSE, VK_MEDIA_PLAY_PAUSE, "play/pause"),
        (HK_STOP, VK_MEDIA_STOP, "stop"),
    ];

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterHotKey(hwnd: HWND, id: i32, fs_modifiers: u32, vk: u32) -> i32;
        fn UnregisterHotKey(hwnd: HWND, id: i32) -> i32;
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Glyph {
        Previous,
        Play,
        Pause,
        Next,
    }

    /// The taskbar buttons' state, on the window's thread.
    struct Thumbs {
        taskbar: Option<ITaskbarList3>,
        added: bool,
        playing: bool,
        has_track: bool,
        icons: Vec<(Glyph, HICON)>,
        created_msg: u32,
    }

    thread_local! {
        static THUMBS: RefCell<Option<Thumbs>> = const { RefCell::new(None) };
    }

    pub struct Controls {
        hwnd: HWND,
        smtc: Option<mpsc::Sender<MediaInfo>>,
        hotkeys_active: Cell<bool>,
    }

    impl Drop for Controls {
        fn drop(&mut self) {
            self.set_hotkeys(false);
        }
    }

    impl Controls {
        pub fn install(hwnd: isize) -> Option<Self> {
            if hwnd == 0 {
                return None;
            }
            let hwnd = HWND(hwnd as *mut _);
            unsafe {
                // Already initialised by the windowing layer; this only makes sure.
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let created_msg = RegisterWindowMessageW(w!("TaskbarButtonCreated"));
                THUMBS.with(|t| {
                    *t.borrow_mut() = Some(Thumbs { taskbar: None, added: false, playing: false, has_track: false, icons: Vec::new(), created_msg });
                });
                let _ = SetWindowSubclass(hwnd, Some(subclass), 0x50_4E_52, 0);
                // The taskbar button may exist already (its message came before us).
                add_buttons(hwnd);
            }
            let smtc = match smtc_for(hwnd) {
                Ok(s) => Some(spawn_smtc(s)),
                Err(e) => {
                    log::warn!("media keys unavailable: {e}");
                    None
                }
            };
            Some(Self { hwnd, smtc, hotkeys_active: Cell::new(false) })
        }

        /// Registers global media key hotkeys while a track is loaded so
        /// previous/next/play-pause keep working even inside fullscreen games
        /// where Windows stops routing SMTC events. Unregisters them when
        /// idle so other apps still receive media keys.
        fn set_hotkeys(&self, enable: bool) {
            if self.hotkeys_active.get() == enable {
                return;
            }
            self.hotkeys_active.set(enable);
            if enable {
                let mut registered = 0;
                for (id, vk, name) in HOTKEYS {
                    if unsafe { RegisterHotKey(self.hwnd, id, MOD_NOREPEAT, vk) } != 0 {
                        registered += 1;
                    } else {
                        log::debug!("media hotkey '{name}' already registered by another app");
                    }
                }
                if registered > 0 {
                    log::info!("registered {registered}/{} global media key hotkeys", HOTKEYS.len());
                }
            } else {
                for (id, _, _) in HOTKEYS {
                    unsafe {
                        let _ = UnregisterHotKey(self.hwnd, id);
                    }
                }
            }
        }

        pub fn update(&self, last: Option<&MediaInfo>, info: &MediaInfo) {
            self.set_hotkeys(info.has_track);
            if let Some(tx) = &self.smtc {
                let _ = tx.send(info.clone());
            }
            if last.is_none_or(|l| l.playing != info.playing || l.has_track != info.has_track) {
                THUMBS.with(|t| {
                    if let Ok(mut t) = t.try_borrow_mut() {
                        if let Some(t) = t.as_mut() {
                            t.playing = info.playing;
                            t.has_track = info.has_track;
                        }
                    }
                });
                unsafe { refresh_buttons(self.hwnd) };
            }
        }
    }

    fn smtc_for(hwnd: HWND) -> windows::core::Result<SystemMediaTransportControls> {
        let interop = windows::core::factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let smtc: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd)? };
        smtc.SetIsEnabled(true)?;
        smtc.SetIsPlayEnabled(true)?;
        smtc.SetIsPauseEnabled(true)?;
        smtc.SetIsStopEnabled(true)?;
        smtc.SetIsNextEnabled(true)?;
        smtc.SetIsPreviousEnabled(true)?;
        smtc.ButtonPressed(&TypedEventHandler::<SystemMediaTransportControls, SystemMediaTransportControlsButtonPressedEventArgs>::new(|_, args| {
            if let Some(args) = args.as_ref() {
                let command = match args.Button()? {
                    SystemMediaTransportControlsButton::Play => Some(MediaCommand::Play),
                    SystemMediaTransportControlsButton::Pause | SystemMediaTransportControlsButton::Stop => Some(MediaCommand::Pause),
                    SystemMediaTransportControlsButton::Next => Some(MediaCommand::Next),
                    SystemMediaTransportControlsButton::Previous => Some(MediaCommand::Previous),
                    _ => None,
                };
                if let Some(c) = command {
                    push_from(MediaSource::Smtc, c);
                }
            }
            Ok(())
        }))?;
        Ok(smtc)
    }

    /// The media card is filled in on its own thread: a cover from a file
    /// waits on the file system.
    fn spawn_smtc(smtc: SystemMediaTransportControls) -> mpsc::Sender<MediaInfo> {
        let (tx, rx) = mpsc::channel::<MediaInfo>();
        std::thread::Builder::new()
            .name("media-controls".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let mut shown: Option<MediaInfo> = None;
                while let Ok(mut info) = rx.recv() {
                    // Only the newest matters.
                    while let Ok(newer) = rx.try_recv() {
                        info = newer;
                    }
                    if let Err(e) = show(&smtc, shown.as_ref(), &info) {
                        log::info!("media card not updated: {e}");
                    }
                    shown = Some(info);
                }
            })
            .ok();
        tx
    }

    fn show(smtc: &SystemMediaTransportControls, shown: Option<&MediaInfo>, info: &MediaInfo) -> windows::core::Result<()> {
        smtc.SetPlaybackStatus(if !info.has_track {
            MediaPlaybackStatus::Closed
        } else if info.playing {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        })?;
        let same_song = shown.is_some_and(|s| s.title == info.title && s.artist == info.artist && s.album == info.album && s.cover == info.cover);
        if same_song {
            return Ok(());
        }
        let d = smtc.DisplayUpdater()?;
        d.ClearAll()?;
        if info.has_track {
            d.SetType(MediaPlaybackType::Music)?;
            let m = d.MusicProperties()?;
            m.SetTitle(&HSTRING::from(info.title.as_str()))?;
            m.SetArtist(&HSTRING::from(info.artist.as_str()))?;
            if let Some(album) = &info.album {
                m.SetAlbumTitle(&HSTRING::from(album.as_str()))?;
            }
            if let Some(cover) = info.cover.as_deref().and_then(|c| cover_ref(c).ok()) {
                d.SetThumbnail(&cover)?;
            }
        }
        d.Update()
    }

    fn cover_ref(cover: &str) -> windows::core::Result<RandomAccessStreamReference> {
        if cover.starts_with("http://") || cover.starts_with("https://") {
            RandomAccessStreamReference::CreateFromUri(&Uri::CreateUri(&HSTRING::from(cover))?)
        } else {
            let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(cover))?.get()?;
            RandomAccessStreamReference::CreateFromFile(&file)
        }
    }

    unsafe extern "system" fn subclass(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
        // Never panics: an unwind can't cross this callback. The state is
        // only borrowed briefly, as Windows calls back in here from the
        // taskbar calls below.
        let created = THUMBS.with(|t| t.try_borrow().ok().and_then(|t| t.as_ref().map(|t| t.created_msg))).unwrap_or(0);
        if created != 0 && msg == created {
            // Explorer (re)made the taskbar button: the buttons go on again.
            THUMBS.with(|t| {
                if let Ok(mut t) = t.try_borrow_mut() {
                    if let Some(t) = t.as_mut() {
                        t.added = false;
                    }
                }
            });
            unsafe { add_buttons(hwnd) };
        } else if msg == WM_HOTKEY {
            match wp.0 as i32 {
                HK_PREV => push_from(MediaSource::HotKey, MediaCommand::Previous),
                HK_PLAY_PAUSE => push_from(MediaSource::HotKey, MediaCommand::PlayPause),
                HK_NEXT => push_from(MediaSource::HotKey, MediaCommand::Next),
                HK_STOP => push_from(MediaSource::HotKey, MediaCommand::Pause),
                _ => return unsafe { DefSubclassProc(hwnd, msg, wp, lp) },
            }
            return LRESULT(0);
        } else if msg == WM_COPYDATA && crate::tray::handle_copydata(lp.0) {
            return LRESULT(1);
        } else if msg == WM_COMMAND && ((wp.0 >> 16) & 0xffff) as u32 == THBN_CLICKED {
            match (wp.0 & 0xffff) as u32 {
                ID_PREVIOUS => push_from(MediaSource::Taskbar, MediaCommand::Previous),
                ID_PLAY_PAUSE => push_from(MediaSource::Taskbar, MediaCommand::PlayPause),
                ID_NEXT => push_from(MediaSource::Taskbar, MediaCommand::Next),
                _ => {}
            }
            return LRESULT(0);
        }
        unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
    }

    /// The taskbar and the buttons to send, with the state released again.
    fn prepared(hwnd: HWND, adding: bool) -> Option<(ITaskbarList3, [THUMBBUTTON; 3])> {
        THUMBS.with(|t| {
            let mut t = t.try_borrow_mut().ok()?;
            let t = t.as_mut()?;
            if t.added == adding {
                return None;
            }
            if t.taskbar.is_none() {
                t.taskbar = unsafe { CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) }.ok().filter(|tb| unsafe { tb.HrInit() }.is_ok());
            }
            let buttons = buttons(hwnd, t);
            Some((t.taskbar.clone()?, buttons))
        })
    }

    unsafe fn add_buttons(hwnd: HWND) {
        let Some((taskbar, buttons)) = prepared(hwnd, true) else { return };
        if unsafe { taskbar.ThumbBarAddButtons(hwnd, &buttons) }.is_ok() {
            log::info!("taskbar preview buttons added");
            THUMBS.with(|t| {
                if let Ok(mut t) = t.try_borrow_mut() {
                    if let Some(t) = t.as_mut() {
                        t.added = true;
                    }
                }
            });
        }
    }

    unsafe fn refresh_buttons(hwnd: HWND) {
        let Some((taskbar, buttons)) = prepared(hwnd, false) else { return };
        let _ = unsafe { taskbar.ThumbBarUpdateButtons(hwnd, &buttons) };
    }

    fn buttons(hwnd: HWND, t: &mut Thumbs) -> [THUMBBUTTON; 3] {
        let middle = if t.playing { (Glyph::Pause, "Pause") } else { (Glyph::Play, "Play") };
        let flags = if t.has_track { THBF_ENABLED } else { THBF_DISABLED };
        let mut make = |id: u32, glyph: Glyph, tip: &str| {
            let mut b = THUMBBUTTON { dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS, iId: id, hIcon: icon(hwnd, t, glyph), dwFlags: flags, ..Default::default() };
            for (dst, src) in b.szTip.iter_mut().zip(tip.encode_utf16().take(259)) {
                *dst = src;
            }
            b
        };
        [make(ID_PREVIOUS, Glyph::Previous, "Previous"), make(ID_PLAY_PAUSE, middle.0, middle.1), make(ID_NEXT, Glyph::Next, "Next")]
    }

    fn icon(hwnd: HWND, t: &mut Thumbs, glyph: Glyph) -> HICON {
        if let Some((_, h)) = t.icons.iter().find(|(g, _)| *g == glyph) {
            return *h;
        }
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(hwnd).max(96)) }.max(16);
        let h = unsafe { make_icon(glyph, size) }.unwrap_or_default();
        t.icons.push((glyph, h));
        h
    }

    /// Coverage of the glyph at a point of the unit square.
    fn inside(glyph: Glyph, x: f32, y: f32) -> bool {
        let tri = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
            let s = |p: (f32, f32), q: (f32, f32)| (x - q.0) * (p.1 - q.1) - (p.0 - q.0) * (y - q.1);
            let (d1, d2, d3) = (s(a, b), s(b, c), s(c, a));
            !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
        };
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| x >= x0 && x <= x1 && y >= y0 && y <= y1;
        match glyph {
            Glyph::Play => tri((0.30, 0.18), (0.30, 0.82), (0.80, 0.50)),
            Glyph::Pause => rect(0.26, 0.20, 0.42, 0.80) || rect(0.58, 0.20, 0.74, 0.80),
            Glyph::Next => tri((0.20, 0.20), (0.20, 0.80), (0.64, 0.50)) || rect(0.66, 0.20, 0.80, 0.80),
            Glyph::Previous => tri((0.80, 0.20), (0.80, 0.80), (0.36, 0.50)) || rect(0.20, 0.20, 0.34, 0.80),
        }
    }

    /// A white glyph on transparent, smoothed by 4×4 supersampling.
    unsafe fn make_icon(glyph: Glyph, size: i32) -> windows::core::Result<HICON> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let color = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
        let pixels = unsafe { std::slice::from_raw_parts_mut(bits as *mut u32, (size * size) as usize) };
        for py in 0..size {
            for px in 0..size {
                let mut hits = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let x = (px as f32 + (sx as f32 + 0.5) / 4.0) / size as f32;
                        let y = (py as f32 + (sy as f32 + 0.5) / 4.0) / size as f32;
                        hits += inside(glyph, x, y) as u32;
                    }
                }
                let a = hits * 255 / 16;
                pixels[(py * size + px) as usize] = (a << 24) | 0x00FF_FFFF;
            }
        }
        let mask = unsafe { CreateBitmap(size, size, 1, 1, None) };
        let icon = unsafe { CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: color, ..Default::default() }) };
        unsafe {
            let _ = DeleteObject(color.into());
            let _ = DeleteObject(mask.into());
        }
        icon
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn glyphs_have_their_shapes() {
            assert!(inside(Glyph::Play, 0.45, 0.5) && !inside(Glyph::Play, 0.9, 0.5));
            assert!(inside(Glyph::Pause, 0.3, 0.5) && !inside(Glyph::Pause, 0.5, 0.5));
            assert!(inside(Glyph::Next, 0.72, 0.5) && inside(Glyph::Next, 0.3, 0.5));
            assert!(inside(Glyph::Previous, 0.25, 0.5) && inside(Glyph::Previous, 0.7, 0.5));
        }
    }
}
