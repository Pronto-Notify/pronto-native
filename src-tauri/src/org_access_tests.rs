use super::*;
use serde_json::json;
use std::collections::HashMap;

const OAUTH_MSG: &str = "Although you appear to have the correct authorization credentials, the `acme` organization has enabled OAuth App access restrictions, meaning that data access to third-parties is limited. For more information on these restrictions, including how to enable this app, visit https://docs.github.com/articles/restricting-access-to-your-organization-s-data/";
const SAML_MSG: &str = "Resource protected by organization SAML enforcement. You must grant your OAuth token access to this organization.";

fn oauth(org: &str) -> OrgAccessIssue {
    OrgAccessIssue::new(Some(org.to_string()), OrgAccessKind::OauthRestricted)
}

fn sso(org: Option<&str>) -> OrgAccessIssue {
    OrgAccessIssue::new(org.map(String::from), OrgAccessKind::SsoRequired)
}

// ── from_error_message ──────────────────────────────────────────────────────

#[test]
fn oauth_restriction_message_names_the_org() {
    assert_eq!(from_error_message(OAUTH_MSG, None), Some(oauth("acme")));
}

#[test]
fn oauth_restriction_message_without_backticks_still_parses() {
    let msg = OAUTH_MSG.replace('`', "");
    assert_eq!(from_error_message(&msg, None), Some(oauth("acme")));
}

#[test]
fn oauth_restriction_message_prefers_the_org_in_the_message() {
    assert_eq!(
        from_error_message(OAUTH_MSG, Some("other")),
        Some(oauth("acme"))
    );
}

#[test]
fn saml_message_uses_the_fallback_org() {
    assert_eq!(
        from_error_message(SAML_MSG, Some("acme")),
        Some(sso(Some("acme")))
    );
}

#[test]
fn saml_message_without_fallback_has_no_org() {
    assert_eq!(from_error_message(SAML_MSG, None), Some(sso(None)));
}

#[test]
fn unrelated_message_is_not_an_access_issue() {
    assert_eq!(
        from_error_message("Could not resolve to a Repository", Some("acme")),
        None
    );
}

// ── help URLs ───────────────────────────────────────────────────────────────

#[test]
fn oauth_issue_links_to_the_app_authorization_page() {
    assert_eq!(
        oauth("acme").help_url,
        format!(
            "https://github.com/settings/connections/applications/{}",
            crate::auth::CLIENT_ID
        )
    );
}

#[test]
fn sso_issue_with_org_links_to_the_org_sso_page() {
    assert_eq!(
        sso(Some("acme")).help_url,
        "https://github.com/orgs/acme/sso"
    );
}

#[test]
fn sso_issue_without_org_links_to_the_faq() {
    assert_eq!(sso(None).help_url, FAQ_URL);
}

#[test]
fn org_with_unsafe_characters_is_dropped_from_urls() {
    let issue = OrgAccessIssue::new(Some("acme/../x".into()), OrgAccessKind::SsoRequired);
    assert_eq!(issue.org, None);
    assert_eq!(issue.help_url, FAQ_URL);
}

// ── from_graphql_errors ─────────────────────────────────────────────────────

#[test]
fn graphql_errors_collect_issues_and_map_aliases_to_orgs() {
    let errors = json!([
        { "type": "FORBIDDEN", "path": ["pr0"], "message": SAML_MSG },
        { "type": "FORBIDDEN", "path": ["open", "nodes", 2], "message": OAUTH_MSG },
        { "type": "NOT_FOUND", "path": ["pr1"], "message": "Could not resolve" }
    ]);
    let aliases = HashMap::from([("pr0".to_string(), "bigco".to_string())]);
    assert_eq!(
        from_graphql_errors(&errors, &aliases),
        vec![sso(Some("bigco")), oauth("acme")]
    );
}

#[test]
fn graphql_errors_that_are_not_an_array_yield_nothing() {
    assert!(from_graphql_errors(&json!(null), &HashMap::new()).is_empty());
}

// ── from_rest_response ──────────────────────────────────────────────────────

#[test]
fn rest_403_with_sso_header_is_sso_required() {
    let body = json!({ "message": SAML_MSG }).to_string();
    assert_eq!(
        from_rest_response(
            403,
            Some("required; url=https://github.com/orgs/acme/sso?x=1"),
            &body,
            "acme"
        ),
        Some(sso(Some("acme")))
    );
}

#[test]
fn rest_403_with_oauth_restriction_body() {
    let body = json!({ "message": OAUTH_MSG }).to_string();
    assert_eq!(
        from_rest_response(403, None, &body, "acme"),
        Some(oauth("acme"))
    );
}

#[test]
fn rest_403_rate_limit_is_not_an_access_issue() {
    let body = json!({ "message": "API rate limit exceeded" }).to_string();
    assert_eq!(from_rest_response(403, None, &body, "acme"), None);
}

#[test]
fn rest_non_403_is_not_an_access_issue() {
    let body = json!({ "message": OAUTH_MSG }).to_string();
    assert_eq!(from_rest_response(404, None, &body, "acme"), None);
}

// ── merge ───────────────────────────────────────────────────────────────────

#[test]
fn merge_dedupes_and_keeps_order() {
    let merged = merge(
        vec![oauth("acme"), sso(Some("bigco"))],
        vec![oauth("acme"), oauth("zeta")],
    );
    assert_eq!(
        merged,
        vec![oauth("acme"), sso(Some("bigco")), oauth("zeta")]
    );
}

#[test]
fn merge_drops_orgless_sso_when_a_named_one_exists() {
    let merged = merge(vec![sso(None)], vec![sso(Some("bigco"))]);
    assert_eq!(merged, vec![sso(Some("bigco"))]);
}

#[test]
fn merge_keeps_a_single_orgless_sso() {
    assert_eq!(merge(vec![sso(None)], vec![sso(None)]), vec![sso(None)]);
}
