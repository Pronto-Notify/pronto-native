use crate::github::{FetchResult, PullRequest};

/// Information needed to display and handle a macOS notification.
#[derive(Debug, Clone, PartialEq)]
pub struct NotificationInfo {
    pub title: String,
    pub body: String,
    /// URL to open when the user clicks the notification.
    /// `None` for multi-PR notifications (opens the popup instead).
    pub url: Option<String>,
    /// PR URLs to dismiss from attention when the notification is clicked.
    pub attention_urls: Vec<String>,
}

/// Build notification info from attention PRs in a fetch result.
/// Returns `None` if there are no attention PRs.
pub fn build_attention_notification(
    result: &FetchResult,
    already_notified: &std::collections::HashSet<String>,
) -> Option<NotificationInfo> {
    let attention_prs: Vec<&PullRequest> = result
        .open
        .iter()
        .chain(result.watched_open.iter())
        .chain(result.recently_merged.iter())
        .chain(result.watched_recently_merged.iter())
        .filter(|pr| result.attention_urls.contains(&pr.url))
        .filter(|pr| !already_notified.contains(&pr.url))
        .collect();

    if attention_prs.is_empty() {
        return None;
    }

    let all_urls: Vec<String> = attention_prs.iter().map(|pr| pr.url.clone()).collect();

    if attention_prs.len() == 1 {
        let pr = attention_prs[0];
        let changes = result
            .element_changes
            .get(&pr.url)
            .cloned()
            .unwrap_or_default();
        Some(NotificationInfo {
            title: pr.title.clone(),
            body: changes.describe(pr.merged),
            url: Some(pr.url.clone()),
            attention_urls: all_urls,
        })
    } else {
        let count = attention_prs.len();
        let names: Vec<String> = attention_prs.iter().map(|pr| pr.title.clone()).collect();
        Some(NotificationInfo {
            title: format!("{} PRs need attention", count),
            body: names.join("\n"),
            url: None,
            attention_urls: all_urls,
        })
    }
}

/// Build notification info for a workflow status change.
pub fn build_workflow_notification(
    repo: &str,
    workflow_name: &str,
    conclusion: &str,
    html_url: Option<&str>,
) -> NotificationInfo {
    let title = format!("{} — {}", repo, workflow_name);
    let body = if conclusion == "success" {
        "Workflow succeeded".to_string()
    } else {
        format!("Workflow {}", conclusion)
    };
    NotificationInfo {
        title,
        body,
        url: html_url.map(|u| u.to_string()),
        attention_urls: vec![],
    }
}

/// Handle notification click by opening the URL in the default browser.
pub fn open_notification_url(url: &str) {
    let _ = open::that(url);
}

/// What a click on the custom banner does. Kept on the Rust side: the banner
/// webview only reports "clicked", so it can never ask the app to open an
/// arbitrary URL.
#[derive(Debug, Clone, PartialEq)]
pub enum ClickTarget {
    /// Open a GitHub page (a single PR or workflow run).
    OpenUrl(String),
    /// Open the Pronto popup (grouped notifications, updates).
    OpenPopup,
    /// Just close the banner (errors, hints).
    Close,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NotifyClick {
    pub target: ClickTarget,
    /// PRs to take out of attention once the user has acted on the banner,
    /// matching the native notification's click.
    pub dismiss_urls: Vec<String>,
}

const GITHUB_PREFIX: &str = "https://github.com/";

impl NotifyClick {
    /// Same click behaviour as the native notification: a URL opens it,
    /// no URL (grouped) opens the popup.
    pub fn from_info(info: &NotificationInfo) -> Self {
        let base = match &info.url {
            Some(url) => Self::open_url(url),
            None => Self::open_popup(),
        };
        Self { dismiss_urls: info.attention_urls.clone(), ..base }
    }

    /// Open a GitHub URL; anything else falls back to opening the popup.
    pub fn open_url(url: &str) -> Self {
        let target = if url.starts_with(GITHUB_PREFIX) {
            ClickTarget::OpenUrl(url.to_string())
        } else {
            ClickTarget::OpenPopup
        };
        Self { target, dismiss_urls: vec![] }
    }

    pub fn open_popup() -> Self {
        Self { target: ClickTarget::OpenPopup, dismiss_urls: vec![] }
    }

    pub fn close() -> Self {
        Self { target: ClickTarget::Close, dismiss_urls: vec![] }
    }
}

/// JS that re-renders an open banner. The data goes in as JSON and the
/// frontend renders it as text: titles carry PR titles, which anyone can write.
pub fn render_notify_js(data: &crate::types::NotifyData) -> String {
    let json = serde_json::to_string(data).unwrap_or_else(|_| "null".to_string());
    format!("window.__prontoRenderNotify?.({json});")
}

#[cfg(test)]
#[path = "notification_tests.rs"]
mod tests;
