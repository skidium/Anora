//! First-run guide: a card over the window that walks through what Anora
//! needs (signing in, Last.fm) and what it does on its
//! own. Every button calls the same action as its twin in Settings, and each
//! step shows the live state, so a finished step says so. Shown until it is
//! finished or skipped once; Settings › Desktop opens it again.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use auth::window::Service;
use state::ui::Route;

use crate::app::Anora;
use crate::theme::{TypeExt as _, ty};
use super::widgets::*;

const STEPS: usize = 4;

impl Anora {
    pub fn open_onboarding(&mut self, cx: &mut Context<Self>) {
        self.onboarding = Some(0);
        cx.notify();
    }

    /// Closes the guide for good (until Settings opens it again).
    fn finish_onboarding(&mut self, cx: &mut Context<Self>) {
        self.onboarding = None;
        self.update_settings(cx, |s| s.onboarded = true);
        self.invite_to_discord(cx);
        cx.notify();
    }

    /// Asks once, after the guide, to join Anora's Discord.
    pub fn invite_to_discord(&mut self, cx: &mut Context<Self>) {
        if !self.settings.invited && std::env::var_os("ANORA_SHOWCASE_NAME").is_none() {
            self.update_settings(cx, |s| s.invited = true);
            self.dialog = Some(super::dialogs::DialogRequest::Discord);
        }
    }

    fn onboarding_go(&mut self, step: usize, cx: &mut Context<Self>) {
        self.onboarding = Some(step.min(STEPS - 1));
        cx.notify();
    }

    pub fn render_onboarding(&mut self, step: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (title, body) = match step {
            0 => self.onboarding_welcome(),
            1 => self.onboarding_sign_in(cx),
            2 => self.onboarding_more(),
            _ => self.onboarding_done(),
        };
        let last = step + 1 == STEPS;
        let dots = (0..STEPS).map(|i| div().size(px(6.0)).rounded_full().bg(if i == step { p.key } else { p.quaternary }));
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .pt(px(22.0))
            .child(div().flex().gap(px(6.0)).children(dots))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .when(!last, |d| d.child(pill_button("onb-skip", None, "Skip Setup", false, self, |a, _, cx| a.finish_onboarding(cx), cx)))
                    .when(step > 0, |d| d.child(pill_button("onb-back", None, "Back", false, self, move |a, _, cx| a.onboarding_go(step - 1, cx), cx)))
                    .child(if last {
                        pill_button("onb-done", None, "Start Listening", true, self, |a, _, cx| a.finish_onboarding(cx), cx)
                    } else {
                        pill_button("onb-next", None, if step == 0 { "Get Started" } else { "Next" }, true, self, move |a, _, cx| {
                            a.onboarding_go(step + 1, cx);
                            if step == 0 {
                                a.open_sign_in_screen(false, cx);
                            }
                        }, cx)
                    }),
            );
        // A scrim over the whole window, the card in its middle.
        div()
            .id("onboarding")
            .absolute()
            .inset_0()
            .occlude()
            .bg(p.scrim)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("onboarding-card")
                    .w(px(560.0))
                    .max_h(relative(0.9))
                    .overflow_y_scroll()
                    .p(px(28.0))
                    .rounded(px(18.0))
                    .bg(p.menu_bg)
                    .border_1()
                    .border_color(p.divider)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(div().ty(ty::FOOTNOTE).text_color(p.tertiary).child(format!("Step {} of {STEPS}", step + 1)))
                    .child(div().ty(ty::TITLE_1_EMPHASIZED).text_color(p.primary).child(title))
                    .children(body)
                    .child(footer),
            )
            .into_any_element()
    }

    pub(crate) fn para(&self, text: impl Into<SharedString>) -> AnyElement {
        div().w_full().whitespace_normal().ty(ty::BODY_TALL).text_color(self.palette.secondary).child(text.into()).into_any_element()
    }

    /// A finished step: a green check and what is now true.
    pub(crate) fn done_line(&self, text: impl Into<SharedString>) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .p(px(10.0))
            .rounded(px(10.0))
            .bg(p.shelf_bg)
            .child(svg_icon("check", 16.0, p.green))
            .child(div().flex_1().min_w_0().ty(ty::BODY_EMPHASIZED).text_color(p.primary).child(text.into()))
            .into_any_element()
    }

    fn onboarding_welcome(&mut self) -> (String, Vec<AnyElement>) {
        let logo = img(crate::assets::logo()).size(px(52.0)).into_any_element();
        (
            "Welcome to Anora".into(),
            vec![
                logo,
                self.para("Anora plays YouTube Music, your Spotify playlists and your own files, with lyrics that keep time word by word."),
                self.para("Next, sign in to the services you use. You can skip any of it and change it later in Settings."),
            ],
        )
    }

    fn onboarding_sign_in(&mut self, cx: &mut Context<Self>) -> (String, Vec<AnyElement>) {
        let mut body = vec![self.para("The sign-in screen has YouTube Music, Spotify and Last.fm in one place. Sign in to the ones you use, then come back here. You can also search and play without any of them.")];
        for (name, account) in [("YouTube Music", self.signed_in_as(Service::YouTube)), ("Spotify", self.signed_in_as(Service::Spotify)), ("Last.fm", self.accounts.lastfm_user.clone())] {
            if let Some(account) = account {
                body.push(self.done_line(format!("{name}: {account}")));
            }
        }
        body.push(div().flex().child(pill_button("onb-sign-in", Some("log-in"), "Open Sign-In", true, self, |a, _, cx| a.open_sign_in_screen(false, cx), cx)).into_any_element());
        ("Sign in".into(), body)
    }

    fn onboarding_more(&mut self) -> (String, Vec<AnyElement>) {
        let p = self.palette;
        let item = |icon: &str, title: &str, text: &str| {
            div()
                .flex()
                .gap(px(12.0))
                .child(div().flex_none().pt(px(2.0)).child(svg_icon(icon, 18.0, p.key)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(div().ty(ty::BODY_EMPHASIZED).text_color(p.primary).child(title.to_string()))
                        .child(div().whitespace_normal().ty(ty::BODY_TALL).text_color(p.secondary).child(text.to_string())),
                )
                .into_any_element()
        };
        (
            "Good to know".into(),
            vec![
                item("mic-vocal", "Lyrics", "Anora tries 15 lyrics sources in turn and keeps time word by word. Open the full-screen player to see them; reorder the sources in Settings › Appearance."),
                item("gamepad-2", "Discord", "With the Discord app open, your status shows what you're listening to. Choose how it reads in Settings › Discord."),
                item("hard-drive", "Your own files", "Add music folders in Settings › Library; they appear under On This Computer. Downloads go to your Music folder."),
                item("audio-lines", "Sound", "Crossfade, automix, an equalizer and loudness levelling are in Settings › Playback and Equalizer."),
            ],
        )
    }

    fn onboarding_done(&mut self) -> (String, Vec<AnyElement>) {
        let mut body = vec![self.para("That's everything. Search for a song, open a playlist from the sidebar, or start one of your mixes on Home.")];
        let mut missing = Vec::new();
        if self.accounts.youtube.is_none() {
            missing.push("YouTube Music");
        }
        if self.accounts.lastfm_user.is_none() {
            missing.push("Last.fm");
        }
        if !missing.is_empty() {
            body.push(self.para(format!("Not connected yet: {}. You can sign in any time from Settings › Account.", missing.join(" and "))));
        }
        ("You're all set".into(), body)
    }

    /// Settings › Desktop: open the guide again.
    pub fn onboarding_settings_row_action(&mut self, cx: &mut Context<Self>) {
        self.navigate(Route::Home, cx);
        self.open_onboarding(cx);
    }
}
