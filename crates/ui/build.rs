//! Embeds the web app's icons (icons/web, rendered from its own React icon
//! components) and the bundled fonts, so the binary carries them; on Windows
//! it also embeds the app icon.

use std::fmt::Write as _;
use std::path::Path;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut out = String::from("pub static WEB_ICONS: &[(&str, &[u8])] = &[\n");
    let mut icons: Vec<_> = std::fs::read_dir(root.join("icons/web")).unwrap().flatten().map(|e| e.path()).collect();
    icons.sort();
    for path in icons.iter().filter(|p| p.extension().is_some_and(|e| e == "svg")) {
        let name = path.file_stem().unwrap().to_string_lossy();
        writeln!(out, "    ({name:?}, include_bytes!({:?})),", path.to_string_lossy()).unwrap();
    }
    out.push_str("];\n\npub static FONTS: &[&[u8]] = &[\n");
    let mut fonts: Vec<_> = std::fs::read_dir(root.join("fonts")).unwrap().flatten().map(|e| e.path()).collect();
    fonts.sort();
    for path in fonts.iter().filter(|p| p.extension().is_some_and(|e| e == "ttf")) {
        writeln!(out, "    include_bytes!({:?}),", path.to_string_lossy()).unwrap();
    }
    out.push_str("];\n");
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("web_assets.rs"), out).unwrap();
    println!("cargo::rerun-if-changed=icons/web");
    println!("cargo::rerun-if-changed=fonts");
    println!("cargo::rerun-if-changed=assets/anora.ico");

    // Native macOS moving-cover decoder (AVAssetReader -> BGRA frames).
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo::rerun-if-changed=src/moving_macos.m");
        cc::Build::new()
            .file("src/moving_macos.m")
            .flag("-fobjc-arc")
            .compile("anora_moving_macos");
        println!("cargo::rustc-link-lib=framework=AVFoundation");
        println!("cargo::rustc-link-lib=framework=CoreMedia");
        println!("cargo::rustc-link-lib=framework=CoreVideo");
        println!("cargo::rustc-link-lib=framework=Foundation");
    }

    // Now Playing: Control Center, media keys, seeking and the upcoming songs.
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo::rerun-if-changed=src/now_playing_macos.m");
        cc::Build::new().file("src/now_playing_macos.m").flag("-fobjc-arc").flag("-Wno-unused-parameter").compile("anora_now_playing_macos");
        println!("cargo::rustc-link-lib=framework=AppKit");
        println!("cargo::rustc-link-lib=framework=MediaPlayer");
        println!("cargo::rustc-link-lib=framework=QuartzCore");
    }

    // The exe's icon (resource 1, which the window and taskbar also use) and version info.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/anora.ico").set("ProductName", "Anora").set("FileDescription", "Anora").set("LegalCopyright", "GPL-3.0-or-later");
        if let Err(e) = res.compile() {
            println!("cargo::warning=couldn't embed the icon: {e}");
        }
    }
}
