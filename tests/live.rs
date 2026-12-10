//! Live provider tests, run by the user against the real APIs.
//!
//! These are the only tests in the project that may make network calls. They
//! are `#[ignore]` and return immediately unless `OPEN_PROMPTS_LIVE=1`, so
//! `cargo test` and `cargo test -- --ignored` stay offline.
//!
//! Run them with:
//!
//! ```text
//! OPEN_PROMPTS_LIVE=1 cargo test --locked --test live -- --ignored --nocapture
//! ```
//!
//! Each provider gets one text request and one image request. A provider that
//! is not configured is skipped, not failed, so a machine with only one key can
//! still run the others. Ollama is not covered: its built-in default model has
//! no vision support, so an image request there would fail for a reason the
//! test cannot control.
//!
//! The output includes the masked request and the raw response, which is what
//! the user compares against `tests/fixtures/sse/` when a provider changes its
//! stream format.

use std::collections::HashMap;
use std::error::Error;

use open_prompts::config::{Config, ProviderConfig};
use open_prompts::engine::{DraftImage, SendResult, UserDraft, assemble_request, new_client, send};
use open_prompts::paths::Paths;
use open_prompts::providers::adapter_for;
use open_prompts::storage::{NewChat, Store};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// The small PNG used for the image requests.
const TINY_PNG: &[u8] = include_bytes!("fixtures/images/tiny.png");

#[tokio::test]
#[ignore = "live test; set OPEN_PROMPTS_LIVE=1"]
async fn anthropic_text() -> Result<(), Box<dyn Error>> {
    run_live("anthropic", false).await
}

#[tokio::test]
#[ignore = "live test; set OPEN_PROMPTS_LIVE=1"]
async fn anthropic_image() -> Result<(), Box<dyn Error>> {
    run_live("anthropic", true).await
}

#[tokio::test]
#[ignore = "live test; set OPEN_PROMPTS_LIVE=1"]
async fn openai_text() -> Result<(), Box<dyn Error>> {
    run_live("openai", false).await
}

#[tokio::test]
#[ignore = "live test; set OPEN_PROMPTS_LIVE=1"]
async fn openai_image() -> Result<(), Box<dyn Error>> {
    run_live("openai", true).await
}

#[tokio::test]
#[ignore = "live test; set OPEN_PROMPTS_LIVE=1"]
async fn gemini_text() -> Result<(), Box<dyn Error>> {
    run_live("gemini", false).await
}

#[tokio::test]
#[ignore = "live test; set OPEN_PROMPTS_LIVE=1"]
async fn gemini_image() -> Result<(), Box<dyn Error>> {
    run_live("gemini", true).await
}

#[tokio::test]
#[ignore = "live test; set OPEN_PROMPTS_LIVE=1"]
async fn deepseek_text() -> Result<(), Box<dyn Error>> {
    run_live("deepseek", false).await
}

#[tokio::test]
#[ignore = "live test; set OPEN_PROMPTS_LIVE=1"]
async fn deepseek_image() -> Result<(), Box<dyn Error>> {
    run_live("deepseek", true).await
}

/// Send one text or image request through the real engine.
async fn run_live(name: &str, image: bool) -> Result<(), Box<dyn Error>> {
    if !live_requested() {
        eprintln!("skipping live test: set OPEN_PROMPTS_LIVE=1 to run it");
        return Ok(());
    }

    let config = load_config()?;
    let Some(provider) = configured_provider(&config, name) else {
        eprintln!("skipping {name}: the provider has no usable key");
        return Ok(());
    };
    let model = provider
        .default_model
        .clone()
        .ok_or_else(|| format!("provider `{name}` has no default_model"))?;

    // A new chat starts with the provider's default params, so required fields
    // such as Anthropic's `max_tokens` are present exactly as in the TUI.
    let mut store = Store::open_in_memory()?;
    let chat_id = store.create_chat(&NewChat {
        title: "live test".to_string(),
        provider: name.to_string(),
        model,
        params: provider.default_params.clone(),
        ..NewChat::default()
    })?;
    let chat = store
        .chat(chat_id)?
        .ok_or("a just-created chat is missing")?;

    let (prompt, attachments, images) = draft(image);
    let draft = UserDraft {
        text: prompt,
        images,
    };
    let wire = assemble_request(&config, &store, &chat, Some(&draft))?;
    let body = wire.body_for_sending(&attachments)?;
    let secret = provider.resolved_api_key();

    println!("\n=== {name} {} request ===", kind(image));
    println!("{} {}", wire.method, redact(&wire.url, secret.as_deref()));
    for (header, value) in &wire.masked().headers {
        println!("{header}: {value}");
    }
    println!(
        "{}",
        redact(
            &serde_json::to_string_pretty(&wire.body)?,
            secret.as_deref()
        )
    );

    let (events, mut receiver) = mpsc::unbounded_channel();
    let outcome = send(
        &new_client()?,
        &wire,
        body,
        adapter_for(provider.provider_type).new_accumulator(),
        CancellationToken::new(),
        events,
        chat.id,
    )
    .await;
    let mut events_received = 0;
    while receiver.try_recv().is_ok() {
        events_received += 1;
    }

    println!("=== {name} {} response ===", kind(image));
    println!("status: {:?}", outcome.status_code);
    println!(
        "result: {}",
        redact(&format!("{:?}", outcome.result), secret.as_deref())
    );
    println!("stop reason: {:?}", outcome.finished.stop_reason);
    println!("usage: {:?}", outcome.finished.usage);
    println!("stream events: {events_received}");
    println!(
        "reply:\n{}",
        redact(&outcome.finished.text, secret.as_deref())
    );
    if matches!(outcome.result, SendResult::Completed) {
        println!("=== {name} raw response ===");
        println!("{}", redact(&outcome.response_raw, secret.as_deref()));
    } else {
        // An error body is provider-authored; do not dump it unasked.
        println!("raw response omitted: the request did not complete");
    }

    if !matches!(outcome.result, SendResult::Completed) {
        return Err(format!("{name} {} request did not complete", kind(image)).into());
    }
    if outcome.finished.text.trim().is_empty() {
        return Err(format!("{name} {} request returned no text", kind(image)).into());
    }
    Ok(())
}

/// Whether the user asked for live tests.
fn live_requested() -> bool {
    matches!(std::env::var("OPEN_PROMPTS_LIVE"), Ok(value) if value == "1")
}

/// Load the same configuration the TUI uses, honouring `OPEN_PROMPTS_CONFIG`.
fn load_config() -> Result<Config, Box<dyn Error>> {
    let paths = Paths::resolve()?;
    Ok(Config::load(&paths.config_file(), &paths.config_dir)?)
}

/// The named provider, but only when it can make requests.
fn configured_provider<'a>(config: &'a Config, name: &str) -> Option<&'a ProviderConfig> {
    let provider = config.providers.get(name)?;
    provider.is_configured().then_some(provider)
}

/// The prompt text, expanded image bytes and draft images for one request.
fn draft(image: bool) -> (String, HashMap<String, Vec<u8>>, Vec<DraftImage>) {
    if !image {
        return (
            "Reply with one short sentence: hello from the open-prompts live test.".to_string(),
            HashMap::new(),
            Vec::new(),
        );
    }

    let sha256 = hex_sha256(TINY_PNG);
    let draft_image = DraftImage {
        sha256: sha256.clone(),
        mime: "image/png".to_string(),
    };
    let mut attachments = HashMap::new();
    attachments.insert(sha256, TINY_PNG.to_vec());
    (
        "Reply with one short sentence describing this image.".to_string(),
        attachments,
        vec![draft_image],
    )
}

/// Lowercase hex SHA-256, the attachment store's file name.
fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Replace a known credential so a provider that echoes it cannot print it.
fn redact(text: &str, secret: Option<&str>) -> String {
    match secret {
        Some(secret) if !secret.is_empty() => text.replace(secret, "$API_KEY"),
        _ => text.to_string(),
    }
}

/// `text` or `image`, for output labels.
fn kind(image: bool) -> &'static str {
    if image { "image" } else { "text" }
}
