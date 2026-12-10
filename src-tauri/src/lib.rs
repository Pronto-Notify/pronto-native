pub mod auth;
pub mod github;
pub mod updater;
#[cfg(target_os = "macos")]
pub mod macos_notify;
pub mod notification;
pub mod org_access;
pub mod tray;
pub mod types;

pub use types::*;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use tauri::{Emitter, Manager};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

// Module-level functions for ProntoPanel ObjC class overrides.
// Defined here (not inside a block) so Rust gives them higher-ranked
// lifetime bounds required by objc2's MethodImplementation trait.
#[cfg(target_os = "macos")]
extern "C-unwind" fn pronto_panel_can_become_key(
    _this: &objc2::runtime::AnyObject,
    _sel: objc2::runtime::Sel,
) -> objc2::runtime::Bool {
    objc2::runtime::Bool::YES
}

fn load_settings(path: &PathBuf) -> Settings {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_settings(path: &PathBuf, settings: &Settings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

fn settings_path(app: &tauri::AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .expect("no app data dir")
        .join("settings.json")
}

pub struct AppState {
    pub cached_prs: Mutex<Option<github::FetchResult>>,
    pub seen_prs: Mutex<HashMap<String, String>>,
    pub cached_token: Mutex<Option<String>>,
    pub settings: Mutex<Settings>,
    pub last_workflow_status: Mutex<Option<github::WorkflowStatus>>,
    pub notified_prs: Mutex<HashSet<String>>,
    pub http_client: reqwest::Client,
    pub last_tray_attention: Mutex<Option<bool>>,
    pub viewer_login: Mutex<String>,
    pub viewer_avatar_url: Mutex<String>,
    pub pending_notifications: Mutex<Vec<NotifyData>>,
    pub notify_close_tx: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    /// What a click on the open custom banner does (see `notification_clicked`).
    pub notify_click: Mutex<Option<notification::NotifyClick>>,
    pub cached_releases: Mutex<Option<Vec<github::Release>>>,
    /// Last-known tray icon frame per screen index, in AppKit logical points
    /// (bottom-left origin). Populated whenever a positioning lookup succeeds;
    /// used as a fallback when a later lookup misses (e.g. notification fires
    /// before macOS has the per-screen status-bar window enumerable).
    pub tray_frame_cache: Mutex<HashMap<usize, (f64, f64, f64, f64)>>,
    pub last_request_prs: Mutex<HashMap<String, github::ReviewRequestPr>>,
}

fn get_token(state: &AppState) -> Result<String, String> {
    let cache = state.cached_token.lock().unwrap();
    if let Some(ref token) = *cache {
        return Ok(token.clone());
    }
    drop(cache);

    match auth::load_token() {
        Some(token) => {
            let mut cache = state.cached_token.lock().unwrap();
            *cache = Some(token.clone());
            Ok(token)
        }
        None => Err("not_authenticated".to_string()),
    }
}

fn send_attention_notification(
    app: &tauri::AppHandle,
    result: &github::FetchResult,
    send_native: bool,
) {
    let already_notified = app
        .try_state::<AppState>()
        .map(|state| state.notified_prs.lock().unwrap().clone())
        .unwrap_or_default();

    let info = match notification::build_attention_notification(result, &already_notified) {
        Some(info) => info,
        None => return,
    };

    // Mark these PRs as notified
    if let Some(state) = app.try_state::<AppState>() {
        let mut notified = state.notified_prs.lock().unwrap();
        for pr in result
            .open
            .iter()
            .chain(result.watched_open.iter())
            .chain(result.recently_merged.iter())
            .chain(result.watched_recently_merged.iter())
        {
            if result.attention_urls.contains(&pr.url) {
                notified.insert(pr.url.clone());
            }
        }
    }

    // Determine sound kind from the dominant element change
    let sound_kind = result
        .element_changes
        .values()
        .find(|c| c.checks_failed)
        .map(|c| c.sound_kind())
        .unwrap_or("attention");

    if send_native {
        macos_notify::send(&info);
    } else {
        show_tray_notification(
            app,
            "attention",
            sound_kind,
            &info.title,
            &info.body,
            notification::NotifyClick::from_info(&info),
        );
    }
}

fn send_review_request_notification(
    app: &tauri::AppHandle,
    new_prs: &[github::ReviewRequestPr],
    send_native: bool,
) {
    if new_prs.is_empty() {
        return;
    }
    let (title, body) = if new_prs.len() == 1 {
        (new_prs[0].title.clone(), "Review requested".to_string())
    } else {
        (
            format!("{} review requests", new_prs.len()),
            new_prs
                .iter()
                .map(|pr| pr.title.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        )
    };
    let info = notification::NotificationInfo {
        title,
        body,
        url: if new_prs.len() == 1 {
            Some(new_prs[0].url.clone())
        } else {
            None
        },
        attention_urls: vec![],
    };
    if send_native {
        macos_notify::send(&info);
    } else {
        show_tray_notification(
            app,
            "attention",
            "attention",
            &info.title,
            &info.body,
            notification::NotifyClick::from_info(&info),
        );
    }
}

pub(crate) fn set_tray_attention(app: &tauri::AppHandle, attention: bool) {
    if let Some(state) = app.try_state::<AppState>() {
        let mut last = state.last_tray_attention.lock().unwrap();
        // When not in attention mode, skip if nothing changed.
        // When in attention mode, always update to pick up dark/light mode changes.
        if !attention && *last == Some(false) {
            return;
        }
        *last = Some(attention);
    }
    tray::update_tray_icon(app, attention);
}

/// Build a lightweight snapshot of PR data for change detection.
/// Captures fields that affect frontend rendering (draft state, titles, counts, etc.)
/// so that any visible change triggers a `prs-updated` event.
fn pr_snapshot(result: &github::FetchResult) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    for pr in result
        .open
        .iter()
        .chain(result.watched_open.iter())
        .chain(result.recently_merged.iter())
        .chain(result.recently_closed.iter())
        .chain(result.watched_recently_merged.iter())
        .chain(result.watched_recently_closed.iter())
        .chain(result.review_requests.iter())
    {
        let unresolved = pr
            .review_threads
            .nodes
            .iter()
            .filter(|t| !t.is_resolved)
            .count();
        let resolved = pr
            .review_threads
            .nodes
            .iter()
            .filter(|t| t.is_resolved)
            .count();
        let thread_comments: i32 = pr
            .review_threads
            .nodes
            .iter()
            .map(|t| t.comments.total_count)
            .sum();
        let checks_state = pr
            .commits
            .nodes
            .last()
            .and_then(|c| c.commit.status_check_rollup.as_ref())
            .map(|s| s.state.as_str())
            .unwrap_or("");
        let _ = write!(
            s,
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}\n",
            pr.url,
            pr.state,
            pr.is_draft,
            pr.merged,
            pr.review_decision.as_deref().unwrap_or(""),
            pr.merge_queue_entry.is_some(),
            pr.reviews.total_count,
            pr.comments.total_count,
            unresolved,
            resolved,
            thread_comments,
        );
        let _ = write!(s, "{}:checks={}\n", pr.url, checks_state);
    }
    // Blocked orgs are part of what the popup shows: an approval must trigger a re-render.
    for issue in &result.org_access_issues {
        let org = issue.org.as_deref().unwrap_or("");
        let _ = writeln!(s, "access:{:?}:{org}", issue.kind);
    }
    s
}

fn process_result(
    app: &tauri::AppHandle,
    mut result: github::FetchResult,
    notify: bool,
) -> (github::FetchResult, bool) {
    let mut changed = true;
    if let Some(state) = app.try_state::<AppState>() {
        let (prev_attention, prev_pr_snapshot) = {
            let cache = state.cached_prs.lock().unwrap();
            let prev = cache.as_ref();
            (
                prev.map(|r| r.attention_urls.clone()).unwrap_or_default(),
                prev.map(|r| pr_snapshot(r)).unwrap_or_default(),
            )
        };

        {
            let mut seen = state.seen_prs.lock().unwrap();
            let settings = state.settings.lock().unwrap().clone();

            let mut viewer_became_known = false;
            if !result.viewer_login.is_empty() {
                let mut current = state.viewer_login.lock().unwrap();
                if current.is_empty() {
                    viewer_became_known = true;
                }
                *current = result.viewer_login.clone();
            }
            if !result.viewer_avatar_url.is_empty() {
                *state.viewer_avatar_url.lock().unwrap() = result.viewer_avatar_url.clone();
            }
            let viewer_login = state.viewer_login.lock().unwrap().clone();
            if viewer_became_known {
                tray::rebuild_tray_menu(app);
            }

            let (attention, element_changes) =
                tray::process_attention(&result, &mut seen, &settings, &viewer_login);
            result.attention_urls = attention;
            result.element_changes = element_changes;
        }

        // Drop entries from notified_prs that are no longer in attention so they
        // can trigger a fresh notification if they re-enter attention later.
        {
            let attention_set: HashSet<&str> =
                result.attention_urls.iter().map(|s| s.as_str()).collect();
            state
                .notified_prs
                .lock()
                .unwrap()
                .retain(|url| attention_set.contains(url.as_str()));
        }

        // Always show popup notifications; only send macOS native if enabled
        send_attention_notification(app, &result, notify);

        changed =
            result.attention_urls != prev_attention || pr_snapshot(&result) != prev_pr_snapshot;
        set_tray_attention(app, !result.attention_urls.is_empty());

        let mut cache = state.cached_prs.lock().unwrap();
        *cache = Some(result.clone());
    }

    // ── Review request diffing ────────────────────────────────────────────────
    if let Some(state) = app.try_state::<AppState>() {
        let mut last = state.last_request_prs.lock().unwrap();
        let current_urls: HashSet<String> =
            result.review_requests_raw.iter().map(|pr| pr.url.clone()).collect();

        // New arrivals — skip on very first poll (last is empty) to avoid startup spam
        let new_prs: Vec<github::ReviewRequestPr> = if !last.is_empty() {
            result
                .review_requests_raw
                .iter()
                .filter(|pr| !last.contains_key(&pr.url))
                .cloned()
                .collect()
        } else {
            vec![]
        };
        if !new_prs.is_empty() {
            send_review_request_notification(app, &new_prs, notify);
        }

        // Departed with a review → auto-watch
        let to_watch: Vec<String> = last
            .values()
            .filter(|pr| !current_urls.contains(&pr.url) && pr.viewer_latest_review.is_some())
            .map(|pr| pr.url.clone())
            .collect();

        if !to_watch.is_empty() {
            let mut settings = state.settings.lock().unwrap();
            for url in &to_watch {
                if !settings.watched_prs.contains(url) {
                    settings.watched_prs.push(url.clone());
                }
            }
            let updated = settings.clone();
            drop(settings);
            let _ = save_settings(&settings_path(app), &updated);
        }

        // Update last_request_prs for next poll
        *last = result
            .review_requests_raw
            .iter()
            .map(|pr| (pr.url.clone(), pr.clone()))
            .collect();
    }

    (result, changed)
}

#[tauri::command]
async fn check_auth(app: tauri::AppHandle) -> Result<bool, String> {
    let state = app.state::<AppState>();
    Ok(get_token(&state).is_ok())
}

#[tauri::command]
fn get_app_version(app: tauri::AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
fn check_version_update(app: tauri::AppHandle) -> bool {
    let current = app.package_info().version.to_string();
    let path = settings_path(&app);
    let mut settings = load_settings(&path);
    match &settings.last_seen_version {
        Some(v) if v == &current => false,
        None => {
            // First install — save version, no cue
            settings.last_seen_version = Some(current);
            let _ = save_settings(&path, &settings);
            false
        }
        Some(_) => {
            // Version changed — update and signal new
            settings.last_seen_version = Some(current);
            let _ = save_settings(&path, &settings);
            true
        }
    }
}

#[tauri::command]
fn fetch_releases(app: tauri::AppHandle) -> Vec<github::Release> {
    let state = app.state::<AppState>();
    let cache = state.cached_releases.lock().unwrap();
    cache.clone().unwrap_or_default()
}

#[tauri::command]
async fn start_login() -> Result<auth::DeviceCodeResponse, String> {
    auth::start_device_flow().await
}

#[tauri::command]
async fn poll_login(app: tauri::AppHandle, device_code: String) -> Result<bool, String> {
    match auth::poll_for_token(&device_code).await? {
        Some(token) => {
            auth::save_token(&token)?;
            let state = app.state::<AppState>();
            let mut cache = state.cached_token.lock().unwrap();
            *cache = Some(token);
            drop(cache);
            tray::rebuild_tray_menu(&app);
            Ok(true)
        }
        None => Ok(false),
    }
}

#[tauri::command]
async fn login_with_pat(app: tauri::AppHandle, token: String) -> Result<(), String> {
    auth::validate_token(&token).await?;
    auth::save_token(&token)?;
    let state = app.state::<AppState>();
    let mut cache = state.cached_token.lock().unwrap();
    *cache = Some(token);
    drop(cache);
    tray::rebuild_tray_menu(&app);
    Ok(())
}

#[tauri::command]
async fn logout(app: tauri::AppHandle) -> Result<(), String> {
    tray::perform_logout(&app);
    Ok(())
}

#[tauri::command]
fn get_settings(app: tauri::AppHandle) -> Settings {
    let state = app.state::<AppState>();
    let s = state.settings.lock().unwrap().clone();
    s
}

#[tauri::command]
fn update_settings(app: tauri::AppHandle, settings: Settings) -> Result<(), String> {
    let state = app.state::<AppState>();
    save_settings(&settings_path(&app), &settings)?;

    let toggle = settings.global_toggle_shortcut.clone();
    let reload = settings.global_reload_shortcut.clone();
    let watch = settings.global_watch_shortcut.clone();

    *state.settings.lock().unwrap() = settings;

    if let Err(e) = update_global_shortcuts(app.clone(), toggle, reload, watch) {
        eprintln!("[pronto] Failed to update global shortcuts: {}", e);
    }

    Ok(())
}

/// Snapshot of settings needed for a fetch + process cycle.
struct FetchSettings {
    notify: bool,
    merged_hours: u64,
    show_merged: bool,
    closed_hours: u64,
    show_closed: bool,
    show_requests: bool,
    hidden_orgs: Vec<String>,
    hidden_repos: Vec<String>,
    hidden_prs: Vec<HiddenPr>,
    ignored_labels: Vec<String>,
    watched_users: Vec<String>,
    watched_prs: Vec<String>,
    workflow_settings: Settings,
}

fn snapshot_fetch_settings(settings: &Settings) -> FetchSettings {
    FetchSettings {
        notify: settings.use_native_notifications,
        merged_hours: settings.merged_window_hours,
        show_merged: settings.show_recently_merged,
        closed_hours: settings.closed_window_hours,
        show_closed: settings.show_closed,
        show_requests: settings.show_requests,
        hidden_orgs: settings.hidden_orgs.clone(),
        hidden_repos: settings.hidden_repos.clone(),
        hidden_prs: settings.hidden_prs.clone(),
        ignored_labels: settings.ignored_labels.clone(),
        watched_users: settings.watched_users.clone(),
        watched_prs: settings.watched_prs.clone(),
        workflow_settings: Settings {
            workflow_monitor_enabled: settings.workflow_monitor_enabled,
            workflow_org: settings.workflow_org.clone(),
            workflow_repo: settings.workflow_repo.clone(),
            workflow_name: settings.workflow_name.clone(),
            ..Default::default()
        },
    }
}

/// Remove expired followed PRs from settings and persist to disk.
fn cleanup_expired_watched_prs(state: &AppState, app: &tauri::AppHandle, expired: &[String]) {
    if expired.is_empty() {
        return;
    }
    let mut settings = state.settings.lock().unwrap();
    settings.watched_prs.retain(|url| !expired.contains(url));
    let settings_to_save = settings.clone();
    drop(settings);
    let _ = save_settings(&settings_path(app), &settings_to_save);
}

/// Pure filter: given commented-PR candidates plus the user's current followed
/// and hidden URLs, returns the subset that should be newly auto-followed.
/// Drops empty strings, anything already followed, and anything explicitly
/// hidden by the user. Extracted so the dedup rules are unit-testable.
fn compute_new_auto_watches(
    candidates: &[String],
    existing: &[String],
    hidden: &[String],
) -> Vec<String> {
    let existing_set: HashSet<&str> = existing.iter().map(String::as_str).collect();
    let hidden_set: HashSet<&str> = hidden.iter().map(String::as_str).collect();
    candidates
        .iter()
        .filter(|u| {
            !u.is_empty() && !existing_set.contains(u.as_str()) && !hidden_set.contains(u.as_str())
        })
        .cloned()
        .collect()
}

/// Auto-watch PRs the viewer has commented on (issue #50).
/// Filters out PRs already followed and PRs the viewer has explicitly hidden,
/// then appends the rest to `settings.watched_prs`, persists, and emits
/// `prs-auto-watched` so the UI can highlight the newly tracked PRs.
fn auto_watch_commented_prs(state: &AppState, app: &tauri::AppHandle, candidates: &[String]) {
    if candidates.is_empty() {
        return;
    }
    let mut settings = state.settings.lock().unwrap();
    if !settings.auto_watch_commented_prs {
        return;
    }
    let hidden: Vec<String> = settings.hidden_prs.iter().map(|h| h.url.clone()).collect();
    let new_urls = compute_new_auto_watches(candidates, &settings.watched_prs, &hidden);
    if new_urls.is_empty() {
        return;
    }
    settings.watched_prs.extend(new_urls.clone());
    let settings_to_save = settings.clone();
    drop(settings);
    let _ = save_settings(&settings_path(app), &settings_to_save);
    let _ = app.emit("prs-auto-watched", new_urls);
}

fn filter_hidden_prs(
    mut result: github::FetchResult,
    hidden_prs: &[HiddenPr],
) -> github::FetchResult {
    if !hidden_prs.is_empty() {
        let hidden_urls: std::collections::HashSet<&str> =
            hidden_prs.iter().map(|h| h.url.as_str()).collect();
        result
            .open
            .retain(|pr| !hidden_urls.contains(pr.url.as_str()));
        result
            .recently_merged
            .retain(|pr| !hidden_urls.contains(pr.url.as_str()));
        result
            .recently_closed
            .retain(|pr| !hidden_urls.contains(pr.url.as_str()));
        result
            .watched_open
            .retain(|pr| !hidden_urls.contains(pr.url.as_str()));
        result
            .watched_recently_merged
            .retain(|pr| !hidden_urls.contains(pr.url.as_str()));
        result
            .watched_recently_closed
            .retain(|pr| !hidden_urls.contains(pr.url.as_str()));
    }
    result
}

#[tauri::command]
async fn fetch_all_prs(app: tauri::AppHandle) -> Result<github::FetchResult, String> {
    let state = app.state::<AppState>();
    let token = get_token(&state)?;
    let fs = {
        let s = state.settings.lock().unwrap();
        snapshot_fetch_settings(&s)
    };
    let mut result = github::fetch_all_prs(
        &state.http_client,
        &token,
        fs.merged_hours,
        fs.show_merged,
        fs.closed_hours,
        fs.show_closed,
        fs.show_requests,
        &fs.hidden_orgs,
        &fs.hidden_repos,
        &fs.ignored_labels,
        &fs.watched_users,
        &fs.watched_prs,
    )
    .await
    .map_err(|e| {
        let msg = e.to_string();
        if msg.starts_with("auth_expired") {
            let mut cache = state.cached_token.lock().unwrap();
            *cache = None;
            "auth_expired".to_string()
        } else {
            msg
        }
    })?;

    cleanup_expired_watched_prs(&state, &app, &result.expired_watched_prs);
    auto_watch_commented_prs(&state, &app, &result.commented_pr_urls);
    result = filter_hidden_prs(result, &fs.hidden_prs);

    let workflow =
        fetch_workflow_if_enabled(&state.http_client, &token, &fs.workflow_settings).await;
    result = with_workflow_access_issue(result, &workflow);
    if let Some(wf) = workflow.status {
        check_workflow_attention(&app, &wf, false);
        result.workflow_status = Some(wf);
    }

    Ok(process_result(&app, result, false).0)
}

#[tauri::command]
fn dismiss_pr(app: tauri::AppHandle, url: String) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };

    let (is_open, fingerprint, result_clone, viewer_login) = {
        let cache = state.cached_prs.lock().unwrap();
        let Some(result) = cache.as_ref() else { return };
        let is_open = result
            .open
            .iter()
            .chain(result.watched_open.iter())
            .any(|p| p.url == url);
        let pr_opt = result
            .open
            .iter()
            .chain(result.watched_open.iter())
            .chain(result.recently_merged.iter())
            .chain(result.watched_recently_merged.iter())
            .chain(result.recently_closed.iter())
            .chain(result.watched_recently_closed.iter())
            .find(|p| p.url == url);
        let Some(pr) = pr_opt else { return };
        let viewer_login = state.viewer_login.lock().unwrap().clone();
        (
            is_open,
            tray::attention_fingerprint(pr, &viewer_login),
            result.clone(),
            viewer_login,
        )
    };

    {
        let mut seen = state.seen_prs.lock().unwrap();
        if is_open {
            // For open PRs: update fingerprint so the current state is no longer "new"
            seen.insert(url.clone(), fingerprint);
        } else {
            // For merged/closed PRs: remove from seen so contains_key() returns false
            seen.remove(&url);
        }
        let settings = state.settings.lock().unwrap().clone();
        let has_attention =
            !tray::attention_urls(&result_clone, &seen, &settings, &viewer_login).is_empty();
        drop(seen);
        set_tray_attention(&app, has_attention);
    }

    {
        let mut notified = state.notified_prs.lock().unwrap();
        notified.remove(&url);
    }
}

fn check_workflow_attention(
    app: &tauri::AppHandle,
    new_status: &github::WorkflowStatus,
    notify: bool,
) -> bool {
    let Some(state) = app.try_state::<AppState>() else {
        return false;
    };
    let mut last = state.last_workflow_status.lock().unwrap();

    // If workflow is in_progress, don't notify and don't update last status
    // This allows us to detect conclusion changes even if in_progress occurs in between
    if new_status.conclusion == "unknown" {
        return false;
    }

    let changed = match last.as_ref() {
        Some(prev) => {
            // Only notify if the actual conclusion changed (not in_progress)
            // e.g., failure -> success or success -> failure
            prev.conclusion != new_status.conclusion && prev.conclusion != "unknown"
        }
        None => false,
    };

    if changed {
        let info = notification::build_workflow_notification(
            &new_status.repo,
            &new_status.workflow_name,
            &new_status.conclusion,
            Some(&new_status.html_url),
        );

        // Determine sound kind from workflow conclusion
        let sound_kind = if new_status.conclusion == "success" {
            "workflow_success"
        } else {
            "workflow_failure"
        };

        if notify {
            macos_notify::send(&info);
        } else {
            show_tray_notification(
                app,
                "workflow",
                sound_kind,
                &info.title,
                &info.body,
                notification::NotifyClick::from_info(&info),
            );
        }
    }

    // Only update last status if it's an actual conclusion, not in_progress
    *last = Some(new_status.clone());
    changed
}

async fn fetch_workflow_if_enabled(
    client: &reqwest::Client,
    token: &str,
    settings: &Settings,
) -> github::WorkflowFetch {
    if !settings.workflow_monitor_enabled
        || settings.workflow_org.is_empty()
        || settings.workflow_repo.is_empty()
        || settings.workflow_name.is_empty()
    {
        return github::WorkflowFetch::default();
    }
    github::fetch_workflow_status(
        client,
        token,
        &settings.workflow_org,
        &settings.workflow_repo,
        &settings.workflow_name,
    )
    .await
    .unwrap_or_else(|e| {
        eprintln!("[pronto] Workflow fetch failed: {e}");
        github::WorkflowFetch::default()
    })
}

/// Add the workflow monitor's access issue (if any) to a fetch result.
fn with_workflow_access_issue(
    result: github::FetchResult,
    workflow: &github::WorkflowFetch,
) -> github::FetchResult {
    let extra: Vec<_> = workflow.access_issue.iter().cloned().collect();
    github::FetchResult {
        org_access_issues: org_access::merge(result.org_access_issues, extra),
        ..result
    }
}

/// Parse a shortcut string like "Super+Ctrl+P" into (Modifiers, Code)
fn parse_shortcut_string(s: &str) -> Result<Shortcut, String> {
    let parts: Vec<&str> = s.split('+').collect();
    if parts.is_empty() {
        return Err("Empty shortcut string".to_string());
    }

    let mut modifiers = Modifiers::empty();
    let mut key_part = "";

    for part in &parts {
        match *part {
            "Super" => modifiers |= Modifiers::SUPER,
            "Ctrl" => modifiers |= Modifiers::CONTROL,
            "Shift" => modifiers |= Modifiers::SHIFT,
            "Alt" => modifiers |= Modifiers::ALT,
            k => key_part = k,
        }
    }

    let code = match key_part.to_uppercase().as_str() {
        "P" => Code::KeyP,
        "R" => Code::KeyR,
        "A" => Code::KeyA,
        "B" => Code::KeyB,
        "C" => Code::KeyC,
        "D" => Code::KeyD,
        "E" => Code::KeyE,
        "F" => Code::KeyF,
        "G" => Code::KeyG,
        "H" => Code::KeyH,
        "I" => Code::KeyI,
        "J" => Code::KeyJ,
        "K" => Code::KeyK,
        "L" => Code::KeyL,
        "M" => Code::KeyM,
        "N" => Code::KeyN,
        "O" => Code::KeyO,
        "Q" => Code::KeyQ,
        "S" => Code::KeyS,
        "T" => Code::KeyT,
        "U" => Code::KeyU,
        "V" => Code::KeyV,
        "W" => Code::KeyW,
        "X" => Code::KeyX,
        "Y" => Code::KeyY,
        "Z" => Code::KeyZ,
        "0" => Code::Digit0,
        "1" => Code::Digit1,
        "2" => Code::Digit2,
        "3" => Code::Digit3,
        "4" => Code::Digit4,
        "5" => Code::Digit5,
        "6" => Code::Digit6,
        "7" => Code::Digit7,
        "8" => Code::Digit8,
        "9" => Code::Digit9,
        " " | "SPACE" => Code::Space,
        "ENTER" => Code::Enter,
        _ => return Err(format!("Unknown key: {}", key_part)),
    };

    Ok(Shortcut::new(Some(modifiers), code))
}

fn normalize_github_pr_url(url: &str) -> Option<String> {
    let url = url.trim();
    // Support URLs with or without scheme — Chromium browsers hide "https://" in the address bar
    let after_domain = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))
        .or_else(|| url.strip_prefix("github.com/"))?;
    let parts: Vec<&str> = after_domain.splitn(4, '/').collect();
    if parts.len() < 4 || parts[2] != "pull" {
        return None;
    }
    // Strip sub-paths, query strings, fragments from the PR number segment
    let pr_num_str = parts[3].split(&['/', '?', '#'][..]).next()?;
    pr_num_str.parse::<u64>().ok()?; // validate it's a number
    Some(format!(
        "https://github.com/{}/{}/pull/{}",
        parts[0], parts[1], pr_num_str
    ))
}

/// Read the clipboard contents. No permissions required.
fn get_text_for_watch() -> Option<String> {
    use std::process::Command;
    Command::new("pbpaste")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .filter(|s| !s.is_empty())
}

fn create_notify_window(app: &tauri::AppHandle) {
    #[cfg(debug_assertions)]
    let url = tauri::WebviewUrl::External("http://localhost:1420/".parse().unwrap());
    #[cfg(not(debug_assertions))]
    let url = tauri::WebviewUrl::App("index.html".into());

    // Capture the frontmost app before creating the notification window,
    // so we can restore focus if our window steals it.
    #[cfg(target_os = "macos")]
    let prev_app = {
        use objc2_app_kit::NSWorkspace;
        NSWorkspace::sharedWorkspace().frontmostApplication()
    };

    let win = tauri::WebviewWindowBuilder::new(app, "notify", url)
        .title("")
        .inner_size(340.0, 80.0)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .shadow(false)
        .focused(false)
        // The banner never takes focus, so without this macOS spends the first
        // click on activating the window and the click/drag never reaches it.
        .accept_first_mouse(true)
        .build();

    if let Ok(win) = win {
        // On macOS, position natively below the tray icon on the screen
        // chosen by the `popup_screen` setting (so the notification appears
        // on the same display as the popup, including secondary monitors).
        #[cfg(target_os = "macos")]
        crate::tray::position_notify_window(app, &win);

        #[cfg(not(target_os = "macos"))]
        {
            use tauri_plugin_positioner::{Position, WindowExt};
            let old_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(|_| {}));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                win.move_window(Position::TrayBottomCenter)
            }));
            std::panic::set_hook(old_hook);

            if result.is_err() {
                let _ = win.move_window(Position::TopRight);
            }
        }

        #[cfg(target_os = "macos")]
        if let Some(prev) = prev_app {
            use objc2_app_kit::NSApplicationActivationOptions;
            prev.activateWithOptions(NSApplicationActivationOptions::empty());
        }
    }
}

fn schedule_notify_close(app: &tauri::AppHandle, timeout_ms: u64) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };

    // Cancel any previous timer
    if let Some(tx) = state.notify_close_tx.lock().unwrap().take() {
        let _ = tx.send(());
    }

    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    *state.notify_close_tx.lock().unwrap() = Some(tx);

    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(timeout_ms)) => {
                let h = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    if let Some(win) = h.get_webview_window("notify") {
                        let _ = win.destroy();
                    }
                });
            }
            _ = rx => {}
        }
    });
}

/// Pick the macOS system sound name for a notification kind.
fn sound_for_kind(kind: &str) -> &'static str {
    match kind {
        "checks_failed" | "workflow_failure" => "Basso",
        "workflow_success" => "Funk",
        _ => "Purr", // changes_requested, new_reviews, merge_queue, etc.
    }
}

/// Play a macOS system sound on the main thread at the given volume (0.0–1.0).
#[cfg(target_os = "macos")]
fn play_system_sound(app: &tauri::AppHandle, sound_name: &str, volume: f32) {
    let name_owned = sound_name.to_string();
    let _ = app.run_on_main_thread(move || {
        use objc2_app_kit::NSSound;
        use objc2_foundation::NSString;

        let name = NSString::from_str(&name_owned);
        if let Some(sound) = NSSound::soundNamed(&name) {
            sound.setVolume(volume);
            sound.play();
        }
    });
}

fn show_tray_notification(
    app: &tauri::AppHandle,
    kind: &str,
    sound_kind: &str,
    title: &str,
    message: &str,
    on_click: notification::NotifyClick,
) {
    let (play_sound, sound_volume, user_duration_ms) = app
        .try_state::<AppState>()
        .map(|s| {
            let g = s.settings.lock().unwrap();
            (g.notification_sound, g.notification_volume as f32, g.notification_duration_secs * 1000)
        })
        .unwrap_or((false, 0.0, 8000));

    if play_sound {
        let sound_name = sound_for_kind(sound_kind);
        play_system_sound(app, sound_name, sound_volume);
    }

    let data = NotifyData {
        kind: kind.to_string(),
        title: title.to_string(),
        message: message.to_string(),
    };

    let timeout_ms: u64 = match kind {
        "error" => 7000,
        "update" => 8000,
        _ => user_duration_ms,
    };

    // Window creation and positioning must happen on the main thread —
    // the AppKit `setFrame_display` calls used for positioning silently
    // no-op when invoked from a Tokio worker thread (which is where
    // `poll_prs` calls us from for PR/workflow notifications).  Without
    // this hop the banner ends up at Tauri's default location (centered).
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(state) = app_handle.try_state::<AppState>() {
            *state.notify_click.lock().unwrap() = Some(on_click);
        }
        if let Some(win) = app_handle.get_webview_window("notify") {
            #[cfg(target_os = "macos")]
            crate::tray::position_notify_window(&app_handle, &win);
            let _ = win.eval(notification::render_notify_js(&data));
            schedule_notify_close(&app_handle, timeout_ms);
            return;
        }

        if let Some(state) = app_handle.try_state::<AppState>() {
            state.pending_notifications.lock().unwrap().clear();
            state.pending_notifications.lock().unwrap().push(data);
        }

        create_notify_window(&app_handle);
        schedule_notify_close(&app_handle, timeout_ms);
    });
}

#[tauri::command]
fn get_notification_data(app: tauri::AppHandle) -> Vec<NotifyData> {
    app.try_state::<AppState>()
        .map(|s| std::mem::take(&mut *s.pending_notifications.lock().unwrap()))
        .unwrap_or_default()
}

/// Trigger a sample notification of the given kind so the banner can be
/// tested without waiting for real PR/workflow events. Wired to the dev
/// states preview panel; the panel itself is gated by `import.meta.env.DEV`
/// on the frontend, so this command is unreachable in release UI.
#[tauri::command]
fn dev_trigger_notification(app: tauri::AppHandle, kind: Option<String>) {
    let kind = kind.unwrap_or_else(|| "attention".to_string());
    let (title, message): (&str, &str) = match kind.as_str() {
        "workflow" => ("Workflow failed", "ci.yml on main — build step exited 1"),
        "error" => ("Something went wrong", "Could not refresh PRs (sample error)"),
        "update" => ("Update available", "Pronto 9.9.9 is ready to install"),
        "watch" => ("Now watching", "octocat/hello-world#1"),
        _ => ("PR needs attention", "octocat/hello-world#42 — 2 review comments"),
    };
    let on_click = match kind.as_str() {
        "error" => notification::NotifyClick::close(),
        "update" => notification::NotifyClick::open_popup(),
        _ => notification::NotifyClick::open_url("https://github.com/octocat/Hello-World/pull/1"),
    };
    show_tray_notification(&app, &kind, "attention", title, message, on_click);
}

#[tauri::command]
fn play_sound(app: tauri::AppHandle, kind: Option<String>) {
    let volume = app
        .try_state::<AppState>()
        .map(|s| s.settings.lock().unwrap().notification_volume as f32)
        .unwrap_or(0.35);
    let sound_name = sound_for_kind(kind.as_deref().unwrap_or("attention"));
    play_system_sound(&app, sound_name, volume);
}

#[tauri::command]
fn dismiss_notification(app: tauri::AppHandle) {
    close_notify_window(&app);
}

/// Cancel the auto-close timer, forget the click action and destroy the
/// banner. Returns the click action the banner had.
fn close_notify_window(app: &tauri::AppHandle) -> Option<notification::NotifyClick> {
    let on_click = app.try_state::<AppState>().and_then(|state| {
        if let Some(tx) = state.notify_close_tx.lock().unwrap().take() {
            let _ = tx.send(());
        }
        state.notify_click.lock().unwrap().take()
    });
    if let Some(win) = app.get_webview_window("notify") {
        let _ = win.destroy();
    }
    on_click
}

/// A click on the custom banner: same behaviour as clicking a native
/// notification (open the PR, or the popup for grouped ones; clear those PRs'
/// attention). The banner only says "clicked": the action lives here.
#[tauri::command]
fn notification_clicked(app: tauri::AppHandle) {
    let Some(on_click) = close_notify_window(&app) else {
        return;
    };
    match &on_click.target {
        notification::ClickTarget::OpenUrl(url) => notification::open_notification_url(url),
        notification::ClickTarget::OpenPopup => {
            let visible = app
                .get_webview_window("main")
                .and_then(|w| w.is_visible().ok())
                .unwrap_or(false);
            if !visible {
                tray::toggle_window(&app, tray::ToggleSource::TrayClick);
            }
        }
        notification::ClickTarget::Close => {}
    }
    for url in on_click.dismiss_urls {
        dismiss_pr(app.clone(), url);
    }
}

fn toggle_watched_pr(app: &tauri::AppHandle, pr_url: String) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let path = settings_path(app);

    let added = {
        let mut settings = state.settings.lock().unwrap();
        if settings.watched_prs.contains(&pr_url) {
            settings.watched_prs.retain(|u| u != &pr_url);
            let _ = save_settings(&path, &settings);
            false
        } else {
            settings.watched_prs.push(pr_url.clone());
            let _ = save_settings(&path, &settings);
            true
        }
    };

    let _ = app.emit(
        "pr-watch-toggled",
        serde_json::json!({ "url": pr_url, "added": added }),
    );
    let short = pr_url
        .strip_prefix("https://github.com/")
        .unwrap_or(&pr_url)
        .to_string();
    let (title, kind) = if added {
        ("Watching PR", "success")
    } else {
        ("Unwatched PR", "removed")
    };

    // Only show tray notification if the main window is not visible
    let main_visible = app
        .get_webview_window("main")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    if !main_visible {
        show_tray_notification(
            app,
            kind,
            "attention",
            title,
            &short,
            notification::NotifyClick::open_url(&pr_url),
        );
    }
}

#[tauri::command]
fn dismiss_workflow(app: tauri::AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let last = state.last_workflow_status.lock().unwrap();
    if last.is_none() {
        return;
    }
    drop(last);

    let has_pr_attention = {
        let cache = state.cached_prs.lock().unwrap();
        cache
            .as_ref()
            .map(|r| !r.attention_urls.is_empty())
            .unwrap_or(false)
    };
    set_tray_attention(&app, has_pr_attention);
}

#[tauri::command]
fn update_global_shortcuts(
    app: tauri::AppHandle,
    toggle: String,
    reload: String,
    watch: String,
) -> Result<(), String> {
    // Unregister all existing shortcuts
    app.global_shortcut()
        .unregister_all()
        .map_err(|e| e.to_string())?;

    // Parse and register toggle shortcut
    let toggle_shortcut = parse_shortcut_string(&toggle)?;
    let handle = app.clone();
    app.global_shortcut()
        .on_shortcut(toggle_shortcut, move |_app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let h = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    tray::toggle_window(&h, tray::ToggleSource::GlobalShortcut);
                });
            }
        })
        .map_err(|e| e.to_string())?;

    // Parse and register reload shortcut
    let reload_shortcut = parse_shortcut_string(&reload)?;
    let handle = app.clone();
    app.global_shortcut()
        .on_shortcut(reload_shortcut, move |_app, _shortcut, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            let h = handle.clone();
            tauri::async_runtime::spawn(async move {
                let Some(state) = h.try_state::<AppState>() else {
                    return;
                };
                let _ = h.emit("polling-started", ());
                let fs = {
                    let s = state.settings.lock().unwrap();
                    snapshot_fetch_settings(&s)
                };
                let token = match get_token(&state) {
                    Ok(t) => t,
                    Err(_) => return,
                };

                let pr_fetch = github::fetch_all_prs(
                    &state.http_client,
                    &token,
                    fs.merged_hours,
                    fs.show_merged,
                    fs.closed_hours,
                    fs.show_closed,
                    fs.show_requests,
                    &fs.hidden_orgs,
                    &fs.hidden_repos,
                    &fs.ignored_labels,
                    &fs.watched_users,
                    &fs.watched_prs,
                )
                .await;
                if let Ok(result) = pr_fetch {
                    cleanup_expired_watched_prs(&state, &h, &result.expired_watched_prs);
                    auto_watch_commented_prs(&state, &h, &result.commented_pr_urls);
                    let result = filter_hidden_prs(result, &fs.hidden_prs);
                    let workflow = fetch_workflow_if_enabled(
                        &state.http_client,
                        &token,
                        &fs.workflow_settings,
                    )
                    .await;
                    let result = with_workflow_access_issue(result, &workflow);

                    if let Some(wf) = workflow.status {
                        let mut result_with_wf = result;
                        result_with_wf.workflow_status = Some(wf.clone());
                        let _wf_attention = check_workflow_attention(&h, &wf, fs.notify);
                        let (pr_result, _changed) = process_result(&h, result_with_wf, fs.notify);
                        let _ = h.emit("prs-updated", pr_result);
                    } else {
                        let (pr_result, _changed) = process_result(&h, result, fs.notify);
                        let _ = h.emit("prs-updated", pr_result);
                    }
                }
                let _ = h.emit("polling-complete", ());
            });
        })
        .map_err(|e| e.to_string())?;

    // Parse and register watch-PR shortcut
    let watch_shortcut = parse_shortcut_string(&watch)?;
    let handle = app.clone();
    app.global_shortcut()
        .on_shortcut(watch_shortcut, move |_app, _shortcut, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            let h = handle.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let clipboard_text = get_text_for_watch();
                let h2 = h.clone();
                let _ = h.run_on_main_thread(move || match clipboard_text {
                    Some(text) => {
                        let trimmed = text.trim();
                        match normalize_github_pr_url(trimmed) {
                            Some(pr_url) => toggle_watched_pr(&h2, pr_url),
                            None => show_tray_notification(
                                &h2,
                                "error",
                                "attention",
                                "Not a PR URL",
                                "Copy a GitHub PR URL and try again",
                                notification::NotifyClick::close(),
                            ),
                        }
                    }
                    None => show_tray_notification(
                        &h2,
                        "error",
                        "attention",
                        "No URL Found",
                        "Copy a GitHub PR URL first",
                        notification::NotifyClick::close(),
                    ),
                });
            });
        })
        .map_err(|e| e.to_string())?;

    // Dev-only: cycle through sample notification kinds with a global shortcut
    // (Cmd+Ctrl+N on macOS / Ctrl+Alt+N elsewhere) so the banner can be tested
    // with the popup closed.
    #[cfg(debug_assertions)]
    {
        #[cfg(target_os = "macos")]
        let dev_shortcut = Shortcut::new(Some(Modifiers::SUPER | Modifiers::CONTROL), Code::KeyN);
        #[cfg(not(target_os = "macos"))]
        let dev_shortcut = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyN);

        let handle = app.clone();
        let counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        app.global_shortcut()
            .on_shortcut(dev_shortcut, move |_app, _shortcut, event| {
                if event.state != ShortcutState::Pressed {
                    return;
                }
                let kinds = ["attention", "workflow", "error", "update", "watch"];
                let idx = counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % kinds.len();
                let kind = kinds[idx].to_string();
                let h = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    dev_trigger_notification(h, Some(kind));
                });
            })
            .map_err(|e| e.to_string())?;
    }

    Ok(())
}

async fn poll_prs(app: tauri::AppHandle) {
    // Fetch immediately on startup so data is available before the first interval elapses.
    let _ = app.emit("polling-started", ());
    let initial_fetch = {
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        let fs = {
            let s = state.settings.lock().unwrap();
            snapshot_fetch_settings(&s)
        };
        match get_token(&state) {
            Ok(token) => {
                let pr_fetch = github::fetch_all_prs(
                    &state.http_client,
                    &token,
                    fs.merged_hours,
                    fs.show_merged,
                    fs.closed_hours,
                    fs.show_closed,
                    fs.show_requests,
                    &fs.hidden_orgs,
                    &fs.hidden_repos,
                    &fs.ignored_labels,
                    &fs.watched_users,
                    &fs.watched_prs,
                )
                .await;
                if let Ok(mut result) = pr_fetch {
                    cleanup_expired_watched_prs(&state, &app, &result.expired_watched_prs);
                    auto_watch_commented_prs(&state, &app, &result.commented_pr_urls);
                    result = filter_hidden_prs(result, &fs.hidden_prs);
                    let workflow = fetch_workflow_if_enabled(
                        &state.http_client,
                        &token,
                        &fs.workflow_settings,
                    )
                    .await;
                    result = with_workflow_access_issue(result, &workflow);
                    if let Some(wf) = workflow.status {
                        let wf_attention = check_workflow_attention(&app, &wf, false);
                        result.workflow_status = Some(wf);
                        let (pr_result, changed) = process_result(&app, result, false);
                        if wf_attention && pr_result.attention_urls.is_empty() {
                            set_tray_attention(&app, true);
                        }
                        if changed || wf_attention {
                            let _ = app.emit("prs-updated", pr_result);
                        }
                    } else {
                        let (pr_result, changed) = process_result(&app, result, false);
                        if changed {
                            let _ = app.emit("prs-updated", pr_result);
                        }
                    }
                }
                Some(token)
            }
            Err(_) => None,
        }
    };
    drop(initial_fetch);
    let _ = app.emit("polling-complete", ());

    loop {
        let interval = app
            .try_state::<AppState>()
            .map(|s| s.settings.lock().unwrap().poll_interval_secs)
            .unwrap_or(60);
        tokio::time::sleep(Duration::from_secs(interval)).await;
        let _ = app.emit("polling-started", ());

        let Some(state) = app.try_state::<AppState>() else {
            continue;
        };
        let fs = {
            let s = state.settings.lock().unwrap();
            snapshot_fetch_settings(&s)
        };
        let token = match get_token(&state) {
            Ok(t) => t,
            Err(_) => continue,
        };

        let pr_fetch = github::fetch_all_prs(
            &state.http_client,
            &token,
            fs.merged_hours,
            fs.show_merged,
            fs.closed_hours,
            fs.show_closed,
            fs.show_requests,
            &fs.hidden_orgs,
            &fs.hidden_repos,
            &fs.ignored_labels,
            &fs.watched_users,
            &fs.watched_prs,
        )
        .await;
        match pr_fetch {
            Ok(mut result) => {
                cleanup_expired_watched_prs(&state, &app, &result.expired_watched_prs);
                auto_watch_commented_prs(&state, &app, &result.commented_pr_urls);
                result = filter_hidden_prs(result, &fs.hidden_prs);
                let workflow =
                    fetch_workflow_if_enabled(&state.http_client, &token, &fs.workflow_settings)
                        .await;
                result = with_workflow_access_issue(result, &workflow);

                let (changed, pr_result) = if let Some(wf) = workflow.status {
                    let wf_attention = check_workflow_attention(&app, &wf, fs.notify);
                    result.workflow_status = Some(wf);
                    let (pr_result, changed) = process_result(&app, result, fs.notify);

                    if wf_attention && pr_result.attention_urls.is_empty() {
                        set_tray_attention(&app, true);
                    }
                    (changed || wf_attention, pr_result)
                } else {
                    let (pr_result, changed) = process_result(&app, result, fs.notify);
                    (changed, pr_result)
                };

                if changed {
                    let _ = app.emit("prs-updated", pr_result);
                }
            }
            Err(e) => {
                let msg = e.to_string();
                eprintln!("[pronto] Poll failed: {}", msg);
                if msg.starts_with("auth_expired") {
                    let mut cache = state.cached_token.lock().unwrap();
                    *cache = None;
                    let _ = app.emit("auth-expired", ());
                }
            }
        }
        let _ = app.emit("polling-complete", ());
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updater::UpdaterState::default())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            fetch_all_prs,
            dismiss_pr,
            dismiss_workflow,
            check_auth,
            get_app_version,
            start_login,
            poll_login,
            login_with_pat,
            logout,
            get_settings,
            update_settings,
            update_global_shortcuts,
            get_notification_data,
            dismiss_notification,
            notification_clicked,
            updater::get_update_status,
            updater::check_update_now,
            updater::install_update,
            fetch_releases,
            check_version_update,
            play_sound,
            dev_trigger_notification,
        ])
        .setup(|app| {
            let settings = load_settings(&settings_path(app.handle()));
            app.manage(AppState {
                cached_prs: Mutex::new(None),
                seen_prs: Mutex::new(HashMap::new()),
                cached_token: Mutex::new(None),
                settings: Mutex::new(settings),
                last_workflow_status: Mutex::new(None),
                notified_prs: Mutex::new(HashSet::new()),
                http_client: reqwest::Client::new(),
                last_tray_attention: Mutex::new(None),
                viewer_login: Mutex::new(String::new()),
                viewer_avatar_url: Mutex::new(String::new()),
                pending_notifications: Mutex::new(Vec::new()),
                notify_close_tx: Mutex::new(None),
                notify_click: Mutex::new(None),
                cached_releases: Mutex::new(None),
                tray_frame_cache: Mutex::new(HashMap::new()),
                last_request_prs: Mutex::new(HashMap::new()),
            });
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            tray::setup_tray(app)?;
            #[cfg(target_os = "macos")]
            macos_notify::init(app.handle());

            // Warm the tray-frame cache synchronously here, before the
            // polling task is spawned.  v0.10.0 fetches PRs immediately on
            // startup, so workflow notifications can fire within ~1s — we
            // need the cache populated before that happens.  setup() runs
            // on the main thread and `setup_tray` above already created
            // the NSStatusBarWindow synchronously, so this is safe.
            #[cfg(target_os = "macos")]
            tray::warm_tray_frame_cache(app.handle());

            if let Some(window) = app.get_webview_window("main") {
                // Convert the window to NSPanel so it can float above fullscreen apps.
                // NSPanel is the standard AppKit mechanism for auxiliary windows (pickers,
                // HUDs, menu-bar popups) that need to appear on every Space and over
                // fullscreen apps.  Plain NSWindow cannot do this reliably.
                #[cfg(target_os = "macos")]
                if let Ok(ptr) = window.ns_window() {
                    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder};
                    use objc2_app_kit::{
                        NSFloatingWindowLevel, NSPanel, NSWindowCollectionBehavior,
                        NSWindowStyleMask,
                    };

                    // Register ProntoPanel (subclass of NSPanel) with
                    // canBecomeKeyWindow → YES so WKWebView receives keyboard events.
                    let panel_superclass =
                        AnyClass::get(c"NSPanel").expect("NSPanel class not found");
                    let pronto_class = if let Some(existing) = AnyClass::get(c"ProntoPanel") {
                        existing
                    } else {
                        let mut builder = ClassBuilder::new(c"ProntoPanel", panel_superclass)
                            .expect("failed to create ProntoPanel class");
                        unsafe {
                            builder.add_method(
                                objc2::sel!(canBecomeKeyWindow),
                                pronto_panel_can_become_key as extern "C-unwind" fn(_, _) -> _,
                            );
                        }
                        builder.register()
                    };

                    // Isa-swap to ProntoPanel.
                    unsafe { AnyObject::set_class(&*ptr.cast::<AnyObject>(), pronto_class) };

                    let panel: &NSPanel = unsafe { &*ptr.cast::<NSPanel>() };
                    panel.setFloatingPanel(true);
                    panel.setBecomesKeyOnlyIfNeeded(false);

                    // NonactivatingPanel is CRITICAL for fullscreen overlay.
                    // Without it, showing the panel activates the app and macOS
                    // pulls the user out of the fullscreen Space.  With it, the
                    // panel overlays without activation.  Keyboard events still
                    // reach WKWebView because canBecomeKeyWindow returns YES and
                    // the panel becomes the key window via makeKeyWindow().
                    let mask = panel.styleMask();
                    panel.setStyleMask(mask | NSWindowStyleMask::NonactivatingPanel);

                    panel.setCollectionBehavior(
                        panel.collectionBehavior()
                            | NSWindowCollectionBehavior::CanJoinAllSpaces
                            | NSWindowCollectionBehavior::FullScreenAuxiliary,
                    );
                    panel.setLevel(NSFloatingWindowLevel);
                    panel.setHidesOnDeactivate(false);
                }

                // Park the window off-screen so the first show() doesn't
                // flash briefly at the default center position before the
                // real positioning takes effect.
                let _ = window.set_position(tauri::PhysicalPosition::new(-9999_i32, -9999_i32));

                let w = window.clone();
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::Focused(false) = event {
                        let _ = w.hide();
                    }
                });
            }

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                poll_prs(handle).await;
            });

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                updater::poll_updates(handle).await;
            });

            // Fetch releases once at startup
            let releases_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                match github::fetch_releases_from_github(
                    &releases_handle.state::<AppState>().http_client,
                )
                .await
                {
                    Ok(releases) => {
                        let state = releases_handle.state::<AppState>();
                        let mut cache = state.cached_releases.lock().unwrap();
                        *cache = Some(releases);
                    }
                    Err(e) => eprintln!("[pronto] Failed to fetch releases: {e}"),
                }
            });

            // Setup global shortcuts from settings
            let (toggle, reload, watch) = {
                let state = app.state::<AppState>();
                let settings = state.settings.lock().unwrap();
                (
                    settings.global_toggle_shortcut.clone(),
                    settings.global_reload_shortcut.clone(),
                    settings.global_watch_shortcut.clone(),
                )
            };
            update_global_shortcuts(app.handle().clone(), toggle, reload, watch)?;

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod auto_watch_tests {
    use super::compute_new_auto_watches;

    fn s(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn empty_candidates_returns_empty() {
        let out = compute_new_auto_watches(&[], &s(&["x"]), &s(&["y"]));
        assert!(out.is_empty());
    }

    #[test]
    fn drops_already_followed() {
        let candidates = s(&["a", "b", "c"]);
        let existing = s(&["b"]);
        let out = compute_new_auto_watches(&candidates, &existing, &[]);
        assert_eq!(out, s(&["a", "c"]));
    }

    #[test]
    fn drops_hidden() {
        let candidates = s(&["a", "b", "c"]);
        let hidden = s(&["c"]);
        let out = compute_new_auto_watches(&candidates, &[], &hidden);
        assert_eq!(out, s(&["a", "b"]));
    }

    #[test]
    fn drops_empty_url_strings() {
        let candidates = s(&["", "a", ""]);
        let out = compute_new_auto_watches(&candidates, &[], &[]);
        assert_eq!(out, s(&["a"]));
    }

    #[test]
    fn applies_followed_and_hidden_together() {
        let candidates = s(&["a", "b", "c", "d"]);
        let existing = s(&["a"]);
        let hidden = s(&["d"]);
        let out = compute_new_auto_watches(&candidates, &existing, &hidden);
        assert_eq!(out, s(&["b", "c"]));
    }

    #[test]
    fn preserves_input_order() {
        let candidates = s(&["c", "a", "b"]);
        let out = compute_new_auto_watches(&candidates, &[], &[]);
        assert_eq!(out, s(&["c", "a", "b"]));
    }

    #[test]
    fn no_new_when_all_are_already_followed() {
        let candidates = s(&["a", "b"]);
        let existing = s(&["a", "b"]);
        let out = compute_new_auto_watches(&candidates, &existing, &[]);
        assert!(out.is_empty());
    }
}

#[cfg(test)]
mod org_access_wiring_tests {
    use super::{pr_snapshot, with_workflow_access_issue};
    use crate::github::{github_tests::make_fetch_result, WorkflowFetch};
    use crate::org_access::{OrgAccessIssue, OrgAccessKind};

    fn oauth(org: &str) -> OrgAccessIssue {
        OrgAccessIssue::new(Some(org.to_string()), OrgAccessKind::OauthRestricted)
    }

    #[test]
    fn workflow_issue_is_added_once() {
        let result = github_result(vec![oauth("acme")]);
        let workflow = WorkflowFetch {
            status: None,
            access_issue: Some(oauth("acme")),
        };
        assert_eq!(
            with_workflow_access_issue(result, &workflow).org_access_issues,
            vec![oauth("acme")]
        );
    }

    #[test]
    fn workflow_without_issue_leaves_result_alone() {
        let result = github_result(vec![oauth("acme")]);
        let out = with_workflow_access_issue(result, &WorkflowFetch::default());
        assert_eq!(out.org_access_issues, vec![oauth("acme")]);
    }

    #[test]
    fn snapshot_changes_when_an_org_is_approved() {
        let before = pr_snapshot(&github_result(vec![oauth("acme")]));
        let after = pr_snapshot(&github_result(vec![]));
        assert_ne!(before, after);
    }

    fn github_result(issues: Vec<OrgAccessIssue>) -> crate::github::FetchResult {
        crate::github::FetchResult {
            org_access_issues: issues,
            ..make_fetch_result(vec![])
        }
    }
}
