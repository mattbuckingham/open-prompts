//! Request assembly: the single source of truth for what is sent.
//! Reads the prompt file and history, never HTTP or UI; adapters own provider JSON shapes.

use std::path::PathBuf;

use serde_json::{Map, Value};
use thiserror::Error;

use crate::config::{Config, ProviderConfig};
use crate::prompts;
use crate::providers::{self, Adapter, BuildInput, Part, Turn};
use crate::storage::{self, Chat, Message, MessageStatus, StorageError, Store};
use crate::wire::WireRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserDraft {
    pub text: String,
    /// In the order they were added.
    pub images: Vec<DraftImage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftImage {
    /// Lowercase hex SHA-256 of the stored bytes.
    pub sha256: String,
    pub mime: String,
}

#[derive(Debug, Error)]
pub enum SendBlocked {
    #[error("provider `{provider}` is not configured")]
    UnknownProvider {
        /// The name the chat asked for.
        provider: String,
    },
    #[error("system prompt file {} cannot be read: {reason}", path.display())]
    PromptFile {
        /// The file the chat points at.
        path: PathBuf,
        reason: String,
    },
    #[error("chat params may not set `{key}`; the app owns that field")]
    ReservedKey {
        /// The reserved key the chat tried to set.
        key: String,
    },
    #[error(transparent)]
    Storage(#[from] StorageError),
}

/// Reads the prompt file on every call; nothing is cached. The chat's params are
/// merged over the adapter body last, so every other field is the adapter's own.
pub fn assemble_request(
    config: &Config,
    store: &Store,
    chat: &Chat,
    draft: Option<&UserDraft>,
) -> Result<WireRequest, SendBlocked> {
    let messages = store.messages(chat.id)?;
    assemble_request_from_messages(config, chat, &messages, draft)
}

/// `assemble_request` reads the store and calls this; the TUI uses it to validate a
/// rewind before deleting anything, passing the history the send will leave behind.
pub(crate) fn assemble_request_from_messages(
    config: &Config,
    chat: &Chat,
    messages: &[Message],
    draft: Option<&UserDraft>,
) -> Result<WireRequest, SendBlocked> {
    let provider =
        config
            .providers
            .get(&chat.provider)
            .ok_or_else(|| SendBlocked::UnknownProvider {
                provider: chat.provider.clone(),
            })?;
    let adapter = providers::adapter_for(provider.provider_type);

    let system = read_system_prompt(chat)?;
    let mut turns = turns_for(chat, messages);
    if let Some(draft) = draft {
        turns.push(draft_turn(draft));
    }

    // Check before building so a param cannot silently replace model, history or streaming.
    for key in adapter.reserved_body_keys() {
        if chat.params.contains_key(*key) {
            return Err(SendBlocked::ReservedKey {
                key: (*key).to_string(),
            });
        }
    }

    let built = adapter.build(
        provider,
        &BuildInput {
            model: chat.model.clone(),
            system,
            turns,
        },
    );
    let mut body = built.body;
    merge_params(&mut body, &chat.params);

    Ok(WireRequest {
        method: "POST".to_string(),
        url: built.url,
        headers: request_headers(provider, chat, adapter, &built.headers),
        body,
    })
}

/// A whitespace-only file means no system field; an unreadable file blocks the
/// send rather than silently dropping the prompt.
fn read_system_prompt(chat: &Chat) -> Result<Option<String>, SendBlocked> {
    let Some(path) = &chat.prompt_path else {
        return Ok(None);
    };
    let contents = prompts::read(path).map_err(|error| SendBlocked::PromptFile {
        path: path.clone(),
        reason: error.to_string(),
    })?;
    if prompts::is_blank(&contents) {
        Ok(None)
    } else {
        Ok(Some(contents))
    }
}

/// Every message in order, skipping error replies.
fn turns_for(chat: &Chat, messages: &[Message]) -> Vec<Turn> {
    let mut turns = Vec::with_capacity(messages.len());
    for message in messages {
        if message.status == MessageStatus::Error {
            continue;
        }
        turns.push(turn_for(chat, message));
    }
    turns
}

/// Native content is replayed only when it came from this chat's provider and model
/// and the user has not edited it.
fn turn_for(chat: &Chat, message: &Message) -> Turn {
    let role = match message.role {
        storage::Role::User => providers::Role::User,
        storage::Role::Assistant => providers::Role::Assistant,
    };
    let native = if role == providers::Role::Assistant
        && !message.edited
        && message.provider.as_deref() == Some(chat.provider.as_str())
        && message.model.as_deref() == Some(chat.model.as_str())
    {
        message.native.clone()
    } else {
        None
    };

    let mut parts = images_for(&message.attachments);
    parts.push(Part::Text(message.content.clone()));
    Turn {
        role,
        parts,
        native,
    }
}

fn images_for(attachments: &[storage::MessageAttachment]) -> Vec<Part> {
    attachments
        .iter()
        .map(|attachment| Part::Image {
            sha256: attachment.sha256.clone(),
            mime: attachment.mime.clone(),
        })
        .collect()
}

fn draft_turn(draft: &UserDraft) -> Turn {
    let mut parts = draft
        .images
        .iter()
        .map(|image| Part::Image {
            sha256: image.sha256.clone(),
            mime: image.mime.clone(),
        })
        .collect::<Vec<_>>();
    parts.push(Part::Text(draft.text.clone()));
    Turn {
        role: providers::Role::User,
        parts,
        native: None,
    }
}

fn merge_params(body: &mut Value, params: &Map<String, Value>) {
    if let Value::Object(body) = body {
        merge_objects(body, params);
    }
}

fn merge_objects(target: &mut Map<String, Value>, source: &Map<String, Value>) {
    for (key, value) in source {
        match (target.get_mut(key), value) {
            (Some(Value::Object(target_object)), Value::Object(source_object)) => {
                merge_objects(target_object, source_object);
            }
            _ => {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}

/// In the order the preview shows them.
fn request_headers(
    provider: &ProviderConfig,
    chat: &Chat,
    adapter: &dyn Adapter,
    adapter_headers: &[(String, String)],
) -> Vec<(String, String)> {
    let mut headers = vec![
        ("content-type".to_string(), "application/json".to_string()),
        ("accept".to_string(), "text/event-stream".to_string()),
        (
            "user-agent".to_string(),
            format!("open-prompts/{}", env!("CARGO_PKG_VERSION")),
        ),
    ];
    headers.extend(adapter_headers.iter().cloned());
    headers.extend(
        provider
            .headers
            .iter()
            .map(|(name, value)| (name.clone(), value.clone())),
    );
    headers.extend(
        chat.headers
            .iter()
            .map(|(name, value)| (name.clone(), value.clone())),
    );
    if let Some(key) = provider.resolved_api_key() {
        headers.extend(adapter.auth_headers(&key));
    }
    headers
}
