//! Self-update via `tauri-plugin-updater`.
//!
//! Every install (DMG or Homebrew cask, which declares `auto_updates true`)
//! updates itself from `latest.json` on the latest GitHub release. The
//! artifact is signed with the updater key; the plugin verifies it against
//! the `pubkey` in `tauri.conf.json` before replacing the bundle.

use serde::Serialize;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

/// How often the background loop asks GitHub for `latest.json`.
const CHECK_INTERVAL: Duration = Duration::from_secs(4 * 60 * 60);
/// First check waits for startup work (auth, first PR poll) to settle.
const STARTUP_DELAY: Duration = Duration::from_secs(30);
/// Fallback when an in-place install fails (e.g. app run from the DMG).
pub const RELEASES_URL: &str = "https://github.com/pronto-notify/pronto-native/releases/latest";
const STATUS_EVENT: &str = "update-status";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhase {
    UpToDate,
    Available,
    Installing,
    Failed,
}

/// Snapshot sent to the frontend (footer indicator + Settings → Updates).
#[derive(Debug, Clone, Serialize)]
pub struct UpdateStatus {
    pub phase: UpdatePhase,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub error: Option<String>,
    pub checked_at: String,
}

#[derive(Default)]
pub struct UpdaterState {
    status: Mutex<Option<UpdateStatus>>,
    announced_version: Mutex<Option<String>>,
    /// Version whose *silent* install failed; never retried silently.
    failed_silent_version: Mutex<Option<String>>,
    /// Set while a download/install runs: one installer at a time.
    installing: AtomicBool,
}

/// RAII claim on `UpdaterState::installing`.
struct InstallGuard<'a>(&'a AtomicBool);

impl<'a> InstallGuard<'a> {
    fn acquire(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self(flag))
    }
}

impl Drop for InstallGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// What to do once a check finds a newer version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateAction {
    /// Download, install and relaunch without asking.
    InstallSilently,
    /// Show the footer indicator (and a one-time banner); user clicks to install.
    Notify,
}

/// Everything that must allow a silent (unasked) install.
#[derive(Debug, Clone, Copy)]
pub struct SilentInstallGate {
    pub auto_update_enabled: bool,
    /// Without it the plugin falls back to an admin-password prompt, which
    /// must never appear unprompted.
    pub install_location_writable: bool,
    /// A relaunch would yank the panel away mid-use.
    pub popup_visible: bool,
    /// Retrying a failed silent install every 4h just flip-flops the UI.
    pub failed_before: bool,
}

pub fn decide_action(gate: SilentInstallGate) -> UpdateAction {
    let allowed = gate.auto_update_enabled
        && gate.install_location_writable
        && !gate.popup_visible
        && !gate.failed_before;
    if allowed {
        UpdateAction::InstallSilently
    } else {
        UpdateAction::Notify
    }
}

/// The plugin moves the bundle directory itself (`rename(bundle, tmp)`),
/// which needs write access to the bundle, not just its parent: a
/// root-owned `Pronto.app` in a writable `/Applications` still prompts.
pub fn bundle_replaceable_by(owner_uid: u32, mode: u32, our_uid: u32) -> bool {
    owner_uid == our_uid && mode & 0o200 != 0
}

/// Banner once per announced version, not on every 4-hourly check.
pub fn should_announce(previously_announced: Option<&str>, latest: &str) -> bool {
    previously_announced != Some(latest)
}

/// `…/Pronto.app/Contents/MacOS/Pronto` → `…/Pronto.app`.
pub fn bundle_path_from_exe(exe: &Path) -> Option<PathBuf> {
    let bundle = exe.parent()?.parent()?.parent()?;
    let is_app = bundle.extension().is_some_and(|ext| ext == "app");
    is_app.then(|| bundle.to_path_buf())
}

/// Can we replace the bundle without admin rights? Probes the parent
/// folder (usually `/Applications`) with a temp file, whose owner is also
/// our uid, then checks the bundle itself.
fn install_location_writable() -> bool {
    let Some(bundle) = std::env::current_exe()
        .ok()
        .and_then(|exe| bundle_path_from_exe(&exe))
    else {
        return false;
    };
    let Some(parent) = bundle.parent() else {
        return false;
    };
    let probe = parent.join(format!(".pronto-update-probe-{}", std::process::id()));
    let our_uid = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .and_then(|file| file.metadata())
    {
        Ok(meta) => meta.uid(),
        Err(_) => return false,
    };
    let _ = std::fs::remove_file(&probe);
    std::fs::metadata(&bundle)
        .map(|meta| bundle_replaceable_by(meta.uid(), meta.mode(), our_uid))
        .unwrap_or(false)
}

fn running_from_bundle() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| bundle_path_from_exe(&exe))
        .is_some()
}

fn popup_visible(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

fn auto_update_enabled(app: &AppHandle) -> bool {
    app.try_state::<crate::AppState>()
        .map(|s| s.settings.lock().unwrap().auto_update_enabled)
        .unwrap_or(true)
}

fn current_version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

fn publish(app: &AppHandle, status: UpdateStatus) -> UpdateStatus {
    if let Some(state) = app.try_state::<UpdaterState>() {
        *state.status.lock().unwrap() = Some(status.clone());
    }
    let _ = app.emit(STATUS_EVENT, status.clone());
    status
}

fn status(
    app: &AppHandle,
    phase: UpdatePhase,
    latest: Option<String>,
    error: Option<String>,
) -> UpdateStatus {
    UpdateStatus {
        phase,
        current_version: current_version(app),
        latest_version: latest,
        error,
        checked_at: chrono::Utc::now().to_rfc3339(),
    }
}

async fn fetch_update(app: &AppHandle) -> Result<Option<Update>, String> {
    let updater = app
        .updater()
        .map_err(|e| format!("updater unavailable: {e}"))?;
    updater
        .check()
        .await
        .map_err(|e| format!("update check failed: {e}"))
}

fn current_status(app: &AppHandle) -> Option<UpdateStatus> {
    app.try_state::<UpdaterState>()
        .and_then(|s| s.status.lock().unwrap().clone())
}

fn installing_status(app: &AppHandle) -> UpdateStatus {
    current_status(app)
        .filter(|s| s.phase == UpdatePhase::Installing)
        .unwrap_or_else(|| status(app, UpdatePhase::Installing, None, None))
}

/// Download, verify, replace the bundle and relaunch. Only returns when it
/// did not restart: another install running, the popup opened during a
/// silent download, or a failure.
async fn install(app: &AppHandle, update: Update, user_initiated: bool) -> UpdateStatus {
    let Some(state) = app.try_state::<UpdaterState>() else {
        return status(
            app,
            UpdatePhase::Failed,
            None,
            Some("updater not ready".into()),
        );
    };
    let Some(_guard) = InstallGuard::acquire(&state.installing) else {
        return installing_status(app);
    };
    let latest = Some(update.version.clone());
    publish(
        app,
        status(app, UpdatePhase::Installing, latest.clone(), None),
    );

    let result = match update.download(|_, _| {}, || {}).await {
        Ok(bytes) if !user_initiated && popup_visible(app) => {
            // Opened mid-download: don't relaunch under the user. Bytes are
            // dropped; the next check (or a click) downloads again.
            let _ = bytes;
            return publish(app, status(app, UpdatePhase::Available, latest, None));
        }
        Ok(bytes) => update.install(bytes),
        Err(e) => Err(e),
    };
    match result {
        Ok(()) => app.restart(),
        Err(e) => {
            eprintln!("[updater] install of {latest:?} failed: {e}");
            if !user_initiated {
                *state.failed_silent_version.lock().unwrap() = latest.clone();
                announce_once(app, &update.version);
            }
            let message = format!("Couldn't install the update automatically: {e}");
            publish(app, status(app, UpdatePhase::Failed, latest, Some(message)))
        }
    }
}

fn announce_once(app: &AppHandle, version: &str) {
    let Some(state) = app.try_state::<UpdaterState>() else {
        return;
    };
    let mut announced = state.announced_version.lock().unwrap();
    if should_announce(announced.as_deref(), version) {
        crate::show_tray_notification(
            app,
            "update",
            "attention",
            "Update available",
            &format!("Pronto {version} is ready to install"),
            crate::notification::NotifyClick::open_popup(),
        );
        *announced = Some(version.to_string());
    }
}

fn install_in_progress(app: &AppHandle) -> bool {
    app.try_state::<UpdaterState>()
        .is_some_and(|s| s.installing.load(Ordering::Acquire))
}

fn silent_install_failed_for(app: &AppHandle, version: &str) -> bool {
    app.try_state::<UpdaterState>()
        .is_some_and(|s| s.failed_silent_version.lock().unwrap().as_deref() == Some(version))
}

/// One check. Background checks may install silently and announce with a
/// banner; user-initiated checks ("Check now") only report.
async fn run_check(app: &AppHandle, user_initiated: bool) -> UpdateStatus {
    // Never overwrite `installing` with a fresh check result.
    if install_in_progress(app) {
        return installing_status(app);
    }
    let update = match fetch_update(app).await {
        Ok(update) => update,
        Err(e) => {
            eprintln!("[updater] {e}");
            let failed = status(app, UpdatePhase::Failed, None, Some(e));
            // A transient background failure must not hide an "available"
            // indicator from an earlier check; only report it when asked.
            return if user_initiated {
                publish(app, failed)
            } else {
                failed
            };
        }
    };
    if install_in_progress(app) {
        return installing_status(app);
    }
    let Some(update) = update else {
        return publish(app, status(app, UpdatePhase::UpToDate, None, None));
    };

    let action = decide_action(SilentInstallGate {
        auto_update_enabled: !user_initiated && auto_update_enabled(app),
        install_location_writable: install_location_writable(),
        popup_visible: popup_visible(app),
        failed_before: silent_install_failed_for(app, &update.version),
    });
    match action {
        UpdateAction::InstallSilently => install(app, update, false).await,
        UpdateAction::Notify => {
            if !user_initiated {
                announce_once(app, &update.version);
            }
            let latest = Some(update.version.clone());
            publish(app, status(app, UpdatePhase::Available, latest, None))
        }
    }
}

/// Background loop. Disabled in debug builds: a dev binary in `target/`
/// is not an installed bundle and must never be replaced.
pub async fn poll_updates(app: AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    tokio::time::sleep(STARTUP_DELAY).await;
    loop {
        run_check(&app, false).await;
        tokio::time::sleep(CHECK_INTERVAL).await;
    }
}

#[tauri::command]
pub fn get_update_status(app: AppHandle) -> Option<UpdateStatus> {
    current_status(&app)
}

/// Settings → "Check now". Never installs on its own: the user is looking.
#[tauri::command]
pub async fn check_update_now(app: AppHandle) -> UpdateStatus {
    run_check(&app, true).await
}

/// Footer indicator / Settings → "Install & restart". User-initiated, so the
/// plugin's admin-password fallback for non-writable locations is acceptable.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    // A dev binary in `target/` is not a bundle; the plugin would replace
    // the build directory.
    if !running_from_bundle() {
        return Err("Updates only install into an app bundle (not in dev builds)".into());
    }
    if install_in_progress(&app) {
        return Ok(());
    }
    let update = match fetch_update(&app).await {
        Ok(update) => update,
        Err(e) => {
            publish(
                &app,
                status(&app, UpdatePhase::Failed, None, Some(e.clone())),
            );
            return Err(e);
        }
    };
    match update {
        Some(update) => {
            let outcome = install(&app, update, true).await;
            match outcome.phase {
                UpdatePhase::Installing => Ok(()),
                _ => Err(outcome
                    .error
                    .unwrap_or_else(|| "install failed".to_string())),
            }
        }
        None => {
            publish(&app, status(&app, UpdatePhase::UpToDate, None, None));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed() -> SilentInstallGate {
        SilentInstallGate {
            auto_update_enabled: true,
            install_location_writable: true,
            popup_visible: false,
            failed_before: false,
        }
    }

    #[test]
    fn installs_silently_only_when_every_gate_allows() {
        assert_eq!(decide_action(allowed()), UpdateAction::InstallSilently);
    }

    #[test]
    fn notifies_when_auto_update_disabled() {
        let gate = SilentInstallGate {
            auto_update_enabled: false,
            ..allowed()
        };
        assert_eq!(decide_action(gate), UpdateAction::Notify);
    }

    #[test]
    fn notifies_when_install_location_not_writable() {
        let gate = SilentInstallGate {
            install_location_writable: false,
            ..allowed()
        };
        assert_eq!(decide_action(gate), UpdateAction::Notify);
    }

    #[test]
    fn notifies_when_popup_is_visible() {
        let gate = SilentInstallGate {
            popup_visible: true,
            ..allowed()
        };
        assert_eq!(decide_action(gate), UpdateAction::Notify);
    }

    #[test]
    fn notifies_instead_of_retrying_a_version_whose_silent_install_failed() {
        let gate = SilentInstallGate {
            failed_before: true,
            ..allowed()
        };
        assert_eq!(decide_action(gate), UpdateAction::Notify);
    }

    #[test]
    fn bundle_is_replaceable_when_owned_by_us_with_owner_write() {
        assert!(bundle_replaceable_by(501, 0o755, 501));
    }

    #[test]
    fn bundle_is_not_replaceable_when_owned_by_root() {
        assert!(!bundle_replaceable_by(0, 0o755, 501));
    }

    #[test]
    fn bundle_is_not_replaceable_without_owner_write_bit() {
        assert!(!bundle_replaceable_by(501, 0o555, 501));
    }

    #[test]
    fn announces_a_version_never_announced() {
        assert!(should_announce(None, "0.12.0"));
    }

    #[test]
    fn announces_a_newer_version_than_last_announced() {
        assert!(should_announce(Some("0.12.0"), "0.13.0"));
    }

    #[test]
    fn does_not_reannounce_the_same_version() {
        assert!(!should_announce(Some("0.12.0"), "0.12.0"));
    }

    #[test]
    fn bundle_path_resolves_from_executable() {
        let exe = Path::new("/Applications/Pronto.app/Contents/MacOS/Pronto");
        assert_eq!(
            bundle_path_from_exe(exe),
            Some(PathBuf::from("/Applications/Pronto.app"))
        );
    }

    #[test]
    fn bundle_path_is_none_outside_an_app_bundle() {
        let exe = Path::new("/Users/me/pronto/target/debug/pronto");
        assert_eq!(bundle_path_from_exe(exe), None);
    }

    #[test]
    fn install_guard_admits_one_installer_at_a_time() {
        let flag = AtomicBool::new(false);
        let first = InstallGuard::acquire(&flag);
        assert!(first.is_some());
        assert!(InstallGuard::acquire(&flag).is_none());
        drop(first);
        assert!(InstallGuard::acquire(&flag).is_some());
    }
}
