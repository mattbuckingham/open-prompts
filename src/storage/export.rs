//! Chat export to Markdown and JSON.
//!
//! Exports are read-only snapshots. This module must not modify stored data,
//! read the prompt file or perform HTTP; the caller passes in the prompt file's
//! current contents.

use serde_json::Value;

use super::{Chat, ChatId, Message, Result, is_secret_header};

/// The chat fields an export may contain.
///
/// Headers are deliberately omitted: chat headers can carry credentials, and
/// the key-masking rule wins over JSON "full fidelity". Params are included,
/// but any credential-looking header value that appears in them is replaced so
/// a duplicated secret cannot slip out through a param.
#[derive(serde::Serialize)]
struct JsonChat<'a> {
    id: ChatId,
    title: &'a str,
    provider: &'a str,
    model: &'a str,
    prompt_path: Option<&'a std::path::PathBuf>,
    params: &'a Value,
    preview_before_send: Option<bool>,
    pinned: bool,
    created_at: i64,
    updated_at: i64,
}

/// A full JSON snapshot of a chat without its headers.
///
/// Messages include their visible text, thinking, status, usage and attachment
/// metadata. Assistant native replay content is skipped by `Message`'s
/// serializer because it can contain provider-signed reasoning.
#[derive(serde::Serialize)]
struct JsonExport<'a> {
    chat: JsonChat<'a>,
    prompt_contents: Option<&'a str>,
    messages: &'a [Message],
}

/// Render a chat as Markdown for reading and sharing.
///
/// `prompt_contents` is the system prompt file's current text, or `None` when
/// the chat has no file or the caller could not read it.
///
/// Message bodies are written as raw Markdown on purpose: headings and code
/// fences in a reply should look the same in the export as in the app.
pub fn to_markdown(chat: &Chat, messages: &[Message], prompt_contents: Option<&str>) -> String {
    let secrets = header_secrets(chat);
    let mut out = String::new();
    out.push_str("# ");
    out.push_str(&heading_text(&redact_text(&chat.title, &secrets)));
    out.push_str("\n\n");
    let target = inline_code(&format!("{}:{}", chat.provider, chat.model));
    out.push_str(&format!("Target: `{target}`\n\n"));
    push_system_prompt(&mut out, chat, prompt_contents, &secrets);

    for message in messages {
        let role = match message.role {
            super::Role::User => "User",
            super::Role::Assistant => "Assistant",
        };
        out.push_str("## ");
        out.push_str(role);
        out.push_str("\n\n");
        out.push_str(&redact_text(&message.content, &secrets));
        out.push_str("\n\n");
        if !message.attachments.is_empty() {
            let names = message
                .attachments
                .iter()
                .map(|attachment| {
                    format!(
                        "`{}`",
                        inline_code(&redact_text(&attachment.filename, &secrets))
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str("Images: ");
            out.push_str(&names);
            out.push_str("\n\n");
        }
    }
    out
}

/// Append the chat's system prompt section, with its stored path.
fn push_system_prompt(
    out: &mut String,
    chat: &Chat,
    prompt_contents: Option<&str>,
    secrets: &[String],
) {
    let Some(path) = &chat.prompt_path else {
        out.push_str("System prompt file: none\n\n");
        return;
    };
    // Stored paths are UTF-8 (see `path_to_string`); the display fallback is
    // only for paths written by an older build.
    let path = match path.to_str() {
        Some(text) => inline_code(text),
        None => inline_code(&path.display().to_string()),
    };
    let path = redact_text(&path, secrets);
    out.push_str(&format!("System prompt file: `{path}`\n\n"));
    out.push_str("## System prompt\n\n");
    match prompt_contents {
        Some(contents) => {
            out.push_str(&redact_text(contents.trim_end(), secrets));
            out.push_str("\n\n");
        }
        None => out.push_str("_The system prompt file could not be read._\n\n"),
    }
}

/// Render a chat as pretty-printed JSON, including params and visible content.
///
/// Chat headers are left out because they may hold credentials; assistant
/// native replay content is left out because it is provider-internal. See
/// [`JsonChat`].
pub fn to_json(chat: &Chat, messages: &[Message], prompt_contents: Option<&str>) -> Result<String> {
    let params = redacted_params(chat);
    let secrets = header_secrets(chat);
    let prompt_contents = prompt_contents.map(|text| redact_text(text, &secrets));
    let export = JsonExport {
        chat: JsonChat {
            id: chat.id,
            title: &chat.title,
            provider: &chat.provider,
            model: &chat.model,
            prompt_path: chat.prompt_path.as_ref(),
            params: &params,
            preview_before_send: chat.preview_before_send,
            pinned: chat.pinned,
            created_at: chat.created_at,
            updated_at: chat.updated_at,
        },
        prompt_contents: prompt_contents.as_deref(),
        messages,
    };
    Ok(serde_json::to_string_pretty(&export)?)
}

/// Clone the params, redacting secret-named fields and credential values.
fn redacted_params(chat: &Chat) -> Value {
    let mut params = Value::Object(chat.params.clone());
    redact_named_params(&mut params);
    let secrets = header_secrets(chat);
    redact_header_values(&mut params, &secrets);
    params
}

/// Redact every param whose name looks like a credential.
fn redact_named_params(value: &mut Value) {
    match value {
        Value::Array(items) => {
            for item in items {
                redact_named_params(item);
            }
        }
        Value::Object(map) => {
            for (name, item) in map.iter_mut() {
                if is_secret_header(name) {
                    *item = Value::String("[redacted]".to_string());
                } else {
                    redact_named_params(item);
                }
            }
        }
        _ => {}
    }
}

/// Credential values from chat headers, including tokens inside them.
fn header_secrets(chat: &Chat) -> Vec<String> {
    let mut secrets = Vec::new();
    for (name, value) in &chat.headers {
        if is_secret_header(name) && !value.is_empty() {
            secrets.extend(secret_parts(value));
        }
    }
    secrets
}

/// The full header value plus the token or cookie value inside it.
fn secret_parts(value: &str) -> Vec<String> {
    let mut parts = vec![value.to_string()];
    for token in value.split_whitespace() {
        let lowered = token.to_ascii_lowercase();
        if lowered != "bearer" && lowered != "basic" && lowered != "token" && token.len() >= 6 {
            parts.push(token.to_string());
        }
    }
    for segment in value.split(';') {
        if let Some((_, part)) = segment.split_once('=') {
            let part = part.trim();
            if part.len() >= 6 {
                parts.push(part.to_string());
            }
        }
    }
    parts.sort();
    parts.dedup();
    parts
}

/// Walk a JSON value and replace every occurrence of a header value.
fn redact_header_values(value: &mut Value, secrets: &[String]) {
    match value {
        Value::String(text) => {
            *text = redact_text(text, secrets);
        }
        Value::Array(items) => {
            for item in items {
                redact_header_values(item, secrets);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                redact_header_values(item, secrets);
            }
        }
        _ => {}
    }
}

/// Replace every occurrence of a secret value in `text`.
fn redact_text(text: &str, secrets: &[String]) -> String {
    let mut redacted = text.to_string();
    for secret in secrets {
        if !secret.is_empty() {
            redacted = redacted.replace(secret.as_str(), "[redacted]");
        }
    }
    redacted
}

/// Collapse whitespace so a title cannot break the Markdown heading structure.
fn heading_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Normalise text for a single-backtick code span.
fn inline_code(text: &str) -> String {
    heading_text(text).replace('`', "'")
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::storage::{Attachment, NewChat, NewMessage, Store};

    fn exported_chat() -> Result<(Store, Chat, Vec<Message>)> {
        let mut store = Store::open_in_memory()?;
        let mut new = NewChat {
            title: "Trip plan".to_string(),
            provider: "anthropic".to_string(),
            model: "claude-opus-5-5".to_string(),
            prompt_path: Some("/prompts/trip.md".into()),
            ..NewChat::default()
        };
        new.params.insert("temperature".to_string(), json!(0.2));
        new.params
            .insert("token".to_string(), json!("Bearer test-secret"));
        new.params
            .insert("only_token".to_string(), json!("test-secret"));
        new.params.insert("tenant".to_string(), json!("acme"));
        new.params
            .insert("client_secret".to_string(), json!("unmatched-value"));
        let chat_id = store.create_chat(&new)?;
        // New chats refuse credential headers, but an older database may still
        // hold one, so export must redact it.
        let headers = json!({
            "authorization": "Bearer test-secret",
            "x-tenant": "acme",
        })
        .to_string();
        store.conn.execute(
            "UPDATE chats SET headers = ?2 WHERE id = ?1",
            rusqlite::params![chat_id, headers],
        )?;
        let user = store.append_message(
            chat_id,
            &NewMessage::user("Where should I go?".to_string()),
            &[],
        )?;
        let sha256 = "a".repeat(64);
        store.record_attachment(&Attachment {
            sha256: sha256.clone(),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 8,
            width: Some(1),
            height: Some(1),
        })?;
        store.link_attachment(user, 0, &sha256, "map.png")?;
        let mut assistant = NewMessage::assistant(
            "Try Lisbon.".to_string(),
            "anthropic".to_string(),
            "claude-opus-5-5".to_string(),
        );
        assistant.native = Some(json!({"content": [{"type": "text", "text": "native-only"}]}));
        store.append_message(chat_id, &assistant, &[])?;
        let chat = match store.chat(chat_id)? {
            Some(chat) => chat,
            None => panic!("the chat should exist"),
        };
        let messages = store.messages(chat_id)?;
        Ok((store, chat, messages))
    }

    #[test]
    fn markdown_has_the_target_the_prompt_and_the_messages() -> Result<()> {
        let (_store, chat, messages) = exported_chat()?;
        let markdown = to_markdown(&chat, &messages, Some("# Be terse\ntest-secret\n"));

        assert!(markdown.starts_with("# Trip plan\n\n"));
        assert!(markdown.contains("Target: `anthropic:claude-opus-5-5`"));
        assert!(markdown.contains("System prompt file: `/prompts/trip.md`"));
        assert!(markdown.contains("## System prompt\n\n# Be terse\n[redacted]"));
        assert!(markdown.contains("## User\n\nWhere should I go?"));
        assert!(markdown.contains("Images: `map.png`"));
        assert!(markdown.contains("## Assistant\n\nTry Lisbon."));
        assert!(!markdown.contains("test-secret"));
        Ok(())
    }

    #[test]
    fn markdown_says_when_there_is_no_prompt_file() -> Result<()> {
        let new = NewChat {
            title: "Line one\n## Line two".to_string(),
            ..NewChat::default()
        };
        let mut store = Store::open_in_memory()?;
        let chat_id = store.create_chat(&new)?;
        let chat = match store.chat(chat_id)? {
            Some(chat) => chat,
            None => panic!("the chat should exist"),
        };
        let markdown = to_markdown(&chat, &[], None);
        assert!(markdown.starts_with("# Line one ## Line two\n\n"));
        assert!(markdown.contains("System prompt file: none"));
        assert!(!markdown.contains("## System prompt"));
        Ok(())
    }

    #[test]
    fn secret_parts_include_bearer_and_cookie_tokens() {
        assert!(secret_parts("Bearer abcdefghijk").contains(&"abcdefghijk".to_string()));
        let cookie = secret_parts("session=abcdefghijk; theme=dark");
        assert!(cookie.contains(&"abcdefghijk".to_string()));
        assert!(!cookie.contains(&"dark".to_string()));
    }

    #[test]
    fn json_keeps_params_messages_and_attachments() -> Result<()> {
        let (_store, chat, messages) = exported_chat()?;
        let json = to_json(&chat, &messages, Some("# Be terse\ntest-secret\n"))?;
        assert!(!json.contains("test-secret"));
        assert!(!json.contains("native-only"));
        let parsed: Value = serde_json::from_str(&json)?;

        assert_eq!(parsed["chat"]["title"], "Trip plan");
        assert_eq!(parsed["chat"]["params"]["temperature"], 0.2);
        assert_eq!(parsed["chat"]["params"]["token"], "[redacted]");
        assert_eq!(parsed["chat"]["params"]["only_token"], "[redacted]");
        assert_eq!(parsed["prompt_contents"], "# Be terse\n[redacted]\n");
        assert_eq!(parsed["chat"]["params"]["client_secret"], "[redacted]");
        assert_eq!(parsed["chat"]["params"]["tenant"], "acme");
        assert!(!json.contains("unmatched-value"));
        assert!(parsed["chat"].get("headers").is_none());
        assert_eq!(parsed["messages"][0]["role"], "user");
        assert_eq!(parsed["messages"][0]["content"], "Where should I go?");
        assert_eq!(
            parsed["messages"][0]["attachments"][0]["filename"],
            "map.png"
        );
        assert_eq!(parsed["messages"][1]["role"], "assistant");
        assert_eq!(parsed["messages"][1]["content"], "Try Lisbon.");
        assert!(parsed["messages"][1].get("native").is_none());
        Ok(())
    }
}
