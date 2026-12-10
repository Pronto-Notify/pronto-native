use super::*;

// ── Fixtures ──────────────────────────────────────────────────────────────────
// These are `pub` so tray_tests.rs can reuse them.

pub fn make_pr(url: &str) -> PullRequest {
    PullRequest {
        title: "Test PR".to_string(),
        url: url.to_string(),
        state: "OPEN".to_string(),
        merged: false,
        is_draft: false,
        repository: Repository {
            name: "repo".to_string(),
            owner: Owner {
                login: "org".to_string(),
            },
        },
        merge_queue_entry: None,
        review_decision: None,
        created_at: "2024-01-01T00:00:00Z".to_string(),
        merged_at: None,
        closed_at: None,
        merge_state_status: None,
        reviews: Reviews { total_count: 0 },
        comments: Comments {
            total_count: 0,
            nodes: vec![],
        },
        review_threads: ReviewThreads { nodes: vec![] },
        commits: CommitConnection { nodes: vec![] },
        author: Owner {
            login: "author".to_string(),
        },
    }
}

pub fn with_checks(mut pr: PullRequest, state: &str) -> PullRequest {
    pr.commits = CommitConnection {
        nodes: vec![CommitNode {
            commit: Commit {
                oid: "abc123".to_string(),
                status_check_rollup: Some(StatusCheckRollup {
                    state: state.to_string(),
                }),
            },
        }],
    };
    pr
}

pub fn with_merge_state(mut pr: PullRequest, merge_state: &str) -> PullRequest {
    pr.merge_state_status = Some(merge_state.to_string());
    pr
}

pub fn make_fetch_result(open: Vec<PullRequest>) -> FetchResult {
    FetchResult {
        open,
        recently_merged: vec![],
        recently_closed: vec![],
        watched_open: vec![],
        watched_recently_merged: vec![],
        watched_recently_closed: vec![],
        attention_urls: vec![],
        element_changes: std::collections::HashMap::new(),
        workflow_status: None,
        expired_watched_prs: vec![],
        commented_pr_urls: vec![],
        viewer_login: "viewer".to_string(),
        viewer_avatar_url: String::new(),
        review_requests: vec![],
        review_requests_raw: vec![],
        org_access_issues: vec![],
    }
}

// ── PrElementChanges::describe ────────────────────────────────────────────────

#[test]
fn describe_merged() {
    let changes = PrElementChanges::default();
    assert_eq!(changes.describe(true), "PR was merged");
}

#[test]
fn describe_approved() {
    let changes = PrElementChanges {
        became_approved: true,
        ..Default::default()
    };
    assert_eq!(changes.describe(false), "PR was approved");
}

#[test]
fn describe_changes_requested() {
    let changes = PrElementChanges {
        became_changes_requested: true,
        ..Default::default()
    };
    assert_eq!(changes.describe(false), "Changes requested");
}

#[test]
fn describe_review_required() {
    let changes = PrElementChanges {
        became_review_required: true,
        ..Default::default()
    };
    assert_eq!(changes.describe(false), "Review required");
}

#[test]
fn describe_checks_failed() {
    let changes = PrElementChanges {
        checks_failed: true,
        ..Default::default()
    };
    assert_eq!(changes.describe(false), "Checks failed");
}

#[test]
fn describe_checks_recovered() {
    let changes = PrElementChanges {
        checks_recovered: true,
        ..Default::default()
    };
    assert_eq!(changes.describe(false), "Checks passed");
}

#[test]
fn describe_kicked_from_queue() {
    let changes = PrElementChanges {
        kicked_from_queue: true,
        ..Default::default()
    };
    assert_eq!(changes.describe(false), "Removed from merge queue");
}

#[test]
fn describe_new_comment() {
    let changes = PrElementChanges {
        new_comment: true,
        ..Default::default()
    };
    assert_eq!(changes.describe(false), "New comments");
}

#[test]
fn describe_new_comment_participated() {
    let changes = PrElementChanges {
        new_comment_participated: true,
        ..Default::default()
    };
    assert_eq!(changes.describe(false), "Reply to your comment");
}

#[test]
fn describe_participated_takes_priority_over_new_comment() {
    let changes = PrElementChanges {
        new_comment: true,
        new_comment_participated: true,
        ..Default::default()
    };
    assert!(changes.describe(false).contains("Reply to your comment"));
    assert!(!changes.describe(false).contains("New comments"));
}

#[test]
fn describe_multiple_changes_joined() {
    let changes = PrElementChanges {
        became_approved: true,
        checks_failed: true,
        ..Default::default()
    };
    let desc = changes.describe(false);
    assert!(desc.contains("PR was approved"));
    assert!(desc.contains("Checks failed"));
}

#[test]
fn describe_empty_returns_state_changed() {
    let changes = PrElementChanges::default();
    assert_eq!(changes.describe(false), "State changed");
}

// ── PullRequest::status ───────────────────────────────────────────────────────

#[test]
fn status_open() {
    let pr = make_pr("url");
    assert!(matches!(pr.status(), PrStatus::Open));
}

#[test]
fn status_merged() {
    let mut pr = make_pr("url");
    pr.state = "MERGED".to_string();
    pr.merged = true;
    assert!(matches!(pr.status(), PrStatus::Merged));
}

#[test]
fn status_closed() {
    let mut pr = make_pr("url");
    pr.state = "CLOSED".to_string();
    assert!(matches!(pr.status(), PrStatus::Closed));
}

#[test]
fn status_in_queue() {
    let mut pr = make_pr("url");
    pr.merge_queue_entry = Some(MergeQueueEntry { position: 1 });
    assert!(matches!(pr.status(), PrStatus::InQueue));
}

#[test]
fn status_draft() {
    let mut pr = make_pr("url");
    pr.is_draft = true;
    assert!(matches!(pr.status(), PrStatus::Draft));
}

// ── PullRequest::review_label ─────────────────────────────────────────────────

#[test]
fn review_label_approved() {
    let mut pr = make_pr("url");
    pr.review_decision = Some("APPROVED".to_string());
    pr.reviews.total_count = 2;
    assert_eq!(pr.review_label(), "2 approved");
}

#[test]
fn review_label_changes_requested() {
    let mut pr = make_pr("url");
    pr.review_decision = Some("CHANGES_REQUESTED".to_string());
    assert_eq!(pr.review_label(), "changes requested");
}

#[test]
fn review_label_review_required_no_approvals() {
    let mut pr = make_pr("url");
    pr.review_decision = Some("REVIEW_REQUIRED".to_string());
    assert_eq!(pr.review_label(), "needs reviews");
}

#[test]
fn review_label_review_required_with_approvals() {
    let mut pr = make_pr("url");
    pr.review_decision = Some("REVIEW_REQUIRED".to_string());
    pr.reviews.total_count = 1;
    assert_eq!(pr.review_label(), "1 / needs reviews");
}

#[test]
fn review_label_no_decision() {
    let pr = make_pr("url");
    assert_eq!(pr.review_label(), "");
}

// ── Comments::subtract_bots ───────────────────────────────────────────────────

#[test]
fn subtract_bots_removes_bot_count() {
    let mut comments = Comments {
        total_count: 5,
        nodes: vec![
            CommentNode {
                author: CommentAuthor {
                    login: "human".to_string(),
                    type_name: "User".to_string(),
                },
            },
            CommentNode {
                author: CommentAuthor {
                    login: "bot".to_string(),
                    type_name: "Bot".to_string(),
                },
            },
            CommentNode {
                author: CommentAuthor {
                    login: "bot2".to_string(),
                    type_name: "Bot".to_string(),
                },
            },
        ],
    };
    comments.subtract_bots();
    assert_eq!(comments.total_count, 3);
}

#[test]
fn subtract_bots_clamps_to_zero() {
    let mut comments = Comments {
        total_count: 1,
        nodes: vec![
            CommentNode {
                author: CommentAuthor {
                    login: "bot".to_string(),
                    type_name: "Bot".to_string(),
                },
            },
            CommentNode {
                author: CommentAuthor {
                    login: "bot2".to_string(),
                    type_name: "Bot".to_string(),
                },
            },
        ],
    };
    comments.subtract_bots();
    assert_eq!(comments.total_count, 0);
}

#[test]
fn subtract_bots_no_bots_unchanged() {
    let mut comments = Comments {
        total_count: 3,
        nodes: vec![CommentNode {
            author: CommentAuthor {
                login: "human".to_string(),
                type_name: "User".to_string(),
            },
        }],
    };
    comments.subtract_bots();
    assert_eq!(comments.total_count, 3);
}

// ── Comments::last_human_commenter ────────────────────────────────────────────

#[test]
fn last_human_commenter_finds_last_non_bot() {
    let comments = Comments {
        total_count: 2,
        nodes: vec![
            CommentNode {
                author: CommentAuthor {
                    login: "alice".to_string(),
                    type_name: "User".to_string(),
                },
            },
            CommentNode {
                author: CommentAuthor {
                    login: "bot".to_string(),
                    type_name: "Bot".to_string(),
                },
            },
        ],
    };
    assert_eq!(comments.last_human_commenter(), Some("alice"));
}

#[test]
fn last_human_commenter_none_when_all_bots() {
    let comments = Comments {
        total_count: 1,
        nodes: vec![CommentNode {
            author: CommentAuthor {
                login: "bot".to_string(),
                type_name: "Bot".to_string(),
            },
        }],
    };
    assert_eq!(comments.last_human_commenter(), None);
}

#[test]
fn last_human_commenter_none_when_empty() {
    let comments = Comments {
        total_count: 0,
        nodes: vec![],
    };
    assert_eq!(comments.last_human_commenter(), None);
}

// ── apply_merge_state ─────────────────────────────────────────────────────────

#[test]
fn apply_merge_state_clean_forces_success() {
    let mut pr = with_checks(with_merge_state(make_pr("url"), "CLEAN"), "FAILURE");
    apply_merge_state(&mut pr);
    let state = pr.commits.nodes[0]
        .commit
        .status_check_rollup
        .as_ref()
        .unwrap()
        .state
        .as_str();
    assert_eq!(state, "SUCCESS");
}

#[test]
fn apply_merge_state_unstable_converts_failure_to_success() {
    let mut pr = with_checks(with_merge_state(make_pr("url"), "UNSTABLE"), "FAILURE");
    apply_merge_state(&mut pr);
    let state = pr.commits.nodes[0]
        .commit
        .status_check_rollup
        .as_ref()
        .unwrap()
        .state
        .as_str();
    assert_eq!(state, "SUCCESS");
}

#[test]
fn apply_merge_state_blocked_success_becomes_pending() {
    let mut pr = with_checks(with_merge_state(make_pr("url"), "BLOCKED"), "SUCCESS");
    apply_merge_state(&mut pr);
    let state = pr.commits.nodes[0]
        .commit
        .status_check_rollup
        .as_ref()
        .unwrap()
        .state
        .as_str();
    assert_eq!(state, "PENDING");
}

#[test]
fn apply_merge_state_blocked_success_with_review_stays_success() {
    let mut pr = with_checks(with_merge_state(make_pr("url"), "BLOCKED"), "SUCCESS");
    pr.review_decision = Some("REVIEW_REQUIRED".to_string());
    apply_merge_state(&mut pr);
    let state = pr.commits.nodes[0]
        .commit
        .status_check_rollup
        .as_ref()
        .unwrap()
        .state
        .as_str();
    assert_eq!(state, "SUCCESS");
}

#[test]
fn apply_merge_state_clean_keeps_pending() {
    let mut pr = with_checks(with_merge_state(make_pr("url"), "CLEAN"), "PENDING");
    apply_merge_state(&mut pr);
    let state = pr.commits.nodes[0]
        .commit
        .status_check_rollup
        .as_ref()
        .unwrap()
        .state
        .as_str();
    assert_eq!(state, "PENDING");
}

#[test]
fn apply_merge_state_has_hooks_keeps_pending() {
    let mut pr = with_checks(with_merge_state(make_pr("url"), "HAS_HOOKS"), "PENDING");
    apply_merge_state(&mut pr);
    let state = pr.commits.nodes[0]
        .commit
        .status_check_rollup
        .as_ref()
        .unwrap()
        .state
        .as_str();
    assert_eq!(state, "PENDING");
}

#[test]
fn apply_merge_state_no_merge_state_noop() {
    let mut pr = with_checks(make_pr("url"), "FAILURE");
    apply_merge_state(&mut pr);
    let state = pr.commits.nodes[0]
        .commit
        .status_check_rollup
        .as_ref()
        .unwrap()
        .state
        .as_str();
    assert_eq!(state, "FAILURE");
}

// ── build_exclusions ─────────────────────────────────────────────────────────

#[test]
fn build_exclusions_empty_lists() {
    assert_eq!(build_exclusions(&[], &[]), "");
}

#[test]
fn build_exclusions_one_org() {
    let result = build_exclusions(&["myorg".to_string()], &[]);
    assert_eq!(result, " -org:myorg");
}

#[test]
fn build_exclusions_multiple_orgs_and_repos() {
    let result = build_exclusions(
        &["org1".to_string(), "org2".to_string()],
        &["owner/repo1".to_string(), "owner/repo2".to_string()],
    );
    assert_eq!(
        result,
        " -org:org1 -org:org2 -repo:owner/repo1 -repo:owner/repo2"
    );
}

// ── is_pr_older_than_48h ─────────────────────────────────────────────────────

#[test]
fn older_than_48h_no_timestamps() {
    let pr = make_pr("url");
    assert!(!is_pr_older_than_48h(&pr));
}

#[test]
fn older_than_48h_merged_24h_ago() {
    let mut pr = make_pr("url");
    let ts = (chrono::Utc::now() - chrono::Duration::hours(24)).to_rfc3339();
    pr.merged_at = Some(ts);
    assert!(!is_pr_older_than_48h(&pr));
}

#[test]
fn older_than_48h_merged_72h_ago() {
    let mut pr = make_pr("url");
    let ts = (chrono::Utc::now() - chrono::Duration::hours(72)).to_rfc3339();
    pr.merged_at = Some(ts);
    assert!(is_pr_older_than_48h(&pr));
}

#[test]
fn older_than_48h_closed_72h_ago() {
    let mut pr = make_pr("url");
    let ts = (chrono::Utc::now() - chrono::Duration::hours(72)).to_rfc3339();
    pr.closed_at = Some(ts);
    assert!(is_pr_older_than_48h(&pr));
}

#[test]
fn older_than_48h_invalid_date_string() {
    let mut pr = make_pr("url");
    pr.merged_at = Some("not-a-date".to_string());
    assert!(!is_pr_older_than_48h(&pr));
}

// ── sound_kind ───────────────────────────────────────────────────────────────

#[test]
fn sound_kind_checks_failed() {
    let changes = PrElementChanges {
        checks_failed: true,
        became_changes_requested: true,
        ..Default::default()
    };
    assert_eq!(changes.sound_kind(), "checks_failed");
}

#[test]
fn sound_kind_default_attention() {
    let changes = PrElementChanges {
        became_changes_requested: true,
        ..Default::default()
    };
    assert_eq!(changes.sound_kind(), "attention");
}

#[test]
fn sound_kind_empty_changes() {
    let changes = PrElementChanges::default();
    assert_eq!(changes.sound_kind(), "attention");
}

// ── ReviewRequestPr ───────────────────────────────────────────────────────────

pub fn make_review_request_pr(url: &str) -> ReviewRequestPr {
    ReviewRequestPr {
        title: "Review me".to_string(),
        url: url.to_string(),
        state: "OPEN".to_string(),
        merged: false,
        is_draft: false,
        created_at: "2024-01-01T00:00:00Z".to_string(),
        repository: Repository {
            name: "repo".to_string(),
            owner: Owner { login: "org".to_string() },
        },
        author: Owner { login: "alice".to_string() },
        viewer_latest_review: None,
    }
}

#[test]
fn review_request_pr_deserialises_with_review() {
    let json = r#"{
        "title": "Fix bug",
        "url": "https://github.com/org/repo/pull/1",
        "state": "OPEN",
        "merged": false,
        "isDraft": false,
        "createdAt": "2024-01-01T00:00:00Z",
        "repository": { "name": "repo", "owner": { "login": "org" } },
        "author": { "login": "alice" },
        "viewerLatestReview": { "state": "APPROVED" }
    }"#;
    let pr: ReviewRequestPr = serde_json::from_str(json).unwrap();
    assert_eq!(pr.url, "https://github.com/org/repo/pull/1");
    assert_eq!(pr.viewer_latest_review.unwrap().state, "APPROVED");
}

#[test]
fn review_request_pr_deserialises_without_review() {
    let json = r#"{
        "title": "Fix bug",
        "url": "https://github.com/org/repo/pull/2",
        "state": "OPEN",
        "merged": false,
        "isDraft": false,
        "createdAt": "2024-01-01T00:00:00Z",
        "repository": { "name": "repo", "owner": { "login": "org" } },
        "author": { "login": "bob" },
        "viewerLatestReview": null
    }"#;
    let pr: ReviewRequestPr = serde_json::from_str(json).unwrap();
    assert!(pr.viewer_latest_review.is_none());
}

#[test]
fn new_request_urls_detected_correctly() {
    let prev: std::collections::HashMap<String, ReviewRequestPr> =
        std::collections::HashMap::new();
    let current = vec![make_review_request_pr("https://github.com/org/repo/pull/10")];
    let new_urls: Vec<String> = current
        .iter()
        .filter(|pr| !prev.contains_key(&pr.url))
        .map(|pr| pr.url.clone())
        .collect();
    assert_eq!(new_urls, vec!["https://github.com/org/repo/pull/10"]);
}

#[test]
fn departed_pr_with_review_should_auto_watch() {
    let mut prev = std::collections::HashMap::new();
    let mut pr = make_review_request_pr("https://github.com/org/repo/pull/11");
    pr.viewer_latest_review = Some(ViewerReview { state: "APPROVED".to_string() });
    prev.insert(pr.url.clone(), pr);
    let current: Vec<ReviewRequestPr> = vec![];
    let current_urls: std::collections::HashSet<String> =
        current.iter().map(|p| p.url.clone()).collect();
    let to_watch: Vec<String> = prev
        .values()
        .filter(|pr| !current_urls.contains(&pr.url) && pr.viewer_latest_review.is_some())
        .map(|pr| pr.url.clone())
        .collect();
    assert_eq!(to_watch, vec!["https://github.com/org/repo/pull/11"]);
}

#[test]
fn departed_pr_without_review_should_not_auto_watch() {
    let mut prev = std::collections::HashMap::new();
    let pr = make_review_request_pr("https://github.com/org/repo/pull/12");
    prev.insert(pr.url.clone(), pr);
    let current: Vec<ReviewRequestPr> = vec![];
    let current_urls: std::collections::HashSet<String> =
        current.iter().map(|p| p.url.clone()).collect();
    let to_watch: Vec<String> = prev
        .values()
        .filter(|pr| !current_urls.contains(&pr.url) && pr.viewer_latest_review.is_some())
        .map(|pr| pr.url.clone())
        .collect();
    assert!(to_watch.is_empty());
}

// ── build_label_exclusions ────────────────────────────────────────────────────

#[test]
fn build_label_exclusions_empty_produces_empty_string() {
    assert_eq!(build_label_exclusions(&[]), "");
}

#[test]
fn build_label_exclusions_single_word_label() {
    let labels = vec!["wip".to_string()];
    assert_eq!(build_label_exclusions(&labels), " -label:wip");
}

#[test]
fn build_label_exclusions_label_with_spaces_is_quoted() {
    let labels = vec!["do not review".to_string()];
    assert_eq!(build_label_exclusions(&labels), r#" -label:\"do not review\""#);
}

#[test]
fn build_label_exclusions_multiple_labels() {
    let labels = vec!["wip".to_string(), "do not review".to_string()];
    assert_eq!(
        build_label_exclusions(&labels),
        r#" -label:wip -label:\"do not review\""#
    );
}

// ── Org access: null nodes + error collection ────────────────────────────────

use crate::org_access::{OrgAccessIssue, OrgAccessKind};
use serde_json::json;

const OAUTH_RESTRICTED_MSG: &str = "Although you appear to have the correct authorization credentials, the `acme` organization has enabled OAuth App access restrictions, meaning that data access to third-parties is limited.";
const SAML_MSG: &str = "Resource protected by organization SAML enforcement. You must grant your OAuth token access to this organization.";

fn pr_json(url: &str, owner: &str) -> serde_json::Value {
    json!({
        "title": "T", "url": url, "state": "OPEN", "merged": false, "isDraft": false,
        "createdAt": "2026-12-01T00:00:00Z",
        "repository": { "name": "repo", "owner": { "login": owner } },
        "reviews": { "totalCount": 0 },
        "comments": { "totalCount": 0, "nodes": [] },
        "reviewThreads": { "nodes": [] },
        "commits": { "nodes": [] },
        "author": { "login": "me" }
    })
}

#[test]
fn search_result_skips_null_nodes() {
    let value = json!({ "nodes": [null, pr_json("https://github.com/o/r/pull/1", "o")] });
    let result: SearchResult = serde_json::from_value(value).unwrap();
    assert_eq!(result.nodes.len(), 1);
}

#[test]
fn review_request_search_skips_null_nodes() {
    let value = json!({ "nodes": [null] });
    let result: ReviewRequestSearchResult = serde_json::from_value(value).unwrap();
    assert!(result.nodes.is_empty());
}

#[test]
fn url_search_skips_null_nodes() {
    let value = json!({ "nodes": [null, { "url": "https://github.com/o/r/pull/2" }] });
    let result: UrlSearchResult = serde_json::from_value(value).unwrap();
    assert_eq!(result.nodes.len(), 1);
}

#[test]
fn prs_by_url_response_reports_blocked_orgs_and_keeps_the_rest() {
    let response = json!({
        "data": {
            "pr0": null,
            "pr1": { "pullRequest": pr_json("https://github.com/ok/r/pull/3", "ok") },
            "pr2": null
        },
        "errors": [
            { "type": "FORBIDDEN", "path": ["pr0"], "message": SAML_MSG },
            { "type": "FORBIDDEN", "path": ["pr2"], "message": OAUTH_RESTRICTED_MSG }
        ]
    });
    let aliases = std::collections::HashMap::from([
        ("pr0".to_string(), "bigco".to_string()),
        ("pr1".to_string(), "ok".to_string()),
        ("pr2".to_string(), "acme".to_string()),
    ]);
    let buckets = parse_prs_by_url_response(&response, &aliases, 3);
    assert_eq!(buckets.open.len(), 1);
    assert_eq!(
        buckets.access_issues,
        vec![
            OrgAccessIssue::new(Some("bigco".into()), OrgAccessKind::SsoRequired),
            OrgAccessIssue::new(Some("acme".into()), OrgAccessKind::OauthRestricted),
        ]
    );
}

#[test]
fn watched_users_response_tolerates_null_nodes_and_reports_issues() {
    let response = json!({
        "data": { "u0_open": { "nodes": [null, pr_json("https://github.com/o/r/pull/4", "o")] } },
        "errors": [{ "type": "FORBIDDEN", "path": ["u0_open", "nodes", 0], "message": SAML_MSG }]
    });
    let buckets = parse_watched_users_response(&response, 1);
    assert_eq!(buckets.open.len(), 1);
    assert_eq!(
        buckets.access_issues,
        vec![OrgAccessIssue::new(None, OrgAccessKind::SsoRequired)]
    );
}

#[test]
fn fetch_result_serializes_org_access_issues() {
    let mut result = make_fetch_result(vec![]);
    result.org_access_issues = vec![OrgAccessIssue::new(
        Some("acme".into()),
        OrgAccessKind::OauthRestricted,
    )];
    let value = serde_json::to_value(&result).unwrap();
    assert_eq!(value["org_access_issues"][0]["org"], "acme");
    assert_eq!(value["org_access_issues"][0]["kind"], "oauth_restricted");
}
