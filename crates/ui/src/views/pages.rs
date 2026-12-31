//! Routed pages (web `routes/*`): Home, New, Search, Album, Artist,
//! Playlist, Browse, Library sections, Spotify import.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use model::{HeaderInfo, Track, format_duration};
use state::queue::SourceType;
use state::ui::{LibrarySection, Route};

use super::widgets::*;
use crate::app::{DownloadState, Anora, Page, Scope};
use crate::art;
use crate::theme::{TypeExt as _, size, ty};

impl Anora {
    pub fn render_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let route = self.route().clone();
        match &route {
            Route::Settings | Route::SettingsPage { .. } => return self.render_settings(cx),
            Route::Debug => return self.render_debug(cx),
            Route::Extension { id } => return self.render_extension(&id.clone(), cx),
            _ => {}
        }
        let key = crate::app::page_key(&route, &self.scope);
        // Take the page out while rendering so views can borrow `self` mutably.
        let Some(page) = self.pages.remove(&key) else {
            // Dropped as out of date while on screen.
            self.ensure_page(cx);
            return loading(self);
        };
        let body = match &page {
            Page::Loading => {
                if let Route::Search { query } = &route {
                    self.search_frame(query, loading(self), cx)
                } else {
                    loading(self)
                }
            }
            Page::Failed(e) => failure(self, e, cx),
            Page::Home(home) => {
                let shelves: Vec<AnyElement> = home.shelves.iter().enumerate().map(|(i, s)| shelf_view(self, s, i, cx)).collect();
                div().flex().flex_col().child(page_title(self, "Home")).children(shelves).into_any_element()
            }
            Page::Browse(b) => self.browse_view(&route, b, cx),
            Page::Categories(groups) => {
                let content = self.categories_view(groups, cx);
                self.search_frame("", content, cx)
            }
            Page::Album(a) => self.album_view(a, cx),
            Page::Artist(a) => self.artist_view(a, cx),
            Page::Playlist(pl) => {
                let tracks = Rc::new(self.filter_explicit(&pl.tracks));
                self.collection_view(&pl.header, tracks, SourceType::Playlist, &pl.id, false, Vec::new(), cx)
            }
            Page::Search(results) => {
                let query = if let Route::Search { query } = &route { query.clone() } else { String::new() };
                let content = self.search_results(results, cx);
                self.search_frame(&query, content, cx)
            }
            Page::ModuleSearch(tracks) => {
                let query = if let Route::Search { query } = &route { query.clone() } else { String::new() };
                let content = self.module_results(tracks, cx);
                self.search_frame(&query, content, cx)
            }
            Page::PluginSearch { plugin_id, tracks } => {
                let query = if let Route::Search { query } = &route { query.clone() } else { String::new() };
                let content = self.plugin_results(plugin_id, tracks, cx);
                self.search_frame(&query, content, cx)
            }
            Page::Tracks { title, tracks } => self.tracks_page(&route, title, tracks, cx),
            Page::SpotifyHome(lists) => self.spotify_home(lists, cx),
            Page::SpotifyPlaylist { playlist, tracks, matching } => self.spotify_playlist(playlist, tracks, *matching, cx),
            Page::AnoraPlaylist { id, name, tracks } => self.anora_playlist_view(*id, name, tracks, cx),
            Page::YouTube(tracks) => {
                let query = if let Route::YouTube { query } = &route { query.clone() } else { String::new() };
                self.youtube_view(&query, tracks, cx)
            }
            Page::Navidrome(home) => {
                let shelves = home.shelves.iter().enumerate().map(|(i, s)| shelf_view(self, s, 60 + i, cx)).collect();
                self.navidrome_view(shelves, cx)
            }
            Page::NavidromeSearch(results) => {
                let found = self.search_results(results, cx);
                self.navidrome_view(vec![found], cx)
            }
            Page::Wrapped(w) => self.wrapped_view(w, cx),
        };
        self.pages.entry(key).or_insert(page);
        body
    }

    // ---- headers -----------------------------------------------------------------

    /// Album/playlist header (web `CollectionHeader`): art, title, artist,
    /// meta, description, Play/Shuffle.
    fn collection_view(&mut self, header: &HeaderInfo, tracks: Rc<Vec<Track>>, kind: SourceType, id: &str, album: bool, extra: Vec<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let art_url = header.thumbnail.as_deref().map(|u| providers::youtube::artwork::at_pixels(u, 544));
        let decoded = art_url.as_deref().and_then(|u| self.artwork(u, 270.0, cx));
        let tint = decoded.as_ref().filter(|_| self.settings.appearance.page_tint).map(|d| art::color(d.tint));
        let on_dark_tint = decoded.as_ref().map(|d| d.tint_is_dark).unwrap_or(false) && tint.is_some();
        let (title_c, sub_c) = if on_dark_tint { (hsla(0.0, 0.0, 1.0, 0.92), hsla(0.0, 0.0, 1.0, 0.64)) } else { (p.primary, p.secondary) };
        let art_el = artwork(self, header.thumbnail.as_deref(), 270.0, size::R_ART_LARGE, false, cx);
        let source = Anora::source(&header.title, kind, Some(id));
        let total: u32 = tracks.iter().filter_map(|t| t.duration_sec).sum();
        let all = tracks.len();
        let tracks = self.filter_by_query(&tracks, cx);
        let no_match = self.list_query(cx).filter(|_| tracks.is_empty());
        let (t1, t2, t3, s1) = (tracks.clone(), tracks.clone(), tracks.clone(), source.clone());
        let s2 = source.clone();
        let discs = if album && self.settings.content.album_discs && self.list_query(cx).is_none() { self.album_discs(id, header, &tracks, cx) } else { None };
        let list = match discs {
            Some(discs) => {
                // Each disc under its heading, numbered from 1 again.
                let mut counts: HashMap<u32, u32> = HashMap::new();
                let shown: Vec<(u32, Track)> = tracks
                    .iter()
                    .map(|t| {
                        let disc = discs.get(&t.video_id).copied().unwrap_or(1);
                        let n = counts.entry(disc).or_insert(0);
                        *n += 1;
                        (disc, Track { index: Some(*n), ..t.clone() })
                    })
                    .collect();
                let ctx = RowContext { id: "collection", tracks: Rc::new(shown.iter().map(|(_, t)| t.clone()).collect()), source, show_art: false, show_album: false, numbered: true };
                let mut column = div().flex().flex_col();
                let mut current = 0;
                for (i, (disc, _)) in shown.iter().enumerate() {
                    if *disc != current {
                        current = *disc;
                        column = column.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .pt(px(if i == 0 { 4.0 } else { 22.0 }))
                                .pb(px(6.0))
                                .px(px(8.0))
                                .child(svg_icon("disc-3", 15.0, p.secondary))
                                .child(div().ty(ty::TITLE_3_EMPHASIZED).text_color(p.secondary).child(format!("Disc {disc}"))),
                        );
                    }
                    column = column.child(track_row(self, &ctx, i, cx));
                }
                column
            }
            None => {
                let ctx = RowContext { id: "collection", tracks: tracks.clone(), source, show_art: !album, show_album: !album, numbered: album };
                track_list(self, &ctx, cx)
            }
        };
        let library = header.library.clone();
        let signed_in = self.yt.signed_in();
        div()
            .flex()
            .flex_col()
            // Web `DetailHeader` pt-5, clear of the window controls' row when drawn.
            .pt(px(if super::title_bar::draws_controls() { super::title_bar::CONTROL } else { 20.0 }))
            .child(
                div()
                    .relative()
                    .flex()
                    .gap(px(32.0))
                    .items_end()
                    .pb(px(28.0))
                    .when_some(tint, |d, c| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(-120.0))
                                .left(px(-40.0))
                                .right(px(-40.0))
                                .bottom(px(0.0))
                                .bg(linear_gradient(180.0, linear_color_stop(c.opacity(0.85), 0.0), linear_color_stop(p.page_bg.opacity(0.0), 1.0))),
                        )
                    })
                    .child({
                        let slot = self.cover.slot.clone();
                        let thumb = header.thumbnail.clone();
                        div()
                            .id("header-art")
                            .relative()
                            .shadow_lg()
                            .rounded(px(size::R_ART_LARGE))
                            .child(canvas(move |b, _, _| slot.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
                            .child(art_el)
                            .when_some(thumb, |d, thumb| {
                                d.cursor_pointer().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_cover(thumb.clone(), cx)))
                            })
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .min_w_0()
                            .flex_1()
                            .child(div().ty(ty::LARGE_TITLE_EMPHASIZED).text_color(title_c).line_clamp(2).child(header.title.clone()))
                            .child(if header.artists.is_empty() {
                                div().min_w_0().truncate().ty(ty::TITLE_2).text_color(p.key).child(header.subtitle.clone()).into_any_element()
                            } else {
                                artist_links_styled("header", &header.artists, true, ty::TITLE_2, p.key, cx)
                            })
                            .child(div().ty(ty::CALLOUT_EMPHASIZED).text_color(sub_c).child(header.meta.clone()))
                            .when_some(header.description.clone(), |d, desc| {
                                d.child(div().pt(px(6.0)).max_w(px(640.0)).line_clamp(3).ty(ty::BODY_TALL).text_color(sub_c).child(desc))
                            })
                            .child(
                                div()
                                    .flex()
                                    .gap(px(12.0))
                                    .pt(px(16.0))
                                    .child(pill_button("play-all", Some("play"), "Play", true, self, move |a, _, cx| a.play_list(&t1, 0, s1.clone(), cx), cx))
                                    .child(pill_button("shuffle-all", Some("shuffle"), "Shuffle", true, self, move |a, _, cx| a.shuffle_list(&t2, s2.clone(), cx), cx))
                                    .when(!self.plugins.is_empty() || t3.iter().any(|t| t.local_path.is_none() && !t.video_id.contains(':')), |d| {
                                        d.child(pill_button("download-collection", Some("download"), "Download", false, self, move |a, _, cx| a.open_plugin_download(t3.as_ref().clone(), cx), cx))
                                    })
                                    .when_some(library.filter(|_| signed_in), |d, lib| {
                                        let label = if lib.saved { "Remove from Library" } else { "Add to Library" };
                                        d.child(pill_button("library-toggle", Some(if lib.saved { "check" } else { "plus" }), label, false, self, move |a, _, cx| a.toggle_saved(lib.playlist_id.clone(), !lib.saved, cx), cx))
                                    })
                                    .children(extra)
                                    .child(list_search(self, cx)),
                            ),
                    ),
            )
            .child(list)
            .when_some(no_match, |d, _| d.child(div().py(px(20.0)).ty(ty::BODY).text_color(p.secondary).child("No songs match your search.")))
            .child(div().pt(px(14.0)).ty(ty::CALLOUT).text_color(p.secondary).child(if tracks.len() == all {
                format!("{all} songs, {}", long_duration(total))
            } else {
                format!("{} of {all} songs", tracks.len())
            }))
            .into_any_element()
    }

    /// The disc each of an album's songs is on (from Apple Music, kept a
    /// month), or None while it's looked up or when the album has one disc.
    fn album_discs(&mut self, id: &str, header: &HeaderInfo, tracks: &[Track], cx: &mut Context<Self>) -> Option<Rc<HashMap<String, u32>>> {
        if let Some(known) = self.album_discs.get(id) {
            return known.clone();
        }
        let by_video = |discs: Vec<u32>, tracks: &[Track]| Rc::new(tracks.iter().map(|t| t.video_id.clone()).zip(discs).collect::<HashMap<_, _>>());
        let cache_key = format!("album-discs:{id}");
        if let Some(saved) = self.db.cache_get(&cache_key).and_then(|v| serde_json::from_str::<Option<Vec<u32>>>(&v).ok()) {
            let found = saved.filter(|d| d.len() == tracks.len()).map(|d| by_video(d, tracks));
            self.album_discs.insert(id.to_string(), found.clone());
            return found;
        }
        self.album_discs.insert(id.to_string(), None);
        let artist = header.artists.first().map(|a| a.name.clone()).unwrap_or_else(|| header.subtitle.clone());
        let (album, titles, db) = (header.title.clone(), tracks.iter().map(|t| t.title.clone()).collect::<Vec<_>>(), self.db.clone());
        let (id, tracks) = (id.to_string(), tracks.to_vec());
        self.bg(
            cx,
            move || {
                let found = providers::apple::album_discs(&artist, &album, &titles);
                if let Ok(discs) = &found {
                    let ttl = if discs.is_some() { 30 * 86_400 } else { 7 * 86_400 };
                    let _ = db.cache_put(&cache_key, &serde_json::to_string(discs).unwrap_or_default(), ttl);
                }
                found
            },
            move |this, found, _| match found {
                Ok(Some(discs)) => {
                    this.album_discs.insert(id, Some(by_video(discs, &tracks)));
                }
                Ok(None) => {}
                Err(e) => {
                    log::info!("album discs for {id}: {e:#}");
                    // Ask again next time the album opens.
                    this.album_discs.remove(&id);
                }
            },
        );
        None
    }

    fn album_view(&mut self, a: &model::AlbumPage, cx: &mut Context<Self>) -> AnyElement {
        let tracks = Rc::new(self.filter_explicit(&a.tracks));
        let head = self.collection_view(&a.header, tracks, SourceType::Album, &a.id, true, Vec::new(), cx);
        let more: Vec<AnyElement> = a.more.iter().enumerate().map(|(i, s)| shelf_view(self, s, 40 + i, cx)).collect();
        div().flex().flex_col().child(head).child(div().pt(px(40.0)).children(more)).into_any_element()
    }

    fn browse_view(&mut self, route: &Route, b: &model::BrowsePage, cx: &mut Context<Self>) -> AnyElement {
        let title = match route {
            Route::New => "New".to_string(),
            Route::Library { section } => section.title().to_string(),
            _ => b.title.clone(),
        };
        let shelves: Vec<AnyElement> = b.shelves.iter().enumerate().map(|(i, s)| shelf_view(self, s, i, cx)).collect();
        let grid_el = (!b.grid.is_empty()).then(|| grid(self, &b.grid.clone(), "browse-grid", cx));
        let tracks = (!b.tracks.is_empty()).then(|| {
            let filtered = Rc::new(self.filter_explicit(&b.tracks));
            let source = Anora::source(&title, SourceType::Library, None);
            let (t1, t2) = (filtered.clone(), filtered.clone());
            let (s1, s2) = (source.clone(), source.clone());
            let ctx = RowContext {
                id: "browse-tracks",
                tracks: filtered,
                source,
                show_art: true,
                show_album: true,
                numbered: false,
            };
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .pb(px(16.0))
                        .child(pill_button("play-tracks", Some("play"), "Play", true, self, move |a, _, cx| a.play_list(&t1, 0, s1.clone(), cx), cx))
                        .child(pill_button("shuffle-tracks", Some("shuffle"), "Shuffle", true, self, move |a, _, cx| a.shuffle_list(&t2, s2.clone(), cx), cx)),
                )
                .child(track_list(self, &ctx, cx))
        });
        let empty = shelves.is_empty() && grid_el.is_none() && tracks.is_none();
        div()
            .flex()
            .flex_col()
            .child(page_title(self, title))
            .when(empty, |d| d.child(empty_state(self, "library", "Nothing here yet", "Music you save on YouTube Music shows up here.")))
            .when_some(tracks, |d, t| d.child(t))
            .when_some(grid_el, |d, g| d.child(g))
            .children(shelves)
            .into_any_element()
    }

    /// The YouTube tab: a search box over all of YouTube, then its videos as songs.
    fn youtube_view(&mut self, query: &str, tracks: &[Track], cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let input = self.fields["youtube_search"].clone();
        let list = if tracks.is_empty() {
            if query.is_empty() {
                empty_state(self, "search", "Search YouTube", "Everything on YouTube, including music YouTube Music doesn't have: unreleased songs, live sets, covers and remixes.")
            } else {
                empty_state(self, "search", "No Results", "Try a different search.")
            }
        } else {
            let ctx = RowContext { id: "youtube", tracks: Rc::new(self.filter_explicit(tracks)), source: Anora::source("YouTube", SourceType::Search, None), show_art: true, show_album: false, numbered: false };
            track_list(self, &ctx, cx).into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .child(page_title(self, "YouTube".to_string()))
            .child(
                div().w(px(492.0)).max_w_full().pb(px(20.0)).child(
                    gpui_kit::component::input::Input::new(&input)
                        .prefix(svg_icon("search", 15.0, p.secondary))
                        .cleanable(true)
                        .h(px(38.0))
                        .rounded(px(1000.0))
                        .ty(ty::BODY)
                        .border_color(p.search_border)
                        .bg(p.page_bg),
                ),
            )
            .child(list)
            .into_any_element()
    }

    /// The listener's Navidrome server; until one is connected, where to add it.
    fn navidrome_view(&mut self, content: Vec<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let page = div().flex().flex_col().child(page_title(self, "Navidrome".to_string()));
        if providers::navidrome::login().is_none() {
            let connect = pill_button("navidrome-connect", None, "Connect", true, self, |this, window, cx| this.connect_navidrome(window, cx), cx);
            return page
                .gap(px(10.0))
                .child(div().ty(ty::BODY).text_color(p.secondary).pb(px(6.0)).child("Play the music on your own Navidrome server. Anora keeps a sign-in token, not your password."))
                .child(self.field("navidrome_server", 340.0))
                .child(self.field("navidrome_user", 340.0))
                .child(self.field("navidrome_password", 340.0))
                .child(div().flex().pt(px(6.0)).child(connect))
                .into_any_element();
        }
        let input = self.fields["navidrome_search"].clone();
        let disconnect = pill_button("navidrome-disconnect", None, "Disconnect", false, self, |this, _, cx| this.disconnect_navidrome(cx), cx);
        page.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .pb(px(20.0))
                .child(
                    div().w(px(492.0)).max_w_full().child(
                        gpui_kit::component::input::Input::new(&input)
                            .prefix(svg_icon("search", 15.0, p.secondary))
                            .cleanable(true)
                            .h(px(38.0))
                            .rounded(px(1000.0))
                            .ty(ty::BODY)
                            .border_color(p.search_border)
                            .bg(p.page_bg),
                    ),
                )
                .child(disconnect),
        )
        .when(content.is_empty(), |d| d.child(empty_state(self, "search", "No Music", "Your server has no music yet.")))
        .children(content)
        .into_any_element()
    }

    fn tracks_page(&mut self, route: &Route, title: &str, tracks: &[Track], cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let every = Rc::new(tracks.to_vec());
        let tracks = self.filter_by_query(&every, cx);
        let no_match = self.list_query(cx).filter(|_| tracks.is_empty());
        let section = if let Route::Library { section } = route { Some(*section) } else { None };
        let (t1, t2) = (tracks.clone(), tracks.clone());
        let source = Anora::source(title, if section == Some(LibrarySection::Local) { SourceType::Local } else { SourceType::Library }, None);
        let (s1, s2) = (source.clone(), source.clone());
        let ctx = RowContext { id: "tracks", tracks: tracks.clone(), source, show_art: true, show_album: true, numbered: false };
        let list = track_list(self, &ctx, cx);
        let on_disk = matches!(section, Some(LibrarySection::Local | LibrarySection::Downloads));
        let queue = (section == Some(LibrarySection::Downloads) && !self.active_downloads.is_empty()).then(|| self.download_queue(cx));
        let queued = queue.is_some();
        let lyrics_label = match self.lyrics_saving {
            Some((done, all, _)) => format!("Stop ({done} of {all})"),
            None => "Save Lyrics Offline".to_string(),
        };
        let files = every.clone();
        let empty = match section {
            Some(LibrarySection::Local) => Some(empty_state(self, "folder", "No local music", "Add a folder in Settings › Library and Anora will scan it.")),
            Some(LibrarySection::Downloads) => Some(empty_state(self, "download", "No downloads", "Choose Download on any song to keep it on this computer.")),
            _ => Some(empty_state(self, "clock", "No history", "Songs you play show up here.")),
        };
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    // On the title's line, clear of the window controls above.
                    .items_end()
                    .justify_between()
                    .child(page_title(self, title.to_string()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .pb(px(14.0))
                            .gap(px(10.0))
                            .when(section == Some(LibrarySection::Local), |d| {
                                d.child(div().ty(ty::CALLOUT).text_color(p.secondary).child(self.scan_status.clone().unwrap_or_default()))
                                    .when(!every.is_empty(), |d| {
                                        let on = self.remote.sharing();
                                        d.child(pill_button("share-local", Some("lucide-monitor-smartphone"), if on { "Stop Sharing" } else { "Start Sharing" }, on, self, |a, _, cx| a.toggle_sharing(cx), cx))
                                    })
                                    .child(pill_button("local-add", Some("folder"), "Add Folder…", false, self, |a, _, cx| a.choose_library_folder(cx), cx))
                                    .child(pill_button("rescan", Some("refresh-cw"), "Rescan", false, self, |a, _, cx| a.scan_library(cx), cx))
                            })
                            .when(section == Some(LibrarySection::History) && !tracks.is_empty(), |d| {
                                d.child(pill_button("clear-history", Some("trash"), "Clear", false, self, |a, _, cx| {
                                    let _ = a.db.clear_history();
                                    a.reload(cx);
                                }, cx))
                            }),
                    ),
            )
            .children(queue)
            .when(!every.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .pb(px(16.0))
                        .child(pill_button("play-tracks", Some("play"), "Play", true, self, move |a, _, cx| a.play_list(&t1, 0, s1.clone(), cx), cx))
                        .child(pill_button("shuffle-tracks", Some("shuffle"), "Shuffle", true, self, move |a, _, cx| a.shuffle_list(&t2, s2.clone(), cx), cx))
                        .when(on_disk, |d| {
                            d.child(pill_button("save-lyrics", Some("t-lyrics"), lyrics_label, false, self, move |a, _, cx| a.save_all_lyrics(files.as_ref().clone(), cx), cx))
                        })
                        .child(list_search(self, cx))
                        .when(section == Some(LibrarySection::Local), |d| {
                            use state::LocalSort::*;
                            let sorts = [(Artist, "Artist"), (Title, "Title"), (Album, "Album"), (Newest, "Newest"), (Oldest, "Oldest")];
                            d.child(div().flex_1()).child(segmented(
                                "local-sort",
                                sorts.into_iter().map(|(v, l)| (v, l.into())).collect(),
                                &self.settings.library.local_sort,
                                self,
                                |a, v, cx| {
                                    a.update_settings(cx, |s| s.library.local_sort = v);
                                    a.reload(cx);
                                },
                                cx,
                            ))
                        }),
                )
                .child(list)
                .when_some(no_match, |d, _| d.child(div().py(px(20.0)).ty(ty::BODY).text_color(p.secondary).child("No songs match your search.")))
            })
            .when(every.is_empty() && !queued, |d| d.children(empty))
            .into_any_element()
    }

    /// What is downloading and waiting to, above the finished downloads.
    fn download_queue(&mut self, cx: &mut Context<Self>) -> AnyElement {
        const SHOWN: usize = 8;
        let p = self.palette;
        let all = self.active_downloads.len();
        let rows: Vec<AnyElement> = self
            .active_downloads
            .iter()
            .take(SHOWN)
            .enumerate()
            .map(|(i, d)| {
                let id = d.track.video_id.clone();
                let waiting = matches!(self.downloads.get(&id), Some(DownloadState::Waiting));
                let status = match self.downloads.get(&id) {
                    Some(DownloadState::Running(_)) if d.cancel.load(std::sync::atomic::Ordering::Relaxed) => "Stopping…".to_string(),
                    Some(DownloadState::Running(f)) => format!("{:.0}%", f * 100.0),
                    _ => "Waiting".to_string(),
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .h(px(34.0))
                    .px(px(8.0))
                    .child(div().flex_1().min_w_0().truncate().ty(ty::BODY).text_color(p.primary).child(format!("{} — {}", d.track.title, d.track.artist_line())))
                    .child(div().flex_none().ty(ty::CALLOUT).text_color(p.secondary).child(status))
                    .child(div().w(px(24.0)).flex_none().when(waiting || !d.by_extension, |el| {
                        el.child(
                            div()
                                .id(("cancel-download", i))
                                .size(px(24.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(p.quinary))
                                .child(svg_icon("x", 13.0, p.secondary))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.cancel_download(&id, cx))),
                        )
                    }))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .mb(px(24.0))
            .p(px(12.0))
            .rounded(px(size::R_ART_MEDIUM))
            .bg(p.shelf_bg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(8.0))
                    .pb(px(6.0))
                    .child(div().ty(ty::TITLE_3_EMPHASIZED).text_color(p.primary).child(if all == 1 { "Downloading 1 song".to_string() } else { format!("Downloading {all} songs") }))
                    .child(pill_button("cancel-downloads", None, "Cancel All", false, self, |a, _, cx| a.cancel_all_downloads(cx), cx)),
            )
            .children(rows)
            .when(all > SHOWN, |d| d.child(div().px(px(8.0)).pt(px(4.0)).ty(ty::CALLOUT).text_color(p.secondary).child(format!("and {} more", all - SHOWN))))
            .into_any_element()
    }

    // ---- search --------------------------------------------------------------------

    /// The search page frame: scope chips (YouTube Music and each module) above results.
    fn search_frame(&mut self, query: &str, content: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let mut scopes = vec![Scope::All, Scope::Songs, Scope::Albums, Scope::Artists, Scope::Playlists, Scope::Videos];
        for m in self.modules.iter().filter(|m| m.enabled) {
            if self.manifests.get(&m.url).map(|mf| mf.declares("search")).unwrap_or(false) {
                scopes.push(Scope::Module(m.url.clone()));
            }
        }
        let options: Vec<(Scope, SharedString)> = scopes.iter().map(|s| (s.clone(), s.label(self).into())).collect();
        let selected = self.scope.clone();
        div()
            .flex()
            .flex_col()
            .child(self.search_bar(cx))
            .when(!query.is_empty(), |d| d.child(div().mt(px(4.0)).pb(px(20.0)).child(segmented("scope", options, &selected, self, |a, s, cx| a.set_scope(s, cx), cx))))
            .when(query.is_empty(), |d| d.child(div().h(px(14.0))))
            .child(content)
            .into_any_element()
    }

    /// The search page's bar (web SearchPage + SearchField): a 38px pill,
    /// at most 492px wide, centred, 12px above and below, on header material.
    fn search_bar(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .justify_center()
            .py(px(12.0))
            .bg(p.header_material)
            .child(
                div().w(px(492.0)).max_w_full().child(
                    gpui_kit::component::input::Input::new(&self.search_input)
                        .prefix(svg_icon("search", 15.0, p.secondary))
                        .cleanable(true)
                        .h(px(38.0))
                        .rounded(px(1000.0))
                        .ty(ty::BODY)
                        .border_color(p.search_border)
                        .bg(p.page_bg),
                ),
            )
            .into_any_element()
    }

    fn categories_view(&mut self, groups: &[model::CategoryGroup], cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(28.0))
            .children(groups.iter().enumerate().map(|(g, group)| {
                div().flex().flex_col().gap(px(12.0)).child(section_title(self, group.title.clone())).child(div().flex().flex_wrap().gap(px(12.0)).children(
                    group.categories.iter().enumerate().map(|(i, c)| {
                        let link = c.link.clone();
                        let color = crate::theme::hex6(c.color);
                        div()
                            .id(("category", g * 1000 + i))
                            .w(px(196.0))
                            .h(px(64.0))
                            .rounded(px(size::R_ART_MEDIUM))
                            .bg(p.shelf_bg)
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.85))
                            .child(div().w(px(6.0)).h_full().bg(color))
                            .child(div().px(px(12.0)).ty(ty::BODY_EMPHASIZED).text_color(p.primary).child(c.title.clone()))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.navigate(Route::Browse { id: link.browse_id.clone(), params: link.params.clone() }, cx)
                            }))
                    }),
                ))
            }))
            .into_any_element()
    }

    fn search_results(&mut self, r: &model::SearchResults, cx: &mut Context<Self>) -> AnyElement {
        if r.is_empty() {
            return empty_state(self, "search", "No Results", "Try a different search.");
        }
        // YouTube's top match leads, then its other songs.
        let songs: Vec<Track> = r.top.iter().chain(r.songs.iter()).filter_map(|i| i.as_track()).collect();
        let mut seen = std::collections::HashSet::new();
        let songs: Vec<Track> = songs.into_iter().filter(|t| seen.insert(t.video_id.clone())).collect();
        let videos: Vec<Track> = r.videos.iter().filter_map(|i| i.as_track()).collect();
        let mut sections: Vec<AnyElement> = Vec::new();
        let top_cards: Vec<model::MusicItem> = r.top.iter().filter(|i| i.as_track().is_none()).cloned().collect();
        if !top_cards.is_empty() {
            sections.push(div().flex().flex_col().gap(px(10.0)).pb(px(28.0)).child(section_title(self, "Top Results")).child(grid(self, &top_cards, "top", cx)).into_any_element());
        }
        if !songs.is_empty() {
            let ctx = RowContext { id: "songs", tracks: Rc::new(self.filter_explicit(&songs)), source: Anora::source("Search", SourceType::Search, None), show_art: true, show_album: true, numbered: false };
            let list = track_list(self, &ctx, cx);
            sections.push(div().flex().flex_col().gap(px(6.0)).pb(px(28.0)).child(section_title(self, "Songs")).child(list).into_any_element());
        }
        for (title, items, id) in [("Artists", &r.artists, "artists"), ("Albums", &r.albums, "albums"), ("Playlists", &r.playlists, "playlists")] {
            if !items.is_empty() {
                let g = grid(self, &items.clone(), id, cx);
                sections.push(div().flex().flex_col().gap(px(10.0)).pb(px(28.0)).child(section_title(self, title)).child(g).into_any_element());
            }
        }
        if !videos.is_empty() {
            let ctx = RowContext { id: "videos", tracks: Rc::new(videos), source: Anora::source("Search", SourceType::Search, None), show_art: true, show_album: false, numbered: false };
            let list = track_list(self, &ctx, cx);
            sections.push(div().flex().flex_col().gap(px(6.0)).child(section_title(self, "Videos")).child(list).into_any_element());
        }
        div().flex().flex_col().children(sections).into_any_element()
    }

    fn module_results(&mut self, tracks: &[providers::modules::ModuleTrack], cx: &mut Context<Self>) -> AnyElement {
        let Scope::Module(url) = self.scope.clone() else { return div().into_any_element() };
        if tracks.is_empty() {
            return empty_state(self, "search", "No Results", "This module found nothing for that search.");
        }
        let p = self.palette;
        let rows: Vec<Track> = tracks.iter().filter_map(|t| self.module_track(&url, t)).collect();
        let badges: Vec<(bool, String)> = tracks.iter().map(|t| (t.is_hi_res, t.audio_quality.clone())).collect();
        let ctx = RowContext { id: "module", tracks: Rc::new(rows), source: Anora::source("Search", SourceType::Search, None), show_art: true, show_album: true, numbered: false };
        let list = track_list(self, &ctx, cx);
        let hi_res = badges.iter().filter(|b| b.0).count();
        div()
            .flex()
            .flex_col()
            .when(hi_res > 0, |d| d.child(div().pb(px(8.0)).ty(ty::CALLOUT).text_color(p.secondary).child(format!("{hi_res} Hi-Res results"))))
            .child(list)
            .into_any_element()
    }

    fn plugin_results(&mut self, plugin_id: &str, tracks: &[providers::plugins::PluginTrack], cx: &mut Context<Self>) -> AnyElement {
        if tracks.is_empty() {
            return empty_state(self, "search", "No Results", "This plugin provider found nothing for that search.");
        }
        let rows: Vec<Track> = tracks.iter().map(|t| self.plugin_track_to_track(plugin_id, t)).collect();
        let ctx = RowContext {
            id: "plugin-search",
            tracks: Rc::new(rows),
            source: Anora::source("Plugin Search", SourceType::Search, None),
            show_art: true,
            show_album: true,
            numbered: false,
        };
        track_list(self, &ctx, cx).into_any_element()
    }

    // ---- Spotify -------------------------------------------------------------------

    fn spotify_home(&mut self, lists: &[providers::spotify::SpotifyPlaylist], cx: &mut Context<Self>) -> AnyElement {
        let items: Vec<model::MusicItem> = lists
            .iter()
            .map(|l| model::MusicItem {
                kind: model::ItemKind::SpotifyPlaylist,
                id: l.id.clone(),
                title: l.name.clone(),
                // Spotify's list of playlists comes without their number of songs.
                subtitle: match (l.owner.as_str(), l.track_count) {
                    (owner, 0) => owner.into(),
                    ("", n) => format!("{n} songs"),
                    (owner, n) => format!("{owner} · {n} songs"),
                },
                thumbnail: l.image.clone(),
                ..Default::default()
            })
            .collect();
        let who = self.accounts.spotify_name.clone().unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .child(page_title(self, "Spotify"))
            .child(div().pb(px(20.0)).ty(ty::BODY).text_color(self.palette.secondary).child(format!(
                "Playlists from {who}. Songs play from YouTube Music, matched by title, artist and length."
            )))
            .child(grid(self, &items, "spotify", cx))
            .into_any_element()
    }

    fn spotify_playlist(&mut self, pl: &providers::spotify::SpotifyPlaylist, tracks: &[Track], matching: bool, cx: &mut Context<Self>) -> AnyElement {
        let matched = tracks.iter().filter(|t| t.playable()).count();
        let header = HeaderInfo {
            title: pl.name.clone(),
            subtitle: pl.owner.clone(),
            meta: if matching { format!("Matching {matched} of {}…", tracks.len()) } else { format!("{matched} of {} songs found on YouTube Music", tracks.len()) },
            thumbnail: pl.image.clone(),
            ..Default::default()
        };
        let playable: Vec<Track> = tracks.to_vec();
        let (name, rows) = (pl.name.clone(), playable.clone());
        let copy = pill_button("copy-to-yt", Some("arrow-right-left"), "Copy to YouTube Music", false, self, move |a, _, cx| {
            if matching {
                a.toast("Still matching songs on YouTube Music: try again when it's done");
            } else {
                a.copy_to_youtube(name.clone(), &rows, cx);
            }
        }, cx);
        self.collection_view(&header, Rc::new(playable), SourceType::Playlist, &pl.id, false, vec![copy.into_any_element()], cx)
    }

    // ---- Anora playlists ------------------------------------------------------------

    fn anora_playlist_view(&mut self, id: i64, name: &str, tracks: &[Track], cx: &mut Context<Self>) -> AnyElement {
        let header = HeaderInfo {
            title: name.to_string(),
            subtitle: "Anora Playlist".into(),
            meta: "Saved on this computer".into(),
            thumbnail: tracks.iter().find_map(|t| t.thumbnail.clone()),
            ..Default::default()
        };
        let extra = vec![
            pill_button("anora-rename", Some("pencil"), "Rename", false, self, move |a, _, cx| a.open_anora_playlist_name(Some(id), None, cx), cx).into_any_element(),
            pill_button("anora-delete", Some("trash"), "Delete", false, self, move |a, _, cx| a.delete_anora_playlist(id, cx), cx).into_any_element(),
        ];
        let mut extra = extra;
        if !tracks.is_empty() {
            let (title, rows) = (name.to_string(), tracks.to_vec());
            extra.push(
                pill_button("anora-copy-yt", Some("arrow-right-left"), "Copy to YouTube Music", false, self, move |a, _, cx| a.copy_to_youtube(title.clone(), &rows, cx), cx)
                    .into_any_element(),
            );
        }
        let view = self.collection_view(&header, Rc::new(tracks.to_vec()), SourceType::Playlist, &format!("anora:{id}"), false, extra, cx);
        if !tracks.is_empty() {
            return view;
        }
        div()
            .flex()
            .flex_col()
            .child(view)
            .child(div().py(px(20.0)).ty(ty::BODY).text_color(self.palette.secondary).child(
                "Empty for now. Every song's ⋯ menu has Add to Anora Playlist: songs from YouTube Music, your Spotify playlists, downloads and files on this computer.",
            ))
            .into_any_element()
    }

    pub fn toggle_saved(&mut self, playlist_id: String, saved: bool, cx: &mut Context<Self>) {
        let yt = self.yt.clone();
        self.bg(cx, move || crate::services::with_fresh_login(&yt, || yt.set_saved(&playlist_id, saved)), move |this, res, cx| match res {
            Ok(()) => {
                this.toast(if saved { "Added to your library" } else { "Removed from your library" });
                this.reload(cx);
            }
            Err(e) => this.toast_error(format!("{e:#}")),
        });
    }

    fn render_debug(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let lines = vec![
            format!("Audio device: {} @ {} Hz", self.snapshot.device, self.snapshot.output_rate),
            format!("Engine: {}", if self.engine.is_some() { "running" } else { "unavailable" }),
            format!("Queue: {} entries, index {}", self.player.queue.len(), self.player.index),
            format!("Visitor: {}", self.yt.visitor_data().map(|_| "set").unwrap_or("none")),
            format!("Discord: {}", self.presence_status()),
            format!("Artwork cache: data dir {}", storage::cache_dir().display()),
        ];
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(page_title(self, "Debug"))
            .children(lines.into_iter().map(|l| div().ty(ty::BODY).text_color(p.secondary).child(l)))
            .into_any_element()
    }
}

pub fn long_duration(total: u32) -> String {
    let h = total / 3600;
    let m = (total % 3600) / 60;
    if h > 0 { format!("{h} hour{} {m} minutes", if h == 1 { "" } else { "s" }) } else { format!("{m} minutes") }
}

#[allow(dead_code)]
fn short(seconds: u32) -> String {
    format_duration(seconds)
}
