//! The `ask` subcommand: assemble, preview, send and optionally save one prompt.
//!
//! This module wires the CLI to the same engine, storage and generation code
//! the TUI uses. Request preparation lives in `request`, sending in `send`; this
//! file only parses input and picks the path.

use std::io::Read;
use std::path::PathBuf;

use anyhow::{Context, bail};
use serde_json::{Map, Value};

use super::request::{self, PendingImage};
use super::send;
use super::{AskArgs, require_configured};
use crate::config::{Config, ProviderConfig};
use crate::engine::UserDraft;
use crate::paths::Paths;
use crate::target::Target;

/// The parsed input shared by the preview, send and save paths.
struct Inputs {
    target: Target,
    prompt: String,
    title: String,
    system: Option<PathBuf>,
    params: Map<String, Value>,
    images: Vec<PendingImage>,
    attachments_dir: PathBuf,
}

/// Run `open-prompts ask`.
pub async fn run(config: &Config, paths: &Paths, args: AskArgs) -> anyhow::Result<()> {
    let AskArgs {
        model,
        system,
        params,
        images,
        dry_run,
        save,
        prompt,
    } = args;
    let target = Target::parse(&model)?;
    let provider = config
        .providers
        .get(&target.provider)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("provider `{}` is not configured", target.provider))?;
    require_configured(&provider)?;
    let prompt = read_prompt(prompt).await?;
    let params = parse_params(params.as_deref())?;
    let inputs = inputs(paths, target, prompt, system, params, images).await?;

    if dry_run {
        preview(config, inputs).await
    } else if save {
        save_chat(config, paths, inputs).await
    } else {
        send_unsaved(config, inputs, provider).await
    }
}

/// Import images and collect the input the chosen path needs.
async fn inputs(
    paths: &Paths,
    target: Target,
    prompt: String,
    system: Option<PathBuf>,
    params: Map<String, Value>,
    images: Vec<PathBuf>,
) -> anyhow::Result<Inputs> {
    let title = title_for(&prompt);
    let attachments_dir = paths.data_dir.join("attachments");
    let images = request::import_images(images, attachments_dir.clone()).await?;
    Ok(Inputs {
        target,
        prompt,
        title,
        system,
        params,
        images,
        attachments_dir,
    })
}

/// Print the masked request without sending it.
async fn preview(config: &Config, inputs: Inputs) -> anyhow::Result<()> {
    let config = config.clone();
    let draft = UserDraft {
        text: inputs.prompt.clone(),
        images: request::draft_images(&inputs.images),
    };
    let preview = tokio::task::spawn_blocking(move || {
        request::dry_run_preview(
            &config,
            &inputs.target,
            inputs.title,
            inputs.system,
            inputs.params,
            draft,
        )
    })
    .await
    .context("waiting for the preview")??;
    print!("{preview}");
    Ok(())
}

/// Create the chat and send its first prompt, saving the reply and exchange.
async fn save_chat(config: &Config, paths: &Paths, inputs: Inputs) -> anyhow::Result<()> {
    let prepare_config = config.clone();
    let data_dir = paths.data_dir.clone();
    let prepared = tokio::task::spawn_blocking(move || {
        request::prepare_saved(
            &prepare_config,
            &data_dir,
            &inputs.target,
            inputs.title,
            inputs.prompt,
            inputs.system,
            inputs.params,
            inputs.images,
            inputs.attachments_dir,
        )
    })
    .await
    .context("waiting for the saved chat")??;
    send::send_saved(config.clone(), prepared).await
}

/// Send without saving the chat or exchange.
async fn send_unsaved(
    config: &Config,
    inputs: Inputs,
    provider: ProviderConfig,
) -> anyhow::Result<()> {
    let prepare_config = config.clone();
    let draft = UserDraft {
        text: inputs.prompt.clone(),
        images: request::draft_images(&inputs.images),
    };
    let (chat, wire, body) = tokio::task::spawn_blocking(move || {
        request::prepare_unsaved(
            &prepare_config,
            &inputs.target,
            inputs.title,
            inputs.system,
            inputs.params,
            draft,
            inputs.images,
            inputs.attachments_dir,
        )
    })
    .await
    .context("waiting for the request")??;
    send::send_unsaved(&provider, &chat, &wire, body).await
}

/// The prompt from the argument, or from stdin when it is omitted.
async fn read_prompt(prompt: Option<String>) -> anyhow::Result<String> {
    let Some(prompt) = prompt else {
        return tokio::task::spawn_blocking(read_stdin)
            .await
            .context("waiting for the prompt on stdin")?;
    };
    Ok(prompt)
}

/// Read all of stdin as the prompt.
fn read_stdin() -> anyhow::Result<String> {
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .context("reading the prompt from stdin")?;
    if text.trim().is_empty() {
        bail!("no prompt given; pass PROMPT or pipe one on stdin");
    }
    Ok(text)
}

/// Parse `-p` as a JSON object of provider-native body fields.
fn parse_params(text: Option<&str>) -> anyhow::Result<Map<String, Value>> {
    let Some(text) = text else {
        return Ok(Map::new());
    };
    let value: Value = serde_json::from_str(text).context("`--params` must be a JSON object")?;
    match value {
        Value::Object(params) => Ok(params),
        _ => bail!("`--params` must be a JSON object"),
    }
}

/// A short chat title from the prompt's first non-empty line.
fn title_for(prompt: &str) -> String {
    let first = prompt
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("ask")
        .trim();
    let mut title: String = first.chars().take(60).collect();
    if first.chars().count() > 60 {
        title.push('…');
    }
    title
}

#[cfg(test)]
mod tests {
    use super::{parse_params, title_for};

    #[test]
    fn params_must_be_an_object() {
        assert!(parse_params(Some("[1, 2]")).is_err());
        assert!(parse_params(Some("not json")).is_err());
        assert!(parse_params(Some("{\"max_tokens\": 10}")).is_ok());
        assert!(parse_params(None).is_ok());
    }

    #[test]
    fn a_title_uses_the_first_non_empty_line() {
        assert_eq!(title_for("\n  hello world  \nsecond"), "hello world");
        assert_eq!(title_for(""), "ask");
    }
}
