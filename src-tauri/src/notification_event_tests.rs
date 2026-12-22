use super::*;

#[test]
fn notification_kind_serializes_to_snake_case() {
    let json = serde_json::to_string(&NotificationKind::PrAttention).unwrap();
    assert_eq!(json, r#""pr_attention""#);

    let json = serde_json::to_string(&NotificationKind::WorkflowSuccess).unwrap();
    assert_eq!(json, r#""workflow_success""#);

    let json = serde_json::to_string(&NotificationKind::WorkflowFailure).unwrap();
    assert_eq!(json, r#""workflow_failure""#);

    let json = serde_json::to_string(&NotificationKind::Follow).unwrap();
    assert_eq!(json, r#""follow""#);

    let json = serde_json::to_string(&NotificationKind::Unfollow).unwrap();
    assert_eq!(json, r#""unfollow""#);

    let json = serde_json::to_string(&NotificationKind::Version).unwrap();
    assert_eq!(json, r#""version""#);

    let json = serde_json::to_string(&NotificationKind::Error).unwrap();
    assert_eq!(json, r#""error""#);
}

#[test]
fn notification_event_serializes_completely() {
    let event = NotificationEvent {
        id: "test-123".to_string(),
        kind: NotificationKind::PrAttention,
        title: "PR needs review".to_string(),
        body: "Changes requested".to_string(),
        url: Some("https://github.com/org/repo/pull/1".to_string()),
        pr_urls: vec!["https://github.com/org/repo/pull/1".to_string()],
        actions: vec![],
        auto_dismiss_ms: None,
        timestamp: 1700000000,
    };

    let json: serde_json::Value = serde_json::to_value(&event).unwrap();
    assert_eq!(json["id"], "test-123");
    assert_eq!(json["kind"], "pr_attention");
    assert_eq!(json["title"], "PR needs review");
    assert_eq!(json["body"], "Changes requested");
    assert_eq!(json["url"], "https://github.com/org/repo/pull/1");
    assert_eq!(json["pr_urls"][0], "https://github.com/org/repo/pull/1");
    assert!(json["actions"].as_array().unwrap().is_empty());
    assert!(json["auto_dismiss_ms"].is_null());
    assert_eq!(json["timestamp"], 1700000000);
}

#[test]
fn notification_event_with_actions() {
    let event = NotificationEvent {
        id: "version-1".to_string(),
        kind: NotificationKind::Version,
        title: "New Version Available".to_string(),
        body: "v1.0.0 is available".to_string(),
        url: Some("https://github.com/org/repo/releases/tag/v1.0.0".to_string()),
        pr_urls: vec![],
        actions: vec![
            NotificationAction {
                label: "Update Now".to_string(),
                action: "open_url".to_string(),
            },
            NotificationAction {
                label: "Later".to_string(),
                action: "dismiss".to_string(),
            },
        ],
        auto_dismiss_ms: Some(0),
        timestamp: 1700000000,
    };

    let json: serde_json::Value = serde_json::to_value(&event).unwrap();
    assert_eq!(json["kind"], "version");
    assert_eq!(json["actions"].as_array().unwrap().len(), 2);
    assert_eq!(json["actions"][0]["label"], "Update Now");
    assert_eq!(json["actions"][0]["action"], "open_url");
    assert_eq!(json["actions"][1]["label"], "Later");
    assert_eq!(json["auto_dismiss_ms"], 0);
}
