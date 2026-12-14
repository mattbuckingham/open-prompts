//! Unit tests for the wire request transforms.

use super::*;
use serde_json::json;

fn request_with(headers: &[(&str, &str)], body: serde_json::Value) -> WireRequest {
    WireRequest {
        method: "POST".to_string(),
        url: "https://api.example.com/v1/messages".to_string(),
        headers: headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        body,
    }
}

fn hash(character: char) -> String {
    character.to_string().repeat(64)
}

#[test]
fn masked_hides_every_credential_header_and_keeps_the_original() {
    let wire = request_with(
        &[
            ("content-type", "application/json"),
            ("X-Api-Key", "sk-ant-1234567890abcdefghijklmnopqrstuvwxyz"),
            (
                "authorization",
                "Bearer sk-openai-1234567890abcdefghijklmnop",
            ),
            ("x-goog-api-key", "AIzaSyA1234567890abcdefghijklmnopqrstu"),
            ("x-custom-token", "0123456789abcdef0123456789abcdef"),
        ],
        json!({"model": "test"}),
    );

    let masked = wire.masked();

    assert_eq!(
        masked.headers[0],
        ("content-type".to_string(), "application/json".to_string())
    );
    assert_eq!(masked.headers[1].1, "sk-ant…wxyz");
    assert_eq!(masked.headers[2].1, "Bearer sk-ope…mnop");
    assert_eq!(masked.headers[3].1, "AIzaSy…rstu");
    assert_eq!(masked.headers[4].1, "012345…cdef");
    assert_eq!(
        wire.headers[1].1,
        "sk-ant-1234567890abcdefghijklmnopqrstuvwxyz"
    );
}

#[test]
fn debug_does_not_print_auth_header_values() {
    let wire = request_with(
        &[("authorization", "Bearer sk-secret-1234567890")],
        json!({"model": "test"}),
    );
    let shown = format!("{wire:?}");
    assert!(!shown.contains("sk-secret-1234567890"));
    assert!(shown.contains("Bearer …"));
}

#[test]
fn masked_fully_hides_short_values() {
    let wire = request_with(&[("authorization", "short")], json!({}));
    assert_eq!(wire.masked().headers[0].1, "…");
}

#[test]
fn masked_is_idempotent_for_its_own_output() {
    let wire = request_with(&[("x-api-key", "sk-1234567890abcdef")], json!({}));
    let once = wire.masked();
    assert_eq!(once.masked(), once);

    let bearer = request_with(
        &[("authorization", "Bearer sk-1234567890abcdef")],
        json!({}),
    );
    let once = bearer.masked();
    assert_eq!(once.masked(), once);
}

#[test]
fn to_log_json_keeps_the_preview_shape_and_placeholders() {
    let placeholder = format!("{ATTACHMENT_PREFIX}{}", hash('a'));
    let wire = request_with(
        &[("authorization", "Bearer sk-secret-1234567890")],
        json!({
            "model": "test",
            "messages": [{"role": "user", "content": placeholder.clone()}],
        }),
    );

    let text = match wire.to_log_json() {
        Ok(text) => text,
        Err(error) => panic!("the request did not serialize: {error}"),
    };
    let logged: serde_json::Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(error) => panic!("the log JSON did not parse: {error}"),
    };

    let keys = match logged.as_object() {
        Some(object) => object.keys().cloned().collect::<Vec<_>>(),
        None => panic!("the logged request is not an object"),
    };
    assert_eq!(keys, ["method", "url", "headers", "body"]);
    assert_eq!(logged["method"], json!("POST"));
    assert_eq!(logged["url"], json!(wire.url.clone()));
    assert!(!text.contains("sk-secret-1234567890"));
    assert!(text.contains("Bearer …"));
    assert_eq!(logged["body"]["messages"][0]["content"], json!(placeholder));
}

#[test]
fn masked_keeps_the_body_exactly() {
    // The preview must equal what is sent, so a credential the user typed
    // into a param stays visible here; the doc comment says so.
    let body = json!({"token": "visible-by-design"});
    let wire = request_with(&[("authorization", "secret-1234567890")], body.clone());
    assert_eq!(wire.masked().body, body);
}

#[test]
fn body_expansion_replaces_placeholders_everywhere() -> Result<(), Box<dyn std::error::Error>> {
    let sha256 = hash('a');
    let mut attachments = HashMap::new();
    attachments.insert(sha256.clone(), b"image bytes".to_vec());
    let wire = request_with(
        &[],
        json!({
            "messages": [{
                "content": [
                    {"type": "text", "text": format!("before {ATTACHMENT_PREFIX}{sha256} after")},
                    {"type": "image", "data": format!("data:image/png;base64,{ATTACHMENT_PREFIX}{sha256}")}
                ]
            }]
        }),
    );

    let body = wire.body_for_sending(&attachments)?;
    let parsed: serde_json::Value = serde_json::from_str(&body)?;
    let content = &parsed["messages"][0]["content"];

    let expected = format!("before {} after", STANDARD.encode(b"image bytes"));
    assert_eq!(content[0]["text"], expected);
    assert_eq!(
        content[1]["data"],
        format!("data:image/png;base64,{}", STANDARD.encode(b"image bytes"))
    );
    // The request itself still holds the placeholder.
    assert!(wire.body.to_string().contains(ATTACHMENT_PREFIX));
    Ok(())
}

#[test]
fn a_missing_attachment_is_an_error() {
    let sha256 = hash('b');
    let wire = request_with(&[], json!({"text": format!("{ATTACHMENT_PREFIX}{sha256}")}));

    let result = wire.body_for_sending(&HashMap::new());
    let Err(WireError::MissingAttachment { sha256: missing }) = result else {
        panic!("expected a missing attachment, got {result:?}");
    };
    assert_eq!(missing, sha256);
}

#[test]
fn text_that_only_looks_like_a_placeholder_is_left_alone() -> Result<(), Box<dyn std::error::Error>>
{
    let wire = request_with(
        &[],
        json!({"text": "$attachment:not-a-hash and $attachment:abc"}),
    );
    let body = wire.body_for_sending(&HashMap::new())?;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body)?["text"],
        "$attachment:not-a-hash and $attachment:abc"
    );
    Ok(())
}

#[test]
fn uppercase_hashes_resolve_to_the_same_attachment() -> Result<(), Box<dyn std::error::Error>> {
    let sha256 = hash('a');
    let mut attachments = HashMap::new();
    attachments.insert(sha256.clone(), b"image bytes".to_vec());
    let wire = request_with(
        &[],
        json!({"text": format!("{ATTACHMENT_PREFIX}{}", sha256.to_ascii_uppercase())}),
    );
    let body = wire.body_for_sending(&attachments)?;
    assert!(body.contains(&STANDARD.encode(b"image bytes")));
    Ok(())
}

#[test]
fn base64_uses_the_standard_alphabet_without_line_breaks() -> Result<(), Box<dyn std::error::Error>>
{
    // 0xfb 0xff encodes to "+/8=" in the standard alphabet.
    let sha256 = hash('c');
    let mut attachments = HashMap::new();
    attachments.insert(sha256.clone(), vec![0xfb, 0xff]);
    let wire = request_with(&[], json!({"text": format!("{ATTACHMENT_PREFIX}{sha256}")}));
    let body = wire.body_for_sending(&attachments)?;
    assert!(body.contains("+/8="));
    Ok(())
}

#[test]
fn curl_output_uses_the_env_var_and_never_the_key() -> Result<(), Box<dyn std::error::Error>> {
    let wire = request_with(
        &[
            ("content-type", "application/json"),
            ("authorization", "Bearer sk-openai-secret-1234567890"),
        ],
        json!({"model": "gpt", "quote": "it's here"}),
    );

    let command = wire.to_curl("OPENAI_API_KEY", "sk-openai-secret-1234567890")?;

    assert!(command.contains("'https://api.example.com/v1/messages'"));
    assert!(command.contains(" -N "), "curl must not buffer the stream");
    assert!(command.contains("'authorization: Bearer '\"$OPENAI_API_KEY\""));
    assert!(command.contains(r#"--data-raw '{"model":"gpt","quote":"it'\''s here"}'"#));
    assert!(!command.contains("sk-openai-secret"));
    Ok(())
}

#[test]
fn an_authorization_header_not_carrying_the_key_is_masked() -> Result<(), Box<dyn std::error::Error>>
{
    let wire = request_with(
        &[("authorization", "Bearer sk-openai-secret-1234567890")],
        json!({}),
    );
    let command = wire.to_curl("OPENAI_API_KEY", "sk-another-key")?;
    assert!(command.contains("authorization: Bearer sk-ope…7890"));
    assert!(!command.contains("$OPENAI_API_KEY"));
    assert!(!command.contains("sk-openai-secret"));
    Ok(())
}

#[test]
fn a_different_authorization_credential_is_masked_even_with_a_key()
-> Result<(), Box<dyn std::error::Error>> {
    let wire = request_with(&[("authorization", "Basic dXNlcjpwYXNz")], json!({}));
    let command = wire.to_curl("PROVIDER_API_KEY", "sk-provider-key")?;
    assert!(command.contains("authorization: Basic …"));
    assert!(!command.contains("$PROVIDER_API_KEY"));
    assert!(!command.contains("dXNlcjpwYXNz"));
    Ok(())
}

#[test]
fn curl_uses_the_bare_env_var_for_api_key_headers() -> Result<(), Box<dyn std::error::Error>> {
    for name in ["x-api-key", "api-key", "x-goog-api-key"] {
        let wire = request_with(&[(name, "sk-secret-value")], json!({}));
        let command = wire.to_curl("PROVIDER_API_KEY", "sk-secret-value")?;
        assert!(command.contains(&format!("'{name}: '\"$PROVIDER_API_KEY\"")));
        assert!(!command.contains("sk-secret-value"));
    }
    Ok(())
}

#[test]
fn an_authorization_header_without_a_scheme_uses_the_bare_key()
-> Result<(), Box<dyn std::error::Error>> {
    let wire = request_with(&[("authorization", "sk-secret-value")], json!({}));
    let command = wire.to_curl("PROVIDER_API_KEY", "sk-secret-value")?;
    assert!(command.contains("'authorization: '\"$PROVIDER_API_KEY\""));
    assert!(!command.contains("sk-secret-value"));
    Ok(())
}

#[test]
fn a_custom_header_uses_the_env_var_when_it_carries_the_known_key()
-> Result<(), Box<dyn std::error::Error>> {
    let wire = request_with(&[("x-auth-token", "Token sk-provider-key")], json!({}));
    let command = wire.to_curl("PROVIDER_API_KEY", "sk-provider-key")?;
    assert!(command.contains("'x-auth-token: Token '\"$PROVIDER_API_KEY\""));
    assert!(!command.contains("sk-provider-key"));
    Ok(())
}

#[test]
fn an_api_key_header_with_a_different_credential_is_masked()
-> Result<(), Box<dyn std::error::Error>> {
    let wire = request_with(&[("x-api-key", "another-secret-123456")], json!({}));
    let command = wire.to_curl("PROVIDER_API_KEY", "sk-provider-key")?;
    assert!(command.contains("x-api-key: anothe…3456"));
    assert!(!command.contains("$PROVIDER_API_KEY"));
    Ok(())
}

#[test]
fn curl_masks_other_secret_headers() -> Result<(), Box<dyn std::error::Error>> {
    let wire = request_with(&[("x-custom-token", "0123456789abcdef")], json!({}));
    let command = wire.to_curl("SOME_KEY", "some-other-key")?;
    assert!(command.contains("x-custom-token: 012345…cdef"));
    assert!(!command.contains("0123456789abcdef"));
    Ok(())
}

#[test]
fn curl_rejects_an_env_name_the_shell_would_rewrite() {
    let wire = request_with(&[("x-api-key", "secret")], json!({}));
    for name in ["", "1KEY", "A-B", "KEY;rm", "$KEY"] {
        let result = wire.to_curl(name, "secret");
        let Err(WireError::InvalidEnvName { name: rejected }) = result else {
            panic!("expected a rejected env name, got {result:?}");
        };
        assert_eq!(rejected, name);
    }
}

#[test]
fn curl_with_a_rendered_body_uses_it_verbatim() -> Result<(), Box<dyn std::error::Error>> {
    let wire = request_with(&[("x-api-key", "secret")], json!({"text": "placeholder"}));
    let command =
        wire.to_curl_with_body("ANTHROPIC_API_KEY", "secret", r#"{"text":"expanded"}"#)?;
    assert!(command.contains(r#"--data-raw '{"text":"expanded"}'"#));
    assert!(!command.contains("placeholder"));
    Ok(())
}

#[test]
fn curl_refuses_a_body_that_contains_the_key() {
    for key in ["sk-12345", "sk-abcd-1234", "sk-0123456789abcdef"] {
        let header = format!("Bearer {key}");
        let wire = request_with(&[("authorization", header.as_str())], json!({"param": key}));
        match wire.to_curl("PROVIDER_API_KEY", key) {
            Err(WireError::KeyInBody) => {}
            other => panic!("expected the key in the body to be refused, got {other:?}"),
        }
    }
}

#[test]
fn a_key_repeated_in_the_body_and_a_header_is_refused() {
    let wire = request_with(
        &[("x-request-id", "sk-12345")],
        json!({"first": "sk-12345", "second": "sk-12345"}),
    );
    match wire.to_curl("PROVIDER_API_KEY", "sk-12345") {
        Err(WireError::KeyInBody) => {}
        other => panic!("expected the body key to be refused first, got {other:?}"),
    }
}

#[test]
fn curl_refuses_a_non_secret_header_that_contains_the_key() {
    let wire = request_with(&[("x-request-id", "id-sk-12345-abc")], json!({}));
    match wire.to_curl("PROVIDER_API_KEY", "sk-12345") {
        Err(WireError::KeyInHeader { name }) => assert_eq!(name, "x-request-id"),
        other => panic!("expected the key in a header to be refused, got {other:?}"),
    }
}

#[test]
fn a_key_inside_a_longer_credential_is_not_a_match() -> Result<(), Box<dyn std::error::Error>> {
    let wire = request_with(&[("authorization", "Bearer xsk-123y")], json!({}));
    let command = wire.to_curl("PROVIDER_API_KEY", "sk-123")?;
    assert!(!command.contains("sk-123"));
    assert!(!command.contains("$PROVIDER_API_KEY"));
    Ok(())
}

#[test]
fn an_empty_key_matches_nothing() -> Result<(), Box<dyn std::error::Error>> {
    let wire = request_with(&[("x-api-key", "")], json!({"text": ""}));
    let command = wire.to_curl("PROVIDER_API_KEY", "")?;
    assert!(!command.contains("$PROVIDER_API_KEY"));
    Ok(())
}

#[test]
fn an_env_name_is_only_validated_when_it_is_used() -> Result<(), Box<dyn std::error::Error>> {
    let plain = request_with(&[("content-type", "application/json")], json!({}));
    let command = plain.to_curl("not a valid name", "unused-key")?;
    assert!(command.starts_with("curl "));

    let keyed = request_with(&[("x-api-key", "secret")], json!({}));
    let result = keyed.to_curl("not a valid name", "secret");
    let Err(WireError::InvalidEnvName { .. }) = result else {
        panic!("expected the used env name to be rejected, got {result:?}");
    };

    // A different credential means the env var is not used, so the name is
    // not validated.
    let other = request_with(&[("x-api-key", "other-secret")], json!({}));
    assert!(other.to_curl("not a valid name", "sk-provider-key").is_ok());
    Ok(())
}

#[test]
fn an_expanded_attachment_cannot_trigger_the_body_key_check()
-> Result<(), Box<dyn std::error::Error>> {
    // "ABCDEF" encodes to "QUJDREVG", so the expanded body contains the key
    // by coincidence; the check runs on the placeholder body instead.
    let sha256 = hash('e');
    let mut attachments = HashMap::new();
    attachments.insert(sha256.clone(), b"ABCDEF".to_vec());
    let wire = request_with(
        &[],
        json!({"image": format!("{ATTACHMENT_PREFIX}{sha256}")}),
    );
    let body = wire.body_for_sending(&attachments)?;
    assert!(body.contains("QUJDREVG"));
    let command = wire.to_curl_with_body("PROVIDER_API_KEY", "QUJDREVG", &body)?;
    assert!(command.contains(&body));
    Ok(())
}

#[test]
fn curl_refuses_a_url_that_contains_the_key() {
    let mut wire = request_with(&[], json!({}));
    wire.url = "https://api.example.com?key=sk-12345".to_string();
    match wire.to_curl("PROVIDER_API_KEY", "sk-12345") {
        Err(WireError::KeyInUrl) => {}
        other => panic!("expected the URL key to be refused, got {other:?}"),
    }
}

#[test]
fn to_curl_refuses_unexpanded_placeholders() {
    let sha256 = hash('d');
    let wire = request_with(&[], json!({"text": format!("{ATTACHMENT_PREFIX}{sha256}")}));
    match wire.to_curl("SOME_KEY", "unused-key") {
        Err(WireError::UnexpandedAttachment) => {}
        other => panic!("expected unexpanded placeholders to be refused, got {other:?}"),
    }
}

#[test]
fn mask_secret_keeps_six_and_four_characters() {
    assert_eq!(
        mask_secret("abcdefghijklmnopqrstuvwxyz0123456789"),
        "abcdef…6789"
    );
    // A bare value keeps the rule it had before auth schemes were recognised.
    assert_eq!(mask_secret("abcdefghijkl"), "abcdef…ijkl");
    assert_eq!(mask_secret("abcdefghij"), "…");
    assert_eq!(mask_secret(""), "…");
}

#[test]
fn mask_secret_fully_hides_a_short_token_after_a_scheme() {
    // 6 + 4 of a 12-character Basic payload would show most of `user:pass`.
    assert_eq!(mask_secret("Basic dXNlcjpwYXNz"), "Basic …");
    assert_eq!(mask_secret("Bearer dXNlcjpwYXNz"), "Bearer …");

    // The threshold is 24 characters: one below is hidden, one at it is not.
    assert_eq!(mask_secret("Bearer 0123456789abcdefghijklm"), "Bearer …");
    assert_eq!(
        mask_secret("Bearer 0123456789abcdefghijklmn"),
        "Bearer 012345…klmn"
    );

    // A value that merely contains the marker is still masked normally.
    assert_ne!(mask_secret("abc…realsecret"), "abc…realsecret");
    assert_eq!(mask_secret("Bearer abc…realsecret"), "Bearer …");
}

#[test]
fn mask_secret_keeps_an_auth_scheme_and_masks_the_token() {
    assert_eq!(
        mask_secret("Bearer sk-secret-1234567890abcdefghij"),
        "Bearer sk-sec…ghij"
    );
    assert_eq!(mask_secret("Bearer sk-secret-1234567890"), "Bearer …");
    assert_eq!(mask_secret("Basic dXNlcjpwYXNz"), "Basic …");
    assert_eq!(mask_secret("Bearer short"), "Bearer …");
    // A value that is not `<scheme> <token>` is masked as a whole.
    assert_eq!(mask_secret("a=b; c=defghijkl"), "a=b; c…ijkl");
}
