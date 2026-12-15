//! Tests for the request preview screen.

use super::*;

const RESERVED: &[&str] = &["model", "messages", "system", "stream"];

fn wire() -> WireRequest {
    WireRequest {
        method: "POST".to_string(),
        url: "https://api.anthropic.com/v1/messages".to_string(),
        headers: vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("x-api-key".to_string(), "test-key-0123456789".to_string()),
        ],
        body: serde_json::json!({
            "model": "claude-opus-5-5",
            "max_tokens": 10,
            "messages": [],
            "stream": true,
            "custom": {"on": true},
        }),
    }
}

fn preview() -> RequestPreview {
    RequestPreview::new(
        "anthropic",
        wire(),
        None,
        Some("ANTHROPIC_API_KEY".to_string()),
        "test-key-0123456789".to_string(),
        RESERVED,
    )
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(character: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(character), KeyModifiers::CONTROL)
}

#[test]
fn starts_with_the_assembled_body() {
    let preview = preview();
    let body = preview.body_text();
    assert!(body.contains("\"max_tokens\": 10"), "body: {body}");
    assert!(
        body.contains("\"model\": \"claude-opus-5-5\""),
        "body: {body}"
    );
    assert!(preview.error().is_none());
}

#[test]
fn ctrl_s_returns_the_edited_body_and_esc_cancels() {
    let mut preview = preview();
    preview.replace_body_text(r#"{"model": "other", "custom": 1}"#);

    match preview.handle_key(ctrl('s')) {
        Some(PreviewEvent::Send { wire, .. }) => {
            assert_eq!(
                wire.body,
                serde_json::json!({"model": "other", "custom": 1})
            );
        }
        other => panic!("expected a send, got {other:?}"),
    }
    assert_eq!(
        preview.handle_key(key(KeyCode::Esc)),
        Some(PreviewEvent::Cancel)
    );
}

#[test]
fn invalid_json_is_refused_and_keeps_the_screen_open() {
    let mut preview = preview();
    preview.replace_body_text("{broken");
    assert_eq!(preview.handle_key(ctrl('s')), None);
    assert!(
        preview
            .error()
            .is_some_and(|error| error.contains("Invalid JSON")),
        "error: {:?}",
        preview.error()
    );

    preview.replace_body_text("[]");
    assert_eq!(preview.handle_key(ctrl('s')), None);
    assert!(
        preview
            .error()
            .is_some_and(|error| error.contains("JSON object")),
        "error: {:?}",
        preview.error()
    );
}

#[test]
fn ctrl_k_keeps_only_the_fields_the_adapter_does_not_own() {
    let mut preview = preview();
    match preview.handle_key(ctrl('k')) {
        Some(PreviewEvent::KeepParams(params)) => {
            assert_eq!(params.get("max_tokens"), Some(&serde_json::json!(10)));
            assert_eq!(params.get("custom"), Some(&serde_json::json!({"on": true})));
            for reserved in RESERVED {
                assert!(!params.contains_key(*reserved), "kept `{reserved}`");
            }
        }
        other => panic!("expected kept params, got {other:?}"),
    }
}

#[test]
fn an_unbound_ctrl_key_leaves_the_body_alone() {
    let mut preview = preview();
    let before = preview.body_text();
    assert_eq!(preview.handle_key(ctrl('d')), None);
    assert_eq!(preview.body_text(), before);
    assert_eq!(preview.handle_key(ctrl('n')), None);
    assert_eq!(preview.body_text(), before);
}

#[test]
fn ctrl_y_returns_a_curl_command_without_the_key() {
    let mut preview = preview();
    match preview.handle_key(ctrl('y')) {
        Some(PreviewEvent::CopyCurl(command)) => {
            assert!(command.contains("$ANTHROPIC_API_KEY"), "command: {command}");
            assert!(!command.contains("test-key-0123456789"), "leaked the key");
        }
        other => panic!("expected a curl command, got {other:?}"),
    }
}

#[test]
fn ctrl_y_explains_a_missing_key_env() {
    let mut preview = RequestPreview::new(
        "anthropic",
        wire(),
        None,
        None,
        "test-key-0123456789".to_string(),
        RESERVED,
    );
    assert_eq!(preview.handle_key(ctrl('y')), None);
    assert!(
        preview
            .error()
            .is_some_and(|error| error.contains("api_key_env")),
        "error: {:?}",
        preview.error()
    );
}

#[test]
fn every_listed_key_is_handled() {
    for (label, _) in KEYS {
        for event in crate::tui::screens::key_events_for_label(label) {
            let mut preview = preview();
            let before = preview.body_text();
            let handled = match event.modifiers {
                KeyModifiers::CONTROL if event.code == KeyCode::Char('s') => {
                    preview.handle_key(event).is_some()
                }
                KeyModifiers::CONTROL if event.code == KeyCode::Char('k') => {
                    preview.handle_key(event).is_some()
                }
                KeyModifiers::CONTROL if event.code == KeyCode::Char('y') => {
                    preview.handle_key(event).is_some()
                }
                KeyModifiers::CONTROL => false,
                _ if event.code == KeyCode::Esc => preview.handle_key(event).is_some(),
                _ => {
                    preview.handle_key(event);
                    preview.body_text() != before
                }
            };
            assert!(handled, "{label}: {event:?}");
        }
    }
}
