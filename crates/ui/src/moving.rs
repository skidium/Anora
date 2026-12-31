//! The full-screen player's cover as it's drawn over the immersive
//! background (its edges melting away), and Apple Music's moving covers.
//!
//! A moving cover is a short silent MP4. Its thread decodes a frame only once
//! the last one was taken, so a window that isn't drawn costs nothing.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, Weak};

use gpui_kit::*;

/// Whether this platform can decode them.
pub const PLAYS: bool = cfg!(any(windows, target_os = "macos"));

/// Which edges of the cover melt into the background.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edges {
    Whole = 0,
    /// Filling the window's top left corner: the right and the bottom.
    Corner = 1,
    /// In the middle of the window: the sides and the bottom.
    Middle = 2,
}

/// How much of the cover shows at `at` (0..1 across it) with `edges`.
fn shows(edges: Edges, x: f32, y: f32) -> f32 {
    let ease = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    match edges {
        Edges::Whole => 1.0,
        Edges::Corner => ease((1.0 - x) / 0.34) * ease((1.0 - y) / 0.42),
        Edges::Middle => ease((1.0 - x) / 0.24) * ease(x / 0.24) * ease((1.0 - y) / 0.42),
    }
}

/// The middle square of a BGRA picture, its edges melted.
fn melted(bgra: &[u8], (w, h): (usize, usize), edges: Edges, opacity: f32) -> Option<Arc<RenderImage>> {
    let side = w.min(h);
    if side == 0 || bgra.len() < w * h * 4 {
        return None;
    }
    let (left, top) = ((w - side) / 2, (h - side) / 2);
    let mut out = Vec::with_capacity(side * side * 4);
    // The pattern is one row's times one column's.
    let across: Vec<f32> = (0..side).map(|x| shows(edges, (x as f32 + 0.5) / side as f32, 0.0)).collect();
    for y in 0..side {
        let down = shows(edges, 0.5, (y as f32 + 0.5) / side as f32) * opacity * 255.0;
        let row = &bgra[((top + y) * w + left) * 4..][..side * 4];
        for (px, across) in row.chunks_exact(4).zip(&across) {
            out.extend_from_slice(&[px[0], px[1], px[2], (across * down) as u8]);
        }
    }
    let image = image::RgbaImage::from_raw(side as u32, side as u32, out)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
}

/// Shared with the decoding thread, which ends when the player lets go of it.
struct Film {
    edges: AtomicU8,
    next: Mutex<Option<Arc<RenderImage>>>,
}

#[derive(Default)]
pub struct Covers {
    /// The album whose moving cover is wanted, by its key.
    wanted: Option<String>,
    film: Option<Arc<Film>>,
    frame: Option<Arc<RenderImage>>,
    /// The still cover with melted edges, and what it was made from.
    still: Option<(ImageId, Edges, Arc<RenderImage>)>,
    retired: Vec<Arc<RenderImage>>,
}

impl Covers {
    /// True when the moving cover of `album` has to be looked up.
    pub fn want(&mut self, album: Option<String>) -> bool {
        if self.wanted == album {
            return false;
        }
        self.film = None;
        self.retired.extend(self.frame.take());
        self.wanted = album;
        self.wanted.is_some()
    }

    pub fn play(&mut self, album: &str, file: PathBuf) {
        if self.wanted.as_deref() != Some(album) {
            return;
        }
        let film = Arc::new(Film { edges: AtomicU8::new(Edges::Whole as u8), next: Mutex::new(None) });
        let weak = Arc::downgrade(&film);
        self.film = Some(film);
        std::thread::spawn(move || {
            if let Err(e) = decode::play(&file, &weak) {
                log::warn!("the moving cover stopped: {e:#}");
            }
        });
    }

    pub fn playing(&self) -> bool {
        self.film.is_some()
    }

    /// The moving cover's frame to draw now.
    pub fn frame(&mut self, edges: Edges, window: &mut Window) -> Option<Arc<RenderImage>> {
        for old in self.retired.drain(..) {
            let _ = window.drop_image(old);
        }
        let film = self.film.as_ref()?;
        film.edges.store(edges as u8, Ordering::Relaxed);
        if let Some(next) = film.next.lock().unwrap().take() {
            self.retired.extend(self.frame.replace(next));
        }
        self.frame.clone()
    }

    /// `cover` with its edges melted.
    pub fn still(&mut self, cover: &Arc<RenderImage>, edges: Edges) -> Option<Arc<RenderImage>> {
        if self.still.as_ref().is_none_or(|(id, e, _)| *id != cover.id || *e != edges) {
            let size = cover.size(0);
            let made = melted(cover.as_bytes(0)?, (size.width.0 as usize, size.height.0 as usize), edges, 1.0)?;
            self.retired.extend(self.still.replace((cover.id, edges, made)).map(|(_, _, old)| old));
        }
        self.still.as_ref().map(|(_, _, i)| i.clone())
    }

    /// The player closed: nothing plays, and the GPU gets its room back.
    pub fn stop(&mut self, window: &mut Window) {
        let Covers { frame, still, retired, .. } = std::mem::take(self);
        for old in retired.into_iter().chain(frame).chain(still.map(|(_, _, i)| i)) {
            let _ = window.drop_image(old);
        }
    }
}

#[cfg(windows)]
mod decode {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::core::{GUID, HSTRING};

    use super::*;

    /// The moving cover fades in over the still one.
    const FADE: f32 = 0.6;

    pub fn play(file: &Path, film: &Weak<Film>) -> anyhow::Result<()> {
        // SAFETY: plain COM calls on objects made, used and dropped on this thread;
        // the locked buffer is only read between Lock and Unlock, within `len`.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let mut options = None;
            MFCreateAttributes(&mut options, 1)?;
            let options = options.ok_or_else(|| anyhow::anyhow!("no attributes"))?;
            options.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(file), &options)?;
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(video, None, &wanted)?;
            let kind = reader.GetCurrentMediaType(video)?;
            let size = kind.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (w, h) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
            // A negative stride: the rows come bottom first.
            let upside_down = kind.GetUINT32(&MF_MT_DEFAULT_STRIDE).is_ok_and(|s| (s as i32) < 0);
            let opened = Instant::now();
            // When the clip's time zero was. Its first frame is shown at once,
            // whatever time it carries: Apple's clips start counting at 10 s.
            let mut began: Option<Instant> = None;
            loop {
                let (mut flags, mut at, mut sample) = (0u32, 0i64, None);
                reader.ReadSample(video, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample))?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    reader.SetCurrentPosition(&GUID::zeroed(), &0i64.into())?;
                    began = None;
                    std::thread::sleep(Duration::from_millis(5));
                    if film.strong_count() == 0 {
                        return Ok(());
                    }
                    continue;
                }
                let Some(sample) = sample else { continue };
                let at = Duration::from_nanos(at.max(0) as u64 * 100);
                let zero = *began.get_or_insert_with(|| Instant::now().checked_sub(at).unwrap_or_else(Instant::now));
                let due = zero + at;
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                // Wait until the last frame was taken.
                let edges = loop {
                    let Some(film) = film.upgrade() else { return Ok(()) };
                    if film.next.lock().unwrap().is_none() {
                        break match film.edges.load(Ordering::Relaxed) {
                            1 => Edges::Corner,
                            2 => Edges::Middle,
                            _ => Edges::Whole,
                        };
                    }
                    drop(film);
                    std::thread::sleep(Duration::from_millis(8));
                };
                // Nobody drew for a while: carry on from here, not at double speed.
                let late = Instant::now().saturating_duration_since(due);
                if late > Duration::from_millis(100) {
                    began = Some(zero + late);
                }
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
                buffer.Lock(&mut data, None, Some(&mut len))?;
                let bytes = std::slice::from_raw_parts(data, len as usize);
                let opacity = (opened.elapsed().as_secs_f32() / FADE).min(1.0);
                let picture = if upside_down && bytes.len() >= w * h * 4 {
                    let turned: Vec<u8> = bytes[..w * h * 4].chunks_exact(w * 4).rev().flatten().copied().collect();
                    melted(&turned, (w, h), edges, opacity)
                } else {
                    melted(bytes, (w, h), edges, opacity)
                };
                buffer.Unlock()?;
                let Some(film) = film.upgrade() else { return Ok(()) };
                *film.next.lock().unwrap() = picture;
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod decode {
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int};
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::*;

    /// The moving cover fades in over the still one.
    const FADE: f32 = 0.6;

    #[repr(C)]
    struct AnoraVideo {
        _private: [u8; 0],
    }

    unsafe extern "C" {
        fn anora_video_open(utf8_path: *const c_char) -> *mut AnoraVideo;
        fn anora_video_next_frame(
            v: *mut AnoraVideo,
            out_buf: *mut *mut u8,
            out_w: *mut c_int,
            out_h: *mut c_int,
            out_pts_sec: *mut f64,
        ) -> c_int;
        fn anora_video_free_buf(buf: *mut u8);
        fn anora_video_rewind(v: *mut AnoraVideo) -> c_int;
        fn anora_video_close(v: *mut AnoraVideo);
    }

    struct VideoHandle(*mut AnoraVideo);

    impl Drop for VideoHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { anora_video_close(self.0) };
            }
        }
    }

    pub fn play(file: &Path, film: &Weak<Film>) -> anyhow::Result<()> {
        let path_str = file.to_str().ok_or_else(|| anyhow::anyhow!("non-UTF-8 moving cover path"))?;
        let c_path = CString::new(path_str)?;
        let raw = unsafe { anora_video_open(c_path.as_ptr()) };
        if raw.is_null() {
            anyhow::bail!("AVAssetReader could not open {}", file.display());
        }
        let video = VideoHandle(raw);
        let opened = Instant::now();
        let mut began: Option<Instant> = None;

        loop {
            let mut buf: *mut u8 = std::ptr::null_mut();
            let (mut w, mut h, mut pts_sec) = (0 as c_int, 0 as c_int, 0.0f64);
            let status = unsafe { anora_video_next_frame(video.0, &mut buf, &mut w, &mut h, &mut pts_sec) };
            if status == 0 {
                if film.strong_count() == 0 {
                    return Ok(());
                }
                if unsafe { anora_video_rewind(video.0) } == 0 {
                    anyhow::bail!("failed to rewind moving cover");
                }
                began = None;
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            if status < 0 || buf.is_null() || w <= 0 || h <= 0 {
                anyhow::bail!("failed to decode moving cover frame");
            }
            let (w, h) = (w as usize, h as usize);
            let at = Duration::from_secs_f64(pts_sec.max(0.0));
            let zero = *began.get_or_insert_with(|| Instant::now().checked_sub(at).unwrap_or_else(Instant::now));
            let due = zero + at;
            std::thread::sleep(due.saturating_duration_since(Instant::now()));

            let edges = loop {
                let Some(film) = film.upgrade() else {
                    unsafe { anora_video_free_buf(buf) };
                    return Ok(());
                };
                if film.next.lock().unwrap().is_none() {
                    break match film.edges.load(Ordering::Relaxed) {
                        1 => Edges::Corner,
                        2 => Edges::Middle,
                        _ => Edges::Whole,
                    };
                }
                drop(film);
                std::thread::sleep(Duration::from_millis(8));
            };

            let late = Instant::now().saturating_duration_since(due);
            if late > Duration::from_millis(100) {
                began = Some(zero + late);
            }

            let opacity = (opened.elapsed().as_secs_f32() / FADE).min(1.0);
            let bytes = unsafe { std::slice::from_raw_parts(buf, w * h * 4) };
            let picture = melted(bytes, (w, h), edges, opacity);
            unsafe { anora_video_free_buf(buf) };

            let Some(film) = film.upgrade() else { return Ok(()) };
            *film.next.lock().unwrap() = picture;
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod decode {
    // shortcut: add GStreamer for Linux when asked.
    pub fn play(_: &std::path::Path, _: &super::Weak<super::Film>) -> anyhow::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Edges, melted};

    #[test]
    fn the_edges_melt_and_the_middle_stays() {
        let (w, h) = (40, 20);
        let picture = [10, 20, 30, 255].repeat(w * h);
        let at = |edges, x: usize, y: usize| {
            let image = melted(&picture, (w, h), edges, 1.0).unwrap();
            assert_eq!((image.size(0).width.0, image.size(0).height.0), (20, 20));
            image.as_bytes(0).unwrap()[(y * 20 + x) * 4..][..4].to_vec()
        };
        assert_eq!(at(Edges::Whole, 19, 19), [10, 20, 30, 255]);
        assert!(at(Edges::Corner, 0, 0)[3] >= 254 && at(Edges::Corner, 19, 0)[3] < 5 && at(Edges::Corner, 0, 19)[3] < 5);
        assert!(at(Edges::Middle, 10, 0)[3] >= 254 && at(Edges::Middle, 0, 0)[3] < 10 && at(Edges::Middle, 10, 19)[3] < 10);
        assert!(melted(&picture[..100], (w, h), Edges::Whole, 1.0).is_none());
    }
}
