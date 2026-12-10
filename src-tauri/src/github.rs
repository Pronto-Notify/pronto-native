use crate::org_access::{self, OrgAccessIssue};
use reqwest::header::{AUTHORIZATION, USER_AGENT};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;

/// GitHub returns `null` in place of search results the token can't see
/// (for example PRs in an org that enforces SAML SSO). Drop them instead of
/// failing the whole list.
fn skip_null_nodes<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let nodes: Vec<Option<T>> = Vec::deserialize(deserializer)?;
    Ok(nodes.into_iter().flatten().collect())
}

#[derive(Debug, Serialize)]
pub struct GraphQLQuery {
    pub query: String,
}

#[derive(Debug, Deserialize)]
pub struct GraphQLResponse {
    pub data: Option<Data>,
    #[serde(default)]
    pub errors: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub struct Viewer {
    pub login: String,
    #[serde(rename = "avatarUrl", default)]
    pub avatar_url: String,
}

#[derive(Debug, Deserialize)]
pub struct Data {
    pub viewer: Viewer,
    pub open: SearchResult,
    #[serde(rename = "recentlyMerged")]
    pub recently_merged: SearchResult,
    #[serde(rename = "recentlyClosed")]
    pub recently_closed: SearchResult,
    #[serde(default)]
    pub commented: Option<UrlSearchResult>,
}

#[derive(Debug, Deserialize)]
pub struct SearchResult {
    #[serde(deserialize_with = "skip_null_nodes")]
    pub nodes: Vec<PullRequest>,
}

#[derive(Debug, Deserialize, Default)]
pub struct UrlSearchResult {
    #[serde(deserialize_with = "skip_null_nodes")]
    pub nodes: Vec<UrlNode>,
}

#[derive(Debug, Deserialize)]
pub struct UrlNode {
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct PullRequest {
    pub title: String,
    pub url: String,
    pub state: String,
    pub merged: bool,
    #[serde(rename = "isDraft")]
    pub is_draft: bool,
    pub repository: Repository,
    #[serde(rename = "mergeQueueEntry")]
    pub merge_queue_entry: Option<MergeQueueEntry>,
    #[serde(rename = "reviewDecision")]
    pub review_decision: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "mergedAt")]
    pub merged_at: Option<String>,
    #[serde(rename = "closedAt")]
    pub closed_at: Option<String>,
    #[serde(rename = "mergeStateStatus")]
    pub merge_state_status: Option<String>,
    pub reviews: Reviews,
    pub comments: Comments,
    #[serde(rename = "reviewThreads")]
    pub review_threads: ReviewThreads,
    pub commits: CommitConnection,
    pub author: Owner,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Owner {
    pub login: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Repository {
    pub name: String,
    pub owner: Owner,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct MergeQueueEntry {
    pub position: i32,
}

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
pub struct Reviews {
    #[serde(rename = "totalCount")]
    pub total_count: i32,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct CommentAuthor {
    pub login: String,
    #[serde(rename = "__typename")]
    pub type_name: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct CommentNode {
    pub author: CommentAuthor,
}

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
pub struct Comments {
    #[serde(rename = "totalCount")]
    pub total_count: i32,
    #[serde(skip_serializing)]
    pub nodes: Vec<CommentNode>,
}

impl Comments {
    /// Adjusts `total_count` to exclude bot comments, using the fetched nodes as a sample.
    /// Accurate when all comments fit within the fetch window (last 100); conservative otherwise.
    pub fn subtract_bots(&mut self) {
        let bot_count = self
            .nodes
            .iter()
            .filter(|n| n.author.type_name == "Bot")
            .count() as i32;
        self.total_count = (self.total_count - bot_count).max(0);
    }

    /// Returns the most recent comment author who is not a bot, if any.
    pub fn last_human_commenter(&self) -> Option<&str> {
        self.nodes
            .iter()
            .rev()
            .find(|n| n.author.type_name != "Bot")
            .map(|n| n.author.login.as_str())
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
pub struct ReviewThreads {
    pub nodes: Vec<ReviewThread>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ReviewThread {
    #[serde(rename = "isResolved")]
    pub is_resolved: bool,
    pub comments: ReviewThreadComments,
    /// First comment in the thread (the thread author). GraphQL alias: `firstComment: comments(first: 1)`.
    #[serde(rename = "firstComment")]
    pub first_comment: Option<ReviewThreadComments>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ReviewThreadComments {
    #[serde(rename = "totalCount")]
    pub total_count: i32,
    pub nodes: Vec<ReviewThreadComment>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ReviewThreadComment {
    pub author: Option<Owner>,
}

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
pub struct CommitConnection {
    pub nodes: Vec<CommitNode>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct CommitNode {
    pub commit: Commit,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Commit {
    pub oid: String,
    #[serde(rename = "statusCheckRollup")]
    pub status_check_rollup: Option<StatusCheckRollup>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct StatusCheckRollup {
    pub state: String,
}

pub enum PrStatus {
    Open,
    Draft,
    Merged,
    Closed,
    InQueue,
}

impl PullRequest {
    pub fn status(&self) -> PrStatus {
        if self.merge_queue_entry.is_some() {
            PrStatus::InQueue
        } else if self.state == "OPEN" && self.is_draft {
            PrStatus::Draft
        } else if self.state == "OPEN" {
            PrStatus::Open
        } else if self.merged {
            PrStatus::Merged
        } else {
            PrStatus::Closed
        }
    }

    pub fn status_icon(&self) -> &str {
        match self.status() {
            PrStatus::Open => "●",
            PrStatus::Draft => "●",
            PrStatus::Merged => "✓",
            PrStatus::Closed => "✗",
            PrStatus::InQueue => "◎",
        }
    }

    pub fn review_label(&self) -> String {
        let approvals = self.reviews.total_count;
        match self.review_decision.as_deref() {
            Some("APPROVED") => format!("{} approved", approvals),
            Some("CHANGES_REQUESTED") => "changes requested".to_string(),
            Some("REVIEW_REQUIRED") => {
                if approvals > 0 {
                    format!("{} / needs reviews", approvals)
                } else {
                    "needs reviews".to_string()
                }
            }
            _ => String::new(),
        }
    }
}

/// Which individual elements changed on a PR since the last poll.
/// Only populated for PRs that are in `attention_urls`.
#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct PrElementChanges {
    pub became_review_required: bool,
    pub became_changes_requested: bool,
    pub became_approved: bool,
    pub checks_failed: bool,
    pub checks_recovered: bool,
    pub kicked_from_queue: bool,
    pub new_comment: bool,
    pub new_comment_participated: bool,
}

impl PrElementChanges {
    /// Produces a human-readable description of what changed, for use in notifications.
    pub fn describe(&self, is_merged: bool) -> String {
        if is_merged {
            return "PR was merged".to_string();
        }

        let mut parts = Vec::new();
        if self.became_approved {
            parts.push("PR was approved");
        }
        if self.became_changes_requested {
            parts.push("Changes requested");
        }
        if self.became_review_required {
            parts.push("Review required");
        }
        if self.checks_failed {
            parts.push("Checks failed");
        }
        if self.checks_recovered {
            parts.push("Checks passed");
        }
        if self.kicked_from_queue {
            parts.push("Removed from merge queue");
        }
        if self.new_comment_participated {
            parts.push("Reply to your comment");
        } else if self.new_comment {
            parts.push("New comments");
        }

        if parts.is_empty() {
            "State changed".to_string()
        } else {
            parts.join(", ")
        }
    }

    /// Returns the sound kind for the most important change.
    /// Priority: checks_failed > everything else (default "attention").
    pub fn sound_kind(&self) -> &'static str {
        if self.checks_failed {
            "checks_failed"
        } else {
            "attention"
        }
    }
}

#[derive(Serialize, Clone)]
pub struct FetchResult {
    pub open: Vec<PullRequest>,
    pub recently_merged: Vec<PullRequest>,
    pub recently_closed: Vec<PullRequest>,
    pub watched_open: Vec<PullRequest>,
    pub watched_recently_merged: Vec<PullRequest>,
    pub watched_recently_closed: Vec<PullRequest>,
    pub attention_urls: Vec<String>,
    pub element_changes: std::collections::HashMap<String, PrElementChanges>,
    pub workflow_status: Option<WorkflowStatus>,
    pub expired_watched_prs: Vec<String>,
    pub commented_pr_urls: Vec<String>,
    pub viewer_login: String,
    pub viewer_avatar_url: String,
    pub review_requests: Vec<PullRequest>,
    #[serde(skip)]
    pub review_requests_raw: Vec<ReviewRequestPr>,
    /// Orgs that hid PRs from this fetch (OAuth App restrictions or SAML SSO).
    pub org_access_issues: Vec<OrgAccessIssue>,
}

/// Open / merged / closed PRs from one query, plus any orgs that blocked it.
#[derive(Debug, Default)]
pub struct PrBuckets {
    pub open: Vec<PullRequest>,
    pub merged: Vec<PullRequest>,
    pub closed: Vec<PullRequest>,
    pub access_issues: Vec<OrgAccessIssue>,
}

/// The viewer's own PRs (author:@me) and the PRs they commented on.
struct AuthorPrs {
    open: Vec<PullRequest>,
    merged: Vec<PullRequest>,
    closed: Vec<PullRequest>,
    commented_urls: Vec<String>,
    viewer_login: String,
    viewer_avatar_url: String,
    access_issues: Vec<OrgAccessIssue>,
}

fn log_graphql_errors(context: &str, errors: Option<&serde_json::Value>) {
    let Some(errors) = errors.and_then(|e| e.as_array()) else {
        return;
    };
    let msgs: Vec<&str> = errors
        .iter()
        .filter_map(|e| e.get("message").and_then(|m| m.as_str()))
        .collect();
    if !msgs.is_empty() {
        eprintln!("[pronto] {context} GraphQL errors: {}", msgs.join("; "));
    }
}

fn access_issues_in(
    response: &serde_json::Value,
    alias_orgs: &HashMap<String, String>,
) -> Vec<OrgAccessIssue> {
    response
        .get("errors")
        .map(|errors| org_access::from_graphql_errors(errors, alias_orgs))
        .unwrap_or_default()
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkflowStatus {
    pub conclusion: String,
    pub status: String,
    pub workflow_name: String,
    pub repo: String,
    pub updated_at: String,
    pub html_url: String,
}

#[derive(Debug, Deserialize)]
struct WorkflowRunsResponse {
    workflow_runs: Vec<WorkflowRun>,
}

#[derive(Debug, Deserialize)]
struct WorkflowRun {
    status: String,
    conclusion: Option<String>,
    updated_at: String,
    html_url: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Release {
    pub tag_name: String,
    pub name: String,
    pub body: String,
    pub published_at: String,
    pub html_url: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ViewerReview {
    pub state: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ReviewRequestPr {
    pub title: String,
    pub url: String,
    pub state: String,
    pub merged: bool,
    #[serde(rename = "isDraft")]
    pub is_draft: bool,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    pub repository: Repository,
    pub author: Owner,
    #[serde(rename = "viewerLatestReview")]
    pub viewer_latest_review: Option<ViewerReview>,
}

#[derive(Debug, Deserialize, Default)]
struct ReviewRequestSearchResult {
    #[serde(deserialize_with = "skip_null_nodes")]
    nodes: Vec<ReviewRequestPr>,
}

#[derive(Debug, Deserialize, Default)]
struct ReviewRequestData {
    #[serde(rename = "reviewRequests")]
    review_requests: ReviewRequestSearchResult,
}

async fn fetch_prs_for_author(
    client: &reqwest::Client,
    token: &str,
    author: &str,
    merged_window_hours: u64,
    show_recently_merged: bool,
    closed_window_hours: u64,
    show_recently_closed: bool,
    exclusions: &str,
) -> Result<AuthorPrs, Box<dyn std::error::Error + Send + Sync>> {
    let merged_cutoff = (chrono::Utc::now() - chrono::Duration::hours(merged_window_hours as i64))
        .format("%Y-%m-%d")
        .to_string();
    let closed_cutoff = (chrono::Utc::now() - chrono::Duration::hours(closed_window_hours as i64))
        .format("%Y-%m-%d")
        .to_string();

    let query = GraphQLQuery {
        query: format!(
            r#"{{
  viewer {{ login avatarUrl }}
  open: search(query: "author:{author} type:pr state:open{exclusions}", type: ISSUE, first: 20) {{
    nodes {{
      ... on PullRequest {{
        title
        url
        state
        merged
        isDraft
        createdAt
        mergedAt
        closedAt
        repository {{ name owner {{ login }} }}
        mergeQueueEntry {{ position }}
        mergeStateStatus
        reviewDecision
        reviews(states: APPROVED) {{ totalCount }}
        comments(last: 5) {{ totalCount nodes {{ author {{ login __typename }} }} }}
        reviewThreads(first: 20) {{ nodes {{ isResolved comments(last: 1) {{ totalCount nodes {{ author {{ login }} }} }} firstComment: comments(first: 1) {{ totalCount nodes {{ author {{ login }} }} }} }} }}
        commits(last: 1) {{ nodes {{ commit {{ oid statusCheckRollup {{ state }} }} }} }}
        author {{ login }}
      }}
    }}
  }}
  recentlyMerged: search(query: "author:{author} type:pr is:merged merged:>{merged_cutoff}{exclusions}", type: ISSUE, first: 10) {{
    nodes {{
      ... on PullRequest {{
        title
        url
        state
        merged
        isDraft
        createdAt
        mergedAt
        closedAt
        repository {{ name owner {{ login }} }}
        mergeQueueEntry {{ position }}
        mergeStateStatus
        reviewDecision
        reviews(states: APPROVED) {{ totalCount }}
        comments(last: 5) {{ totalCount nodes {{ author {{ login __typename }} }} }}
        reviewThreads(first: 20) {{ nodes {{ isResolved comments(last: 1) {{ totalCount nodes {{ author {{ login }} }} }} firstComment: comments(first: 1) {{ totalCount nodes {{ author {{ login }} }} }} }} }}
        commits(last: 1) {{ nodes {{ commit {{ oid statusCheckRollup {{ state }} }} }} }}
        author {{ login }}
      }}
    }}
  }}
  recentlyClosed: search(query: "author:{author} type:pr is:unmerged is:closed closed:>{closed_cutoff}{exclusions}", type: ISSUE, first: 10) {{
    nodes {{
      ... on PullRequest {{
        title
        url
        state
        merged
        isDraft
        createdAt
        mergedAt
        closedAt
        repository {{ name owner {{ login }} }}
        mergeQueueEntry {{ position }}
        mergeStateStatus
        reviewDecision
        reviews(states: APPROVED) {{ totalCount }}
        comments(last: 5) {{ totalCount nodes {{ author {{ login __typename }} }} }}
        reviewThreads(first: 20) {{ nodes {{ isResolved comments(last: 1) {{ totalCount nodes {{ author {{ login }} }} }} firstComment: comments(first: 1) {{ totalCount nodes {{ author {{ login }} }} }} }} }}
        commits(last: 1) {{ nodes {{ commit {{ oid statusCheckRollup {{ state }} }} }} }}
        author {{ login }}
      }}
    }}
  }}
  commented: search(query: "commenter:{author} type:pr state:open -author:{author}{exclusions}", type: ISSUE, first: 50) {{
    nodes {{ ... on PullRequest {{ url }} }}
  }}
}}"#
        ),
    };

    let http_response = client
        .post("https://api.github.com/graphql")
        .header(AUTHORIZATION, format!("Bearer {}", token))
        .header(USER_AGENT, "pronto")
        .json(&query)
        .send()
        .await?;

    let status = http_response.status();
    let raw = http_response.text().await?;

    if !status.is_success() {
        let msg = if status == reqwest::StatusCode::UNAUTHORIZED {
            format!("auth_expired: GitHub API returned {status}: {raw}")
        } else {
            format!("GitHub API returned {status}: {raw}")
        };
        eprintln!("[pronto] {msg}");
        return Err(msg.into());
    }

    let response: GraphQLResponse = serde_json::from_str(&raw).map_err(|e| {
        eprintln!("[pronto] GraphQL parse error: {e}\n[pronto] Response body: {raw}");
        e
    })?;

    log_graphql_errors("Owned PRs", response.errors.as_ref());
    let access_issues = response
        .errors
        .as_ref()
        .map(|errors| org_access::from_graphql_errors(errors, &HashMap::new()))
        .unwrap_or_default();

    let data = response
        .data
        .ok_or_else(|| format!("GitHub GraphQL returned no data: {raw}"))?;

    let viewer_login = data.viewer.login.clone();
    let viewer_avatar_url = data.viewer.avatar_url.clone();
    let mut open = data.open.nodes;
    let mut recently_merged = if show_recently_merged {
        data.recently_merged.nodes
    } else {
        vec![]
    };
    let mut recently_closed = if show_recently_closed {
        data.recently_closed.nodes
    } else {
        vec![]
    };

    for pr in open
        .iter_mut()
        .chain(recently_merged.iter_mut())
        .chain(recently_closed.iter_mut())
    {
        pr.comments.subtract_bots();
        apply_merge_state(pr);
    }

    let commented_urls: Vec<String> = data
        .commented
        .map(|c| {
            c.nodes
                .into_iter()
                .map(|n| n.url)
                .filter(|u| !u.is_empty())
                .collect()
        })
        .unwrap_or_default();

    Ok(AuthorPrs {
        open,
        merged: recently_merged,
        closed: recently_closed,
        commented_urls,
        viewer_login,
        viewer_avatar_url,
        access_issues,
    })
}

const PR_FIELDS: &str = r#"title
      url
      state
      merged
      isDraft
      createdAt
      mergedAt
      closedAt
      repository { name owner { login } }
      mergeQueueEntry { position }
      mergeStateStatus
      reviewDecision
      reviews(states: APPROVED) { totalCount }
      comments(last: 5) { totalCount nodes { author { login __typename } } }
      reviewThreads(first: 20) { nodes { isResolved comments(last: 1) { totalCount nodes { author { login } } } firstComment: comments(first: 1) { totalCount nodes { author { login } } } } }
      commits(last: 1) { nodes { commit { oid statusCheckRollup { state } } } }
      author { login }"#;

/// Fetch PRs for multiple watched users in a single GraphQL request using aliases.
async fn fetch_watched_users_prs(
    client: &reqwest::Client,
    token: &str,
    users: &[String],
    merged_window_hours: u64,
    show_recently_merged: bool,
    closed_window_hours: u64,
    show_recently_closed: bool,
    exclusions: &str,
) -> Result<PrBuckets, Box<dyn std::error::Error + Send + Sync>> {
    let users: Vec<&str> = users
        .iter()
        .map(|u| u.trim())
        .filter(|u| !u.is_empty())
        .collect();
    if users.is_empty() {
        return Ok(PrBuckets::default());
    }

    let merged_cutoff = (chrono::Utc::now() - chrono::Duration::hours(merged_window_hours as i64))
        .format("%Y-%m-%d")
        .to_string();
    let closed_cutoff = (chrono::Utc::now() - chrono::Duration::hours(closed_window_hours as i64))
        .format("%Y-%m-%d")
        .to_string();

    let pr_fragment = PR_FIELDS;

    let mut query_parts = String::from("{");
    for (i, user) in users.iter().enumerate() {
        query_parts.push_str(&format!(
            r#"
  u{i}_open: search(query: "author:{user} type:pr state:open{exclusions}", type: ISSUE, first: 20) {{
    nodes {{ ... on PullRequest {{ {pr_fragment} }} }}
  }}"#
        ));
        if show_recently_merged {
            query_parts.push_str(&format!(
                r#"
  u{i}_merged: search(query: "author:{user} type:pr is:merged merged:>{merged_cutoff}{exclusions}", type: ISSUE, first: 10) {{
    nodes {{ ... on PullRequest {{ {pr_fragment} }} }}
  }}"#
            ));
        }
        if show_recently_closed {
            query_parts.push_str(&format!(
                r#"
  u{i}_closed: search(query: "author:{user} type:pr is:unmerged is:closed closed:>{closed_cutoff}{exclusions}", type: ISSUE, first: 10) {{
    nodes {{ ... on PullRequest {{ {pr_fragment} }} }}
  }}"#
            ));
        }
    }
    query_parts.push_str("\n}");

    let query = GraphQLQuery { query: query_parts };

    let http_response = client
        .post("https://api.github.com/graphql")
        .header(AUTHORIZATION, format!("Bearer {}", token))
        .header(USER_AGENT, "pronto")
        .json(&query)
        .send()
        .await?;

    let status = http_response.status();
    let raw = http_response.text().await?;

    if !status.is_success() {
        eprintln!("[pronto] GitHub API returned {status} for watched users: {raw}");
        return Ok(PrBuckets::default());
    }

    let parsed: serde_json::Value = serde_json::from_str(&raw).map_err(|e| {
        eprintln!("[pronto] Watched users parse error: {e}\n[pronto] Response body: {raw}");
        e
    })?;

    Ok(parse_watched_users_response(&parsed, users.len()))
}

/// Pull the `u{i}_open` / `_merged` / `_closed` aliases out of a watched-users response.
fn parse_watched_users_response(response: &serde_json::Value, user_count: usize) -> PrBuckets {
    log_graphql_errors("Watched users", response.get("errors"));
    let search_nodes = |alias: String| -> Vec<PullRequest> {
        response
            .get("data")
            .and_then(|d| d.get(&alias))
            .and_then(|search| serde_json::from_value::<SearchResult>(search.clone()).ok())
            .map(|r| r.nodes)
            .unwrap_or_default()
    };
    let collect = |suffix: &str| -> Vec<PullRequest> {
        (0..user_count)
            .flat_map(|i| search_nodes(format!("u{i}_{suffix}")))
            .map(prepare_pr)
            .collect()
    };
    PrBuckets {
        open: collect("open"),
        merged: collect("merged"),
        closed: collect("closed"),
        access_issues: access_issues_in(response, &HashMap::new()),
    }
}

fn prepare_pr(pr: PullRequest) -> PullRequest {
    let mut pr = pr;
    pr.comments.subtract_bots();
    apply_merge_state(&mut pr);
    pr
}

/// Uses `mergeStateStatus` to correct the checks rollup state.
/// GitHub's `statusCheckRollup` can be misleading (e.g. reporting FAILURE for
/// non-required checks, or SUCCESS before checks register). `mergeStateStatus`
/// reflects the actual merge readiness as shown in GitHub's UI.
fn apply_merge_state(pr: &mut PullRequest) {
    let Some(merge_state) = pr.merge_state_status.as_deref() else {
        return;
    };
    let Some(node) = pr.commits.nodes.first_mut() else {
        return;
    };
    match merge_state {
        // CLEAN / HAS_HOOKS = all required checks pass
        // Only override FAILURE/ERROR (non-required check failed but PR is mergeable).
        // Never override PENDING — checks are still running even if required ones passed.
        "CLEAN" | "HAS_HOOKS" => {
            if let Some(rollup) = &mut node.commit.status_check_rollup {
                if rollup.state == "FAILURE" || rollup.state == "ERROR" {
                    rollup.state = "SUCCESS".into();
                }
            }
        }
        // UNSTABLE = non-required checks failing, but mergeable → still SUCCESS
        "UNSTABLE" => {
            if let Some(rollup) = &mut node.commit.status_check_rollup {
                if rollup.state == "FAILURE" || rollup.state == "ERROR" {
                    rollup.state = "SUCCESS".into();
                }
            }
        }
        // BLOCKED + rollup SUCCESS = checks haven't registered yet → PENDING
        "BLOCKED" => {
            if let Some(rollup) = &mut node.commit.status_check_rollup {
                if rollup.state == "SUCCESS" {
                    // Could be blocked by reviews (not checks), so check reviewDecision
                    let blocked_by_reviews = matches!(
                        pr.review_decision.as_deref(),
                        Some("REVIEW_REQUIRED") | Some("CHANGES_REQUESTED")
                    );
                    if !blocked_by_reviews {
                        rollup.state = "PENDING".into();
                    }
                }
            }
        }
        _ => {}
    }
}

fn build_exclusions(hidden_orgs: &[String], hidden_repos: &[String]) -> String {
    let mut s = String::new();
    for org in hidden_orgs {
        s.push_str(&format!(" -org:{}", org));
    }
    for repo in hidden_repos {
        s.push_str(&format!(" -repo:{}", repo));
    }
    s
}

fn is_pr_older_than_48h(pr: &PullRequest) -> bool {
    let now = chrono::Utc::now();
    let cutoff = now - chrono::Duration::hours(48);

    // Check merged timestamp
    if let Some(merged_at) = &pr.merged_at {
        if let Ok(merged_time) = chrono::DateTime::parse_from_rfc3339(merged_at) {
            if merged_time < cutoff {
                return true;
            }
        }
    }

    // Check closed timestamp
    if let Some(closed_at) = &pr.closed_at {
        if let Ok(closed_time) = chrono::DateTime::parse_from_rfc3339(closed_at) {
            if closed_time < cutoff {
                return true;
            }
        }
    }

    false
}

fn review_request_to_pr(rr: ReviewRequestPr) -> PullRequest {
    PullRequest {
        title: rr.title,
        url: rr.url,
        state: rr.state,
        merged: rr.merged,
        is_draft: rr.is_draft,
        repository: rr.repository,
        merge_queue_entry: None,
        review_decision: None,
        created_at: rr.created_at,
        merged_at: None,
        closed_at: None,
        merge_state_status: None,
        reviews: Reviews::default(),
        comments: Comments::default(),
        review_threads: ReviewThreads::default(),
        commits: CommitConnection::default(),
        author: rr.author,
    }
}

fn build_label_exclusions(ignored_labels: &[String]) -> String {
    ignored_labels
        .iter()
        .map(|l| {
            if l.contains(' ') {
                format!(" -label:\\\"{}\\\"", l)
            } else {
                format!(" -label:{}", l)
            }
        })
        .collect()
}

pub async fn fetch_review_requests(
    client: &reqwest::Client,
    token: &str,
    ignored_labels: &[String],
) -> Result<(Vec<ReviewRequestPr>, Vec<OrgAccessIssue>), Box<dyn std::error::Error + Send + Sync>> {
    let label_exclusions = build_label_exclusions(ignored_labels);
    let query = GraphQLQuery {
        query: format!(
            r#"{{
  reviewRequests: search(query: "review-requested:@me is:open is:pr -is:draft{label_exclusions}", type: ISSUE, first: 20) {{
    nodes {{
      ... on PullRequest {{
        title url state merged isDraft createdAt
        repository {{ name owner {{ login }} }}
        author {{ login }}
        viewerLatestReview {{ state }}
      }}
    }}
  }}
}}"#
        ),
    };

    let http_response = client
        .post("https://api.github.com/graphql")
        .bearer_auth(token)
        .header(USER_AGENT, "pronto")
        .json(&query)
        .send()
        .await?;

    let status = http_response.status();
    let raw = http_response.text().await?;

    if !status.is_success() {
        eprintln!("[pronto] Review requests API returned {status}: {raw}");
        return Err(format!("GitHub API returned {status}").into());
    }

    let resp: serde_json::Value = serde_json::from_str(&raw).map_err(|e| {
        eprintln!("[pronto] Review requests parse error: {e}\n[pronto] Response body: {raw}");
        e
    })?;

    log_graphql_errors("Review requests", resp.get("errors"));
    let access_issues = access_issues_in(&resp, &HashMap::new());

    let data: ReviewRequestData = serde_json::from_value(resp["data"].clone()).map_err(|e| {
        eprintln!(
            "[pronto] Review requests deserialize error: {e}\n[pronto] data: {}",
            resp["data"]
        );
        e
    })?;
    Ok((data.review_requests.nodes, access_issues))
}

async fn fetch_prs_by_url(
    client: &reqwest::Client,
    token: &str,
    pr_urls: &[String],
) -> Result<PrBuckets, Box<dyn std::error::Error + Send + Sync>> {
    if pr_urls.is_empty() {
        return Ok(PrBuckets::default());
    }

    // Parse URLs and group by repo: owner/repo -> vec of (owner, repo, pr_number)
    let mut repos: std::collections::HashMap<String, Vec<(String, String, String)>> =
        Default::default();
    for url in pr_urls {
        let parts: Vec<&str> = url.trim_end_matches('/').split('/').collect();
        if parts.len() < 5 || parts[parts.len() - 2] != "pull" {
            continue; // Skip invalid URLs
        }
        let owner = parts[parts.len() - 4].to_string();
        let repo = parts[parts.len() - 3].to_string();
        let pr_number = parts[parts.len() - 1].to_string();
        let repo_key = format!("{}/{}", owner, repo);
        repos
            .entry(repo_key)
            .or_insert_with(Vec::new)
            .push((owner, repo, pr_number));
    }

    if repos.is_empty() {
        return Ok(PrBuckets::default());
    }

    // Build a query with aliases for each PR
    let mut query_parts = String::from("{");
    let mut alias_index = 0;
    let mut alias_owners: HashMap<String, String> = HashMap::new();

    for pr_specs in repos.values() {
        for (owner, repo, pr_number) in pr_specs {
            query_parts.push_str(&format!(
                r#"
  pr{alias_index}: repository(owner: "{owner}", name: "{repo}") {{
    pullRequest(number: {pr_number}) {{
      title
      url
      state
      merged
      isDraft
      createdAt
      mergedAt
      closedAt
      mergeQueueEntry {{ position }}
      mergeStateStatus
      reviewDecision
      reviews(states: APPROVED) {{ totalCount }}
      comments(last: 5) {{ totalCount nodes {{ author {{ login __typename }} }} }}
      reviewThreads(first: 20) {{ nodes {{ isResolved comments(last: 1) {{ totalCount nodes {{ author {{ login }} }} }} firstComment: comments(first: 1) {{ totalCount nodes {{ author {{ login }} }} }} }} }}
      commits(last: 1) {{ nodes {{ commit {{ oid statusCheckRollup {{ state }} }} }} }}
      author {{ login }}
      repository {{ name owner {{ login }} }}
    }}
  }}"#
            ));
            alias_owners.insert(format!("pr{alias_index}"), owner.clone());
            alias_index += 1;
        }
    }
    query_parts.push_str("\n}");

    let query = GraphQLQuery { query: query_parts };

    let response = client
        .post("https://api.github.com/graphql")
        .header(AUTHORIZATION, format!("Bearer {}", token))
        .header(USER_AGENT, "pronto")
        .json(&query)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    Ok(parse_prs_by_url_response(
        &response,
        &alias_owners,
        alias_index,
    ))
}

/// Sort the `pr{i}` aliases of a watched-PRs response into open / merged / closed.
/// `alias_owners` maps each alias to the org it queried, so a blocked lookup names its org.
fn parse_prs_by_url_response(
    response: &serde_json::Value,
    alias_owners: &HashMap<String, String>,
    alias_count: usize,
) -> PrBuckets {
    log_graphql_errors("Watched PRs", response.get("errors"));
    let prs: Vec<PullRequest> = (0..alias_count)
        .filter_map(|i| {
            let pr_data = response
                .get("data")?
                .get(format!("pr{i}"))?
                .get("pullRequest")?;
            serde_json::from_value::<PullRequest>(pr_data.clone()).ok()
        })
        .map(prepare_pr)
        .collect();
    let (open, rest): (Vec<_>, Vec<_>) = prs.into_iter().partition(|pr| {
        matches!(
            pr.status(),
            PrStatus::Open | PrStatus::Draft | PrStatus::InQueue
        )
    });
    let (merged, closed) = rest
        .into_iter()
        .partition(|pr| matches!(pr.status(), PrStatus::Merged));
    PrBuckets {
        open,
        merged,
        closed,
        access_issues: access_issues_in(response, alias_owners),
    }
}

pub async fn fetch_all_prs(
    client: &reqwest::Client,
    token: &str,
    merged_window_hours: u64,
    show_recently_merged: bool,
    closed_window_hours: u64,
    show_recently_closed: bool,
    show_requests: bool,
    hidden_orgs: &[String],
    hidden_repos: &[String],
    ignored_labels: &[String],
    watched_users: &[String],
    watched_prs: &[String],
) -> Result<FetchResult, Box<dyn std::error::Error + Send + Sync>> {
    let exclusions = build_exclusions(hidden_orgs, hidden_repos);

    // Fetch PRs authored by the current user (also retrieves viewer login).
    let mine = fetch_prs_for_author(
        client,
        token,
        "@me",
        merged_window_hours,
        show_recently_merged,
        closed_window_hours,
        show_recently_closed,
        &exclusions,
    )
    .await?;

    // Fetch PRs authored by watched users (single batched query).
    let watched_users_prs = fetch_watched_users_prs(
        client,
        token,
        watched_users,
        merged_window_hours,
        show_recently_merged,
        closed_window_hours,
        show_recently_closed,
        &exclusions,
    )
    .await
    .unwrap_or_default();

    // Fetch specifically watched PRs and (optionally) review requests in parallel
    let (watched_pr_result, review_request_result) =
        tokio::join!(fetch_prs_by_url(client, token, watched_prs), async {
            if show_requests {
                fetch_review_requests(client, token, ignored_labels).await
            } else {
                Ok((vec![], vec![]))
            }
        },);
    let watched_by_url = watched_pr_result.unwrap_or_default();
    let (raw_review_requests, request_issues) = review_request_result.unwrap_or_default();
    let review_requests: Vec<PullRequest> = raw_review_requests
        .iter()
        .cloned()
        .map(review_request_to_pr)
        .collect();

    // Identify watched PRs that are older than 48h and should be removed
    let expired_watched_prs: Vec<String> = watched_by_url
        .merged
        .iter()
        .chain(watched_by_url.closed.iter())
        .filter(|pr| is_pr_older_than_48h(pr))
        .map(|pr| pr.url.clone())
        .collect();

    let org_access_issues = [
        watched_users_prs.access_issues,
        watched_by_url.access_issues,
        request_issues,
    ]
    .into_iter()
    .fold(mine.access_issues, org_access::merge);

    Ok(FetchResult {
        open: mine.open,
        recently_merged: mine.merged,
        recently_closed: mine.closed,
        watched_open: [watched_users_prs.open, watched_by_url.open].concat(),
        watched_recently_merged: [watched_users_prs.merged, watched_by_url.merged].concat(),
        watched_recently_closed: [watched_users_prs.closed, watched_by_url.closed].concat(),
        attention_urls: vec![],
        element_changes: std::collections::HashMap::new(),
        workflow_status: None,
        expired_watched_prs,
        commented_pr_urls: mine.commented_urls,
        viewer_login: mine.viewer_login,
        viewer_avatar_url: mine.viewer_avatar_url,
        review_requests,
        review_requests_raw: raw_review_requests,
        org_access_issues,
    })
}

#[cfg(test)]
#[path = "github_tests.rs"]
pub mod github_tests;

pub async fn fetch_workflow_status(
    client: &reqwest::Client,
    token: &str,
    org: &str,
    repo: &str,
    workflow_name: &str,
) -> Result<WorkflowFetch, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!(
        "https://api.github.com/repos/{}/{}/actions/workflows/{}/runs?per_page=10",
        org, repo, workflow_name
    );

    let response = client
        .get(&url)
        .header(AUTHORIZATION, format!("Bearer {}", token))
        .header(USER_AGENT, "pronto")
        .send()
        .await?;

    let status = response.status();
    if !status.is_success() {
        let sso_header = response
            .headers()
            .get("x-github-sso")
            .and_then(|h| h.to_str().ok())
            .map(String::from);
        let body = response.text().await.unwrap_or_default();
        eprintln!("[pronto] Workflow API returned {status} for {org}/{repo}");
        return Ok(WorkflowFetch {
            status: None,
            access_issue: org_access::from_rest_response(
                status.as_u16(),
                sso_header.as_deref(),
                &body,
                org,
            ),
        });
    }

    let runs: WorkflowRunsResponse = response.json().await?;

    // Find the latest successful or failed run for the status indicator (dot)
    let indicator_run = runs
        .workflow_runs
        .iter()
        .find(|r| matches!(r.conclusion.as_deref(), Some("success") | Some("failure")));

    // Find the latest run overall for the text (success, failure, or in_progress)
    let text_run = runs.workflow_runs.first();

    let Some(run) = indicator_run.or(text_run) else {
        return Ok(WorkflowFetch::default());
    };

    let conclusion = indicator_run
        .and_then(|r| r.conclusion.as_deref())
        .unwrap_or("unknown");

    let status = text_run
        .map(|r| {
            if let Some(c) = &r.conclusion {
                c.clone()
            } else {
                r.status.clone()
            }
        })
        .unwrap_or_default();

    Ok(WorkflowFetch {
        status: Some(WorkflowStatus {
            conclusion: conclusion.to_string(),
            status,
            workflow_name: workflow_name.to_string(),
            repo: format!("{}/{}", org, repo),
            updated_at: run.updated_at.clone(),
            html_url: run.html_url.clone(),
        }),
        access_issue: None,
    })
}

/// Result of the workflow monitor's REST call: the status, or the org that blocked it.
#[derive(Debug, Default)]
pub struct WorkflowFetch {
    pub status: Option<WorkflowStatus>,
    pub access_issue: Option<OrgAccessIssue>,
}

pub async fn fetch_releases_from_github(
    client: &reqwest::Client,
) -> Result<Vec<Release>, Box<dyn std::error::Error + Send + Sync>> {
    let response = client
        .get("https://api.github.com/repos/pronto-notify/pronto-native/releases?per_page=5")
        .header(USER_AGENT, "pronto")
        .send()
        .await?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        eprintln!("[pronto] Releases API returned {status}: {body}");
        return Ok(vec![]);
    }

    let releases: Vec<Release> = response.json().await?;
    Ok(releases)
}
