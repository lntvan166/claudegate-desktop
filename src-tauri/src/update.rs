//! Checking GitHub Releases for a newer app, and installing it.
//!
//! The updater replaces a macOS `.app` or a Linux AppImage in place. A `.deb` install (the running
//! binary is one dpkg's `claude-gate` package owns, on amd64) is updated by downloading the new
//! `.deb`, verifying it against the updater's key and running `pkexec apt-get install` on it
//! (`deb_update`). Any other Linux copy (a hand-copied binary, another distro) gets a command to
//! copy. Updating the app writes no shared ClaudeGate state, so read-only mode does not apply.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::UpdaterExt;

use crate::deb_update::{self, RELEASES};

/// Progress of an install, for the Update chip: `{ "stage": "downloading" | "password" | "installing" }`.
pub const PROGRESS_EVENT: &str = "claudegate://update-progress";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallKind {
    /// tauri-plugin-updater replaces the install (macOS, AppImage).
    Updater,
    /// The app downloads, verifies and installs the `.deb` through pkexec.
    Deb,
    /// The app cannot install it; the user runs `command`.
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateView {
    pub version: String,
    pub current: String,
    pub notes: Option<String>,
    /// "Install and restart" works here (`install_kind` is not `manual`).
    pub can_install: bool,
    pub install_kind: InstallKind,
    /// On Linux outside an AppImage: a shell command that downloads and installs the new `.deb`.
    /// The only way for `manual`; a fallback for `deb`.
    pub command: Option<String>,
}

/// Whether the updater can replace this install. On Linux only an AppImage can be, and the
/// AppImage runtime marks itself with `$APPIMAGE`.
pub fn self_updates(linux: bool, appimage: Option<&str>) -> bool {
    !linux || appimage.is_some_and(|p| !p.is_empty())
}

pub fn install_kind(self_updates: bool, deb_install: bool) -> InstallKind {
    if self_updates {
        InstallKind::Updater
    } else if deb_install {
        InstallKind::Deb
    } else {
        InstallKind::Manual
    }
}

/// The command that installs `version`'s `.deb` from the release.
pub fn deb_command(version: &str) -> String {
    let file = format!("ClaudeGate_{version}_amd64.deb");
    format!("curl -fL -o ~/Downloads/{file} {RELEASES}/v{version}/{file} && pkexec apt install -y ~/Downloads/{file}")
}

pub fn view(version: &str, current: &str, notes: Option<String>, kind: InstallKind) -> UpdateView {
    UpdateView {
        version: version.to_string(),
        current: current.to_string(),
        notes: notes.filter(|n| !n.trim().is_empty()),
        can_install: kind != InstallKind::Manual,
        install_kind: kind,
        // Only a validated version goes into a command meant for a shell.
        command: (kind != InstallKind::Updater && deb_update::valid_version(version).is_ok()).then(|| deb_command(version)),
    }
}

fn this_install_self_updates() -> bool {
    self_updates(cfg!(target_os = "linux"), std::env::var("APPIMAGE").ok().as_deref())
}

/// The running binary is the `.deb`'s (see `deb_update::is_deb_install`).
pub(crate) fn this_install_is_deb() -> bool {
    // The path Tauri cached and canonicalised at startup, the one `restart` relaunches.
    let exe = tauri::utils::platform::current_exe().ok();
    let list = deb_update::DPKG_LISTS.iter().find_map(|p| std::fs::read_to_string(p).ok());
    deb_update::is_deb_install(
        cfg!(target_os = "linux"),
        std::env::var("APPIMAGE").ok().as_deref(),
        std::env::consts::ARCH,
        exe.as_deref(),
        list.as_deref(),
    )
}

fn this_install_kind() -> InstallKind {
    install_kind(this_install_self_updates(), this_install_is_deb())
}

/// The newer release, if there is one. `None` when this is the latest.
#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<Option<UpdateView>, String> {
    let update = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())?;
    Ok(update.map(|u| view(&u.version, &u.current_version, u.body.clone(), this_install_kind())))
}

pub(crate) static INSTALLING: AtomicBool = AtomicBool::new(false);

/// Download, verify the signature, install, and restart. Refused where the app cannot install.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    let kind = this_install_kind();
    if kind == InstallKind::Manual {
        return Err("This copy of the app can't update itself; run the command shown to update it.".into());
    }
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return Err("An update is already being installed.".into());
    }
    let result = install(&app, kind).await;
    INSTALLING.store(false, Ordering::SeqCst);
    result?;
    app.restart()
}

async fn install(app: &AppHandle, kind: InstallKind) -> Result<(), String> {
    let update = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("You already have the latest version.")?;
    match kind {
        InstallKind::Updater => update.download_and_install(|_, _| {}, || {}).await.map_err(|e| e.to_string()),
        InstallKind::Deb => install_deb(app, &update.version).await,
        InstallKind::Manual => Err("This copy of the app can't update itself.".into()),
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn progress(app: &AppHandle, stage: &str) {
    let _ = app.emit(PROGRESS_EVENT, serde_json::json!({ "stage": stage }));
}

/// The updater's public key, as configured in `tauri.conf.json` (`plugins.updater.pubkey`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn updater_pubkey(app: &AppHandle) -> Result<String, String> {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("pubkey"))
        .and_then(|k| k.as_str())
        .map(str::to_string)
        .ok_or_else(|| "The updater public key is missing from the app's configuration.".into())
}

#[cfg(not(target_os = "linux"))]
async fn install_deb(_app: &AppHandle, _version: &str) -> Result<(), String> {
    Err("A .deb update only applies on Linux.".into())
}

/// `version` comes from the updater's own check of `latest.json`, never from the webview.
#[cfg(target_os = "linux")]
async fn install_deb(app: &AppHandle, version: &str) -> Result<(), String> {
    use deb_update::*;

    let version = valid_version(version)?.to_string();
    let pubkey = updater_pubkey(app)?;
    let canon = |p: &std::path::Path| std::fs::canonicalize(p).ok();
    let pkexec = pick_root_tool("pkexec", &canon, &root_tool)
        .ok_or("pkexec was not found in /usr/bin, /bin, /usr/sbin or /sbin, so the app can't ask for your password. Copy the command instead.")?;
    let apt_get = pick_root_tool("apt-get", &canon, &root_tool)
        .ok_or("apt-get was not found in /usr/bin, /bin, /usr/sbin or /sbin. Copy the command instead.")?;
    let dpkg_query = pick_root_tool("dpkg-query", &canon, &root_tool)
        .ok_or("dpkg-query was not found in /usr/bin, /bin, /usr/sbin or /sbin. Copy the command instead.")?;

    progress(app, "downloading");
    let (deb_url, sig_url) = deb_urls(&version);
    let sig = download(&sig_url, MAX_SIG_BYTES).await?;
    let sig = String::from_utf8(sig).map_err(|_| "The update signature is not text.".to_string())?;
    let bytes = download(&deb_url, MAX_DEB_BYTES).await?;
    verify_deb(&bytes, &sig, &pubkey, &version)?;

    let bases = download_bases(std::env::var_os("XDG_RUNTIME_DIR").as_deref(), dirs::cache_dir().as_deref());
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let base = crate::update_temp::checked_base(&bases, crate::update_temp::uid())?;
        // Dropping `dir` removes it and the package, whatever happens below.
        let dir = crate::update_temp::PrivateDir::create(&base)?;
        let file = dir.write_new(&deb_name(&version), &bytes)?;
        drop(bytes);
        // Verify what is on disk, right before handing it to root.
        let on_disk = std::fs::read(&file).map_err(|e| format!("Could not read back {}: {e}", file.display()))?;
        verify_deb(&on_disk, &sig, &pubkey, &version)?;
        progress(&app2, "password");
        run_pkexec(&pkexec, &pkexec_args(&apt_get, &file), || progress(&app2, "installing"))?;
        drop(dir);
        // apt said yes; restart only into the version that was verified.
        installed_matches(&dpkg_version(&dpkg_query)?, &version)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// GET `url` over HTTPS with the updater's HTTP stack (reqwest + rustls), at most `max` bytes.
#[cfg(target_os = "linux")]
async fn download(url: &str, max: u64) -> Result<Vec<u8>, String> {
    use std::time::Duration;
    // The updater installs this provider before its first request; do the same in case it has not.
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    let client = reqwest::Client::builder()
        .user_agent(concat!("claudegate-desktop/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let mut resp = client.get(url).send().await.map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Download failed: {} ({url})", resp.status()));
    }
    if resp.content_length().is_some_and(|n| n > max) {
        return Err(format!("Download refused: {url} is larger than expected."));
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("Download failed: {e}"))? {
        if out.len() as u64 + chunk.len() as u64 > max {
            return Err(format!("Download refused: {url} is larger than expected."));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_appimage_self_updates_on_linux() {
        assert!(!self_updates(true, None));
        assert!(!self_updates(true, Some("")));
        assert!(self_updates(true, Some("/home/u/ClaudeGate.AppImage")));
        assert!(self_updates(false, None));
    }

    #[test]
    fn install_kind_prefers_the_updater_then_the_deb() {
        assert_eq!(install_kind(true, true), InstallKind::Updater);
        assert_eq!(install_kind(false, true), InstallKind::Deb);
        assert_eq!(install_kind(false, false), InstallKind::Manual);
    }

    const CMD: &str = "curl -fL -o ~/Downloads/ClaudeGate_0.3.0_amd64.deb \
                       https://github.com/lntvan166/claudegate-desktop/releases/download/v0.3.0/ClaudeGate_0.3.0_amd64.deb \
                       && pkexec apt install -y ~/Downloads/ClaudeGate_0.3.0_amd64.deb";

    #[test]
    fn a_manual_install_gets_a_command_not_a_button() {
        let v = view("0.3.0", "0.2.0", Some("  ".into()), InstallKind::Manual);
        assert_eq!(v.notes, None);
        assert!(!v.can_install);
        assert_eq!(v.command.as_deref(), Some(CMD));
    }

    #[test]
    fn a_deb_install_gets_the_button_and_keeps_the_command() {
        let v = view("0.3.0", "0.2.0", None, InstallKind::Deb);
        assert!(v.can_install);
        assert_eq!(v.install_kind, InstallKind::Deb);
        assert_eq!(v.command.as_deref(), Some(CMD));
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!(json["installKind"], "deb");
        assert_eq!(json["canInstall"], true);
    }

    #[test]
    fn the_updater_needs_no_command() {
        let mac = view("0.3.0", "0.2.0", Some("Fixes".into()), InstallKind::Updater);
        assert_eq!(mac.command, None);
        assert!(mac.can_install);
        assert_eq!(mac.notes.as_deref(), Some("Fixes"));
        assert_eq!(serde_json::to_value(&mac).unwrap()["installKind"], "updater");
    }

    #[test]
    fn a_strange_version_gets_no_shell_command() {
        assert_eq!(view("0.3.0;rm -rf ~", "0.2.0", None, InstallKind::Manual).command, None);
    }
}
