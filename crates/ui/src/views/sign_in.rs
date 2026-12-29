//! The sign-in screen: a tall window of its own with YouTube Music, Spotify and
//! Last.fm in one place: the first two by name and password or through the
//! browser extension, Last.fm by name and password.
//! It draws from `Anora`, so it shows the same state as Settings.

use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use auth::window::Service;

use super::widgets::*;
use crate::app::Anora;
use crate::theme::{TypeExt as _, ty};

const WIDTH: f32 = 440.0;
const HEIGHT: f32 = 780.0;
/// Its own Last.fm boxes: a text box belongs to the window it was made in.
const LASTFM_BOXES: [&str; 4] = ["screen_lastfm_key", "screen_lastfm_secret", "screen_lastfm_user", "screen_lastfm_password"];

/// The open sign-in screen.
#[derive(Default)]
pub struct SignInScreen {
    /// `None` until the window is up.
    pub window: Option<AnyWindowHandle>,
    /// Showing the browser extension's way in.
    pub extension: bool,
}

struct SignInView {
    app: WeakEntity<Anora>,
}

impl SignInView {
    fn new(app: Entity<Anora>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let boxes = ["Last.fm API key", "Last.fm shared secret", "Last.fm username", "Password"]
            .map(|hint| cx.new(|cx| InputState::new(window, cx).placeholder(hint).masked(hint == "Password")));
        let handle = window.window_handle();
        app.update(cx, |a, _| {
            a.fields.extend(LASTFM_BOXES.into_iter().zip(boxes));
            if let Some(s) = a.sign_in_screen.as_mut() {
                s.window = Some(handle);
            }
        });
        cx.observe(&app, |_, _, cx| cx.notify()).detach();
        cx.on_release(|this, cx| {
            let _ = this.app.update(cx, |a, cx| {
                a.sign_in_screen = None;
                for key in LASTFM_BOXES {
                    a.fields.remove(key);
                }
                cx.notify();
            });
        })
        .detach();
        Self { app: app.downgrade() }
    }
}

impl Render for SignInView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app
            .update(cx, |a, cx| {
                a.flush_toasts(window, cx);
                a.render_sign_in_screen(cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

impl Anora {
    /// Opens the sign-in screen, or brings the open one to the front.
    pub fn open_sign_in_screen(&mut self, extension: bool, cx: &mut Context<Self>) {
        if let Some(screen) = self.sign_in_screen.as_mut() {
            screen.extension = extension;
            if let Some(window) = screen.window {
                // Deferred: the click may have come from that very window.
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, _| window.activate_window());
                });
            }
            cx.notify();
            return;
        }
        self.sign_in_screen = Some(SignInScreen { window: None, extension });
        let app = cx.entity();
        cx.spawn(async move |this, cx| {
            let opening = cx.update(|cx| {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx)),
                    window_min_size: Some(size(px(380.0), px(480.0))),
                    titlebar: Some(TitlebarOptions { title: Some("Sign in to Anora".into()), ..Default::default() }),
                    app_id: Some("app.anora.desktop".into()),
                    ..Default::default()
                };
                gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| SignInView::new(app, window, cx)))
            });
            if let Err(e) = opening.await {
                let _ = this.update(cx, |a, cx| {
                    a.sign_in_screen = None;
                    a.toast_error(format!("Couldn't open the sign-in screen: {e:#}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn render_sign_in_screen(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let extension = self.sign_in_screen.as_ref().is_some_and(|s| s.extension);
        let way = |id: &'static str, label: &'static str, on: bool, this: &Self, cx: &mut Context<Self>| {
            pill_button(id, None, label, on == extension, this, move |a, _, cx| a.open_sign_in_screen(on, cx), cx).flex_1().justify_center()
        };
        let ways = div()
            .flex()
            .gap(px(8.0))
            .child(way("way-password", "Name and Password", false, self, cx).h_auto().py(px(5.0)).flex_col().gap(px(0.0)).child(div().ty(ty::FOOTNOTE).child("Recommended")))
            .child(way("way-extension", "Browser Extension", true, self, cx).h_auto());

        let mut cards = Vec::new();
        if extension {
            cards.extend(self.extension_cards(cx));
        } else {
            // An extension asking to pair is answered here too, without switching away from what's being typed.
            if self.bridge.as_ref().is_some_and(|b| b.pair_request().is_some()) {
                let (title, detail, control) = self.extension_pairing(cx);
                cards.push(self.sign_in_card(title, detail, control));
            }
            for (service, name, idle) in [
                (Service::YouTube, "YouTube Music", "Google's sign-in page opens in your browser. Type your name and password there."),
                (Service::Spotify, "Spotify", "Spotify's sign-in page opens in your browser. Type your name and password there."),
            ] {
                let card = match self.signed_in_as(service) {
                    Some(account) => self.done_line(format!("{name}: {account}")),
                    None => self.sign_in_card(name, self.sign_in_hint(service, idle), self.sign_in_buttons(service, cx)),
                };
                cards.push(card);
            }
        }
        cards.push(if let Some(user) = &self.accounts.lastfm_user {
            self.done_line(format!("Last.fm: {user}"))
        } else {
            let (detail, control) = self.lastfm_connect(LASTFM_BOXES, cx);
            self.sign_in_card("Last.fm", detail, control)
        });

        div()
            .id("sign-in-screen")
            .size_full()
            .overflow_y_scroll()
            .font_family(gpui_kit::component::Theme::global(cx).font_family.clone())
            .bg(p.page_bg)
            .text_color(p.primary)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .p(px(28.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(8.0))
                            .child(img(crate::assets::logo()).size(px(56.0)))
                            .child(div().ty(ty::TITLE_1_EMPHASIZED).child("Sign in to Anora"))
                            .child(div().ty(ty::BODY).text_color(p.secondary).child("Pick the services you use. You can skip any of them.")),
                    )
                    .child(ways)
                    .children(cards)
                    .child(pill_button("sign-in-done", None, "Done", true, self, |_, window, _| window.remove_window(), cx).justify_center()),
            )
            .into_any_element()
    }

    /// The account's name, once signed in.
    pub(crate) fn signed_in_as(&self, service: Service) -> Option<String> {
        match service {
            Service::YouTube => self.accounts.youtube.as_ref().map(|a| a.name.clone()),
            Service::Spotify => self.accounts.spotify_name.clone(),
        }
    }

    fn sign_in_card(&self, title: impl Into<SharedString>, detail: impl Into<SharedString>, control: AnyElement) -> AnyElement {
        let p = self.palette;
        let detail = detail.into();
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(14.0))
            .rounded(px(10.0))
            .bg(p.shelf_bg)
            .child(div().ty(ty::BODY_EMPHASIZED).child(title.into()))
            .when(!detail.is_empty(), |d| d.child(self.para(detail)))
            .child(div().flex().child(control))
            .into_any_element()
    }

    fn extension_cards(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut cards = vec![self.para("Anora uses the YouTube Music and Spotify accounts your browser is already signed in to.")];
        for (service, name) in [(Service::YouTube, "YouTube Music"), (Service::Spotify, "Spotify")] {
            if let Some(account) = self.signed_in_as(service) {
                cards.push(self.done_line(format!("{name}: {account}")));
            }
        }
        if !auth::bridge::paired() {
            cards.push(self.sign_in_card("1. Add the extension", super::settings::GET_EXTENSION, self.extension_folder_button(cx)));
        }
        let (title, detail, control) = self.extension_pairing(cx);
        cards.push(self.sign_in_card(if auth::bridge::paired() { title } else { format!("2. {title}") }, detail, control));
        cards
    }
}
