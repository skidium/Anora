//! The glass navigation sidebar, as web `shell/Sidebar.tsx` lays it out:
//! the wordmark, Search/Home/New, Library, Playlists, this computer's music,
//! Spotify, then the account button and the settings cog.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use state::ui::{LibrarySection, Route, SettingsSection};

use super::widgets::*;
use crate::app::Anora;
use crate::theme::{TypeExt as _, mix, size, ty};

/// `item`: h-9, mb-0.5, px-2.5, py-1, rounded 11px, gap-2.5, body-reduced.
const ROW_H: f32 = 36.0;
const ROW_RADIUS: f32 = 11.0;

impl Anora {
    pub fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (open, shown) = self.nav_now;
        // Between its icons and its full width one fades out, then the other in; hiding, the whole thing slides out to the left.
        let layer = |id: &'static str, opacity: f32, nav: AnyElement| div().id(id).absolute().inset_0().overflow_hidden().opacity(opacity).child(nav);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(p.glass)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(px(self.nav_width_now() / shown.max(0.001)))
                    .when(open < 0.5, |d| d.child(layer("nav-slim", 1.0 - 2.0 * open, self.nav_contents(true, cx))))
                    .when(open >= 0.5, |d| d.child(layer("nav-full", 2.0 * open - 1.0, self.nav_contents(false, cx)))),
            )
            // after:shadow-[inset_-1px_0_0_var(--glassMaterialInnerStroke)]
            .child(div().absolute().top_0().bottom_0().right_0().w(px(1.0)).bg(p.glass_stroke))
            .into_any_element()
    }

    /// The sidebar's contents, in full or, `slim`, as icons only: their names
    /// in tooltips, without the playlists (they all share one icon).
    fn nav_contents(&mut self, slim: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let route = self.route().clone();
        let tip = |text: SharedString| move |window: &mut Window, cx: &mut App| gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx);
        // aria-current: color-mix(systemPrimary 10%, transparent).
        let current_bg = mix(p.primary, 0.10);

        let row = |id: SharedString, glyph: AnyElement, label: String, selected: bool, target: Route, cx: &mut Context<Anora>| -> AnyElement {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.0))
                .h(px(ROW_H))
                .mb(px(2.0))
                .px(px(if slim { 8.0 } else { 10.0 }))
                .py(px(4.0))
                .rounded(px(ROW_RADIUS))
                .cursor_pointer()
                .ty(ty::BODY_REDUCED)
                .text_color(p.primary)
                .when(selected, |d| d.bg(current_bg))
                .when(!selected, |d| d.hover(move |d| d.bg(p.quinary)))
                .child(div().size(px(24.0)).flex_none().flex().items_center().justify_center().child(glyph))
                .map(|d| if slim { d.tooltip(tip(label.into())) } else { d.child(div().min_w_0().truncate().child(label)) })
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let search = matches!(target, Route::Search { .. });
                    this.navigate(target.clone(), cx);
                    if search {
                        this.search_input.update(cx, |s, cx| s.focus(window, cx));
                    }
                }))
                .into_any_element()
        };
        // A nav glyph: primary, key colour on the current page (24px, the web's NavIcons).
        let nav_glyph = |name: &str, selected: bool| svg_icon(name, 24.0, if selected { p.key } else { p.primary }).into_any_element();
        // A playlist's glyph: Lucide ListMusic at 17px.
        // The one playing now has the playing mark instead.
        let list_glyph = |selected: bool, playing: bool| {
            svg_icon(if playing { "audio-lines" } else { "list-music" }, 17.0, if selected || playing { p.key } else { p.primary }).into_any_element()
        };
        let now = self.player.current().cloned();
        let playing = |id: &str| now.as_ref().is_some_and(|e| e.is_from(id));
        let header = |text: &str| if slim { div().my(px(8.0)).mx(px(8.0)).h(px(1.0)).flex_none().bg(p.divider) } else { div().mt(px(16.0)).px(px(8.0)).py(px(4.0)).ty(ty::CALLOUT_EMPHASIZED).text_color(p.secondary).child(text.to_string()) };

        let mut items: Vec<AnyElement> = Vec::new();
        for (icon_name, label, target) in [
            ("nav-search", "Search", Route::Search { query: self.last_search() }),
            ("nav-home", "Home", Route::Home),
            ("nav-new", "New", Route::New),
            ("nav-music-videos", "YouTube", Route::YouTube { query: self.fields["youtube_search"].read(cx).value().trim().to_string() }),
            ("headphones", "Navidrome", Route::Navidrome { query: self.fields["navidrome_search"].read(cx).value().trim().to_string() }),
        ] {
            let selected = route.same_section(&target);
            items.push(row(format!("nav-{label}").into(), nav_glyph(icon_name, selected), label.into(), selected, target, cx));
        }
        // From December 1: the year's Wrapped, in red until it's been opened.
        if let Some(year) = storage::wrapped::season(storage::now_secs()).filter(|y| self.wrapped_hidden != Some(*y)) {
            let target = Route::Wrapped { year };
            let selected = route == target;
            let fresh = self.wrapped_seen < Some(year);
            let glyph = svg_icon("sparkles", 18.0, if fresh || selected { p.key } else { p.primary }).into_any_element();
            items.push(row("nav-wrapped".into(), glyph, format!("{year} Wrapped{}", if fresh { " · New" } else { "" }), selected, target, cx));
        }

        let signed_in = self.accounts.youtube.is_some();
        if signed_in {
            items.push(header("Library").into_any_element());
            for section in LibrarySection::SIDEBAR {
                let icon_name = match section {
                    LibrarySection::Recent => "nav-recently-added",
                    LibrarySection::Artists => "nav-artists",
                    LibrarySection::Albums => "nav-albums",
                    LibrarySection::Songs => "nav-songs",
                    _ => "nav-made-for-you",
                };
                let target = Route::Library { section };
                let selected = route.same_section(&target);
                items.push(row(format!("lib-{section:?}").into(), nav_glyph(icon_name, selected), section.title().into(), selected, target, cx));
            }
            items.push(header("Playlists").into_any_element());
            let target = Route::Library { section: LibrarySection::Playlists };
            let selected = route.same_section(&target);
            items.push(row("lib-playlists".into(), nav_glyph("nav-all-playlists", selected), LibrarySection::Playlists.title().into(), selected, target, cx));
            let playlists = if slim { Vec::new() } else { self.sidebar_playlists(cx) };
            for (i, (id, title)) in playlists.into_iter().enumerate() {
                let glyph = list_glyph(matches!(&route, Route::Playlist { id: open } if *open == id), playing(&id));
                let target = Route::Playlist { id };
                let selected = route == target;
                items.push(row(format!("pl-{i}").into(), glyph, title, selected, target, cx));
            }
        }

        // Playlists kept on this computer, signed in or not.
        if !slim {
            items.push(header("Anora Playlists").into_any_element());
            for pl in self.anora_playlists.clone() {
                let target = Route::AnoraPlaylist { id: pl.id };
                let selected = route == target;
                items.push(row(format!("anora-{}", pl.id).into(), list_glyph(selected, playing(&format!("anora:{}", pl.id))), pl.name, selected, target, cx));
            }
            items.push(
                div()
                    .id("anora-new")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(10.0))
                    .h(px(ROW_H))
                    .mb(px(2.0))
                    .px(px(10.0))
                    .rounded(px(ROW_RADIUS))
                    .cursor_pointer()
                    .ty(ty::BODY_REDUCED)
                    .text_color(p.secondary)
                    .hover(move |d| d.bg(p.quinary))
                    .child(div().size(px(24.0)).flex_none().flex().items_center().justify_center().child(svg_icon("plus", 17.0, p.secondary)))
                    .child("New Playlist")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_anora_playlist_name(None, None, cx)))
                    .into_any_element(),
            );
        }

        // Desktop only: music on this computer.
        items.push(header("This Computer").into_any_element());
        for (section, icon_name) in [(LibrarySection::Local, "nav-songs"), (LibrarySection::Downloads, "download"), (LibrarySection::History, "history")] {
            let target = Route::Library { section };
            let selected = route.same_section(&target);
            let glyph = if icon_name.starts_with("nav-") { nav_glyph(icon_name, selected) } else { svg_icon(icon_name, 18.0, if selected { p.key } else { p.primary }).into_any_element() };
            items.push(row(format!("lib-{section:?}").into(), glyph, section.title().into(), selected, target, cx));
        }

        if !self.plugins.is_empty() {
            items.push(header("Extensions").into_any_element());
            for (i, pl) in self.plugins.clone().into_iter().enumerate() {
                let target = Route::Extension { id: pl.manifest.id.clone() };
                let selected = route == target;
                let glyph = svg_icon("plug", 18.0, if selected { p.key } else { p.primary }).into_any_element();
                items.push(row(format!("nav-ext-{i}").into(), glyph, pl.manifest.name, selected, target, cx));
            }
        }

        if self.accounts.spotify_name.is_some() {
            items.push(header("Spotify").into_any_element());
            let selected = route == Route::Spotify;
            items.push(row("nav-spotify".into(), nav_glyph("nav-all-playlists", selected), "All Spotify Playlists".into(), selected, Route::Spotify, cx));
            let playlists = if slim { Vec::new() } else { self.sidebar_spotify_playlists(cx) };
            for (i, (id, title)) in playlists.into_iter().enumerate() {
                let glyph = list_glyph(matches!(&route, Route::SpotifyPlaylist { id: open } if *open == id), playing(&id));
                let target = Route::SpotifyPlaylist { id };
                let selected = route == target;
                items.push(row(format!("sp-{i}").into(), glyph, title, selected, target, cx));
            }
        }

        let account = self.accounts.youtube.clone();
        let settings_selected = route.is_settings();
        let account_button = match &account {
            Some(a) => {
                let photo = a.photo.clone();
                let avatar = artwork(self, photo.as_deref(), 24.0, 12.0, true, cx);
                div()
                    .id("account")
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .w_full()
                    .min_w_0()
                    .px(px(4.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .cursor_pointer()
                    .ty(ty::BODY_REDUCED)
                    .text_color(p.primary)
                    .hover(move |d| d.bg(p.quinary))
                    .child(avatar)
                    .map(|d| if slim { d.justify_center().tooltip(tip(a.name.clone().into())) } else { d.child(div().min_w_0().flex_1().truncate().child(a.name.clone())) })
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.navigate(Route::SettingsPage { section: SettingsSection::Account }, cx)))
                    .into_any_element()
            }
            // Signed out: the web's "Continue with Google" pill.
            None => div()
                .id("account")
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .h(px(32.0))
                .w_full()
                .rounded(px(1000.0))
                .border_1()
                .border_color(p.divider)
                .cursor_pointer()
                .ty(ty::BODY_EMPHASIZED)
                .text_color(p.primary)
                .hover(move |d| d.bg(p.quinary))
                .child(svg_icon("log-in", 16.0, p.primary))
                .map(|d| if slim { d.tooltip(tip("Sign In".into())) } else { d.child("Sign In") })
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_sign_in_screen(false, cx)))
                .into_any_element(),
        };

        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(px(if slim { size::NAV_COLLAPSED } else { size::NAV_WIDTH }))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .id("logo")
                    // Under the traffic lights, when they're there.
                    .mt(px(if cfg!(target_os = "macos") || self.traffic_lights() { 28.0 } else { 4.0 }))
                    .when(!slim, |d| d.h(px(60.0)).px(px(18.0)))
                    .when(slim, |d| d.flex_col().gap(px(8.0)).pt(px(20.0)).pb(px(12.0)))
                    .flex()
                    .flex_none()
                    .items_center()
                    .child(
                        div()
                            .id("logo-link")
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .child(img(crate::assets::logo()).size(px(20.0)).flex_none())
                            .when(!slim, |d| d.child(div().ty(ty::LOGO).text_color(p.primary).child("Anora")))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.navigate(Route::Home, cx))),
                    )
                    // Back and forward, like mouse 4 and 5; dimmed when there's nowhere to go.
                    .child(div().flex().items_center().gap(px(2.0)).map(|d| if slim { d.flex_col() } else { d.ml(px(14.0)) }).children([
                        ("nav-back", "chevron-left", self.history.can_go_back(), true),
                        ("nav-forward", "chevron-right", self.history.can_go_forward(), false),
                    ].map(|(id, glyph, enabled, back)| {
                        div()
                            .id(id)
                            .size(px(26.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.0))
                            .child(svg_icon(glyph, 16.0, if enabled { p.primary } else { p.tertiary }))
                            .when(enabled, |d| {
                                d.cursor_pointer().hover(move |d| d.bg(p.quinary)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if back { this.go_back(cx) } else { this.go_forward(cx) }
                                }))
                            })
                    })).child(
                        div()
                            .id("nav-collapse")
                            .size(px(26.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(move |d| d.bg(p.quinary))
                            .child(svg_icon("panel-left", 16.0, p.primary))
                            .tooltip(tip(if slim { "Expand sidebar" } else { "Collapse sidebar" }.into()))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.update_settings(cx, |s| s.appearance.sidebar_collapsed = !slim);
                                cx.notify();
                            })),
                    )),
            )
            .child(div().id("nav-scroll").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().px(px(12.0)).py(px(4.0)).children(items))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .pt(px(10.0))
                    .pb(px(16.0))
                    .child(
                        div()
                            .flex()
                            .when(slim, |d| d.flex_col())
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(div().min_w_0().map(|d| if slim { d.w_full() } else { d.flex_1() }).child(account_button))
                            // Private session: nothing goes to Last.fm, ListenBrainz or Discord while on.
                            .child({
                                let on = self.private_session;
                                div()
                                    .id("nav-private")
                                    .size(px(28.0))
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(8.0))
                                    .cursor_pointer()
                                    .when(on, |d| d.bg(p.quinary))
                                    .hover(move |d| d.bg(p.quinary))
                                    .child(svg_icon("venetian-mask", 17.0, if on { p.key } else { p.secondary }))
                                    .tooltip(move |window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(if on { "Private session on: not scrobbling or sharing to Discord" } else { "Private session: stop scrobbling and sharing to Discord" }).build(window, cx)
                                    })
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_private_session(!on, cx)))
                            })
                            .child(
                                div()
                                    .id("nav-settings")
                                    .size(px(28.0))
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(8.0))
                                    .cursor_pointer()
                                    .when(settings_selected, |d| d.bg(p.quinary))
                                    .hover(move |d| d.bg(p.quinary))
                                    .child(svg_icon("settings", 17.0, if settings_selected { p.primary } else { p.secondary }))
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        if this.route().is_settings() {
                                            this.leave_settings(cx);
                                        } else {
                                            this.navigate(Route::Settings, cx)
                                        }
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}
