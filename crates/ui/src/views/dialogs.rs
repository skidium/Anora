//! Dialogs (web `SongInfoDialog`, `AudioPipelineDialog`, add-to-playlist,
//! custom sleep timer). Menus ask for one; the next render opens it, since
//! opening needs the window.

use gpui_kit::component::dialog::{Dialog, DialogEntrance};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use model::{Track, format_duration};

use super::{glass, widgets::*};
use crate::app::{Anora, PlaylistSort, now_ms};
use crate::theme::{Palette, Type, TypeExt as _, hex, ty};

/// Orders and filters editable YouTube Music playlists for the picker dialog.
/// `PlaylistSort::Sidebar` matches the left sidebar's playlist order (matching
/// IDs with or without the `VL` prefix); unknown playlists stay at the end in
/// their original API order.
fn filter_and_sort_playlists<'a>(
    lists: &'a [(String, String)],
    sidebar_ids: &[String],
    query: &str,
    sort: PlaylistSort,
) -> Vec<&'a (String, String)> {
    let q = providers::youtube::fold_title(query);
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut matched: Vec<(usize, &'a (String, String))> = lists
        .iter()
        .enumerate()
        .filter(|(_, (_, title))| {
            if words.is_empty() {
                return true;
            }
            let hay = providers::youtube::fold_title(title);
            words.iter().all(|w| hay.contains(w))
        })
        .collect();
    match sort {
        PlaylistSort::Sidebar => {
            let rank: std::collections::HashMap<&str, usize> = sidebar_ids
                .iter()
                .enumerate()
                .map(|(i, id)| (id.trim_start_matches("VL"), i))
                .collect();
            matched.sort_by_key(|(orig, (id, _))| {
                (rank.get(id.trim_start_matches("VL")).copied().unwrap_or(usize::MAX), *orig)
            });
        }
        PlaylistSort::Alphabetical => {
            matched.sort_by(|(_, (id_a, a)), (_, (id_b, b))| {
                a.to_lowercase()
                    .cmp(&b.to_lowercase())
                    .then_with(|| a.cmp(b))
                    .then_with(|| id_a.cmp(id_b))
            });
        }
    }
    matched.into_iter().map(|(_, entry)| entry).collect()
}

/// Anora's own Discord server.
pub const DISCORD: &str = "https://discord.gg/P4dJtnqy7D";

#[derive(Clone)]
pub enum DialogRequest {
    SongInfo(Track),
    AddToPlaylist(Track, Vec<(String, String)>),
    AddToAnoraPlaylist(Track),
    /// Name a new Anora playlist (then add `Track` to it, if given) or rename one.
    AnoraPlaylistName { rename: Option<i64>, add: Option<Track> },
    SleepCustom,
    /// Correct the title, artist and album of a song (its original info).
    EditSong(Track),
    Pipeline,
    /// The browser extension asks to pair: allow or refuse.
    PairExtension(String),
    /// The invitation to Anora's Discord.
    Discord,
    /// How to add a phone, then whether to let in the one that asks.
    AddPhone,
    /// Download one or more tracks (song, album, playlist) via loaded plugins.
    PluginDownload(Vec<Track>),
    /// Browser verification required for a plugin provider.
    PluginVerify {
        plugin_id: String,
        provider_id: String,
        auth_url: String,
        tracks: Vec<Track>,
        quality: String,
    },
}

/// A pop-up's button. It closes the pop-up once `press` has run.
struct Choice {
    label: SharedString,
    main: bool,
    press: Box<dyn Fn(&mut Window, &mut App)>,
}

fn choice(label: impl Into<SharedString>, main: bool, press: impl Fn(&mut Window, &mut App) + 'static) -> Choice {
    Choice { label: label.into(), main, press: Box::new(press) }
}

fn cancel() -> Choice {
    choice("Cancel", false, |_, _| {})
}

/// The text of a pop-up, in line with its title.
fn message(text: impl Into<SharedString>, p: &Palette) -> Div {
    div().px(px(10.0)).ty(Type { weight: FontWeight::NORMAL, size: 15.0, line: 20.0 }).text_color(hex(if p.dark { 0xebebf5b8 } else { 0x3c3c43b8 })).child(text.into())
}

/// The look every pop-up shares, from yourLyrics' `AlertView.qml` (its sizes and
/// colours): glass when the setting is on, a solid card of the same shape when off.
fn alert(dialog: Dialog, app: &Anora, width: f32, title: impl Into<SharedString>, body: impl IntoElement, choices: Vec<Choice>) -> Dialog {
    const RADIUS: f32 = 34.0;
    let p = app.palette;
    let title = title.into();
    let stacked = choices.len() > 2;
    let (pill, pill_over, solid, edge) = if p.dark { (0x78788057, 0x7878806b, 0x2c2c2eff, 0xffffff24) } else { (0x78788029, 0x78788038, 0xfafafaff, 0x0000001a) };
    let buttons = choices.into_iter().enumerate().map(|(i, Choice { label, main, press })| {
        div()
            .id(("choice", i))
            .role(Role::Button)
            .aria_label(label.clone())
            .tab_index(0)
            .flex()
            .items_center()
            .justify_center()
            .h(px(46.0))
            .px(px(12.0))
            .rounded(px(23.0))
            .map(|d| if stacked { d.w_full() } else { d.flex_1().min_w_0() })
            .ty(Type { weight: if main { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }, size: 16.0, line: 20.0 })
            .map(|d| if main { d.bg(p.blue).text_color(white()) } else { d.bg(hex(pill)).text_color(p.primary).hover(move |s| s.bg(hex(pill_over))) })
            .active(|s| s.opacity(0.86))
            .focus_visible(move |s| s.border_2().border_color(p.primary))
            .cursor_pointer()
            .child(div().truncate().child(label))
            .on_click(move |_, window, cx| {
                press(window, cx);
                window.close_dialog(cx);
            })
    });
    dialog
        .entrance(DialogEntrance::Fade)
        .centered()
        .close_button(false)
        .w(px(width))
        .p_0()
        .border_0()
        .bg(transparent_black())
        .rounded(px(RADIUS))
        .child(
            div()
                .id("alert")
                .role(Role::AlertDialog)
                .aria_label(title.clone())
                .relative()
                .flex()
                .flex_col()
                .pt(px(24.0))
                .px(px(14.0))
                .pb(px(14.0))
                .rounded(px(RADIUS))
                .map(|d| if glass::on(app) { d.child(glass::card(p.dark, RADIUS)) } else { d.bg(hex(solid)).border_1().border_color(hex(edge)) })
                .child(div().px(px(10.0)).pb(px(8.0)).ty(Type { weight: FontWeight::SEMIBOLD, size: 17.0, line: 22.0 }).text_color(p.primary).child(title))
                .child(body)
                .child(div().flex().when(stacked, |d| d.flex_col()).gap(px(10.0)).pt(px(19.0)).children(buttons)),
        )
}

fn row(label: &str, value: String, p: &Palette) -> Div {
    div()
        .flex()
        .gap(px(12.0))
        .py(px(5.0))
        .border_b_1()
        .border_color(p.divider)
        .child(div().w(px(110.0)).flex_none().ty(ty::BODY).text_color(p.secondary).child(label.to_string()))
        .child(div().flex_1().ty(ty::BODY).text_color(p.primary).child(value))
}

impl Anora {
    pub fn open_song_info(&mut self, track: Track, cx: &mut Context<Self>) {
        self.dialog = Some(DialogRequest::SongInfo(track));
        cx.notify();
    }

    pub fn open_add_to_playlist(&mut self, mut track: Track, cx: &mut Context<Self>) {
        // Ensure the library playlists page is loaded so sidebar sorting matches it.
        let _ = self.sidebar_playlists(cx);
        let (yt, db) = (self.yt.clone(), self.db.clone());
        let t = track.clone();
        let find = move || -> anyhow::Result<(String, Vec<(String, String)>)> {
            // Files, Spotify and module songs go in as their YouTube Music match.
            let id = library::on_youtube(&yt, &db, &t)?.video_id;
            let lists = yt.editable_playlists(&id)?;
            Ok((id, lists))
        };
        self.bg(cx, find, move |this, res, _| match res {
            Ok((id, lists)) if !lists.is_empty() => {
                track.video_id = id;
                this.dialog = Some(DialogRequest::AddToPlaylist(track, lists));
            }
            Ok(_) => this.toast("You have no playlists you can add to"),
            Err(e) => this.toast_error(format!("{e:#}")),
        });
    }

    pub fn open_add_to_anora_playlist(&mut self, track: Track, cx: &mut Context<Self>) {
        if self.anora_playlists.is_empty() {
            return self.open_anora_playlist_name(None, Some(track), cx);
        }
        self.dialog = Some(DialogRequest::AddToAnoraPlaylist(track));
        cx.notify();
    }

    /// Edit a song's info: `track` as it plays, which may be edited already.
    pub fn open_edit_song(&mut self, track: Track, cx: &mut Context<Self>) {
        let original = self.song_edit(&track.video_id).map(|e| e.original).unwrap_or(track);
        self.dialog = Some(DialogRequest::EditSong(original));
        cx.notify();
    }

    pub fn open_anora_playlist_name(&mut self, rename: Option<i64>, add: Option<Track>, cx: &mut Context<Self>) {
        self.dialog = Some(DialogRequest::AnoraPlaylistName { rename, add });
        cx.notify();
    }

    pub fn open_pending_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(req) = self.dialog.take() else { return };
        let weak = cx.weak_entity();
        match req {
            DialogRequest::SongInfo(t) => {
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let p = a.palette;
                    let stats = a.player.current().filter(|e| e.track.video_id == t.video_id).and_then(|_| a.stats.clone());
                    let info = div()
                                .px(px(10.0))
                                .flex()
                                .flex_col()
                                .child(row("Title", t.title.clone(), &p))
                                .child(row("Artist", t.artist_line(), &p))
                                .child(row("Album", t.album.as_ref().map(|a| a.name.clone()).unwrap_or_else(|| "—".into()), &p))
                                .child(row("Duration", t.duration_sec.map(format_duration).unwrap_or_else(|| "—".into()), &p))
                                .when(t.plays.is_some(), |d| d.child(row("Plays", t.plays.clone().unwrap_or_default(), &p)))
                                .child(row("Explicit", if t.explicit { "Yes".into() } else { "No".into() }, &p))
                                .child(row(if t.local_path.is_some() { "File" } else { "ID" }, t.local_path.clone().unwrap_or_else(|| t.video_id.clone()), &p))
                                .when_some(stats, |d, s| d.child(row("Format", s.summary(), &p)).child(row("Source", s.source.clone(), &p)));
                    alert(dialog, a, 460.0, "Song Info", info, vec![choice("OK", true, |_, _| {})])
                });
            }
            DialogRequest::AddToPlaylist(t, lists) => {
                if let Some(input) = self.fields.get("playlist_search").cloned() {
                    input.update(cx, |s, cx| {
                        s.set_value(String::new(), window, cx);
                        s.focus(window, cx);
                    });
                }
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let p = a.palette;
                    let sort = a.playlist_sort;
                    let input = a.fields.get("playlist_search").cloned();
                    let query = a.field_value("playlist_search", cx);
                    let sidebar_ids: Vec<String> = a.cached_sidebar_playlists().into_iter().map(|(id, _)| id).collect();
                    let shown = filter_and_sort_playlists(&lists, &sidebar_ids, &query, sort);
                    let w_sort = weak.clone();
                    let toolbar = div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .pb(px(10.0))
                        .when_some(input, |d, i| {
                            d.child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&i)
                                        .prefix(svg_icon("search", 13.0, p.secondary))
                                        .cleanable(true)
                                        .h(px(30.0))
                                        .rounded(px(8.0))
                                        .ty(ty::BODY),
                                ),
                            )
                        })
                        .child(
                            div()
                                .id("pl-sort-toggle")
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(px(5.0))
                                .h(px(30.0))
                                .px(px(10.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(p.divider)
                                .bg(p.quinary)
                                .ty(ty::CALLOUT_EMPHASIZED)
                                .text_color(p.primary)
                                .cursor_pointer()
                                .hover(move |d| d.bg(p.hover))
                                .child(svg_icon("chevrons-up-down", 13.0, p.secondary))
                                .child(sort.label())
                                .on_click(move |_, _, cx| {
                                    let _ = w_sort.update(cx, |this, cx| this.toggle_playlist_sort(cx));
                                }),
                        );
                    let body = if shown.is_empty() {
                        div()
                            .py(px(20.0))
                            .text_center()
                            .ty(ty::BODY)
                            .text_color(p.secondary)
                            .child("No playlists match your search.")
                            .into_any_element()
                    } else {
                        let rows = shown.into_iter().enumerate().map(|(i, (id, title))| {
                            let (id, title, vid, w) = (id.clone(), title.clone(), t.video_id.clone(), weak.clone());
                            div()
                                .id(("pl", i))
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(px(10.0))
                                .h(px(36.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .hover(move |d| d.bg(p.hover))
                                .child(svg_icon("list-music", 15.0, p.key))
                                .child(div().min_w_0().flex_1().truncate().child(title.clone()))
                                .on_click(move |_, window, cx| {
                                    let _ = w.update(cx, |this, cx| this.add_to_playlist(id.clone(), title.clone(), vid.clone(), cx));
                                    window.close_dialog(cx);
                                })
                        });
                        div()
                            .id("pl-dialog-list")
                            .flex()
                            .flex_col()
                            .max_h(px(360.0))
                            .overflow_y_scroll()
                            .children(rows)
                            .into_any_element()
                    };
                    alert(dialog, a, 420.0, format!("Add “{}” to a Playlist", t.title), div().flex().flex_col().child(toolbar).child(body), vec![cancel()])
                });
            }
            DialogRequest::AddToAnoraPlaylist(t) => {
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let p = a.palette;
                    let pick = |id: ElementId, glyph: &str, label: String, f: std::rc::Rc<dyn Fn(&mut Anora, &mut Context<Anora>)>| {
                        let w = weak.clone();
                        div()
                            .id(id)
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .h(px(36.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(move |d| d.bg(p.hover))
                            .child(svg_icon(glyph, 15.0, p.key))
                            .child(label)
                            .on_click(move |_, window, cx| {
                                let f = f.clone();
                                let _ = w.update(cx, |this, cx| f(this, cx));
                                window.close_dialog(cx);
                            })
                    };
                    let mut rows: Vec<Stateful<Div>> = a
                        .anora_playlists
                        .iter()
                        .map(|pl| {
                            let (id, song) = (pl.id, t.clone());
                            let label = format!("{} · {} song{}", pl.name, pl.count, if pl.count == 1 { "" } else { "s" });
                            pick(ElementId::Integer(pl.id as u64), "list-music", label, std::rc::Rc::new(move |this: &mut Anora, cx: &mut Context<Anora>| this.add_to_anora_playlist(id, song.clone(), cx)))
                        })
                        .collect();
                    let song = t.clone();
                    rows.push(pick("anora-pl-new".into(), "plus", "New Playlist…".into(), std::rc::Rc::new(move |this: &mut Anora, cx: &mut Context<Anora>| this.open_anora_playlist_name(None, Some(song.clone()), cx))));
                    let list = div().id("anora-pl-list").flex().flex_col().max_h(px(360.0)).overflow_y_scroll().children(rows.into_iter().map(|r| r.flex_none()));
                    alert(dialog, a, 420.0, format!("Add “{}” to an Anora Playlist", t.title), list, vec![cancel()])
                });
            }
            DialogRequest::AnoraPlaylistName { rename, add } => {
                let current = rename.and_then(|id| self.anora_playlists.iter().find(|p| p.id == id)).map(|p| p.name.clone()).unwrap_or_default();
                if let Some(input) = self.fields.get("anora_playlist_name").cloned() {
                    input.update(cx, |s, cx| {
                        s.set_value(current, window, cx);
                        s.focus(window, cx);
                    });
                }
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let input = a.fields.get("anora_playlist_name").cloned();
                    let (w, add) = (weak.clone(), add.clone());
                    let save = choice(if rename.is_some() { "Save" } else { "Create" }, true, move |_, cx| {
                        let add = add.clone();
                        let _ = w.update(cx, |this, cx| {
                            let name = this.field_value("anora_playlist_name", cx).trim().to_string();
                            this.save_anora_playlist_name(rename, if name.is_empty() { "My Playlist".into() } else { name }, add, cx);
                        });
                    });
                    alert(dialog, a, 340.0, if rename.is_some() { "Rename Playlist" } else { "New Anora Playlist" }, div().children(input.map(|i| Input::new(&i))), vec![cancel(), save])
                });
            }
            DialogRequest::EditSong(original) => {
                let edit = self.song_edit(&original.video_id);
                let values = match &edit {
                    Some(e) => [e.title.clone(), e.artist.clone(), e.album.clone().unwrap_or_default()],
                    None => [original.title.clone(), original.artist_line(), original.album.as_ref().map(|a| a.name.clone()).unwrap_or_default()],
                };
                for (key, value) in ["edit_title", "edit_artist", "edit_album"].into_iter().zip(values) {
                    if let Some(input) = self.fields.get(key).cloned() {
                        input.update(cx, |s, cx| s.set_value(value, window, cx));
                    }
                }
                if let Some(input) = self.fields.get("edit_title").cloned() {
                    input.update(cx, |s, cx| s.focus(window, cx));
                }
                let edited = edit.is_some();
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let p = a.palette;
                    let label = |text: &'static str| div().pt(px(8.0)).pb(px(4.0)).ty(ty::CALLOUT).text_color(p.secondary).child(text);
                    let mut body = div().flex().flex_col();
                    for (key, text) in [("edit_title", "Title"), ("edit_artist", "Artist"), ("edit_album", "Album")] {
                        if let Some(i) = a.fields.get(key) {
                            body = body.child(label(text)).child(Input::new(i));
                        }
                    }
                    let (w, w2, save_original, revert_id) = (weak.clone(), weak.clone(), original.clone(), original.video_id.clone());
                    let save = choice("Save", true, move |_, cx| {
                        let original = save_original.clone();
                        let _ = w.update(cx, |this, cx| {
                            let title = this.field_value("edit_title", cx).trim().to_string();
                            let artist = this.field_value("edit_artist", cx).trim().to_string();
                            let album = Some(this.field_value("edit_album", cx).trim().to_string()).filter(|s| !s.is_empty());
                            this.save_song_edit(original, title, artist, album, cx);
                        });
                    });
                    let choices = if edited {
                        let revert = choice("Revert to Original", false, move |_, cx| {
                            let _ = w2.update(cx, |this, cx| this.revert_song_edit(&revert_id, cx));
                        });
                        vec![save, revert, cancel()]
                    } else {
                        vec![cancel(), save]
                    };
                    let body = body.child(div().pt(px(10.0)).ty(ty::CALLOUT).text_color(p.secondary).child("Shown in Anora and sent to Last.fm and ListenBrainz from now on. Settings → Edited Songs lists every song you edit."));
                    alert(dialog, a, 420.0, "Edit Song Info", body.px(px(10.0)), choices)
                });
            }
            DialogRequest::SleepCustom => {
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let input = a.fields.get("sleep_custom").cloned();
                    let w = weak.clone();
                    let start = choice("Start", true, move |_, cx| {
                        let _ = w.update(cx, |this, cx| {
                            let v: u32 = this.field_value("sleep_custom", cx).parse().unwrap_or(30);
                            let minutes = state::sleep::clamp_custom(v);
                            this.sleep.fade_out = this.settings.sleep.fade_out;
                            this.sleep.start_minutes(now_ms(), minutes);
                            this.update_settings(cx, |s| s.sleep.custom_minutes = minutes);
                        });
                    });
                    alert(dialog, a, 300.0, "Sleep Timer", div().children(input.map(|i| Input::new(&i))), vec![cancel(), start])
                });
            }
            DialogRequest::Discord => {
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let text = "It's the easiest place to report bugs, ask for features and hear about new versions. You can also join later from Settings › Discord.";
                    let join = choice("Join", true, |_, _| {
                        let _ = crate::services::open_url(DISCORD);
                    });
                    alert(dialog, a, 300.0, "Join Anora on Discord?", message(text, &a.palette), vec![choice("Not Now", false, |_, _| {}), join])
                });
            }
            DialogRequest::PairExtension(browser) => {
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let answer = |label: &'static str, allow: bool| {
                        let w = weak.clone();
                        choice(label, allow, move |_, cx| {
                            let _ = w.update(cx, |this, cx| if allow { this.allow_pairing(cx) } else { this.refuse_pairing(cx) });
                        })
                    };
                    let text = format!(
                        "The Anora extension in {browser} wants to sign Anora in with that browser's YouTube Music and Spotify sessions. Allow it only if you just installed or opened the extension."
                    );
                    alert(dialog, a, 300.0, "Pair the browser extension?", message(text, &a.palette), vec![answer("Don't Allow", false), answer("Allow", true)])
                });
            }
            DialogRequest::AddPhone => {
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let p = a.palette;
                    let asking = a.remote.asking();
                    let (title, text) = match &asking {
                        Some(phone) => (format!("Allow {}?", phone.name), "It wants to control the music here. You only have to allow it once.".to_string()),
                        None => ("Add a Phone".into(), "On your phone, open the player in Anora, tap the button between the lyrics and the queue and choose this computer. Then click Allow here. Both need the same Wi-Fi. If Windows asks about the network, allow Anora.".into()),
                    };
                    let closed = (weak.clone(), asking.clone());
                    let answer = |label: &'static str, allow: bool| {
                        let (w, phone) = (weak.clone(), asking.clone());
                        choice(label, allow, move |_, cx| {
                            let _ = w.update(cx, |this, _| this.answer_phone(phone.as_ref(), allow));
                        })
                    };
                    let choices = if asking.is_some() { vec![answer("Don't Allow", false), answer("Allow", true)] } else { vec![answer("Cancel", false)] };
                    alert(dialog, a, 300.0, title, message(text, &p), choices).on_close(move |_, _, cx| {
                        let _ = closed.0.update(cx, |this, _| this.answer_phone(closed.1.as_ref(), false));
                    })
                });
            }
            DialogRequest::Pipeline => {
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let p = a.palette;
                    let pb = &a.settings.playback;
                    let s = a.stats.clone().unwrap_or_default();
                    // The web AudioPipelineDialog's stages, in signal order.
                    let stages: Vec<(String, String)> = vec![
                        ("Source".into(), if s.source.is_empty() { "—".into() } else { s.source.clone() }),
                        ("Decode".into(), s.summary()),
                        ("Skip silence".into(), if pb.skip_silence { "On (−50 dBFS, 250 ms)".into() } else { "Off".into() }),
                        ("Speed".into(), format!("{:.2}×{}", pb.speed, if pb.keep_pitch { ", pitch kept (WSOLA)" } else { ", resampled" })),
                        ("Normalise".into(), if pb.normalize { s.loudness_db.map(|l| format!("{l:+.1} dB")).unwrap_or_else(|| "On".into()) } else { "Off".into() }),
                        ("Equaliser".into(), if pb.equalizer.enabled { format!("{} (preamp {:+.1} dB)", pb.equalizer.preset.label(), pb.equalizer.preamp_db) } else { "Off".into() }),
                        ("Transition".into(), if pb.automix { format!("Automix, up to {} bars", pb.automix_bars) } else if pb.crossfade_sec > 0.0 { format!("Crossfade {:.0} s", pb.crossfade_sec) } else if pb.gapless { "Gapless".into() } else { "None".into() }),
                        ("Volume".into(), format!("{:.0}%{}", pb.volume * 100.0, if pb.muted { " (muted)" } else { "" })),
                        ("Output".into(), format!("{} · {:.1} kHz", a.snapshot.device, a.snapshot.output_rate as f32 / 1000.0)),
                    ];
                    let list = div().px(px(10.0)).flex().flex_col().children(stages.into_iter().enumerate().map(|(i, (k, v))| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .py(px(6.0))
                            .child(div().size(px(20.0)).flex_none().rounded_full().bg(p.key.opacity(0.15)).flex().items_center().justify_center().text_size(px(10.0)).text_color(p.key).child((i + 1).to_string()))
                            .child(div().w(px(100.0)).flex_none().ty(ty::BODY_EMPHASIZED).child(k))
                            .child(div().flex_1().min_w_0().ty(ty::BODY).text_color(p.secondary).child(v))
                    }));
                    alert(dialog, a, 480.0, "Audio Pipeline", list, vec![choice("OK", true, |_, _| {})])
                });
            }
            DialogRequest::PluginDownload(tracks) => {
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let p = a.palette;
                    let selected = a.plugin_dl_provider.clone().unwrap_or_default();
                    let download_exts: Vec<(String, providers::plugins::PluginProvider)> = a
                        .plugins
                        .iter()
                        .flat_map(|pl| {
                            pl.providers
                                .iter()
                                .filter(|pr| pr.enabled && pr.has_download)
                                .map(|pr| (pl.manifest.id.clone(), pr.clone()))
                        })
                        .collect();
                    let all_yt = !tracks.is_empty() && tracks.iter().all(|t| !t.video_id.contains(':'));

                    let subtitle = if tracks.len() == 1 {
                        format!("{} — {}", tracks[0].title, tracks[0].artist_line())
                    } else {
                        format!("{} tracks", tracks.len())
                    };

                    let mut provider_buttons: Vec<AnyElement> = download_exts
                        .iter()
                        .enumerate()
                        .map(|(i, (pl_id, pr))| {
                            let active = selected == (pl_id.clone(), pr.id.clone());
                            let pl_id = pl_id.clone();
                            let pid = pr.id.clone();
                            let first_q = pr.quality_options.first().map(|q| q.id.clone());
                            let healthy = pr.error_message.is_empty();
                            let dot_color = if healthy {
                                hsla(142.0 / 360.0, 0.71, 0.45, 1.0)
                            } else {
                                hsla(0.0, 0.75, 0.55, 1.0)
                            };
                            let label = pr.label().to_string();
                            let w = weak.clone();
                            div()
                                .id(("pdl-prov", i))
                                .flex()
                                .items_center()
                                .gap(px(7.0))
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(8.0))
                                .cursor_pointer()
                                .ty(ty::BODY_EMPHASIZED)
                                .when(active, |d| d.bg(p.key_bg).text_color(gpui_kit::white()))
                                .when(!active, |d| d.bg(p.quinary).text_color(p.primary).hover(move |d| d.bg(p.hover)))
                                .child(div().size(px(7.0)).rounded_full().bg(dot_color))
                                .child(label)
                                .on_click(move |_, _, cx| {
                                    let pl_id = pl_id.clone();
                                    let pid = pid.clone();
                                    let first_q = first_q.clone();
                                    let _ = w.update(cx, |this, cx| {
                                        this.plugin_dl_provider = Some((pl_id, pid));
                                        this.plugin_dl_quality = first_q;
                                        cx.notify();
                                    });
                                })
                                .into_any_element()
                        })
                        .collect();

                    if all_yt {
                        let active = selected.0 == "__youtube__";
                        let w = weak.clone();
                        provider_buttons.push(
                            div()
                                .id("pdl-prov-yt")
                                .flex()
                                .items_center()
                                .gap(px(7.0))
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(8.0))
                                .cursor_pointer()
                                .ty(ty::BODY_EMPHASIZED)
                                .when(active, |d| d.bg(p.key_bg).text_color(gpui_kit::white()))
                                .when(!active, |d| d.bg(p.quinary).text_color(p.primary).hover(move |d| d.bg(p.hover)))
                                .child(div().size(px(7.0)).rounded_full().bg(hsla(142.0 / 360.0, 0.71, 0.45, 1.0)))
                                .child("YouTube Music (Built-in)")
                                .on_click(move |_, _, cx| {
                                    let _ = w.update(cx, |this, cx| {
                                        this.plugin_dl_provider = Some(("__youtube__".into(), "__youtube__".into()));
                                        this.plugin_dl_quality = Some("best".into());
                                        cx.notify();
                                    });
                                })
                                .into_any_element(),
                        );
                    }

                    let qualities: Vec<(String, String, String)> = if selected.0 == "__youtube__" {
                        vec![("best".into(), "Best Audio".into(), "Opus/M4A audio direct from YouTube".into())]
                    } else {
                        download_exts
                            .iter()
                            .find(|(pl_id, pr)| pl_id == &selected.0 && pr.id == selected.1)
                            .map(|(_, pr)| {
                                pr.quality_options
                                    .iter()
                                    .map(|q| (q.id.clone(), q.label.clone(), q.description.clone()))
                                    .collect()
                            })
                            .unwrap_or_default()
                    };

                    let quality_rows: Vec<AnyElement> = qualities
                        .into_iter()
                        .enumerate()
                        .map(|(i, (qid, qlabel, qdesc))| {
                            let w_go = weak.clone();
                            let tracks_go = tracks.clone();
                            let pl_go = selected.0.clone();
                            let prov_go = selected.1.clone();
                            div()
                                .id(("pdl-qual", i))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .px(px(14.0))
                                .py(px(10.0))
                                .rounded(px(10.0))
                                .border_1()
                                .border_color(p.divider)
                                .bg(p.quinary)
                                .cursor_pointer()
                                .hover(move |d| d.bg(p.hover))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(12.0))
                                        .min_w_0()
                                        .flex_1()
                                        .child(svg_icon("music", 16.0, p.secondary))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .min_w_0()
                                                .child(div().ty(ty::BODY_EMPHASIZED).text_color(p.primary).child(qlabel))
                                                .when(!qdesc.is_empty(), |d| {
                                                    d.child(div().ty(ty::CALLOUT).text_color(p.secondary).child(qdesc))
                                                }),
                                        ),
                                )
                                .child(svg_icon("chevron-right", 14.0, p.secondary))
                                .on_click(move |_, window, cx| {
                                    let tracks_go = tracks_go.clone();
                                    let pl_go = pl_go.clone();
                                    let prov_go = prov_go.clone();
                                    let qid = qid.clone();
                                    let _ = w_go.update(cx, |this, cx| {
                                        this.download_with_plugin(tracks_go, pl_go, prov_go, qid, cx);
                                    });
                                    window.close_dialog(cx);
                                })
                                .into_any_element()
                        })
                        .collect();

                    let body = div().px(px(10.0))
                                .flex()
                                .flex_col()
                                .gap(px(14.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(div().ty(ty::BODY_EMPHASIZED).text_color(p.primary).child("Download From"))
                                        .child(div().flex().flex_wrap().gap(px(8.0)).children(provider_buttons)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(div().ty(ty::BODY_EMPHASIZED).text_color(p.primary).child("Select Quality"))
                                        .child(div().flex().flex_col().gap(px(6.0)).children(quality_rows)),
                                );
                    alert(dialog, a, 520.0, subtitle, body, vec![cancel()])
                });
            }
            DialogRequest::PluginVerify {
                plugin_id,
                provider_id,
                auth_url,
                tracks,
                quality,
            } => {
                window.open_dialog(cx, move |dialog, _, cx| {
                    let Some(app) = weak.upgrade() else { return dialog };
                    let a = app.read(cx);
                    let p = a.palette;
                    let grant_field = a.field("plugin_grant", 392.0);
                    let url_open = auth_url.clone();
                    let w_verify = weak.clone();
                    let w_retry = weak.clone();
                    let pl1 = plugin_id.clone();
                    let pl2 = plugin_id.clone();
                    let pid1 = provider_id.clone();
                    let pid2 = provider_id.clone();
                    let t1 = tracks.clone();
                    let t2 = tracks.clone();
                    let q1 = quality.clone();
                    let q2 = quality.clone();
                    let body = div()
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .child(message(
                                    "Your browser was opened to the verification page. Complete the check there, then paste the callback URL or grant code below and click Verify & Download.",
                                    &p,
                                ))
                                .when(!auth_url.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .id("pv-open-url")
                                            .px(px(12.0))
                                            .py(px(8.0))
                                            .rounded(px(8.0))
                                            .bg(p.quinary)
                                            .border_1()
                                            .border_color(p.divider)
                                            .cursor_pointer()
                                            .hover(move |d| d.bg(p.hover))
                                            .ty(ty::CALLOUT)
                                            .text_color(p.key)
                                            .child(format!("Open in Browser: {auth_url}"))
                                            .on_click(move |_, _, _| {
                                                let _ = open::that(&url_open);
                                            }),
                                    )
                                })
                                .child(grant_field);
                    let retry = choice(if tracks.is_empty() { "Retry Search" } else { "Retry Download" }, false, move |_, cx| {
                        let (pl, pid, tracks, quality) = (pl2.clone(), pid2.clone(), t2.clone(), q2.clone());
                        let _ = w_retry.update(cx, |this, cx| if tracks.is_empty() { this.search_plugin(cx) } else { this.download_with_plugin(tracks, pl, pid, quality, cx) });
                    });
                    let verify = choice(if tracks.is_empty() { "Verify & Search" } else { "Verify & Download" }, true, move |window, cx| {
                        let (pl, pid, tracks, quality) = (pl1.clone(), pid1.clone(), t1.clone(), q1.clone());
                        let _ = w_verify.update(cx, |this, cx| {
                            let grant = this.field_value("plugin_grant", cx);
                            let Some(rt) = this.plugins.iter().find(|p| p.manifest.id == pl).map(|p| p.runtime.clone()) else { return };
                            if let Err(e) = rt.complete_verification(&pid, &grant) {
                                return this.toast_error(format!("Verification failed: {e:#}"));
                            }
                            this.clear_field("plugin_grant", window, cx);
                            if tracks.is_empty() {
                                this.search_plugin(cx);
                            } else {
                                this.download_with_plugin(tracks, pl, pid, quality, cx);
                            }
                        });
                    });
                    alert(dialog, a, 420.0, format!("Verification Required ({provider_id})"), body, vec![verify, retry, cancel()])
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PlaylistSort, filter_and_sort_playlists};

    fn list(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(id, name)| ((*id).to_string(), (*name).to_string())).collect()
    }

    #[test]
    fn sorts_by_sidebar_order_stripping_vl_prefix() {
        let lists = list(&[("PL1", "Zeta"), ("PL2", "Alpha"), ("PL3", "Extra")]);
        let sidebar = vec!["VLPL2".to_string(), "VLPL1".to_string()];
        let out: Vec<&str> = filter_and_sort_playlists(&lists, &sidebar, "", PlaylistSort::Sidebar)
            .into_iter()
            .map(|(id, _)| id.as_str())
            .collect();
        assert_eq!(out, vec!["PL2", "PL1", "PL3"]);
    }

    #[test]
    fn sorts_alphabetically_and_filters_folded_words() {
        let lists = list(&[("1", "chill Vibes"), ("2", "Workout"), ("3", "Alpha chill")]);
        let alpha: Vec<&str> = filter_and_sort_playlists(&lists, &[], "", PlaylistSort::Alphabetical)
            .into_iter()
            .map(|(id, _)| id.as_str())
            .collect();
        assert_eq!(alpha, vec!["3", "1", "2"]);

        let filtered: Vec<&str> = filter_and_sort_playlists(&lists, &[], "CHILL  vibes", PlaylistSort::Alphabetical)
            .into_iter()
            .map(|(id, _)| id.as_str())
            .collect();
        assert_eq!(filtered, vec!["1"]);
    }
}
