//! Liquid glass, when the setting is on (`Window::paint_glass`): the switch,
//! the segmented control's thumb, and the glass behind panels.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

use gpui_kit::*;

use crate::app::Anora;
use crate::motion::{SPRING_SOFT, lerp, sampled};

/// How long a thumb takes to lift, cross over and settle.
const HOP: f32 = 0.42;

/// Whether to draw glass: the setting, where the renderer can.
pub fn on(app: &Anora) -> bool {
    Window::DRAWS_GLASS && app.settings.appearance.liquid_glass
}

/// Glass filling a panel, to go behind its content.
pub fn pane(tint: Hsla, radius: f32) -> impl IntoElement {
    sheet(Glass { tint, corner_radius: radius, blur: 14.0, bend: 18.0, depth: 14.0, rim: 0.35, opacity: 1.0 })
}

/// The glass of a pop-up (the "alert" material of yourLyrics' `SolariumMaterials.js`).
pub fn card(dark: bool, radius: f32) -> impl IntoElement {
    let tint = crate::theme::hex(if dark { 0x1c1c218f } else { 0xf5f7fc9e });
    sheet(Glass { tint, corner_radius: radius, blur: 14.0, bend: 14.0, depth: 13.0, rim: if dark { 0.18 } else { 0.4 }, opacity: 1.0 })
}

fn sheet(glass: Glass) -> impl IntoElement {
    canvas(|_, _, _| (), move |b, _, window, _| window.paint_glass(b, glass)).absolute().inset_0()
}

/// A thumb `since` seconds after it set off: how far across it is, and how far lifted.
fn hop(since: f32) -> (f32, f32) {
    let t = (since / HOP).clamp(0.0, 1.0);
    let up = if t < 0.3 { t / 0.3 } else { (1.0 - t) / 0.7 };
    (sampled(SPRING_SOFT)(t), up * up * (3.0 - 2.0 * up))
}

/// Where a thumb is on its way between two places. Asks for the next frame while it moves.
pub fn travel(from: Bounds<Pixels>, to: Bounds<Pixels>, moved: Option<Instant>, window: &Window) -> (Bounds<Pixels>, f32) {
    let since = moved.map_or(HOP, |at| at.elapsed().as_secs_f32());
    if since < HOP {
        window.request_animation_frame();
    }
    let (k, lift) = hop(since);
    let mix = |a: Pixels, b: Pixels| px(lerp(a.into(), b.into(), k));
    let at = Bounds {
        origin: point(mix(from.origin.x, to.origin.x), mix(from.origin.y, to.origin.y)),
        size: size(mix(from.size.width, to.size.width), mix(from.size.height, to.size.height)),
    };
    (at, lift)
}

/// The thumb at rest; it fades as it lifts into the lens.
pub fn paint_thumb(b: Bounds<Pixels>, lift: f32, color: Hsla, window: &mut Window) {
    let r = Corners::all(b.size.height / 2.0);
    let shadow = |y: f32, blur: f32, a: f32| BoxShadow { color: hsla(0.0, 0.0, 0.0, a), offset: point(px(0.0), px(y)), blur_radius: px(blur), spread_radius: px(0.0), inset: false };
    window.paint_drop_shadows(b, r, &[shadow(1.0, 3.0, 0.16 * (1.0 - lift))]);
    window.paint_quad(fill(b, color.opacity(1.0 - lift)).corner_radii(r));
}

/// The clear lens a thumb becomes while it moves, over what it passes.
pub fn paint_lens(b: Bounds<Pixels>, lift: f32, window: &mut Window) {
    if lift <= 0.0 {
        return;
    }
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    let (dx, dy) = (px((w * 0.07 + 2.8) * lift / 2.0), px(h * 0.34 * lift / 2.0));
    let grown = Bounds { origin: b.origin - point(dx, dy), size: size(b.size.width + dx * 2.0, b.size.height + dy * 2.0) };
    let radius = f32::from(grown.size.height) / 2.0;
    window.paint_glass(
        grown,
        Glass { tint: hsla(0.0, 0.0, 1.0, 0.08), corner_radius: radius, blur: 0.0, bend: radius * 0.7, depth: radius * 0.75, rim: 0.7, opacity: (lift * 2.0).min(1.0) },
    );
}

/// The switch in glass: gpui-component's behaviour, drawn here.
pub fn switch(id: ElementId, checked: bool, app: &Anora, set: impl Fn(&bool, &mut Window, &mut App) + 'static) -> AnyElement {
    thread_local! {
        /// What each switch last showed, and when it was flipped.
        static FLIPS: RefCell<HashMap<ElementId, (bool, Option<Instant>)>> = Default::default();
    }
    let flipped = FLIPS.with(|f| {
        let mut f = f.borrow_mut();
        let st = f.entry(id.clone()).or_insert((checked, None));
        if st.0 != checked {
            *st = (checked, Some(Instant::now()));
        }
        st.1
    });
    let (off, on, ring) = (app.palette.segmented_bg, app.palette.green, app.palette.green.opacity(0.5));
    gpui_kit::base::Switch::new(id)
        .checked(checked)
        .on_change(move |next, _, window, cx| set(&next, window, cx))
        .w(px(44.0))
        .h(px(22.0))
        .flex_none()
        .rounded_full()
        .cursor_pointer()
        .focus_visible(move |s| s.shadow(vec![BoxShadow { color: ring, offset: point(px(0.0), px(0.0)), blur_radius: px(0.0), spread_radius: px(3.0), inset: false }]))
        .child(
            canvas(
                move |b, window, _| {
                    let thumb = |on: bool| Bounds { origin: b.origin + point(px(if on { 16.0 } else { 2.0 }), px(2.0)), size: size(px(26.0), px(18.0)) };
                    travel(thumb(!checked), thumb(checked), flipped, window)
                },
                move |b, (thumb, lift), window, _| {
                    // The colour follows the thumb across.
                    let green = (f32::from(thumb.origin.x - b.origin.x - px(2.0)) / 14.0).clamp(0.0, 1.0);
                    window.paint_quad(fill(b, off).corner_radii(b.size.height / 2.0));
                    window.paint_quad(fill(b, on.opacity(green)).corner_radii(b.size.height / 2.0));
                    paint_thumb(thumb, lift, white(), window);
                    paint_lens(thumb, lift, window);
                },
            )
            .size_full(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::hop;

    #[::core::prelude::v1::test]
    fn a_thumb_leaves_and_lands_flat() {
        assert_eq!(hop(0.0), (0.0, 0.0));
        assert_eq!(hop(9.0), (1.0, 0.0));
        assert!(hop(0.126).1 > 0.99);
    }
}
