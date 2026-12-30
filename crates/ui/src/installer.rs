//! The setup's window: drag the icon onto the folder, or press Install.
//!
//! `installer/anora.iss` opens it (`--install-window <setup> <folder>`) in place
//! of its own wizard; the setup then does the work, silently, and writes how far
//! it is to a file. Any exit code but 0 brings the ordinary wizard.
//!
//! The same window removes Anora (`--uninstall-window <uninstaller>`): it is what
//! Windows' list of apps runs, and the setup's own uninstaller does the work.
//!
//! Based on yourLyrics by nurislamaibekuly https://github.com/nurislamaibekuly/yourLyrics
//! (GPL-3.0, `qml/installer/InstallerWindow.qml`), rewritten for GPUI and for this setup.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const WIDTH: f32 = 500.0;
const HEIGHT: f32 = 316.0;
/// The two tiles, their contents' size included.
const TILE: f32 = 124.0;
const ICON: f32 = 100.0;
const TOP: f32 = 26.0;
/// Tile, 32, the arrow (22), 32, tile: centred.
const LEFT: f32 = (WIDTH - 2.0 * TILE - 32.0 * 2.0 - 22.0) / 2.0;
const RIGHT: f32 = WIDTH - LEFT - TILE;

/// Dragging the folder into the app gets a quip instead.
const QUIPS: [&str; 4] =
    ["Wrong way around.", "Anora can't hold all your apps.", "That's not how any of this works.", "Okay, now you're just messing with me."];
const SHAKE: [(f32, f32); 6] = [(-8.0, 0.05), (8.0, 0.07), (-6.0, 0.07), (5.0, 0.07), (-2.0, 0.06), (0.0, 0.05)];
const FLIGHT: f32 = 0.22;

#[derive(Clone, Copy, PartialEq)]
enum Piece {
    App,
    Folder,
}

impl Piece {
    /// Its picture's place in the window.
    fn home(self) -> Bounds<Pixels> {
        let inset = (TILE - ICON) / 2.0;
        match self {
            Piece::App => Bounds::new(point(px(LEFT + inset), px(TOP + inset)), size(px(ICON), px(ICON))),
            Piece::Folder => Bounds::new(point(px(RIGHT), px(TOP)), size(px(TILE), px(TILE))),
        }
    }

    fn other(self) -> Self {
        if self == Piece::App { Piece::Folder } else { Piece::App }
    }
}

/// The copy that follows the pointer.
struct Ghost {
    piece: Piece,
    /// Where on the picture it was taken.
    held: Point<Pixels>,
    at: Point<Pixels>,
    moved: bool,
    /// Let go: when, and whether it flies into the folder or back home.
    released: Option<(Instant, bool)>,
}

impl Ghost {
    fn over(&self) -> bool {
        let s = self.piece.home().size;
        self.released.is_none() && self.piece.other().home().contains(&(self.at + point(s.width / 2.0, s.height / 2.0)))
    }
}

#[derive(Clone, PartialEq)]
enum Stage {
    Ready,
    Working(f32),
    Done,
    Failed(SharedString),
}

struct Installer {
    /// Takes Anora off instead: `setup` is then the uninstaller.
    removing: bool,
    setup: PathBuf,
    folder: PathBuf,
    icon: Arc<Image>,
    folder_icon: Arc<Image>,
    focus: FocusHandle,
    stage: Stage,
    shortcut: bool,
    ghost: Option<Ghost>,
    /// How large each picture is drawn: it grows while something is held over it.
    grown: [(bool, f32, Instant); 2],
    quips: usize,
    quipped: Option<Instant>,
}

/// What the window was opened with.
pub struct Asked {
    removing: bool,
    setup: PathBuf,
    folder: PathBuf,
}

pub fn asked_for() -> Option<Asked> {
    asked(std::env::args_os().skip(1))
}

fn asked(mut args: impl Iterator<Item = std::ffi::OsString>) -> Option<Asked> {
    let removing = match args.next()?.to_str()? {
        "--install-window" => false,
        "--uninstall-window" => true,
        _ => return None,
    };
    let setup = PathBuf::from(args.next()?);
    let folder = if removing { setup.parent()?.to_path_buf() } else { args.next()?.into() };
    Some(Asked { removing, setup, folder })
}

/// A program can't be deleted while it runs, so the window that removes Anora is
/// a copy of it. False when this is that copy.
fn handed_to_a_copy(asked: &Asked) -> bool {
    let Some(exe) = std::env::current_exe().ok().filter(|e| e.parent() == Some(&*asked.folder)) else { return false };
    let copy = std::env::temp_dir().join(format!("anora-uninstall-{}.exe", std::process::id()));
    let opened = std::fs::copy(&exe, &copy)
        .and_then(|_| std::process::Command::new(&copy).arg("--uninstall-window").arg(&asked.setup).current_dir(std::env::temp_dir()).spawn());
    if opened.is_err() {
        // No room for the copy: the setup's own uninstaller asks instead.
        let _ = std::process::Command::new(&asked.setup).spawn();
    }
    true
}

/// Deletes that copy, once it has ended.
fn delete_the_copy() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new("cmd.exe")
            .raw_arg(format!("/c ping 127.0.0.1 -n 3 > nul & del /q \"{}\"", exe.display()))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

pub fn run(asked: Asked) {
    if asked.removing && handed_to_a_copy(&asked) {
        return;
    }
    let Asked { removing, setup, folder } = asked;
    gpui_kit::application().with_assets(crate::assets::AppAssets).run(move |cx| {
        let fonts = crate::assets::FONTS.iter().map(|b| std::borrow::Cow::Borrowed(*b)).collect();
        let _ = cx.text_system().add_fonts(fonts);
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        if removing {
            cx.on_app_quit(|_| async { delete_the_copy() }).detach();
        }
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx)),
            titlebar: Some(TitlebarOptions { title: Some(if removing { "Remove Anora" } else { "Install Anora" }.into()), ..Default::default() }),
            is_resizable: false,
            ..Default::default()
        };
        let png = |bytes: &[u8]| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()));
        let opened = cx.open_window(options, move |window, cx| {
            window.activate_window();
            let view = cx.new(|cx| Installer {
                removing,
                setup,
                folder,
                icon: crate::assets::logo(),
                folder_icon: png(include_bytes!("../assets/install-folder.png")),
                focus: cx.focus_handle(),
                stage: Stage::Ready,
                shortcut: true,
                ghost: None,
                grown: [(false, 0.0, Instant::now()); 2],
                quips: 0,
                quipped: None,
            });
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view
        });
        cx.spawn(async move |_| {
            if opened.await.is_err() {
                std::process::exit(1);
            }
        })
        .detach();
    });
}

/// "~\AppData\…", as people know it.
fn shown(folder: &std::path::Path) -> String {
    let home = std::env::var_os("USERPROFILE").and_then(|h| folder.strip_prefix(h).ok().map(|p| format!("~\\{}", p.display())));
    home.unwrap_or_else(|| folder.display().to_string())
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// How far the shaking app is from its place, `t` seconds in.
fn shaken(mut t: f32) -> f32 {
    let mut from = 0.0;
    for (to, length) in SHAKE {
        if t < length {
            return from + (to - from) * t / length;
        }
        t -= length;
        from = to;
    }
    0.0
}

impl Installer {
    fn install(&mut self, cx: &mut Context<Self>) {
        if matches!(self.stage, Stage::Working(_) | Stage::Done) {
            return;
        }
        if self.removing {
            return self.remove(cx);
        }
        let progress = std::env::temp_dir().join(format!("anora-setup-{}.txt", std::process::id()));
        let mut setup = std::process::Command::new(&self.setup);
        setup
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CURRENTUSER"])
            .arg(if self.shortcut { "/MERGETASKS=desktopicon" } else { "/MERGETASKS=!desktopicon" })
            .arg(format!("/PROGRESS={}", progress.display()));
        let mut child = match setup.spawn() {
            Ok(child) => child,
            Err(e) => return self.stage = Stage::Failed(format!("The setup didn't start: {e}").into()),
        };
        self.stage = Stage::Working(0.0);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let ended = loop {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                match child.try_wait() {
                    Ok(None) => {}
                    ended => break ended,
                }
                let done = std::fs::read_to_string(&progress).ok().and_then(|p| p.trim().parse::<f32>().ok());
                if let Some(done) = done {
                    let _ = this.update(cx, |this, cx| {
                        this.stage = Stage::Working((done / 1000.0).clamp(0.0, 1.0));
                        cx.notify();
                    });
                }
            };
            let _ = std::fs::remove_file(&progress);
            let _ = this.update(cx, |this, cx| {
                this.stage = match ended {
                    Ok(Some(code)) if code.success() => Stage::Done,
                    Ok(Some(code)) => Stage::Failed(format!("The setup stopped ({code}). Quit Anora if it's open and try again.").into()),
                    Ok(None) => unreachable!("only an ended setup leaves the loop"),
                    Err(e) => Stage::Failed(e.to_string().into()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let exe = self.folder.join("anora.exe");
        // The uninstaller would leave a running Anora behind, no longer listed in Windows.
        let open = exe.exists() && std::fs::OpenOptions::new().write(true).open(&exe).is_err();
        cx.notify();
        if open {
            return self.stage = Stage::Failed("Anora is open. Quit it, from the tray too, and try again.".into());
        }
        let mut child = match std::process::Command::new(&self.setup).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]).spawn() {
            Ok(child) => child,
            Err(e) => return self.stage = Stage::Failed(format!("The uninstaller didn't start: {e}").into()),
        };
        self.stage = Stage::Working(0.0);
        cx.spawn(async move |this, cx| {
            // It ends a moment before the copy of itself that deletes the last files.
            let mut ended = None;
            while exe.exists() && ended.is_none_or(|at: Instant| at.elapsed() < Duration::from_secs(10)) {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                if ended.is_none() && !matches!(child.try_wait(), Ok(None)) {
                    ended = Some(Instant::now());
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.stage = if exe.exists() { Stage::Failed("Some of Anora's files are still there. Try again.".into()) } else { Stage::Done };
                cx.notify();
            });
        })
        .detach();
    }

    fn primary(&mut self, cx: &mut Context<Self>) {
        if self.stage != Stage::Done {
            return self.install(cx);
        }
        if self.removing {
            return cx.quit();
        }
        match std::process::Command::new(self.folder.join("anora.exe")).current_dir(&self.folder).spawn() {
            Ok(_) => cx.quit(),
            Err(e) => self.stage = Stage::Failed(format!("Anora didn't open: {e}. Open it from the Start menu.").into()),
        }
        cx.notify();
    }

    fn take(&mut self, piece: Piece, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        if !self.removing && self.ghost.is_none() && matches!(self.stage, Stage::Ready | Stage::Failed(_)) {
            let home = piece.home().origin;
            self.ghost = Some(Ghost { piece, held: ev.position - home, at: home, moved: false, released: None });
            cx.notify();
        }
    }

    fn drag(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(ghost) = self.ghost.as_mut().filter(|g| g.released.is_none()) else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            // Let go outside the window.
            return self.release(cx);
        }
        let at = ev.position - ghost.held;
        let far = at - ghost.piece.home().origin;
        ghost.moved |= f32::from(far.x).hypot(f32::from(far.y)) > 2.0;
        ghost.at = at;
        cx.notify();
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        let Some(ghost) = self.ghost.as_mut().filter(|g| g.released.is_none()) else { return };
        let over = ghost.moved && ghost.over();
        let folder = ghost.piece == Piece::Folder;
        ghost.released = Some((Instant::now(), over && !folder));
        if over && folder {
            self.quips += 1;
            self.quipped = Some(Instant::now());
        }
        cx.notify();
    }

    /// The dragged copy, and the end of its flight.
    fn ghost(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let ghost = self.ghost.as_ref()?;
        let (piece, from) = (ghost.piece, ghost.at);
        let home = piece.home();
        let (mut at, mut scale, mut opacity) = (from, 1.0, 1.0);
        if let Some((when, into)) = ghost.released {
            let t = when.elapsed().as_secs_f32() / FLIGHT;
            if t >= 1.0 {
                self.ghost = None;
                if into {
                    self.install(cx);
                }
                return None;
            }
            let to = if into { piece.other().home().center() - point(home.size.width / 2.0, home.size.height / 2.0) } else { home.origin };
            at = from + (to - from) * ease_out(t);
            if into {
                scale = 1.0 - 0.6 * ease_out(t);
                opacity = 1.0 - t.powi(3);
            }
        } else if !ghost.moved {
            return None;
        }
        Some(self.picture(piece, at, scale).opacity(opacity))
    }

    fn picture(&self, piece: Piece, at: Point<Pixels>, scale: f32) -> Div {
        let full = piece.home().size.width;
        let side = full * scale;
        let image = if piece == Piece::App { &self.icon } else { &self.folder_icon };
        div().absolute().left(at.x + (full - side) / 2.0).top(at.y + (full - side) / 2.0).size(side).child(img(image.clone()).size_full())
    }

    /// Whether anything still moves.
    fn moving(&self) -> bool {
        self.ghost.as_ref().is_some_and(|g| g.released.is_some())
            || self.grown.iter().any(|(_, _, since)| since.elapsed().as_secs_f32() < 0.14)
            || self.quipped.is_some()
    }
}

fn button(id: &'static str, label: &'static str, primary: bool, cx: &mut Context<Installer>, click: impl Fn(&mut Installer, &mut Context<Installer>) + 'static) -> Stateful<Div> {
    let (rest, pressed) = if primary { (0x0a84ff, 0x0a6fd8) } else { (0x3a3a3c, 0x4a4a4d) };
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .min_w(px(76.0))
        .h(px(26.0))
        .px(px(12.0))
        .rounded(px(6.0))
        .bg(rgb(rest))
        .active(move |s| s.bg(rgb(pressed)))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| click(this, cx)))
}

impl Render for Installer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.quipped.is_some_and(|q| q.elapsed().as_secs_f32() > 2.6) {
            self.quipped = None;
        }
        let ghost = self.ghost(cx);
        let held = self.ghost.as_ref().filter(|g| g.moved);
        let under = held.filter(|g| g.over()).map(|g| g.piece.other());
        let away = held.map(|g| g.piece);
        let working = matches!(self.stage, Stage::Working(_));
        let mut picture = |piece: Piece| {
            let grown = &mut self.grown[piece as usize];
            let now = |g: &(bool, f32, Instant)| g.1 + (if g.0 { 0.08 } else { 0.0 } - g.1) * ease_out(g.2.elapsed().as_secs_f32() / 0.14);
            let over = under == Some(piece);
            if grown.0 != over {
                *grown = (over, now(grown), Instant::now());
            }
            let scale = 1.0 + now(grown);
            let mut at = piece.home().origin;
            if piece == Piece::App {
                if self.removing {
                    at.x = px((WIDTH - ICON) / 2.0);
                }
                at.x += px(self.quipped.map_or(0.0, |q| shaken(q.elapsed().as_secs_f32())));
            }
            let dim = away == Some(piece) || piece == Piece::App && (working || self.stage == Stage::Done);
            self.picture(piece, at, scale)
                .opacity(if dim { 0.4 } else { 1.0 })
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev, _, cx| this.take(piece, ev, cx)))
        };
        let (app, folder) = (picture(Piece::App), picture(Piece::Folder));
        if self.moving() {
            window.request_animation_frame();
        }

        let label = |left: f32, text: &'static str| {
            div().absolute().left(px(left)).top(px(TOP + TILE + 8.0)).w(px(TILE)).text_center().text_size(px(12.0)).text_color(rgba(0xffffffa6)).child(text)
        };
        let title: SharedString = match &self.stage {
            Stage::Done if self.removing => "Anora was removed".into(),
            Stage::Working(_) if self.removing => "Removing…".into(),
            Stage::Failed(_) if self.removing => "Couldn't remove Anora".into(),
            Stage::Ready if self.removing => "Remove Anora?".into(),
            Stage::Done => "Anora is installed".into(),
            Stage::Working(_) => "Installing…".into(),
            Stage::Failed(_) => "Couldn't install Anora".into(),
            Stage::Ready if self.quipped.is_some() => QUIPS[(self.quips - 1).min(QUIPS.len() - 1)].into(),
            Stage::Ready => "Drag Anora to Programs".into(),
        };
        let (detail, colour) = match &self.stage {
            Stage::Failed(why) => (why.clone(), 0xff8a80),
            _ => (shown(&self.folder).into(), 0x8e8e93),
        };
        let words = div()
            .absolute()
            .top(px(200.0))
            .left(px(32.0))
            .right(px(32.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .text_center()
            .child(div().text_size(px(17.0)).line_height(px(21.0)).font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_size(px(12.0)).line_height(px(15.0)).text_color(rgb(colour)).child(detail));

        let bottom = if let Stage::Working(done) = self.stage {
            div().absolute().bottom(px(30.0)).left(px((WIDTH - 240.0) / 2.0)).w(px(240.0)).h(px(4.0)).rounded(px(2.0)).when(!self.removing, |d| d.bg(rgba(0xffffff26))).child(
                div().h_full().w(relative(done)).rounded(px(2.0)).bg(white()),
            )
        } else {
            let done = self.stage == Stage::Done;
            let primary = match self.stage {
                Stage::Done if self.removing => "Close",
                Stage::Ready if self.removing => "Remove",
                Stage::Done => "Open",
                Stage::Failed(_) => "Try Again",
                _ => "Install",
            };
            div()
                .absolute()
                .bottom(px(16.0))
                .right(px(16.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .when(!done && !self.removing, |d| {
                    d.child(
                        div()
                            .id("shortcut")
                            .pr(px(12.0))
                            .text_size(px(13.0))
                            .text_color(rgba(0xffffffb3))
                            .child(if self.shortcut { "☑  Desktop shortcut" } else { "☐  Desktop shortcut" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.shortcut = !this.shortcut;
                                cx.notify();
                            })),
                    )
                })
                .when(!done, |d| d.child(button("later", if self.removing { "Cancel" } else { "Not now" }, false, cx, |_, cx| cx.quit())))
                .child(button("primary", primary, true, cx, |this, cx| this.primary(cx)))
        };

        div()
            .size_full()
            .relative()
            .bg(rgb(0x1e1e1e))
            .text_color(white())
            .font_family("SF Pro Display")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| match ev.keystroke.key.as_str() {
                "enter" if !working => this.primary(cx),
                "escape" if !working => cx.quit(),
                _ => {}
            }))
            .on_mouse_move(cx.listener(|this, ev, _, cx| this.drag(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.release(cx)))
            .child(app)
            .child(label(if self.removing { (WIDTH - TILE) / 2.0 } else { LEFT }, "Anora"))
            .when(!self.removing, |d| d.child(folder).child(label(RIGHT, "Programs")).child(
                div().absolute().left(px(LEFT + TILE + 32.0)).top(px(TOP + 48.0)).w(px(22.0)).text_center().text_size(px(22.0)).line_height(px(28.0)).text_color(rgba(0xffffff4d)).child("→"),
            ))
            .child(words)
            .child(bottom)
            .children(ghost)
    }
}

#[cfg(test)]
mod tests {
    use super::{Ghost, Piece, asked, point, px, shaken};

    #[test]
    fn a_drop_counts_by_the_middle_of_the_picture() {
        let mut ghost = Ghost { piece: Piece::App, held: point(px(5.0), px(5.0)), at: Piece::App.home().origin, moved: true, released: None };
        assert!(!ghost.over());
        ghost.at = Piece::Folder.home().center() - point(px(50.0), px(50.0));
        assert!(ghost.over());
        ghost.at.x -= px(70.0);
        assert!(!ghost.over());
        let asked = |args: &[&str]| asked(args.iter().map(Into::into)).map(|a| (a.removing, a.folder));
        assert_eq!(asked(&["--uninstall-window", r"C:\A\unins000.exe"]), Some((true, r"C:\A".into())));
        assert_eq!(asked(&["--install-window", r"C:\s.exe", r"C:\A"]), Some((false, r"C:\A".into())));
        assert!(asked(&["--install-window", "x"]).is_none() && asked(&[]).is_none());
        assert_eq!((shaken(0.0), shaken(0.05), shaken(9.0)), (0.0, -8.0, 0.0));
    }
}
