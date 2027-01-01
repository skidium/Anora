//! Default music player registration on Windows: registers Anora's ProgID,
//! supported audio extensions, and Capabilities under `HKCU` so it appears
//! in Windows Settings → Apps → Default apps (even without running the
//! installer, or for portable/dev builds) and can be launched from Explorer
//! and other apps.

use std::path::Path;

/// Pure audio file extensions Anora registers as a music player for.
/// (Subset of `providers::local::AUDIO_EXTENSIONS`; omits `.mp4` so Windows
/// doesn't treat Anora as a video player.)
pub const AUDIO_EXTENSIONS: [&str; 11] = [
    "mp3", "flac", "m4a", "aac", "ogg", "oga", "opus", "wav", "aiff", "aif", "alac",
];

/// Whether `path` looks like an existing audio file we can open directly.
pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTENSIONS.iter().any(|ext| e.eq_ignore_ascii_case(ext)))
        && path.is_file()
}

#[cfg(windows)]
mod imp {
    use super::AUDIO_EXTENSIONS;

    // `HKEY_CURRENT_USER` is the sign-extended 0x80000001.
    const HKCU: isize = 0x8000_0001u32 as i32 as isize;
    const REG_SZ: u32 = 1;

    const PROG_ID: &str = "Anora.Audio";
    const APP_KEY: &str = r"Software\Anora\Capabilities";

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegSetKeyValueW(key: isize, sub: *const u16, name: *const u16, ty: u32, data: *const u8, len: u32) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn set_sz(sub: &str, name: Option<&str>, value: &str) -> bool {
        let sub = wide(sub);
        let name = name.map(wide);
        let data = wide(value);
        unsafe {
            RegSetKeyValueW(
                HKCU,
                sub.as_ptr(),
                name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            ) == 0
        }
    }

    /// Ensures Anora is registered under `HKCU` pointing at the running exe so
    /// it shows up in Windows Settings → Apps → Default apps.
    pub fn register() -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let exe = exe.display().to_string();
        let icon = format!("\"{exe}\",0");
        let cmd = format!("\"{exe}\" \"%1\"");

        let mut ok = true;
        // ProgID
        ok &= set_sz(&format!(r"Software\Classes\{PROG_ID}"), None, "Anora Audio File");
        ok &= set_sz(&format!(r"Software\Classes\{PROG_ID}\DefaultIcon"), None, &icon);
        ok &= set_sz(&format!(r"Software\Classes\{PROG_ID}\shell\open\command"), None, &cmd);

        // Applications\anora.exe (Open With)
        let app_cls = r"Software\Classes\Applications\anora.exe";
        ok &= set_sz(app_cls, Some("FriendlyAppName"), "Anora");
        ok &= set_sz(&format!(r"{app_cls}\DefaultIcon"), None, &icon);
        ok &= set_sz(&format!(r"{app_cls}\shell\open\command"), None, &cmd);

        // Capabilities & RegisteredApplications (Settings → Default apps)
        ok &= set_sz(APP_KEY, Some("ApplicationName"), "Anora");
        ok &= set_sz(APP_KEY, Some("ApplicationDescription"), "Anora music player");
        ok &= set_sz(r"Software\RegisteredApplications", Some("Anora"), APP_KEY);

        let assoc_key = format!(r"{APP_KEY}\FileAssociations");
        let supported_key = format!(r"{app_cls}\SupportedTypes");
        for ext in AUDIO_EXTENSIONS {
            let dot = format!(".{ext}");
            ok &= set_sz(&format!(r"Software\Classes\{dot}\OpenWithProgids"), Some(PROG_ID), "");
            ok &= set_sz(&supported_key, Some(&dot), "");
            ok &= set_sz(&assoc_key, Some(&dot), PROG_ID);
        }
        ok
    }

    /// Registers Anora (if needed) and opens Windows Settings directly to
    /// Anora's Default Apps page.
    pub fn open_windows_settings() -> bool {
        let _ = register();
        if crate::services::open_url("ms-settings:defaultapps?registeredAppUser=Anora").is_ok() {
            return true;
        }
        crate::services::open_url("ms-settings:defaultapps").is_ok()
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn register() -> bool {
        false
    }
    pub fn open_windows_settings() -> bool {
        false
    }
}

#[allow(unused_imports)]
pub use imp::{open_windows_settings, register};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_subset_of_local_audio() {
        for ext in AUDIO_EXTENSIONS {
            assert!(
                providers::local::AUDIO_EXTENSIONS.contains(&ext),
                "{ext} is not in providers::local::AUDIO_EXTENSIONS"
            );
        }
    }
}
