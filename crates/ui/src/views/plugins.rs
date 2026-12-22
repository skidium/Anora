//! Extension page: renders a loaded `.anp` extension's own Search and
//! Downloaded tabs, creator credit card, and sub-provider toggles.

use std::rc::Rc;

use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use model::Track;
use state::queue::SourceType;
use state::ui::{Route, SettingsSection};

use super::widgets::*;
use crate::app::{Anora, PluginTab};
use crate::assets::icon;
use crate::theme::{TypeExt as _, mix, size, ty};

impl Anora {
    pub fn render_extension(&mut self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(pl) = self.plugins.iter().find(|pl| pl.manifest.id == id).cloned() else {
            return div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(page_title(self, "Extensions"))
                .child(empty_state(
                    self,
                    "plug",
                    "Extension not loaded",
                    "Add an extension (.anp) in Settings › Extensions.",
                ))
                .child(pill_button(
                    "ext-open-settings",
                    Some("settings"),
                    "Open Settings › Extensions",
                    true,
                    self,
                    |a, _, cx| a.navigate(Route::SettingsPage { section: SettingsSection::Extensions }, cx),
                    cx,
                ))
                .into_any_element();
        };

        let m = &pl.manifest;
        let pid = m.id.clone();
        let prefix = format!("plugin:{pid}:");
        let dl_tracks: Vec<Track> = self
            .plugin_downloaded
            .iter()
            .filter(|t| t.video_id.starts_with(&prefix))
            .cloned()
            .collect();

        let has_playlists = pl.providers.iter().any(|pr| pr.enabled && pr.has_playlists);
        let settings = pl.runtime.settings();
        let mut active_tab = self.plugin_tab;
        if active_tab == PluginTab::Settings && settings.is_empty() {
            active_tab = PluginTab::Providers;
        }
        if active_tab == PluginTab::Playlists && !has_playlists {
            active_tab = PluginTab::Providers;
        }
        let mut tabs = vec![
            (PluginTab::Providers, "Search".into()),
            (PluginTab::ProvidersList, format!("Providers ({})", pl.providers.len()).into()),
        ];
        if has_playlists {
            tabs.push((PluginTab::Playlists, "Playlists".into()));
        }
        tabs.push((PluginTab::Downloaded, format!("Downloaded ({})", dl_tracks.len()).into()));
        if !settings.is_empty() {
            tabs.push((PluginTab::Settings, "Settings".into()));
        }
        let tab_pid = pid.clone();
        let tab_bar = segmented(
            "ext-tabs",
            tabs,
            &active_tab,
            self,
            move |a, tab, cx| {
                a.plugin_tab = tab;
                if tab == PluginTab::Downloaded {
                    a.refresh_plugin_downloaded(cx);
                }
                if tab == PluginTab::Playlists && a.plugin_playlists.as_ref().is_none_or(|(id, _)| id != &tab_pid) {
                    a.load_plugin_playlists(tab_pid.clone(), cx);
                }
                cx.notify();
            },
            cx,
        );

        if active_tab == PluginTab::Playlists {
            let body = self.render_extension_playlists(&pid, &m.name, cx);
            return div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(page_title(self, m.name.clone()))
                .child(tab_bar)
                .child(body)
                .into_any_element();
        }

        if active_tab == PluginTab::Settings {
            let rows: Vec<AnyElement> = settings
                .into_iter()
                .enumerate()
                .map(|(i, s)| {
                    let (plugin_id, id) = (pid.clone(), s.id);
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(10.0))
                        .bg(p.shelf_bg)
                        .border_1()
                        .border_color(p.divider)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .min_w_0()
                                .flex_1()
                                .child(div().ty(ty::BODY_EMPHASIZED).text_color(p.primary).child(s.label))
                                .child(div().ty(ty::CALLOUT).text_color(p.secondary).child(s.description)),
                        )
                        .child(switch(
                            ("ext-setting", i),
                            s.enabled,
                            self,
                            move |a, on, cx| a.set_plugin_setting(plugin_id.clone(), id.clone(), on, cx),
                            cx,
                        ))
                        .into_any_element()
                })
                .collect();
            return div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(page_title(self, m.name.clone()))
                .child(tab_bar)
                .child(div().flex().flex_col().gap(px(8.0)).children(rows))
                .into_any_element();
        }

        if active_tab == PluginTab::ProvidersList {
            let provider_rows: Vec<AnyElement> = pl
                .providers
                .iter()
                .enumerate()
                .map(|(ri, pr)| {
                    let mut caps = Vec::new();
                    if pr.has_search {
                        caps.push("Search");
                    }
                    if pr.has_download {
                        caps.push("Download");
                    }
                    if pr.has_stream {
                        caps.push("Play");
                    }
                    if pr.has_lyrics {
                        caps.push("Lyrics");
                    }
                    if pr.has_playlists {
                        caps.push("Playlists");
                    }
                    if !pr.actions.is_empty() {
                        caps.push("Song menu");
                    }
                    let q_labels: Vec<String> = pr.quality_options.iter().map(|q| q.label.clone()).collect();
                    let mut detail = format!("v{} · {}", pr.version, caps.join(" · "));
                    if !q_labels.is_empty() {
                        detail.push_str(&format!(" · Qualities: {}", q_labels.join(", ")));
                    }
                    if !pr.error_message.is_empty() {
                        detail.push_str(&format!(" · Error: {}", pr.error_message));
                    }
                    let pl_id_sw = pid.clone();
                    let pr_id_sw = pr.id.clone();
                    div()
                        .id(("ext-prov", ri))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(10.0))
                        .bg(p.shelf_bg)
                        .border_1()
                        .border_color(p.divider)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .min_w_0()
                                .flex_1()
                                .child(div().ty(ty::BODY_EMPHASIZED).text_color(p.primary).child(pr.label().to_string()))
                                .child(div().ty(ty::CALLOUT).text_color(p.secondary).truncate().child(detail)),
                        )
                        .child(switch(
                            ("ext-sw", ri),
                            pr.enabled,
                            self,
                            move |a, on, cx| a.set_plugin_provider_enabled(pl_id_sw.clone(), pr_id_sw.clone(), on, cx),
                            cx,
                        ))
                        .into_any_element()
                })
                .collect();

            return div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(page_title(self, m.name.clone()))
                .child(tab_bar)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .children(provider_rows),
                )
                .into_any_element();
        }

        if active_tab == PluginTab::Downloaded {
            let body = if dl_tracks.is_empty() {
                empty_state(
                    self,
                    "download",
                    "No downloads yet",
                    "Search with any provider and click a track to download it here.",
                )
            } else {
                let ctx = RowContext {
                    id: "ext-downloaded-list",
                    tracks: Rc::new(dl_tracks),
                    source: Anora::source(&m.name, SourceType::Local, None),
                    show_art: true,
                    show_album: true,
                    numbered: false,
                };
                track_list(self, &ctx, cx).into_any_element()
            };
            return div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(page_title(self, m.name.clone()))
                .child(tab_bar)
                .child(body)
                .into_any_element();
        }

        let cta_url = m.cta_url.clone();
        let credit = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .p(px(18.0))
            .rounded(px(size::R_ART_MEDIUM))
            .bg(p.shelf_bg)
            .border_1()
            .border_color(p.divider)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(svg_icon("sparkles", 16.0, p.key))
                            .child(div().ty(ty::TITLE_3_EMPHASIZED).text_color(p.primary).child(m.name.clone()))
                            .when(!m.badge.is_empty(), |d| {
                                d.child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(2.0))
                                        .rounded(px(1000.0))
                                        .bg(mix(p.key, 0.14))
                                        .ty(ty::CALLOUT)
                                        .text_color(p.key)
                                        .child(m.badge.clone()),
                                )
                            }),
                    )
                    .when(!m.author.is_empty() || !m.description.is_empty(), |d| {
                        d.child(
                            div()
                                .ty(ty::BODY)
                                .text_color(p.secondary)
                                .child(if m.author.is_empty() {
                                    m.description.clone()
                                } else if m.description.is_empty() {
                                    format!("Created by {}", m.author)
                                } else {
                                    format!("Created by {} · {}", m.author, m.description)
                                }),
                        )
                    }),
            )
            .when(!m.cta_label.is_empty() && !m.cta_url.is_empty(), |d| {
                d.child(pill_button(
                    "ext-cta-btn",
                    Some("star"),
                    m.cta_label.clone(),
                    true,
                    self,
                    move |_, _, _| {
                        let _ = open::that(&cta_url);
                    },
                    cx,
                ))
            });

        let search_providers: Vec<((String, String), SharedString)> = pl
            .providers
            .iter()
            .filter(|pr| pr.enabled && pr.has_search)
            .map(|pr| ((pid.clone(), pr.id.clone()), SharedString::from(pr.label().to_string())))
            .collect();
        let selected_provider = self
            .plugin_search_provider
            .clone()
            .filter(|(p, _)| p == &pid)
            .or_else(|| search_providers.first().map(|(k, _)| k.clone()))
            .unwrap_or_default();
        if self.plugin_search_provider.as_ref().is_none_or(|(p, _)| p != &pid) && !selected_provider.1.is_empty() {
            self.plugin_search_provider = Some(selected_provider.clone());
        }

        let result_section: AnyElement = if self.plugin_searching {
            loading(self)
        } else if let Some((_, alb, tracks)) = self.plugin_album_open.clone().filter(|(id, _, _)| id == &pid) {
            let list: Vec<Track> = tracks.iter().map(|t| self.plugin_track_to_track(&pid, t)).collect();
            let list_dl = list.clone();
            let ctx = RowContext {
                id: "ext-album-tracks",
                tracks: Rc::new(list),
                source: Anora::source(&alb.name, SourceType::Album, None),
                show_art: true,
                show_album: false,
                numbered: true,
            };
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.0))
                        .child(pill_button("ext-alb-back", Some("chevron-left"), "Back to Results", false, self, |a, _, cx| {
                            a.plugin_album_open = None;
                            cx.notify();
                        }, cx))
                        .child(div().ty(ty::TITLE_3_EMPHASIZED).text_color(p.primary).child(format!("{} — {} ({} tracks)", alb.name, alb.artists, tracks.len())))
                        .when(!list_dl.is_empty(), |d| {
                            d.child(pill_button("ext-alb-dl", Some("download"), "Download Release", true, self, move |a, _, cx| {
                                a.open_plugin_download(list_dl.clone(), cx);
                            }, cx))
                        }),
                )
                .child(track_list(self, &ctx, cx))
                .into_any_element()
        } else {
            let albums = self.plugin_album_results.clone().filter(|(id, _)| id == &pid).map(|(_, l)| l).unwrap_or_default();
            let search_results = self.plugin_search_results.clone();
            let result_tracks: Vec<Track> = match &search_results {
                Some((pl_id, list)) if pl_id == &pid => list
                    .iter()
                    .map(|t| self.plugin_track_to_track(pl_id, t))
                    .collect(),
                _ => Vec::new(),
            };

            if albums.is_empty() && result_tracks.is_empty() {
                div()
                    .py(px(16.0))
                    .ty(ty::BODY)
                    .text_color(p.secondary)
                    .child("Pick a provider from the dropdown and search for songs, albums, EPs, or singles.")
                    .into_any_element()
            } else {
                let mut sections: Vec<AnyElement> = Vec::new();
                if !albums.is_empty() {
                    let rows: Vec<AnyElement> = albums.into_iter().enumerate().map(|(i, alb)| {
                        let badge = match alb.album_type.to_lowercase().as_str() {
                            "single" => "Single",
                            "ep" => "EP",
                            "maxi_single" | "maxi-single" => "Maxi-Single",
                            "compilation" => "Compilation",
                            _ => "Album",
                        };
                        let mut sub = format!("{} · {}", alb.artists, badge);
                        if alb.track_count > 0 {
                            sub.push_str(&format!(" · {} tracks", alb.track_count));
                        }
                        if !alb.release_date.is_empty() {
                            sub.push_str(&format!(" · {}", &alb.release_date[..alb.release_date.len().min(10)]));
                        }
                        let art_url = (!alb.cover_url.is_empty()).then(|| alb.cover_url.clone());
                        let art_el = artwork(self, art_url.as_deref(), 44.0, size::R_ART_SMALL, false, cx);
                        let pid_open = pid.clone();
                        let alb_open = alb.clone();
                        div()
                            .id(("ext-alb", i))
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(8.0))
                            .cursor_pointer()
                            .hover(move |d| d.bg(p.hover))
                            .child(art_el)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .min_w_0()
                                    .flex_1()
                                    .child(div().ty(ty::BODY_EMPHASIZED).text_color(p.primary).truncate().child(alb.name.clone()))
                                    .child(div().ty(ty::CALLOUT).text_color(p.secondary).truncate().child(sub)),
                            )
                            .child(svg_icon("chevron-right", 14.0, p.secondary))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.open_plugin_album(pid_open.clone(), alb_open.clone(), cx);
                            }))
                            .into_any_element()
                    }).collect();
                    sections.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(section_title(self, "Albums, EPs & Singles"))
                            .children(rows)
                            .into_any_element(),
                    );
                }
                if !result_tracks.is_empty() {
                    let ctx = RowContext {
                        id: "ext-tab-results",
                        tracks: Rc::new(result_tracks),
                        source: Anora::source(&m.name, SourceType::Search, None),
                        show_art: true,
                        show_album: true,
                        numbered: false,
                    };
                    sections.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(section_title(self, "Songs"))
                            .child(track_list(self, &ctx, cx))
                            .into_any_element(),
                    );
                }
                div().flex().flex_col().gap(px(20.0)).children(sections).into_any_element()
            }
        };

        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(page_title(self, m.name.clone()))
            .child(tab_bar)
            .child(credit)
            .when(!search_providers.is_empty(), |d| {
                let selected_label = search_providers
                    .iter()
                    .find(|(k, _)| k == &selected_provider)
                    .map(|(_, l)| l.clone())
                    .unwrap_or_else(|| "Select Provider".into());
                let menu_providers = search_providers.clone();
                let weak = cx.weak_entity();
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(section_title(self, format!("Search with {}", m.name)))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    Button::new("ext-provider-dropdown-btn")
                                        .outline()
                                        .label(selected_label)
                                        .icon(Icon::empty().path(icon("chevron-down")))
                                        .dropdown_menu(move |mut menu, _, _| {
                                            for (pair, label) in &menu_providers {
                                                let pair = pair.clone();
                                                let w = weak.clone();
                                                menu = menu.item(
                                                    PopupMenuItem::new(label.clone())
                                                        .icon(Icon::empty().path(icon("search")))
                                                        .on_click(move |_, _, cx| {
                                                            let pair = pair.clone();
                                                            let _ = w.update(cx, |this, cx| {
                                                                this.plugin_search_provider = Some(pair);
                                                                cx.notify();
                                                            });
                                                        }),
                                                );
                                            }
                                            menu
                                        }),
                                )
                                .child(self.field("plugin_search", 320.0))
                                .child(pill_button(
                                    "ext-search-go",
                                    Some("search"),
                                    "Search",
                                    true,
                                    self,
                                    |a, _, cx| a.search_plugin(cx),
                                    cx,
                                )),
                        )
                        .child(result_section),
                )
            })
            .into_any_element()
    }

    /// An extension's Playlists tab: its playlists, or the one open with
    /// "Save as Anora Playlist".
    fn render_extension_playlists(&mut self, pid: &str, name: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        if self.plugin_playlists_loading {
            return loading(self);
        }
        if let Some((_, pl, tracks)) = self.plugin_playlist_open.clone().filter(|(id, _, _)| id == pid) {
            let list: Vec<Track> = tracks.iter().map(|t| self.plugin_track_to_track(pid, t)).collect();
            let ctx = RowContext {
                id: "ext-playlist-tracks",
                tracks: Rc::new(list),
                source: Anora::source(&pl.name, SourceType::Search, None),
                show_art: true,
                show_album: true,
                numbered: true,
            };
            return div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.0))
                        .child(pill_button("ext-pl-back", Some("chevron-left"), "All Playlists", false, self, |a, _, cx| {
                            a.plugin_playlist_open = None;
                            cx.notify();
                        }, cx))
                        .child(div().ty(ty::TITLE_3_EMPHASIZED).text_color(p.primary).child(format!("{} · {} songs", pl.name, tracks.len())))
                        .child(pill_button("ext-pl-save", Some("list-plus"), "Save as Anora Playlist", true, self, |a, _, cx| a.import_plugin_playlist(cx), cx)),
                )
                .child(track_list(self, &ctx, cx))
                .into_any_element();
        }
        let lists = self.plugin_playlists.clone().filter(|(id, _)| id == pid).map(|(_, l)| l).unwrap_or_default();
        if lists.is_empty() {
            return empty_state(self, "list-music", "No playlists", &format!("{name} has no playlists to show."));
        }
        let rows = lists.into_iter().enumerate().map(|(i, (prov, pl))| {
            let (plugin_id, label) = (pid.to_string(), format!("{} · {} songs", pl.name, pl.track_count));
            div()
                .id(("ext-pl", i))
                .flex()
                .items_center()
                .gap(px(10.0))
                .h(px(40.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .cursor_pointer()
                .hover(move |d| d.bg(p.hover))
                .child(svg_icon("list-music", 16.0, p.key))
                .child(div().ty(ty::BODY).text_color(p.primary).truncate().child(label))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_plugin_playlist(plugin_id.clone(), prov.clone(), pl.clone(), cx)))
        });
        div().flex().flex_col().gap(px(2.0)).children(rows).into_any_element()
    }
}
