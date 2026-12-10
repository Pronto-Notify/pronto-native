//! Detects GitHub organizations that block Pronto's token.
//!
//! An org can hide its private data from Pronto in two ways: OAuth App access
//! restrictions (the org hasn't approved Pronto) and SAML single sign-on (the
//! token isn't authorized for the org). Search queries drop the hidden PRs
//! without telling us, but direct lookups (watched PRs by URL, the workflow
//! monitor) and some search results come back with an error. We turn those
//! errors into [`OrgAccessIssue`]s so the popup can explain the missing PRs.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const FAQ_URL: &str =
    "https://prontonotify.com/docs/native/faq#some-of-my-organizations-prs-dont-show-up";

const OAUTH_RESTRICTION_MARKER: &str = "organization has enabled OAuth App access restrictions";
const SAML_MARKER: &str = "SAML enforcement";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrgAccessKind {
    /// The org has OAuth App access restrictions and hasn't approved Pronto.
    OauthRestricted,
    /// The org uses SAML SSO and the token isn't authorized for it.
    SsoRequired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgAccessIssue {
    pub org: Option<String>,
    pub kind: OrgAccessKind,
    pub help_url: String,
}

impl OrgAccessIssue {
    pub fn new(org: Option<String>, kind: OrgAccessKind) -> Self {
        let org = org.filter(|o| is_valid_org_login(o));
        let help_url = help_url(org.as_deref(), kind);
        Self {
            org,
            kind,
            help_url,
        }
    }
}

/// GitHub logins are alphanumerics and hyphens. Anything else never reaches a URL.
fn is_valid_org_login(org: &str) -> bool {
    !org.is_empty() && org.len() <= 39 && org.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn help_url(org: Option<&str>, kind: OrgAccessKind) -> String {
    match (kind, org) {
        (OrgAccessKind::OauthRestricted, _) => format!(
            "https://github.com/settings/connections/applications/{}",
            crate::auth::CLIENT_ID
        ),
        (OrgAccessKind::SsoRequired, Some(org)) => format!("https://github.com/orgs/{org}/sso"),
        (OrgAccessKind::SsoRequired, None) => FAQ_URL.to_string(),
    }
}

/// Classify a GitHub error message. `fallback_org` is used when the message
/// itself doesn't name the org (SAML messages never do).
pub fn from_error_message(message: &str, fallback_org: Option<&str>) -> Option<OrgAccessIssue> {
    if let Some(idx) = message.find(OAUTH_RESTRICTION_MARKER) {
        let org = org_before_marker(&message[..idx]).or(fallback_org.map(String::from));
        return Some(OrgAccessIssue::new(org, OrgAccessKind::OauthRestricted));
    }
    if message.contains(SAML_MARKER) {
        return Some(OrgAccessIssue::new(
            fallback_org.map(String::from),
            OrgAccessKind::SsoRequired,
        ));
    }
    None
}

/// "… credentials, the `acme` " → "acme"
fn org_before_marker(prefix: &str) -> Option<String> {
    let after_the = prefix.rsplit_once(" the ")?.1;
    let org = after_the
        .trim()
        .trim_matches(|c| c == '`' || c == '\'' || c == '"');
    (!org.is_empty()).then(|| org.to_string())
}

/// Collect access issues from a GraphQL `errors` array. `alias_orgs` maps a
/// top-level alias (the first `path` element) to the org it queried.
pub fn from_graphql_errors(
    errors: &serde_json::Value,
    alias_orgs: &HashMap<String, String>,
) -> Vec<OrgAccessIssue> {
    let Some(errors) = errors.as_array() else {
        return Vec::new();
    };
    let issues = errors.iter().filter_map(|err| {
        let message = err.get("message")?.as_str()?;
        let alias_org = err
            .get("path")
            .and_then(|p| p.get(0))
            .and_then(|a| a.as_str())
            .and_then(|alias| alias_orgs.get(alias))
            .map(String::as_str);
        from_error_message(message, alias_org)
    });
    merge(Vec::new(), issues.collect())
}

/// Classify a REST response for a request against `org`.
pub fn from_rest_response(
    status: u16,
    sso_header: Option<&str>,
    body: &str,
    org: &str,
) -> Option<OrgAccessIssue> {
    if status != 403 {
        return None;
    }
    if sso_header.is_some_and(|h| h.starts_with("required")) {
        return Some(OrgAccessIssue::new(
            Some(org.to_string()),
            OrgAccessKind::SsoRequired,
        ));
    }
    let message = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("message")?.as_str().map(String::from))?;
    from_error_message(&message, Some(org))
}

/// Combine two lists, keeping first-seen order and dropping duplicates. An SSO
/// issue with no org is dropped when a named SSO issue exists.
pub fn merge(first: Vec<OrgAccessIssue>, second: Vec<OrgAccessIssue>) -> Vec<OrgAccessIssue> {
    let all: Vec<OrgAccessIssue> = first.into_iter().chain(second).collect();
    let has_named_sso = all
        .iter()
        .any(|i| i.kind == OrgAccessKind::SsoRequired && i.org.is_some());
    all.iter()
        .enumerate()
        .filter(|(idx, issue)| !all[..*idx].contains(issue))
        .filter(|(_, issue)| {
            !(has_named_sso && issue.kind == OrgAccessKind::SsoRequired && issue.org.is_none())
        })
        .map(|(_, issue)| issue.clone())
        .collect()
}

#[cfg(test)]
#[path = "org_access_tests.rs"]
mod org_access_tests;
