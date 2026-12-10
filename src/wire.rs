//! The wire request: masked views, attachment placeholder expansion and curl export.
//!
//! This module describes and transforms a request. It must not perform HTTP;
//! `engine::send` does that. It is also never the source of truth for a body
//! that is sent: only `engine::assemble_request` produces one, so later code
//! cannot build a hidden request here.

use std::collections::HashMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use thiserror::Error;

/// The placeholder adapters write where image bytes will be inserted.
///
/// It is followed by the attachment's 64 hex SHA-256. The syntax is reserved:
/// a string containing a full 64-hex placeholder is expanded whether the
/// adapter or the user wrote it. The preview and the exchange log keep the
/// placeholder; only [`WireRequest::body_for_sending`] expands it.
pub const ATTACHMENT_PREFIX: &str = "$attachment:";

/// A provider request exactly as it will be sent.
///
/// `headers` keeps its order because the preview and the wire show the same
/// order. The body keeps its key order (`serde_json`'s `preserve_order`).
#[derive(Debug, Clone, PartialEq)]
pub struct WireRequest {
    /// The HTTP method, normally `POST`.
    pub method: String,
    /// The full URL, including any model or `alt=sse` query part.
    pub url: String,
    /// Headers in send order. Auth values are present here; [`Self::masked`] is
    /// what the preview, logs and curl output may show.
    pub headers: Vec<(String, String)>,
    /// The JSON body, with attachment placeholders still in place.
    pub body: serde_json::Value,
}

impl WireRequest {
    /// A copy safe to show in the preview, the exchange log and error messages.
    ///
    /// Credential-looking header values are replaced by [`mask_secret`]. The
    /// body is returned unchanged: the preview must equal what is sent (F6.1),
    /// and its attachments are already placeholders. A credential the user
    /// typed into a param therefore stays visible here by design; callers that
    /// persist the request must redact it themselves. The original request
    /// keeps the real header values.
    ///
    /// Curl output may show a masked header as `$KEY_ENV` instead; neither form
    /// contains the key.
    pub fn masked(&self) -> WireRequest {
        let headers = self
            .headers
            .iter()
            .map(|(name, value)| {
                let shown = if is_secret_header(name) {
                    mask_secret(value)
                } else {
                    value.clone()
                };
                (name.clone(), shown)
            })
            .collect();
        WireRequest {
            method: self.method.clone(),
            url: self.url.clone(),
            headers,
            body: self.body.clone(),
        }
    }

    /// The body text to send, with every attachment placeholder expanded.
    ///
    /// `attachments` maps the lowercase hex SHA-256 to the stored image bytes.
    /// A placeholder whose hash is missing is an error: sending the literal
    /// placeholder would hide the failure from the provider's error message.
    pub fn body_for_sending(
        &self,
        attachments: &HashMap<String, Vec<u8>>,
    ) -> Result<String, WireError> {
        let mut body = self.body.clone();
        expand_value(&mut body, attachments)?;
        Ok(serde_json::to_string(&body)?)
    }

    /// A runnable `curl` command that reads the API key from `key_env`.
    ///
    /// `key` is the provider's resolved key. It is used only to recognise the
    /// header that carries it; it never appears in the output. A header whose
    /// value is the key, or ends with ` <key>`, references `$key_env`; every
    /// other credential-looking header is masked.
    ///
    /// A body that still has an attachment placeholder is an error: sending
    /// the literal placeholder would fail at the provider. Expand it with
    /// [`Self::body_for_sending`] first and use [`Self::to_curl_with_body`].
    pub fn to_curl(&self, key_env: &str, key: &str) -> Result<String, WireError> {
        let body = serde_json::to_string(&self.body)?;
        if body.contains(ATTACHMENT_PREFIX) {
            return Err(WireError::UnexpandedAttachment);
        }
        self.to_curl_with_body(key_env, key, &body)
    }

    /// A runnable `curl` command with an already-rendered body.
    ///
    /// `key_env` is only validated when a header actually uses it, so a
    /// command that emits no env reference is valid with any name.
    ///
    /// `key` is used as in [`Self::to_curl`]. The exact key must not appear in
    /// the URL, in the placeholder body or in a non-secret header: that is a
    /// misconfiguration, and the command is refused rather than silently
    /// rewritten. Secret headers are substituted or masked, so they never
    /// expose it. Keys shorter than eight bytes are ignored by this check,
    /// matching storage's redaction rule; real provider keys are far longer.
    /// The body check runs on the placeholder body, so expanded base64 data
    /// cannot produce a false positive.
    pub fn to_curl_with_body(
        &self,
        key_env: &str,
        key: &str,
        body: &str,
    ) -> Result<String, WireError> {
        if contains_key(&self.url, key) {
            return Err(WireError::KeyInUrl);
        }
        // Check the placeholder body, not the rendered one: expanded base64
        // could contain the key by coincidence and must not refuse the command.
        if value_contains_key(&self.body, key) {
            return Err(WireError::KeyInBody);
        }

        let mut command = String::new();
        command.push_str("curl -sS -X ");
        command.push_str(&shell_quote(&self.method.to_ascii_uppercase()));
        command.push(' ');
        command.push_str(&shell_quote(&self.url));

        for (name, value) in &self.headers {
            command.push_str(" \\\n  -H ");
            if let Some(prefix) = key_header_prefix(name, value, key) {
                // `key_env` is validated above, so it is the only part left
                // unquoted for the shell to expand; the prefix is quoted.
                command.push_str(&shell_quote(&prefix));
                command.push_str(&env_reference(key_env)?);
            } else if is_secret_header(name) {
                let shown = format!("{name}: {}", mask_secret(value));
                command.push_str(&shell_quote(&shown));
            } else {
                if contains_key(value, key) {
                    return Err(WireError::KeyInHeader { name: name.clone() });
                }
                command.push_str(&shell_quote(&format!("{name}: {value}")));
            }
        }

        command.push_str(" \\\n  --data-raw ");
        command.push_str(&shell_quote(body));
        Ok(command)
    }
}

/// Why a request cannot be transformed as asked.
#[derive(Debug, Error)]
pub enum WireError {
    /// A placeholder names a hash that is not in the attachment set.
    #[error("attachment {sha256} is missing")]
    MissingAttachment {
        /// The hash the body asked for.
        sha256: String,
    },
    /// The JSON value could not be serialized into a body.
    #[error("cannot serialize the request body: {0}")]
    Json(#[from] serde_json::Error),
    /// The env var name would break the shell command or expand to nothing.
    #[error("`{name}` is not a valid environment variable name")]
    InvalidEnvName {
        /// The rejected name.
        name: String,
    },
    /// The body still carries an attachment placeholder.
    #[error("the body still has an attachment placeholder; expand it with body_for_sending first")]
    UnexpandedAttachment,
    /// The exact API key appears in the body.
    #[error("the body contains the API key; remove it from params before copying as curl")]
    KeyInBody,
    /// The exact API key appears in the URL.
    #[error("the URL contains the API key; remove it before copying as curl")]
    KeyInUrl,
    /// The exact API key appears in a header that is not treated as a credential.
    #[error("header `{name}` contains the API key; remove it before copying as curl")]
    KeyInHeader {
        /// The header that repeats the key.
        name: String,
    },
}

/// Whether a header name usually carries a credential.
///
/// The check is deliberately broad: it drives masking in the preview, the
/// exchange log and exports, where a false positive only hides a harmless
/// value while a false negative leaks a key.
pub(crate) fn is_secret_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "authorization"
        || name == "proxy-authorization"
        || name == "cookie"
        || name == "set-cookie"
        || name.contains("api-key")
        || name.contains("api_key")
        || name.contains("apikey")
        || name.contains("auth")
        || name.contains("credential")
        || name.contains("token")
        || name.contains("secret")
        || name.contains("password")
        || name.contains("passwd")
        || name.ends_with("-key")
}

/// Mask a secret for display: keep the first six and last four characters.
///
/// Short values are fully masked to a single `…`, so every short secret looks
/// the same. The result is safe to show but never reversible, which is why
/// stored and logged values use it too. Exports use a stricter full replacement;
/// these two paths must not be treated as interchangeable.
pub(crate) fn mask_secret(value: &str) -> String {
    let characters = value.chars().collect::<Vec<_>>();
    if characters.len() <= 10 {
        return "…".to_string();
    }
    let prefix = characters[..6].iter().collect::<String>();
    let suffix = characters[characters.len() - 4..]
        .iter()
        .collect::<String>();
    format!("{prefix}…{suffix}")
}

/// The header text before the key, if this header carries that key.
///
/// Any secret header qualifies when its value is exactly the key or
/// `<scheme> <key>` (one space), so a provider key in a custom header still
/// becomes `$KEY_ENV`. Other layouts (cookies, multi-token values, Basic with a
/// base64 payload) are masked rather than risking a wrong substitution.
fn key_header_prefix(name: &str, value: &str, key: &str) -> Option<String> {
    if key.is_empty() || !is_secret_header(name) {
        return None;
    }
    if value == key {
        return Some(format!("{name}: "));
    }
    match value.rsplit_once(' ') {
        Some((before, token)) if token == key => Some(format!("{name}: {before} ")),
        _ => None,
    }
}

/// Secrets shorter than this are not searched for in free text.
///
/// Storage uses the same threshold when it replaces secrets in a response.
pub(crate) const MIN_SECRET_LEN: usize = 8;

/// Whether any string in the value repeats the key.
fn value_contains_key(value: &serde_json::Value, key: &str) -> bool {
    match value {
        serde_json::Value::String(text) => contains_key(text, key),
        serde_json::Value::Array(items) => items.iter().any(|item| value_contains_key(item, key)),
        serde_json::Value::Object(map) => map.values().any(|item| value_contains_key(item, key)),
        _ => false,
    }
}

/// Whether `text` repeats the key.
///
/// Very short values are ignored, matching storage's redaction rule: treating a
/// one-character key as present everywhere would refuse nearly every command.
fn contains_key(text: &str, key: &str) -> bool {
    key.len() >= MIN_SECRET_LEN && text.contains(key)
}

/// The shell form of an env var reference, validating the name first.
///
/// The result is a double-quoted word. The header prefix before it is a
/// single-quoted word; adjacent quoted words concatenate into one argument, so
/// the prefix never goes through the shell's expansion rules.
///
/// This is the only place `key_env` is written into a command.
fn env_reference(name: &str) -> Result<String, WireError> {
    if !is_valid_env_name(name) {
        return Err(WireError::InvalidEnvName {
            name: name.to_string(),
        });
    }
    Ok(format!("\"${name}\""))
}

/// Whether `name` can be written as `$name` without the shell changing it.
fn is_valid_env_name(name: &str) -> bool {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// Wrap `text` in single quotes so the shell treats it literally.
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Expand placeholders inside every string in the value.
fn expand_value(
    value: &mut serde_json::Value,
    attachments: &HashMap<String, Vec<u8>>,
) -> Result<(), WireError> {
    match value {
        serde_json::Value::String(text) => {
            if text.contains(ATTACHMENT_PREFIX) {
                *text = expand_placeholders(text, attachments)?;
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                expand_value(item, attachments)?;
            }
        }
        serde_json::Value::Object(map) => {
            for item in map.values_mut() {
                expand_value(item, attachments)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Replace every `$attachment:<64 hex>` in `text`, keeping ordinary text.
///
/// A prefix not followed by 64 hex digits is literal text. A full 64-hex
/// placeholder whose hash is missing is always an error.
fn expand_placeholders(
    text: &str,
    attachments: &HashMap<String, Vec<u8>>,
) -> Result<String, WireError> {
    let mut expanded = String::with_capacity(text.len());
    let mut rest = text;

    // `ATTACHMENT_PREFIX` is ASCII, so the offsets are always char boundaries.
    while let Some(start) = rest.find(ATTACHMENT_PREFIX) {
        expanded.push_str(&rest[..start]);
        let after_prefix = &rest[start + ATTACHMENT_PREFIX.len()..];

        // A hash is 64 ASCII bytes. Anything else is ordinary text, not a
        // placeholder, so it is copied through untouched.
        let candidate = after_prefix
            .get(..64)
            .filter(|candidate| candidate.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .map(str::to_ascii_lowercase);
        let Some(sha256) = candidate else {
            expanded.push_str(ATTACHMENT_PREFIX);
            rest = after_prefix;
            continue;
        };

        // Hashes are canonically lowercase, so a placeholder in either case
        // names the same stored bytes.
        let Some(bytes) = attachments.get(&sha256) else {
            return Err(WireError::MissingAttachment { sha256 });
        };
        expanded.push_str(&STANDARD.encode(bytes));
        // The previous block matched 64 ASCII hex bytes, so byte 64 is a
        // char boundary.
        rest = &after_prefix[64..];
    }

    expanded.push_str(rest);
    Ok(expanded)
}

#[cfg(test)]
mod tests {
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
                ("X-Api-Key", "sk-ant-1234567890abcdef"),
                ("authorization", "Bearer sk-openai-1234567890"),
                ("x-goog-api-key", "AIzaSyA1234567890abcdef"),
                ("x-custom-token", "0123456789abcdef"),
            ],
            json!({"model": "test"}),
        );

        let masked = wire.masked();

        assert_eq!(
            masked.headers[0],
            ("content-type".to_string(), "application/json".to_string())
        );
        assert_eq!(masked.headers[1].1, "sk-ant…cdef");
        assert_eq!(masked.headers[2].1, "Bearer…7890");
        assert_eq!(masked.headers[3].1, "AIzaSy…cdef");
        assert_eq!(masked.headers[4].1, "012345…cdef");
        assert_eq!(wire.headers[1].1, "sk-ant-1234567890abcdef");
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
    fn text_that_only_looks_like_a_placeholder_is_left_alone()
    -> Result<(), Box<dyn std::error::Error>> {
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
    fn base64_uses_the_standard_alphabet_without_line_breaks()
    -> Result<(), Box<dyn std::error::Error>> {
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
        assert!(command.contains("'authorization: Bearer '\"$OPENAI_API_KEY\""));
        assert!(command.contains(r#"--data-raw '{"model":"gpt","quote":"it'\''s here"}'"#));
        assert!(!command.contains("sk-openai-secret"));
        Ok(())
    }

    #[test]
    fn an_authorization_header_not_carrying_the_key_is_masked()
    -> Result<(), Box<dyn std::error::Error>> {
        let wire = request_with(
            &[("authorization", "Bearer sk-openai-secret-1234567890")],
            json!({}),
        );
        let command = wire.to_curl("OPENAI_API_KEY", "sk-another-key")?;
        assert!(command.contains("authorization: Bearer…7890"));
        assert!(!command.contains("$OPENAI_API_KEY"));
        assert!(!command.contains("sk-openai-secret"));
        Ok(())
    }

    #[test]
    fn a_different_authorization_credential_is_masked_even_with_a_key()
    -> Result<(), Box<dyn std::error::Error>> {
        let wire = request_with(&[("authorization", "Basic dXNlcjpwYXNz")], json!({}));
        let command = wire.to_curl("PROVIDER_API_KEY", "sk-provider-key")?;
        assert!(command.contains("authorization: Basic …YXNz"));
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
        assert_eq!(mask_secret("abcdefghijkl"), "abcdef…ijkl");
        assert_eq!(mask_secret("abcdefghij"), "…");
        assert_eq!(mask_secret(""), "…");
    }
}
