//! Request preparation for `ask`: images, previews and the saved chat record.
//!
//! This module performs no HTTP. It assembles requests through the engine and
//! uses storage on a blocking thread, exactly as the TUI does.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde_json::{Map, Value};

use crate::attachments::{self, ImportedImage};
use crate::config::Config;
use crate::engine::{DraftImage, UserDraft, assemble_request};
use crate::storage::{Attachment, Chat, NewChat, NewExchange, NewMessage, Store};
use crate::target::Target;
use crate::wire::WireRequest;

/// An image copied into the attachment store but not yet linked to a message.
pub(super) struct PendingImage {
    imported: ImportedImage,
    filename: String,
}

/// Everything a saved send needs after the request is assembled.
pub(super) struct SavedSend {
    pub(super) store: Store,
    pub(super) chat: Chat,
    pub(super) wire: WireRequest,
    pub(super) body: String,
    pub(super) exchange_id: i64,
    pub(super) secrets: Vec<String>,
}

/// The parsed input shared by the preview, send and save paths.
pub(super) struct Inputs {
    pub(super) target: Target,
    pub(super) prompt: String,
    pub(super) title: String,
    pub(super) system: Option<PathBuf>,
    pub(super) params: Map<String, Value>,
    pub(super) images: Vec<PendingImage>,
    pub(super) attachments_dir: PathBuf,
}

/// Import images into the content-addressed attachment store.
pub(super) async fn import_images(
    sources: Vec<PathBuf>,
    attachments_dir: PathBuf,
) -> anyhow::Result<Vec<PendingImage>> {
    if sources.is_empty() {
        return Ok(Vec::new());
    }
    tokio::task::spawn_blocking(move || import_images_blocking(&sources, &attachments_dir))
        .await
        .context("waiting for the images to import")?
}

/// Import images on a blocking thread.
fn import_images_blocking(
    sources: &[PathBuf],
    attachments_dir: &Path,
) -> anyhow::Result<Vec<PendingImage>> {
    let mut images = Vec::with_capacity(sources.len());
    for source in sources {
        let imported = attachments::import(source, attachments_dir)
            .with_context(|| format!("attaching {}", source.display()))?;
        let filename = source
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("image")
            .to_string();
        images.push(PendingImage { imported, filename });
    }
    Ok(images)
}

/// The neutral image references a draft carries.
fn draft_images(images: &[PendingImage]) -> Vec<DraftImage> {
    images
        .iter()
        .map(|image| DraftImage {
            sha256: image.imported.sha256.clone(),
            mime: image.imported.format.mime().to_string(),
        })
        .collect()
}

/// Assemble the exact request and format the masked preview.
pub(super) fn dry_run_preview(config: &Config, inputs: Inputs) -> anyhow::Result<String> {
    let Inputs {
        target,
        title,
        system,
        params,
        prompt,
        images,
        ..
    } = inputs;
    let draft = UserDraft {
        text: prompt,
        images: draft_images(&images),
    };
    let chat = draft_chat(&target, title, system, params);
    let store = Store::open_in_memory()?;
    let wire = assemble_request(config, &store, &chat, Some(&draft))?;
    preview_text(&wire)
}

/// Build the chat record a preview or unsaved send uses.
fn draft_chat(
    target: &Target,
    title: String,
    prompt_path: Option<PathBuf>,
    params: Map<String, Value>,
) -> Chat {
    Chat {
        id: 0,
        title,
        provider: target.provider.clone(),
        model: target.model.clone(),
        prompt_path,
        params,
        headers: BTreeMap::new(),
        preview_before_send: None,
        pinned: false,
        created_at: 0,
        updated_at: 0,
    }
}

/// The masked request in the same shape the TUI preview shows.
fn preview_text(wire: &WireRequest) -> anyhow::Result<String> {
    let masked = wire.masked();
    let mut text = format!("{} {}\n", masked.method, masked.url);
    for (name, value) in &masked.headers {
        text.push_str(&format!("{name}: {value}\n"));
    }
    text.push('\n');
    text.push_str(&serde_json::to_string_pretty(&masked.body)?);
    text.push('\n');
    Ok(text)
}

/// Prepare an unsaved send: an in-memory store, a draft turn and expanded body.
pub(super) fn prepare_unsaved(
    config: &Config,
    inputs: Inputs,
) -> anyhow::Result<(Chat, WireRequest, String)> {
    let Inputs {
        target,
        title,
        system,
        params,
        prompt,
        images,
        attachments_dir,
    } = inputs;
    let draft = UserDraft {
        text: prompt,
        images: draft_images(&images),
    };
    let chat = draft_chat(&target, title, system, params);
    let store = Store::open_in_memory()?;
    let wire = assemble_request(config, &store, &chat, Some(&draft))?;
    let body = wire.body_for_sending(&attachment_bytes(&images, &attachments_dir)?)?;
    Ok((chat, wire, body))
}

/// Prepare a saved send: chat, user message, attachments and the exchange row.
pub(super) fn prepare_saved(
    config: &Config,
    data_dir: &Path,
    inputs: Inputs,
) -> anyhow::Result<SavedSend> {
    let Inputs {
        target,
        title,
        system,
        params,
        prompt,
        images,
        attachments_dir,
    } = inputs;
    // Assemble before writing anything, so a missing prompt file or a reserved
    // param cannot leave a half-created chat behind.
    let wire = assemble_saved(
        config,
        &target,
        title.clone(),
        system.clone(),
        params.clone(),
        prompt.clone(),
        &images,
    )?;

    let mut store = Store::open(&data_dir.join("chats.db"))?;
    let chat_id = store.create_chat(&NewChat {
        title,
        provider: target.provider.clone(),
        model: target.model.clone(),
        prompt_path: system,
        params,
        ..NewChat::default()
    })?;
    let chat = store
        .chat(chat_id)?
        .ok_or_else(|| anyhow::anyhow!("chat {chat_id} disappeared after it was created"))?;
    let user_message = store.append_message(chat.id, &NewMessage::user(prompt))?;
    link_images(&mut store, user_message, &images)?;

    let exchange_id = store.start_exchange(&NewExchange {
        chat_id: chat.id,
        message_id: None,
        request: wire.to_log_json()?,
        edited: false,
    })?;
    let body = wire.body_for_sending(&attachment_bytes(&images, &attachments_dir)?)?;
    let secrets = secrets_for(config, &chat);

    Ok(SavedSend {
        store,
        chat,
        wire,
        body,
        exchange_id,
        secrets,
    })
}

/// Assemble the saved send's request from the draft, before any rows exist.
fn assemble_saved(
    config: &Config,
    target: &Target,
    title: String,
    system: Option<PathBuf>,
    params: Map<String, Value>,
    prompt: String,
    images: &[PendingImage],
) -> anyhow::Result<WireRequest> {
    let draft = UserDraft {
        text: prompt,
        images: draft_images(images),
    };
    let scratch_chat = draft_chat(target, title, system, params);
    let scratch = Store::open_in_memory()?;
    let wire = assemble_request(config, &scratch, &scratch_chat, Some(&draft))?;
    Ok(wire)
}

/// Record and link each imported image to the user's message.
fn link_images(store: &mut Store, message_id: i64, images: &[PendingImage]) -> anyhow::Result<()> {
    for (ordinal, image) in images.iter().enumerate() {
        let imported = &image.imported;
        store.record_attachment(&Attachment {
            sha256: imported.sha256.clone(),
            mime: imported.format.mime().to_string(),
            ext: imported.format.ext().to_string(),
            bytes: imported.bytes,
            width: Some(imported.width),
            height: Some(imported.height),
        })?;
        store.link_attachment(
            message_id,
            u32::try_from(ordinal).context("too many images")?,
            &imported.sha256,
            &image.filename,
        )?;
    }
    Ok(())
}

/// The image bytes a request's placeholders expand to.
fn attachment_bytes(
    images: &[PendingImage],
    attachments_dir: &Path,
) -> anyhow::Result<HashMap<String, Vec<u8>>> {
    let mut bytes = HashMap::with_capacity(images.len());
    for image in images {
        let imported = &image.imported;
        let data = attachments::load(attachments_dir, &imported.sha256, imported.format.ext())?;
        bytes.insert(imported.sha256.clone(), data);
    }
    Ok(bytes)
}

/// Every credential the storage layer must redact from a saved reply.
fn secrets_for(config: &Config, chat: &Chat) -> Vec<String> {
    let mut secrets = Vec::new();
    if let Some(provider) = config.providers.get(&chat.provider)
        && let Some(key) = provider.resolved_api_key()
    {
        secrets.push(key);
    }
    if let Some(provider) = config.providers.get(&chat.provider) {
        collect_secret_headers(&provider.headers, &mut secrets);
    }
    collect_secret_headers(&chat.headers, &mut secrets);
    secrets
}

/// Add credential-looking header values to the redaction list.
fn collect_secret_headers(headers: &BTreeMap<String, String>, secrets: &mut Vec<String>) {
    for (name, value) in headers {
        if crate::wire::is_secret_header(name) && !value.is_empty() {
            secrets.push(value.clone());
        }
    }
}
