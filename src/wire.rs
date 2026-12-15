//! The wire request: masked views, attachment placeholder expansion and curl export.
//! Never performs HTTP, or builds a body: only `engine::assemble_request` does.

use std::collections::HashMap;
use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use thiserror::Error;

/// Followed by the attachment's 64 hex SHA-256. The syntax is reserved: a string
/// containing a full 64-hex placeholder is expanded whether the adapter or the user
/// wrote it. The preview and the exchange log keep the placeholder; only
/// [`WireRequest::body_for_sending`] expands it.
pub const ATTACHMENT_PREFIX: &str = "$attachment:";

/// Header order is kept because the preview and the wire show the same order;
/// the body keeps its key order (`serde_json`'s `preserve_order`).
#[derive(Clone, PartialEq)]
pub struct WireRequest {
    pub method: String,
    pub url: String,
    /// In send order. Auth values are present here; [`Self::masked`] is what the
    /// preview, logs and curl output may show.
    pub headers: Vec<(String, String)>,
    /// With attachment placeholders still in place.
    pub body: serde_json::Value,
}

/// Formats the masked request, so debug output and panics never print a key.
impl fmt::Debug for WireRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let masked = self.masked();
        formatter
            .debug_struct("WireRequest")
            .field("method", &masked.method)
            .field("url", &masked.url)
            .field("headers", &masked.headers)
            .field("body", &masked.body)
            .finish()
    }
}

impl WireRequest {
    /// Credential-looking header values are replaced by [`mask_secret`]. The body is
    /// returned unchanged: the preview must equal what is sent (F6.1), and its
    /// attachments are already placeholders. A credential the user typed into a param
    /// therefore stays visible here by design; callers that persist the request must
    /// redact it themselves. The original request keeps the real header values.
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

    /// Serialized in the shape the exchange log stores: `{"method", "url", "headers", "body"}`.
    /// The body keeps its attachment placeholders: the log records what the preview showed,
    /// not the expanded base64.
    pub fn to_log_json(&self) -> Result<String, WireError> {
        let masked = self.masked();
        let value = serde_json::json!({
            "method": masked.method,
            "url": masked.url,
            "headers": masked.headers,
            "body": masked.body,
        });
        Ok(serde_json::to_string(&value)?)
    }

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
        // `-N` disables curl's output buffering, so a streamed reply appears as
        // it arrives instead of in one block at the end.
        command.push_str("curl -sS -N -X ");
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

#[derive(Debug, Error)]
pub enum WireError {
    #[error("attachment {sha256} is missing")]
    MissingAttachment {
        /// The hash the body asked for.
        sha256: String,
    },
    #[error("cannot serialize the request body: {0}")]
    Json(#[from] serde_json::Error),
    #[error("`{name}` is not a valid environment variable name")]
    InvalidEnvName {
        /// The rejected name.
        name: String,
    },
    #[error("the body still has an attachment placeholder; expand it with body_for_sending first")]
    UnexpandedAttachment,
    #[error("the body contains the API key; remove it from params before copying as curl")]
    KeyInBody,
    #[error("the URL contains the API key; remove it before copying as curl")]
    KeyInUrl,
    #[error("header `{name}` contains the API key; remove it before copying as curl")]
    KeyInHeader {
        /// The header that repeats the key.
        name: String,
    },
}

/// Broad on purpose: it drives masking in the preview, exchange log and exports,
/// where a false positive only hides a harmless value while a false negative leaks a key.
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

/// Values of ten characters or fewer are fully masked to a single `…`; the result is
/// safe to show but never reversible, so stored and logged values use it too.
/// Exports use a stricter full replacement; the two paths are not interchangeable.
///
/// A `<scheme> <token>` value (such as `Bearer sk-…`) keeps the scheme and masks only
/// the token, so `Bearer` does not eat the visible characters of the key. A short
/// token after a scheme is masked in full via [`mask_scheme_token`].
pub(crate) fn mask_secret(value: &str) -> String {
    // A stored, already-masked value must not be masked into a different form.
    // The shape is checked exactly (not `contains`), so a credential that
    // happens to contain an ellipsis is still masked.
    if is_masked(value) {
        return value.to_string();
    }
    match value.split_once(' ') {
        Some((scheme, token)) if is_scheme(scheme) && is_single_token(token) => {
            format!("{scheme} {}", mask_scheme_token(token))
        }
        _ => mask_token(value),
    }
}

/// The shape is `…`, or six characters, `…`, four characters, after an optional
/// auth scheme. Nothing else is treated as masked, so a real credential is never
/// passed through on the strength of its content.
fn is_masked(value: &str) -> bool {
    let token = match value.split_once(' ') {
        Some((scheme, token)) if is_scheme(scheme) && is_single_token(token) => token,
        _ => value,
    };
    if token == "…" {
        return true;
    }
    match token.rsplit_once('…') {
        Some((prefix, suffix)) => prefix.chars().count() == 6 && suffix.chars().count() == 4,
        None => false,
    }
}

/// Keeping ten visible characters of a 12-character Basic payload hides only two of
/// them, and those decode to most of `user:pass`. Real provider keys are 40 characters
/// or more, so they keep the six-and-four form.
const MASK_SCHEME_TOKEN_MIN_LEN: usize = 24;

fn is_scheme(text: &str) -> bool {
    (3..=10).contains(&text.len())
        && text
            .chars()
            .all(|character| character.is_ascii_alphabetic())
}

fn is_single_token(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_whitespace)
}

fn mask_token(value: &str) -> String {
    let characters = value.chars().collect::<Vec<_>>();
    if characters.len() <= 10 {
        return "…".to_string();
    }
    six_and_four(&characters)
}

fn mask_scheme_token(value: &str) -> String {
    let characters = value.chars().collect::<Vec<_>>();
    if characters.len() < MASK_SCHEME_TOKEN_MIN_LEN {
        return "…".to_string();
    }
    six_and_four(&characters)
}

fn six_and_four(characters: &[char]) -> String {
    let prefix = characters[..6].iter().collect::<String>();
    let suffix = characters[characters.len() - 4..]
        .iter()
        .collect::<String>();
    format!("{prefix}…{suffix}")
}

/// Any secret header whose value is exactly the key or `<scheme> <key>` (one space)
/// becomes `$KEY_ENV`, so a provider key in a custom header still works. Other layouts
/// (cookies, multi-token values, Basic with a base64 payload) are masked rather than
/// risking a wrong substitution.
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

/// Secrets shorter than this are not searched for in free text, matching storage's
/// threshold when it replaces secrets in a response.
pub(crate) const MIN_SECRET_LEN: usize = 8;

fn value_contains_key(value: &serde_json::Value, key: &str) -> bool {
    match value {
        serde_json::Value::String(text) => contains_key(text, key),
        serde_json::Value::Array(items) => items.iter().any(|item| value_contains_key(item, key)),
        serde_json::Value::Object(map) => map.values().any(|item| value_contains_key(item, key)),
        _ => false,
    }
}

/// Very short values are ignored, matching storage's redaction rule: treating a
/// one-character key as present everywhere would refuse nearly every command.
fn contains_key(text: &str, key: &str) -> bool {
    key.len() >= MIN_SECRET_LEN && text.contains(key)
}

/// The result is a double-quoted word. The header prefix before it is a
/// single-quoted word; adjacent quoted words concatenate into one argument, so
/// the prefix never goes through the shell's expansion rules.
/// This is the only place `key_env` is written into a command.
fn env_reference(name: &str) -> Result<String, WireError> {
    if !is_valid_env_name(name) {
        return Err(WireError::InvalidEnvName {
            name: name.to_string(),
        });
    }
    Ok(format!("\"${name}\""))
}

fn is_valid_env_name(name: &str) -> bool {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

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
mod tests;
