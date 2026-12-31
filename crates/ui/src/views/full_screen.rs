//! The full-screen player (web `FullScreenPlayer` + `MeshBackdrop`).
//!
//! - It grows out of the pill: the window is clipped from the pill's stadium
//!   to the whole screen over 420 ms (`cubic-bezier(.22,1,.36,1)`), fading in
//!   over the first 120 ms, while the cover flies from the pill's 34 px
//!   thumbnail to its place on the hero spring (520 ms). Closing reverses it
//!   in 360 ms on the close spring, fading out over the last 140 ms.
//! - The layout is Apple's: the cover column (`min(32vw, 100vh − 330px,
//!   720px)`), then lyrics or Up Next in `38vw`, `clamp(48px, 7vw, 144px)`
//!   apart, centred.
//! - The cover shrinks to 92% while paused, on an overshooting curve.
//! - Corners: close (top left), window full screen (top right), lyrics
//!   (bottom left), volume and Up Next (bottom right); a grabber at the top
//!   closes it on a click or a pull of 64 px.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use state::RepeatMode;
use state::ui::{FullScreenPanel, Route};

use super::transport;
use super::widgets::*;
use super::{clock, remaining};
use crate::app::{Anora, Knob};
use crate::assets::icon;
use crate::moving::Edges;
use crate::motion::{SPRING_CLOSE, SPRING_HERO, bezier, sampled};
use crate::theme::{TypeExt as _, ty};

const OPEN_MS: f32 = 420.0;
const CLOSE_MS: f32 = 360.0;
const ART_OPEN_MS: f32 = 520.0;

pub struct FullScreenMotion {
    pub closing: Option<Instant>,
    pub pill: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub pill_art: Rc<Cell<Option<Bounds<Pixels>>>>,
    art_slot: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Whether the cover is at full size, and since when.
    /// Playing or not, since when, and the cover's scale at that moment.
    art_playing: (bool, Instant, f32),
    pub mesh: crate::mesh::Mesh,
    pub covers: crate::moving::Covers,
    /// A pull down from the top.
    pull: Option<Pull>,
    /// A pull let go short of closing, springing back: when, and from how far.
    pull_release: Option<(Instant, f32)>,
    /// Where a close started, when it started from a pull.
    pub close_from: Option<Frame>,
    last_viewport: (f32, f32),
    /// The right-hand column shown and since when, for its column-in.
    column: Option<(FullScreenPanel, Instant)>,
}

/// The cover's size while paused.
const PAUSED: f32 = 0.92;

/// The cover in its `slot`, `scale` of full size (1 playing, `PAUSED` paused).
/// Both ends sit exactly on device pixels, so the picture is sharp at rest and
/// doesn't shift as it arrives; in between its edges are fractional.
fn shrunk(slot: Bounds<Pixels>, scale: f32, device: f32) -> Bounds<Pixels> {
    let full = f32::from(slot.size.width) * device;
    let inset = (full * (1.0 - PAUSED) / 2.0).round() * (1.0 - scale) / (1.0 - PAUSED) / device;
    slot.dilate(px(-inset))
}

impl Default for FullScreenMotion {
    fn default() -> Self {
        Self {
            closing: None,
            pill: Rc::new(Cell::new(None)),
            pill_art: Rc::new(Cell::new(None)),
            art_slot: Rc::new(Cell::new(None)),
            art_playing: (true, Instant::now() - Duration::from_secs(5), 1.0),
            mesh: Default::default(),
            covers: Default::default(),
            pull: None,
            pull_release: None,
            close_from: None,
            last_viewport: (1280.0, 800.0),
            column: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Pull {
    start_y: f32,
    dy: f32,
    from_grabber: bool,
    last_y: f32,
    last_at: Instant,
    /// Pixels per millisecond, downwards.
    velocity: f32,
}

/// The player's box: insets from the window's edges, its corner radius, and
/// how far its contents are carried down.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    top: f32,
    left: f32,
    right: f32,
    bottom: f32,
    radius: f32,
    carry: f32,
}

impl Frame {
    fn lerp(a: Frame, b: Frame, t: f32) -> Frame {
        Frame {
            top: lerp(a.top, b.top, t),
            left: lerp(a.left, b.left, t),
            right: lerp(a.right, b.right, t),
            bottom: lerp(a.bottom, b.bottom, t),
            radius: lerp(a.radius, b.radius, t),
            carry: lerp(a.carry, b.carry, t),
        }
    }

    /// The web's pull: down by 0.55 of the drag, scaled to 1 − 3.5% at 240px, rounding to 24px.
    fn pulled(dy: f32, vw: f32, vh: f32) -> Frame {
        let dy = dy.max(0.0);
        let p = (dy / 240.0).min(1.0);
        let scale = 1.0 - p * 0.035;
        let offset = dy * 0.55;
        let (sx, sy) = (vw * (1.0 - scale) / 2.0, vh * (1.0 - scale) / 2.0);
        Frame { top: sy + offset, left: sx, right: sx, bottom: sy - offset, radius: p * 24.0, carry: offset }
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_bounds(a: Bounds<Pixels>, b: Bounds<Pixels>, t: f32) -> Bounds<Pixels> {
    Bounds {
        origin: point(px(lerp(f32::from(a.origin.x), f32::from(b.origin.x), t)), px(lerp(f32::from(a.origin.y), f32::from(b.origin.y), t))),
        size: size(px(lerp(f32::from(a.size.width), f32::from(b.size.width), t)), px(lerp(f32::from(a.size.height), f32::from(b.size.height), t))),
    }
}

impl Anora {
    /// Starts the close; the player leaves the tree once the pill has taken it back.
    pub fn close_full_screen(&mut self, cx: &mut Context<Self>) {
        if self.full_screen.is_none() || self.fs.closing.is_some() {
            return;
        }
        self.fs.closing = Some(Instant::now());
        self.fs.pull = None;
        self.fs.pull_release = None;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(CLOSE_MS as u64 + 20)).await;
            let _ = this.update(cx, |this, cx| {
                if this.fs.closing.is_some() {
                    this.fs.closing = None;
                    this.fs.close_from = None;
                    this.full_screen = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Whether the open or close is still running.
    /// Being pulled down, or springing back: the page shows round it.
    pub fn full_screen_pulled(&self) -> bool {
        self.fs.pull.is_some_and(|p| p.dy > 0.0) || self.fs.pull_release.is_some()
    }

    pub fn full_screen_moving(&self) -> bool {
        self.fs.closing.is_some() || self.full_screen_opened.elapsed().as_secs_f32() * 1000.0 < ART_OPEN_MS + 40.0 || self.fs.mesh.fading()
    }

    pub fn render_full_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette.full_screen();
        let Some(np) = self.player.now_playing.clone() else { return div().into_any_element() };
        let track = self.player.current().map(|e| e.track.clone()).filter(|t| t.video_id == np.video_id);
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        self.fs.last_viewport = (vw, vh);
        let playing = self.is_playing();
        let loading = matches!(self.player.status, state::PlayerStatus::Loading | state::PlayerStatus::Buffering);
        // The cover fills the window's corner, or its height, and melts into its own blurred colours.
        let immersive = self.settings.appearance.immersive_background;
        let glassy = immersive || self.settings.appearance.full_screen_theme == state::FullScreenTheme::Glassy;
        let panel = self.full_screen.unwrap_or(FullScreenPanel::Lyrics);
        let column = panel != FullScreenPanel::Artwork;

        // ---- the morph
        let now = Instant::now();
        let (morph, opacity, art_t) = match self.fs.closing {
            Some(at) => {
                let el = now.duration_since(at).as_secs_f32() * 1000.0;
                let c = bezier(0.32, 0.72, 0.0, 1.0)((el / CLOSE_MS).clamp(0.0, 1.0));
                let fade = crate::motion::ease_out()(((el - (CLOSE_MS - 140.0)) / 140.0).clamp(0.0, 1.0));
                (1.0 - c, 1.0 - fade, 1.0 - sampled(SPRING_CLOSE)((el / CLOSE_MS).clamp(0.0, 1.0)))
            }
            None => {
                let el = now.duration_since(self.full_screen_opened).as_secs_f32() * 1000.0;
                let o = bezier(0.22, 1.0, 0.36, 1.0)((el / OPEN_MS).clamp(0.0, 1.0));
                let fade = crate::motion::ease_out()((el / 120.0).clamp(0.0, 1.0));
                (o, fade, sampled(SPRING_HERO)((el / ART_OPEN_MS).clamp(0.0, 1.0)))
            }
        };
        let pill = self.fs.pill.get().unwrap_or(Bounds { origin: point(px(20.0), px(vh - 76.0)), size: size(px(vw - 40.0), px(56.0)) });
        let (pt, pl) = (f32::from(pill.origin.y), f32::from(pill.origin.x));
        let pr = vw - pl - f32::from(pill.size.width);
        let pb = vh - pt - f32::from(pill.size.height);
        let pill_frame = Frame { top: pt, left: pl, right: pr, bottom: pb, radius: f32::from(pill.size.height) / 2.0, carry: 0.0 };
        let full = Frame::default();
        let frame = if self.fs.closing.is_some() {
            Frame::lerp(self.fs.close_from.unwrap_or(full), pill_frame, 1.0 - morph)
        } else if let Some(pull) = self.fs.pull {
            Frame::pulled(pull.dy, vw, vh)
        } else if let Some((at, from)) = self.fs.pull_release {
            // Let go: back on the soft spring over 0.32 s.
            let t = (now.duration_since(at).as_secs_f32() * 1000.0 / 320.0).clamp(0.0, 1.0);
            if t >= 1.0 {
                self.fs.pull_release = None;
            } else {
                window.request_animation_frame();
            }
            Frame::pulled(from * (1.0 - sampled(crate::motion::SPRING_SOFT)(t)), vw, vh)
        } else {
            Frame::lerp(pill_frame, full, morph)
        };
        let (top, left, right, bottom, radius) = (frame.top, frame.left, frame.right, frame.bottom, frame.radius);
        let settled = morph >= 1.0 && art_t >= 0.999 && self.fs.closing.is_none();

        // ---- the backdrop
        let art_url = np.artwork_url.clone();
        let hi = art_url.as_deref().map(|u| if u.starts_with("http") { providers::youtube::artwork::at_pixels(u, 1200) } else { u.to_string() });
        let narrow = vw < 768.0;
        let art = if narrow { (vw * 0.84).min(vh - 330.0).min(420.0) } else { (vw * 0.32).min(vh - 330.0).min(720.0) }.max(140.0);
        let gap = (vw * 0.07).clamp(48.0, 144.0);
        let pad = if narrow { 24.0 } else { (vw * 0.09).clamp(24.0, 144.0) };
        let hero = immersive.then(|| {
            let (side, left) = if column {
                let left = ((vw - art - gap - vw * 0.38) / 2.0).max(pad);
                ((left + art + gap * 0.6).min(vh), 0.0)
            } else {
                (vh.min(vw), ((vw - vh) / 2.0).max(0.0))
            };
            Bounds { origin: point(px(left.round()), px(0.0)), size: size(px(side.round()), px(side.round())) }
        });
        let edges = match (immersive, column) {
            (false, _) => Edges::Whole,
            (true, true) => Edges::Corner,
            (true, false) => Edges::Middle,
        };
        // About the size it's drawn: a picture drawn at less than half its size shimmers as it scales.
        let (width, other) = if immersive { (1024.0, 640.0) } else if art > 320.0 { (640.0, 320.0) } else { (320.0, 640.0) };
        let decoded = hi.as_deref().and_then(|u| self.artwork(u, width, cx).or_else(|| self.artwork_loaded(u, other)));
        let trio = decoded.as_ref().map(|d| d.trio).unwrap_or(crate::art::FALLBACK_TRIO);
        let backdrop = if glassy {
            let blurred = decoded.as_ref().map(|d| d.blurred.clone());
            div()
                .absolute()
                .inset_0()
                .bg(crate::art::color(trio.deep))
                .when_some(blurred, |d, b| d.child(img(b).absolute().top(px(-96.0)).left(px(-96.0)).w(px(vw + 192.0)).h(px(vh + 192.0)).object_fit(ObjectFit::Cover)))
                .child(div().absolute().inset_0().bg(linear_gradient(180.0, linear_color_stop(hsla(0.0, 0.0, 0.0, 0.34), 0.0), linear_color_stop(hsla(0.0, 0.0, 0.0, 0.64), 1.0))))
                .child(div().absolute().top_0().left_0().right_0().h(relative(0.55)).bg(linear_gradient(180.0, linear_color_stop(hsla(0.0, 0.0, 1.0, 0.08), 0.0), linear_color_stop(hsla(0.0, 0.0, 1.0, 0.0), 1.0))))
                .into_any_element()
        } else {
            let mesh = self.fs.mesh.frame(trio, viewport, window);
            // The mesh is drawn at 1/12 of the window and stretched. Its outer
            // texels blend with neighbours in the GPU's texture atlas (which
            // change with every redraw): hang a texel past each edge so that
            // blend is off screen.
            let texel = vw / crate::mesh::WIDTH as f32 * 1.5;
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .bg(crate::art::color(trio.deep))
                .when_some(mesh, |d, m| {
                    d.child(img(m).absolute().top(px(-texel)).left(px(-texel)).w(px(vw + 2.0 * texel)).h(px(vh + 2.0 * texel)).object_fit(ObjectFit::Fill))
                })
                .into_any_element()
        };

        // ---- the cover
        // Overshoots by a tenth: enough to see on the smaller cover of a small window.
        let swing_at = |since: f32| bezier(0.34, 1.56, 0.64, 1.0)((since / 450.0).clamp(0.0, 1.0));
        let (was_playing, start, from) = self.fs.art_playing;
        if was_playing != playing {
            // Turn around from wherever the cover is now, not from the far end.
            let t = now.duration_since(start).as_secs_f32() * 1000.0;
            let current = lerp(from, if was_playing { 1.0 } else { PAUSED }, swing_at(t));
            self.fs.art_playing = (playing, now, current);
        }
        let since = now.duration_since(self.fs.art_playing.1).as_secs_f32() * 1000.0;
        if since < 450.0 {
            // Paused, nothing else asks for frames: the swing has to.
            window.request_animation_frame();
        }
        let scale = if immersive { 1.0 } else { lerp(self.fs.art_playing.2, if playing { 1.0 } else { PAUSED }, swing_at(since)) };
        let device = window.scale_factor();
        let slot_sink = self.fs.art_slot.clone();
        let paint_cover = {
            self.want_moving_cover(track.as_ref(), cx);
            let moving = self.fs.covers.frame(edges, window);
            if self.fs.covers.playing() {
                window.request_animation_frame();
            }
            let image = decoded.as_ref().map(|d| d.image.clone()).and_then(|i| if immersive { self.fs.covers.still(&i, edges) } else { Some(i) });
            let (glow, blank) = (crate::art::color(trio.prim).opacity(0.4), p.quinary);
            move |b: Bounds<Pixels>, r: f32, window: &mut Window| {
                let shadow = |color, blur: f32, spread: f32| BoxShadow { color, offset: point(px(0.0), px(8.0)), blur_radius: px(blur), spread_radius: px(spread), inset: false };
                let corners = Corners::all(px(r));
                window.with_exact_edges(|window| {
                    if !immersive {
                        window.paint_drop_shadows(b, corners, &[shadow(hsla(0.0, 0.0, 0.0, 0.25), 32.0, 0.0), shadow(glow, 24.0, -f32::from(b.size.width) * 0.04)]);
                    }
                    match &image {
                        Some(i) => {
                            let fit = ObjectFit::Cover.get_bounds(b, i.size(0));
                            let _ = window.paint_image(b, fit, corners, i.clone(), 0, false);
                        }
                        None if immersive => {}
                        None => window.paint_quad(fill(b, blank).corner_radii(corners)),
                    }
                    if let Some(i) = &moving {
                        let _ = window.paint_image(b, b, corners, i.clone(), 0, false);
                    }
                });
            }
        };
        let flying = !settled;
        let radius_at_rest = if immersive { 0.0 } else { 10.0 };
        let cover = {
            let paint = paint_cover.clone();
            canvas(move |b, _, _| slot_sink.set(Some(b)), move |b, _, window, _| {
                if !flying {
                    paint(shrunk(b, scale, device), radius_at_rest, window);
                }
            })
            .absolute()
            .inset_0()
        };
        let (slot, hero) = match hero {
            Some(b) => (None, Some(div().absolute().top(b.origin.y).left(b.origin.x).size(b.size.width).child(cover))),
            None => (Some(div().relative().size(px(art)).child(cover)), None),
        };

        // ---- title, credits and the two actions
        let title = np.title.clone();
        let album = track.as_ref().and_then(|t| t.album.clone());
        let artists = track.as_ref().map(|t| t.artists.clone()).unwrap_or_default();
        let explicit = track.as_ref().map(|t| t.explicit).unwrap_or(false);
        let liked = self.liked.contains(&np.video_id);
        let link = |id: SharedString, text: String, route: Option<Route>, cx: &mut Context<Self>| {
            div()
                .id(id)
                .when(route.is_some(), |d| d.cursor_pointer().hover(|s| s.underline()))
                .child(text)
                .when_some(route, |d, r| {
                    d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.close_full_screen(cx);
                        this.navigate(r.clone(), cx);
                    }))
                })
        };
        let mut credits = div().flex().min_w_0().overflow_hidden().whitespace_nowrap().ty(ty::TITLE_3).text_color(p.secondary);
        if artists.is_empty() {
            credits = credits.child(div().truncate().child(np.artist.clone()));
        } else {
            for (i, a) in artists.iter().enumerate() {
                if i > 0 {
                    credits = credits.child(if i + 1 == artists.len() { " & " } else { ", " });
                }
                credits = credits.child(link(SharedString::from(format!("fs-artist-{i}")), a.name.clone(), a.page_id().map(|id| Route::Artist { id }), cx));
            }
        }
        if let Some(al) = &album {
            credits = credits
                .child(div().mx(px(4.0)).font_weight(FontWeight::SEMIBOLD).child("·"))
                .child(link("fs-album".into(), al.name.clone(), al.id.clone().map(|id| Route::Album { id }), cx));
        }
        let action_pill = |id: &'static str| {
            div()
                .id(id)
                .size(px(32.0))
                .flex_none()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .map(|d| {
                    if glassy {
                        d.bg(hsla(0.0, 0.0, 1.0, 0.12)).border_1().border_color(hsla(0.0, 0.0, 1.0, 0.2)).hover(|s| s.bg(hsla(0.0, 0.0, 1.0, 0.2)))
                    } else {
                        d.bg(p.quinary).hover(move |s| s.bg(p.quaternary))
                    }
                })
        };
        let video_id = np.video_id.clone();
        let weak = cx.entity().downgrade();
        let identity = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .mt(px((vh * 0.032).clamp(20.0, 32.0)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .flex_1()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .child(
                                link("fs-title".into(), title, album.as_ref().and_then(|a| a.id.clone()).map(|id| Route::Album { id }), cx)
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(17.0))
                                    .line_height(px(22.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.primary),
                            )
                            .when(explicit, |d| d.child(div().ml(px(4.0)).child(explicit_badge(self)))),
                    )
                    .child(credits),
            )
            .child(
                action_pill("fs-like")
                    .child(svg_icon(if liked { "t-star-filled" } else { "t-star" }, 18.0, p.primary))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_like(video_id.clone(), cx))),
            )
            .child(
                Button::new("fs-more")
                    .ghost()
                    .xsmall()
                    .rounded_full()
                    .icon(Icon::empty().path(icon("more-horizontal")))
                    .dropdown_menu(move |menu, _, cx| super::player::player_menu(menu, weak.clone(), cx)),
            );

        // ---- the scrubber
        let fraction = self.knob_value(Knob::FullSeek);
        let dragging = matches!(self.drag, Some((Knob::FullSeek, _)));
        let dur = self.duration();
        let pos = if dragging { fraction as f64 * dur } else { self.playhead() };
        let bounds = self.knob_bounds.clone();
        let quality = self.stats.as_ref().and_then(|s| {
            if s.is_hi_res() {
                Some("Hi-Res Lossless")
            } else if s.is_lossless() {
                Some("Lossless")
            } else {
                None
            }
        });
        let scrubber = div()
            .mt(px(14.0))
            .child(
                div()
                    .id("fs-scrub")
                    .group("fs-scrub")
                    .h(px(16.0))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .child({
                        // 4 px, 8 px under the pointer (web full-screen scrubber).
                        let t = self.hover_t("fs-seek", dragging, window);
                        let h = crate::motion::lerp(4.0, 8.0, t);
                        div()
                            .relative()
                            .flex_1()
                            .h(px(h))
                            .rounded(px(h / 2.0))
                            .bg(p.quaternary)
                            .child(canvas(move |b, _, _| {
                                bounds.borrow_mut().insert(Knob::FullSeek, b);
                            }, |_, _, _, _| {}).absolute().inset_0())
                            .child(crate::app::fill_bar(fraction, h, if t > 0.5 { p.primary } else { p.secondary }))
                    })
                    .on_hover(cx.listener(|this, on: &bool, _, cx| this.set_hover("fs-seek", *on, cx)))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                        this.drag = Some((Knob::FullSeek, this.knob_value(Knob::FullSeek)));
                        this.drag_to(ev.position, cx);
                        cx.stop_propagation();
                    })),
            )
            .child(
                div()
                    .relative()
                    .mt(px(2.0))
                    .flex()
                    .justify_between()
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.tertiary)
                    .child(clock(pos))
                    .when_some(quality, |d, q| {
                        d.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .flex()
                                .justify_center()
                                .child(div().flex().items_center().gap(px(4.0)).child(svg().path(crate::assets::web_icon("q-lossless")).w(px(15.0)).h(px(8.0)).text_color(p.tertiary)).child(q)),
                        )
                    })
                    .child(remaining((dur - pos).max(0.0))),
            );

        // ---- the transport
        let pulses = self.pulses;
        let has_track = true;
        let has_next = self.player.index + 1 < self.player.queue.len() as isize || self.player.repeat != RepeatMode::Off || self.player.autoplay;
        let shuffle = self.player.shuffle;
        let repeat = self.player.repeat;
        let button = |id: &'static str, side: f32, glyph: AnyElement, enabled: bool, on: fn(&mut Anora, &mut Context<Anora>), cx: &mut Context<Anora>| {
            div()
                .id(id)
                .size(px(side))
                .flex_none()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .when(!enabled, |d| d.opacity(0.4))
                .when(enabled, |d| d.cursor_pointer().hover(move |s| s.bg(p.quinary)))
                .child(glyph)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if enabled {
                        on(this, cx);
                    }
                }))
                .into_any_element()
        };
        let transport = div()
            .mx_auto()
            .mt(px((vh * 0.016).clamp(8.0, 16.0)))
            .w(px(art.min(315.0)))
            .h(px(52.0))
            .flex()
            .items_center()
            .justify_between()
            .child(button("fs-shuffle", 36.0, transport::shuffle("fs", pulses.shuffle, 30.0, if shuffle { p.primary } else { p.tertiary }), true, |a, cx| a.toggle_shuffle(cx), cx))
            .child(button("fs-prev", 48.0, transport::skip("fs-prev", true, pulses.prev, 40.0, p.primary), has_track, |a, cx| a.previous(cx), cx))
            .child(button(
                "fs-play",
                56.0,
                if loading { transport::pill_loader("fs", 30.0, p.primary) } else { transport::play_pause("fs", playing, pulses.play, 48.0, p.primary) },
                has_track,
                |a, cx| a.play_pause(cx),
                cx,
            ))
            .child(button("fs-next", 48.0, transport::skip("fs-next", false, pulses.next, 40.0, p.primary), has_next, |a, cx| a.next(cx), cx))
            .child(button("fs-repeat", 36.0, transport::repeat("fs", repeat == RepeatMode::One, pulses.repeat, 30.0, if repeat != RepeatMode::Off { p.primary } else { p.tertiary }), true, |a, cx| a.cycle_repeat(cx), cx));

        let player_column = div().w(px(art)).min_w_0().flex().flex_col().when(immersive, |d| d.self_end()).children(slot).child(identity).child(scrubber).child(transport);

        // ---- the right-hand column
        // column-in: 0.56 s on the soft spring after 0.06 s, from 28px right and transparent.
        if self.fs.column.map(|(c, _)| c) != Some(panel) {
            self.fs.column = Some((panel, now));
        }
        let column_t = self.fs.column.map(|(_, at)| ((now.duration_since(at).as_secs_f32() * 1000.0 - 60.0) / 560.0).clamp(0.0, 1.0)).unwrap_or(1.0);
        let column_in = sampled(crate::motion::SPRING_SOFT)(column_t);
        if column_t < 1.0 {
            window.request_animation_frame();
        }
        let side_column = column.then(|| {
            let body = match panel {
                FullScreenPanel::Queue => self.render_up_next(window, cx),
                _ => self.render_lyrics(true, window, cx),
            };
            div()
                .relative()
                .left(px(28.0 * (1.0 - column_in)))
                .opacity(column_t.min(1.0) * column_in.min(1.0))
                .w(px(vw * 0.38))
                .h(px(vh - 128.0))
                .min_h_0()
                .flex()
                .flex_col()
                .when(!narrow, |d| d.pl(px(24.0)))
                .child(body)
        });
        let layout = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .px(px(pad))
            .py(px(64.0))
            .gap(px(gap))
            .child(player_column)
            .children(side_column);

        // ---- the corners
        let chrome = |id: &'static str, glyph: &'static str, size_px: f32, on: bool| {
            div()
                .id(id)
                .size(px(32.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(if on { p.primary } else { p.secondary })
                .map(|d| {
                    if glassy {
                        d.bg(hsla(0.0, 0.0, 1.0, 0.10)).border_1().border_color(hsla(0.0, 0.0, 1.0, 0.18)).hover(|s| s.bg(hsla(0.0, 0.0, 1.0, 0.18)))
                    } else {
                        d.hover(move |s| s.bg(p.quinary))
                    }
                })
                .child(svg().path(icon(glyph)).size(px(size_px)).text_color(if on { p.primary } else { p.secondary }))
        };
        let lyrics_on = panel == FullScreenPanel::Lyrics;
        let queue_on = panel == FullScreenPanel::Queue;
        let fullscreen = window.is_fullscreen();
        let level = if self.settings.playback.muted { 0.0 } else { self.settings.playback.volume };
        let volume_open = self.volume_open;
        // Left of the speaker (32) and Up Next (32), 4 apart, then 8 clear.
        let vol_slider = self.render_volume_slider(Knob::FullVolume, level, 76.0, 0.0, window, cx);
        // Above the title bar nothing is clipped or faded with the player, so
        // while it opens or closes its buttons stay inside it.
        let still = morph >= 1.0 && self.fs.closing.is_none();
        let above = move |child: Stateful<Div>| if still { super::title_bar::above_title_bar(child).into_any_element() } else { child.into_any_element() };
        let lights = (cfg!(target_os = "macos") || self.traffic_lights()) && !fullscreen;
        // The top buttons hang on the player's own top edge, wherever it is.
        let top_corners = div()
            .absolute()
            .top(px(top - frame.carry))
            .left(px(left))
            .w(px(vw - left - right))
            .h(px(64.0))
            // The grabber: a click or a pull down closes.
            .child(above(
                div()
                    .id("fs-grabber")
                    .group("fs-grabber")
                    .absolute()
                    .top_0()
                    .left(px((vw - left - right) / 2.0 - 56.0))
                    .w(px(112.0))
                    .h(px(36.0))
                    .flex()
                    .justify_center()
                    .pt(px(10.0))
                    .cursor_pointer()
                    .child(div().h(px(4.0)).w(px(36.0)).rounded_full().bg(hsla(0.0, 0.0, 1.0, 0.3)).group_hover("fs-grabber", |s| s.w(px(44.0)).bg(hsla(0.0, 0.0, 1.0, 0.55))))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        if cfg!(target_os = "macos") {
                            window.prevent_default();
                        }
                        this.start_pull(f32::from(ev.position.y), true);
                        cx.stop_propagation();
                    }))
                    // It sits over the window's drag strip and blocks it (and so
                    // the player under it): the pull's moves and release start here.
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.pull_move(ev, cx)))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_pull(cx)))
                    .occlude(),
            ))
            .child(above(chrome("fs-close", "chevron-down", 22.0, false).absolute().top(px(if !lights { 16.0 } else if cfg!(target_os = "macos") { 6.0 } else { 2.0 })).left(px(if !lights { 20.0 } else if cfg!(target_os = "macos") { 92.0 } else { super::title_bar::LIGHTS_WIDTH })).occlude().on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_full_screen(cx)))))
            .child({
                // Beside the window controls when they're drawn (in their row,
                // centred on them); in its corner otherwise.
                let beside = super::title_bar::draws_controls() && !fullscreen && !lights;
                let (top, right) = if beside { ((super::title_bar::CONTROL - 32.0) / 2.0, 3.0 * super::title_bar::CONTROL + 8.0) } else { (16.0, 20.0) };
                let button = chrome("fs-window", if fullscreen { "minimize" } else { "maximize" }, 18.0, false)
                    .absolute()
                    .top(px(top))
                    .right(px(right))
                    .occlude()
                    .on_click(|_, window, _| window.toggle_fullscreen());
                above(button)
            });
        let corners = div()
            .absolute()
            .inset_0()
            .child(top_corners)
            .child(
                div()
                    .absolute()
                    .bottom(px(20.0))
                    .left(px(20.0))
                    .child(
                        chrome("fs-lyrics", if lyrics_on { "t-lyrics-active" } else { "t-lyrics" }, 18.0, lyrics_on)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_full_screen_panel(FullScreenPanel::Lyrics, cx))),
                    ),
            )
            .child(
                div()
                    .id("fs-actions")
                    .absolute()
                    .bottom(px(20.0))
                    .right(px(20.0))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .on_hover(cx.listener(|this, hovered: &bool, window, cx| this.hover_volume_group(*hovered, window, cx)))
                    .child({
                        let sink = self.volume_group.clone();
                        canvas(move |b, _, _| sink.set(Some(b)), |_, _, _, _| {}).absolute().inset_0()
                    })
                    .child(vol_slider)
                    .child(
                        div()
                            .id("fs-volume")
                            .size(px(32.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.quinary))
                            .child(transport::volume_icon(level, 18.0, if volume_open { p.primary } else { p.secondary }))
                            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                if *hovered {
                                    this.open_volume(cx);
                                }
                            }))
                            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| this.scroll_volume(ev, cx)))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_mute(cx))),
                    )
                    .child(chrome("fs-queue", "t-up-next", 18.0, queue_on).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_full_screen_panel(FullScreenPanel::Queue, cx)))),
            );

        // ---- the flying cover, between the pill's thumbnail and its slot
        let fly = flying.then(|| {
            let from = self.fs.pill_art.get().unwrap_or(Bounds { origin: point(px(pl + 216.0), px(pt + 11.0)), size: size(px(34.0), px(34.0)) });
            self.fs.art_slot.get().map(|slot| {
                let b = lerp_bounds(from, shrunk(slot, scale, device), art_t.clamp(-0.2, 1.2));
                let r = lerp(6.0, radius_at_rest, art_t.clamp(0.0, 1.0));
                canvas(|_, _, _| {}, move |whole, _, window, _| paint_cover(b + whole.origin, r, window)).absolute().inset_0()
            })
        });

        let (under, over) = if immersive { (fly.flatten(), None) } else { (None, fly.flatten()) };
        let content = div()
            .absolute()
            .top(px(-top + frame.carry))
            .left(px(-left))
            .w(px(vw))
            .h(px(vh))
            .text_color(p.primary)
            .child(backdrop)
            .children(hero)
            .children(under)
            // The title and controls read over any cover.
            .when(immersive, |d| {
                d.child(div().absolute().bottom_0().left_0().right_0().h(relative(0.5)).bg(linear_gradient(180.0, linear_color_stop(hsla(0.0, 0.0, 0.0, 0.0), 0.0), linear_color_stop(hsla(0.0, 0.0, 0.0, 0.5), 1.0))))
            })
            .child(layout)
            .child(corners)
            .children(over);

        div()
            .id("full-screen")
            .absolute()
            .top(px(top))
            .left(px(left))
            .right(px(right))
            .bottom(px(bottom))
            .rounded(px(radius))
            .overflow_hidden()
            .opacity(opacity)
            .occlude()
            // A pull from the top 128px (or anywhere on the grabber) minimises it.
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, _| {
                // Not in the window's title-bar strip: a press there moves the
                // window, and Windows keeps the release to itself.
                let y = f32::from(ev.position.y);
                if this.fs.closing.is_none() && y > super::title_bar::DRAG_HEIGHT && y <= 128.0 {
                    this.start_pull(f32::from(ev.position.y), false);
                }
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.pull_move(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_pull(cx)))
            .child(content)
            .into_any_element()
    }

    /// Looks up and plays the moving cover of the song's album, when they're on.
    fn want_moving_cover(&mut self, track: Option<&model::Track>, cx: &mut Context<Self>) {
        let track = track.filter(|_| self.moving_covers_on());
        let album = track.and_then(|t| Some(format!("{}\n{}", t.artists.first()?.name, t.album.as_ref()?.name)));
        if !self.fs.covers.want(album.clone()) {
            return;
        }
        let (Some(track), Some(album)) = (track.cloned(), album) else { return };
        let db = self.db.clone();
        self.bg(cx, move || library::moving_cover(&db, &track), move |this, found, cx| {
            match found {
                Ok(Some(file)) => this.fs.covers.play(&album, file),
                Ok(None) => {}
                Err(e) => log::warn!("no moving cover: {e:#}"),
            }
            // The next song's, so it's there when that one starts.
            let next = this.player.next_track().cloned();
            this.fetch_moving_cover(next, cx);
        });
    }

    fn moving_covers_on(&self) -> bool {
        let look = &self.settings.appearance;
        crate::moving::PLAYS && look.animated_covers && !look.reduce_motion
    }

    /// Gets the moving cover of the song's album into the cache, ready for
    /// when the player opens: asking Apple and downloading takes seconds.
    pub(crate) fn fetch_moving_cover(&self, track: Option<model::Track>, cx: &mut Context<Self>) {
        let Some(track) = track.filter(|t| t.album.is_some() && self.moving_covers_on()) else { return };
        let db = self.db.clone();
        self.bg(cx, move || library::moving_cover(&db, &track), |_, found, _| {
            if let Err(e) = found {
                log::info!("the moving cover wasn't fetched ahead: {e:#}");
            }
        });
    }

    fn pull_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.fs.pull.is_none() {
            return;
        }
        // The button was let go where the player didn't see it (the window
        // was being moved, or the release landed outside): the pull ends
        // there and springs back, instead of following the pointer.
        if ev.pressed_button != Some(MouseButton::Left) {
            self.cancel_pull(cx);
            return;
        }
        self.pull_to(f32::from(ev.position.y), cx);
    }

    fn cancel_pull(&mut self, cx: &mut Context<Self>) {
        let Some(pull) = self.fs.pull.take() else { return };
        if pull.dy > 0.0 {
            self.fs.pull_release = Some((Instant::now(), pull.dy));
        }
        self.notify_playhead(cx);
    }

    fn pull_to(&mut self, y: f32, cx: &mut Context<Self>) {
        let Some(mut pull) = self.fs.pull else { return };
        let now = Instant::now();
        let dt = (now.duration_since(pull.last_at).as_secs_f32() * 1000.0).max(1.0);
        pull.velocity = (y - pull.last_y) / dt;
        pull.last_y = y;
        pull.last_at = now;
        // Under 6px it's still a click.
        pull.dy = if (y - pull.start_y) <= 6.0 && pull.dy <= 6.0 { (y - pull.start_y).min(0.0) } else { y - pull.start_y };
        let first = self.fs.pull.is_some_and(|p| p.dy <= 0.0) && pull.dy > 0.0;
        self.fs.pull = Some(pull);
        if first {
            // The page under it has to be drawn again now it shows.
            cx.notify();
        } else {
            self.notify_playhead(cx);
        }
    }

    fn end_pull(&mut self, cx: &mut Context<Self>) {
        let Some(pull) = self.fs.pull.take() else { return };
        let dy = pull.dy;
        if dy >= 64.0 || (dy >= 28.0 && pull.velocity >= 0.35) {
            self.close_from_pull(dy, cx);
        } else if dy > 6.0 {
            self.fs.pull_release = Some((Instant::now(), dy));
        } else if pull.from_grabber {
            self.close_full_screen(cx);
        }
        self.notify_playhead(cx);
    }

    fn start_pull(&mut self, y: f32, from_grabber: bool) {
        self.fs.pull_release = None;
        self.fs.pull = Some(Pull { start_y: y, dy: 0.0, from_grabber, last_y: y, last_at: Instant::now(), velocity: 0.0 });
    }

    /// Closes from where a pull left the player, so it shrinks on from there into the pill.
    fn close_from_pull(&mut self, dy: f32, cx: &mut Context<Self>) {
        let size = self.fs.last_viewport;
        self.fs.close_from = Some(Frame::pulled(dy, size.0, size.1));
        self.close_full_screen(cx);
    }

    /// The corner toggles: the same column again closes it, leaving the cover alone.
    pub fn toggle_full_screen_panel(&mut self, want: FullScreenPanel, cx: &mut Context<Self>) {
        self.full_screen = Some(if self.full_screen == Some(want) { FullScreenPanel::Artwork } else { want });
        if want == FullScreenPanel::Lyrics {
            if let Some(t) = self.player.current().map(|e| e.track.clone()) {
                self.fetch_lyrics(&t, cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{PAUSED, shrunk};
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn the_cover_rests_on_whole_pixels() {
        for (device, full) in [(1.0, 301.0), (1.25, 447.0), (1.375, 374.0), (2.0, 615.0)] {
            // A slot as layout gives it: its edges on device pixels.
            let slot = Bounds { origin: point(px(101.0 / device), px(57.0 / device)), size: size(px(full / device), px(full / device)) };
            for scale in [1.0, PAUSED] {
                let b = shrunk(slot, scale, device);
                for edge in [b.left(), b.top(), b.right(), b.bottom()] {
                    let at = f32::from(edge) * device;
                    assert!((at - at.round()).abs() < 0.01, "{at} at {device}x");
                }
                assert!((f32::from(b.center().x - slot.center().x)).abs() < 0.01);
            }
        }
    }
}
