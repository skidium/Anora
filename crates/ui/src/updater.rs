//! Updates from the project's GitHub releases: the newest release's
//! installer is downloaded, checked against the SHA-256 GitHub publishes for
//! it, and run silently; it closes Anora, installs over it and starts it
//! again (`/RELAUNCH=1`, see `installer/anora.iss`). On a Mac it's the disk
//! image: the app in it is copied beside this one, checked, and put in its
//! place, and Anora starts again once this one has quit.

use anyhow::{anyhow, bail, Context as _, Result};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const LATEST: &str = "https://api.github.com/repos/skidium/Anora/releases/latest";
const AGENT: &str = concat!("Anora/", env!("CARGO_PKG_VERSION"), " (update check)");

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub installer_url: String,
    pub installer_name: String,
    pub size: u64,
    /// The installer's SHA-256 as GitHub publishes it, lowercase hex.
    pub sha256: Option<String>,
    pub page_url: String,
}

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn parts(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map_while(|p| p.parse().ok()).collect()
}

/// `a` is a later version than `b` ("1.0.10" > "1.0.9").
pub fn newer(a: &str, b: &str) -> bool {
    let (a, b) = (parts(a), parts(b));
    !a.is_empty() && a > b
}

/// Anora runs from an app it can replace (not a build folder or the disk image).
#[cfg(target_os = "macos")]
pub fn installed() -> bool {
    mac::bundle().is_some_and(|b| mac::replaceable(&b))
}

/// Anora runs from an installation the installer made (not a build folder
/// or a copy), so an update has something to replace.
#[cfg(not(target_os = "macos"))]
pub fn installed() -> bool {
    std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("unins000.exe").exists())).unwrap_or(false)
}

/// Whether a release's file is the one this system installs from.
fn is_installer(name: &str) -> bool {
    if cfg!(target_os = "macos") {
        name.starts_with("Anora-") && name.ends_with("-macos-universal.dmg")
    } else {
        name.starts_with("Anora-Setup") && name.ends_with(".exe")
    }
}

/// The latest release, when it's newer than this one.
pub fn check() -> Result<Option<Release>> {
    let v: serde_json::Value = ureq::get(LATEST)
        .set("User-Agent", AGENT)
        .set("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(20))
        .call()
        .context("couldn't reach GitHub")?
        .into_json()?;
    let tag = v["tag_name"].as_str().unwrap_or_default();
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) || !newer(tag, current()) {
        return Ok(None);
    }
    let asset = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str().is_some_and(is_installer)))
        .ok_or_else(|| anyhow!("the release {tag} has no installer"))?;
    Ok(Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        installer_url: asset["browser_download_url"].as_str().unwrap_or_default().to_string(),
        installer_name: asset["name"].as_str().unwrap_or_default().to_string(),
        size: asset["size"].as_u64().unwrap_or(0),
        sha256: asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(|d| d.to_lowercase()),
        page_url: v["html_url"].as_str().unwrap_or("https://github.com/skidium/Anora/releases").to_string(),
    }))
}

/// Downloads the installer into the temp folder, reporting progress in
/// thousandths, and checks its SHA-256.
pub fn download(r: &Release, progress: &AtomicU32) -> Result<PathBuf> {
    if !r.installer_url.starts_with("https://github.com/") {
        bail!("unexpected download address");
    }
    let dir = std::env::temp_dir().join("Anora-update");
    std::fs::create_dir_all(&dir)?;
    let name = Path::new(&r.installer_name).file_name().ok_or_else(|| anyhow!("bad installer name"))?;
    let path = dir.join(name);
    let resp = ureq::get(&r.installer_url).set("User-Agent", AGENT).call().context("the download didn't start")?;
    let total = resp.header("Content-Length").and_then(|l| l.parse::<u64>().ok()).unwrap_or(r.size).max(1);
    let mut body = resp.into_reader();
    let mut file = std::fs::File::create(&path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut got = 0u64;
    loop {
        let n = body.read(&mut buf).context("the download was cut off")?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        hash.update(&buf[..n]);
        got += n as u64;
        progress.store(((got as f64 / total as f64).min(1.0) * 1000.0) as u32, Ordering::Relaxed);
    }
    file.flush()?;
    drop(file);
    let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    match &r.sha256 {
        Some(want) if *want != digest => {
            let _ = std::fs::remove_file(&path);
            bail!("the download doesn't match the release (checksum differs)")
        }
        None if r.size > 0 && got != r.size => {
            let _ = std::fs::remove_file(&path);
            bail!("the download is incomplete")
        }
        _ => Ok(path),
    }
}

/// Gets the download ready to install (off the UI thread: it copies the
/// whole app on a Mac). Returns what `install` takes.
pub fn prepare(r: &Release, download: PathBuf) -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let bundle = mac::bundle().ok_or_else(|| anyhow!("Anora isn't running from an app"))?;
        let staged = mac::stage(&download, &bundle, &r.version);
        let _ = std::fs::remove_file(&download);
        staged
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = r;
        Ok(download)
    }
}

/// Puts the prepared app in this one's place; Anora must quit right after.
#[cfg(target_os = "macos")]
pub fn install(staged: &Path) -> Result<()> {
    let bundle = mac::bundle().ok_or_else(|| anyhow!("Anora isn't running from an app"))?;
    mac::swap(staged, &bundle)?;
    mac::relaunch(&bundle)
}

/// Starts the installer over this installation; Anora must quit right after.
#[cfg(not(target_os = "macos"))]
pub fn install(installer: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().ok_or_else(|| anyhow!("no install folder"))?;
    // The same kind of install as now, so it lands over this one.
    let per_user = std::env::var_os("LOCALAPPDATA").is_some_and(|l| dir.starts_with(l));
    std::process::Command::new(installer)
        .arg("/SILENT")
        .arg("/SUPPRESSMSGBOXES")
        .arg("/NORESTART")
        .arg("/RELAUNCH=1")
        .arg(if per_user { "/CURRENTUSER" } else { "/ALLUSERS" })
        .arg(format!("/DIR={}", dir.display()))
        .spawn()
        .context("the installer didn't start")?;
    Ok(())
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::process::{Command, Stdio};

    const BUNDLE_ID: &str = "app.anora.desktop";

    /// The `Anora.app` this runs from.
    pub fn bundle() -> Option<PathBuf> {
        bundle_of(&std::env::current_exe().ok()?)
    }

    pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
        let contents = exe.parent().filter(|d| d.ends_with("Contents/MacOS"))?.parent()?;
        contents.parent().filter(|b| b.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
    }

    /// Not run straight from the disk image (or the read-only copy macOS makes
    /// of an app it hasn't cleared), and in a folder this user may change.
    pub fn replaceable(bundle: &Path) -> bool {
        if bundle.components().any(|c| c.as_os_str() == "AppTranslocation") {
            return false;
        }
        let ok = staging(bundle).is_ok_and(|d| std::fs::create_dir_all(&d).is_ok());
        clear(bundle);
        ok
    }

    /// Beside the app, so putting the new one in place is a rename.
    fn staging(bundle: &Path) -> Result<PathBuf> {
        Ok(bundle.parent().ok_or_else(|| anyhow!("no install folder"))?.join(".Anora-update"))
    }

    /// Removes what an earlier update left, the version before this one included.
    fn clear(bundle: &Path) {
        if let Ok(d) = staging(bundle) {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    fn run(program: &str, args: &[&std::ffi::OsStr]) -> Result<String> {
        let out = Command::new(program).args(args).stdin(Stdio::null()).output().with_context(|| format!("{program} didn't start"))?;
        if !out.status.success() {
            bail!("{program}: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// Copies the app out of the disk image and checks it's Anora `version`, whole.
    pub fn stage(image: &Path, bundle: &Path, version: &str) -> Result<PathBuf> {
        clear(bundle);
        let dir = staging(bundle)?;
        std::fs::create_dir_all(&dir).context("couldn't write beside Anora")?;
        let mount = std::env::temp_dir().join(format!("Anora-update-{}", std::process::id()));
        std::fs::create_dir_all(&mount)?;
        run("/usr/bin/hdiutil", &["attach".as_ref(), "-nobrowse".as_ref(), "-readonly".as_ref(), "-noautoopen".as_ref(), "-mountpoint".as_ref(), mount.as_os_str(), image.as_os_str()])?;
        let app = dir.join("Anora.app");
        let copied = run("/usr/bin/ditto", &[mount.join("Anora.app").as_os_str(), app.as_os_str()]);
        if let Err(e) = run("/usr/bin/hdiutil", &["detach".as_ref(), "-force".as_ref(), mount.as_os_str()]) {
            log::info!("update image still mounted: {e:#}");
        }
        let _ = std::fs::remove_dir(&mount);
        let checked = copied.and_then(|_| check(&app, version));
        if let Err(e) = checked {
            clear(bundle);
            return Err(e);
        }
        Ok(app)
    }

    fn check(app: &Path, version: &str) -> Result<()> {
        run("/usr/bin/codesign", &["--verify".as_ref(), "--deep".as_ref(), "--strict".as_ref(), app.as_os_str()]).context("the new app is damaged")?;
        let plist = app.join("Contents/Info.plist");
        let value = |key: &str| run("/usr/bin/plutil", &["-extract".as_ref(), key.as_ref(), "raw".as_ref(), "-o".as_ref(), "-".as_ref(), plist.as_os_str()]);
        let (id, found) = (value("CFBundleIdentifier")?, value("CFBundleShortVersionString")?);
        if id != BUNDLE_ID || found != version {
            bail!("the download holds {id} {found}, not Anora {version}");
        }
        Ok(())
    }

    /// The running app moves aside and the new one takes its name; the old
    /// one comes back if that fails.
    pub fn swap(staged: &Path, bundle: &Path) -> Result<()> {
        let old = staged.with_file_name("Anora-old.app");
        std::fs::rename(bundle, &old).context("couldn't move the old version aside")?;
        if let Err(e) = std::fs::rename(staged, bundle) {
            let _ = std::fs::rename(&old, bundle);
            return Err(e).context("couldn't put the new version in place");
        }
        Ok(())
    }

    /// Opens the app once this process is gone (a minute at most). The old
    /// version is removed when the new one next looks for updates.
    pub fn relaunch(bundle: &Path) -> Result<()> {
        Command::new("/bin/sh")
            .arg("-c")
            .arg("n=0; while kill -0 \"$1\" 2>/dev/null && [ $n -lt 300 ]; do sleep 0.2; n=$((n+1)); done; exec /usr/bin/open \"$2\"")
            .arg("anora-relaunch")
            .arg(std::process::id().to_string())
            .arg(bundle)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("couldn't start Anora again")?;
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn finds_the_bundle() {
            assert_eq!(bundle_of(Path::new("/Applications/Anora.app/Contents/MacOS/anora")), Some("/Applications/Anora.app".into()));
            assert_eq!(bundle_of(Path::new("/src/anora/target/release/anora")), None);
        }

        #[test]
        fn swaps_and_keeps_the_old_one_on_failure() {
            let dir = std::env::temp_dir().join(format!("anora-swap-test-{}", std::process::id()));
            let (bundle, staged) = (dir.join("Anora.app"), dir.join(".Anora-update/Anora.app"));
            std::fs::create_dir_all(&bundle).unwrap();
            std::fs::create_dir_all(&staged).unwrap();
            std::fs::write(bundle.join("v"), "old").unwrap();
            std::fs::write(staged.join("v"), "new").unwrap();
            swap(&staged, &bundle).unwrap();
            assert_eq!(std::fs::read_to_string(bundle.join("v")).unwrap(), "new");
            // Nothing staged any more: the app in place stays.
            std::fs::remove_dir_all(staged.with_file_name("Anora-old.app")).unwrap();
            assert!(swap(&staged, &bundle).is_err());
            assert_eq!(std::fs::read_to_string(bundle.join("v")).unwrap(), "new");
            assert!(replaceable(&bundle) && !dir.join(".Anora-update").exists());
            std::fs::remove_dir_all(&dir).unwrap();
        }

        /// ANORA_TEST_DMG=…/Anora-1.13.1-macos-universal.dmg ANORA_TEST_VERSION=1.13.1
        #[test]
        #[ignore = "needs a release's disk image"]
        fn stages_a_release() {
            let image = PathBuf::from(std::env::var("ANORA_TEST_DMG").unwrap());
            let version = std::env::var("ANORA_TEST_VERSION").unwrap();
            let dir = std::env::temp_dir().join(format!("anora-stage-test-{}", std::process::id()));
            let bundle = dir.join("Anora.app");
            std::fs::create_dir_all(&bundle).unwrap();
            assert!(stage(&image, &bundle, "0.0.1").is_err(), "another version is refused");
            let staged = stage(&image, &bundle, &version).unwrap();
            swap(&staged, &bundle).unwrap();
            check(&bundle, &version).unwrap();
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_installer, newer};

    #[test]
    fn picks_this_systems_file() {
        let files = ["Anora-1.13.1-x86_64.AppImage", "Anora-1.13.1-macos-universal.dmg", "Anora-Setup-1.13.1.exe", "anora_1.13.1_amd64.deb"];
        let want = if cfg!(target_os = "macos") { "Anora-1.13.1-macos-universal.dmg" } else { "Anora-Setup-1.13.1.exe" };
        assert_eq!(files.into_iter().filter(|f| is_installer(f)).collect::<Vec<_>>(), [want]);
    }

    #[test]
    fn versions() {
        assert!(newer("v1.0.9", "1.0.8"));
        assert!(newer("1.0.10", "1.0.9"));
        assert!(newer("v2.0.0", "1.9.9"));
        assert!(!newer("v1.0.8", "1.0.8"));
        assert!(!newer("v1.0.7", "1.0.8"));
        assert!(!newer("garbage", "1.0.8"));
    }
}
