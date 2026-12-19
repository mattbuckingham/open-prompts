//! The wire request: masked views, attachment placeholder expansion and curl export.
//! Never performs HTTP, or builds a body: only `engine::assemble_request` does.

use std::collections::HashMap;
use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use thiserror::Error;

/// Followed by the attachment's 64-hex SHA-256. The preview and exchange log keep the
/// placeholder; only [`WireRequest::body_for_sending`] expands it.
pub const ATTACHMENT_PREFIX: &str = "$attachment:";

/// Header and body key order are kept, so the preview shows the order that is sent.
#[derive(Clone, PartialEq)]
pub struct WireRequest {
    pub method: String,
    pub url: String,
    /// Auth values are real here; [`Self::masked`] is what may be shown.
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
    /// Masks credential-looking headers. The body is unchanged because the preview must
    /// equal what is sent (F6.1), so a key typed into a param stays visible: callers that
    /// store the result must redact it.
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

    /// The exchange log's shape, `{"method", "url", "headers", "body"}`, with placeholders kept.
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

    /// `attachments` maps lowercase hex SHA-256 to image bytes. A missing hash is an error,
    /// because sending the literal placeholder would hide the failure.
    pub fn body_for_sending(
        &self,
        attachments: &HashMap<String, Vec<u8>>,
    ) -> Result<String, WireError> {
        let mut body = self.body.clone();
        expand_value(&mut body, attachments)?;
        Ok(serde_json::to_string(&body)?)
    }

    /// A header whose value is `key` or ends with ` <key>` becomes `$key_env`; other
    /// credential-looking headers are masked. Errors if the body still has a placeholder:
    /// expand it and use [`Self::to_curl_with_body`].
    pub fn to_curl(&self, key_env: &str, key: &str) -> Result<String, WireError> {
        let body = serde_json::to_string(&self.body)?;
        if body.contains(ATTACHMENT_PREFIX) {
            return Err(WireError::UnexpandedAttachment);
        }
        self.to_curl_with_body(key_env, key, &body)
    }

    /// Refuses the command when `key` appears in the URL, the placeholder body or a
    /// non-secret header. Keys shorter than [`MIN_SECRET_LEN`] are not searched for.
    pub fn to_curl_with_body(
        &self,
        key_env: &str,
        key: &str,
        body: &str,
    ) -> Result<String, WireError> {
        if contains_key(&self.url, key) {
            return Err(WireError::KeyInUrl);
        }
        // Expanded base64 could contain the key by coincidence.
        if value_contains_key(&self.body, key) {
            return Err(WireError::KeyInBody);
        }

        let mut command = String::new();
        // `-N` turns off buffering so a streamed reply shows as it arrives.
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
    MissingAttachment { sha256: String },
    #[error("cannot serialize the request body: {0}")]
    Json(#[from] serde_json::Error),
    #[error("`{name}` is not a valid environment variable name")]
    InvalidEnvName { name: String },
    #[error("the body still has an attachment placeholder; expand it with body_for_sending first")]
    UnexpandedAttachment,
    #[error("the body contains the API key; remove it from params before copying as curl")]
    KeyInBody,
    #[error("the URL contains the API key; remove it before copying as curl")]
    KeyInUrl,
    #[error("header `{name}` contains the API key; remove it before copying as curl")]
    KeyInHeader { name: String },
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

/// Values of ten characters or fewer become `…`. A `<scheme> <token>` value keeps the
/// scheme and masks only the token. Exports use a stricter full replacement.
pub(crate) fn mask_secret(value: &str) -> String {
    // Don't re-mask a stored value. The shape is matched exactly, so a key that
    // happens to contain `…` is still masked.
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

/// `…`, or six characters, `…`, four characters, after an optional auth scheme.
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

/// Only `<key>` or `<scheme> <key>` becomes `$KEY_ENV`. Other layouts (cookies, Basic)
/// are masked rather than risk a wrong substitution.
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

/// Short keys are ignored: a one-character key would match nearly every command.
fn contains_key(text: &str, key: &str) -> bool {
    key.len() >= MIN_SECRET_LEN && text.contains(key)
}

/// A double-quoted word that joins the single-quoted prefix, so the shell expands only
/// the env name. The only place `key_env` is written into a command.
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

        // Anything but 64 hex digits is ordinary text.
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
        // The 64 matched bytes are ASCII, so this is a char boundary.
        rest = &after_prefix[64..];
    }

    expanded.push_str(rest);
    Ok(expanded)
}

#[cfg(test)]
mod tests;
