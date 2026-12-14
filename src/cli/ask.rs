//! The `ask` subcommand: assemble, preview, send and optionally save one prompt.
//!
//! This module wires the CLI to the same engine, storage and generation code
//! the TUI uses. Request preparation lives in `request`, sending in `send`; this
//! file only parses input and picks the path.

use std::io::Read;
use std::path::PathBuf;

use anyhow::{Context, bail};
use serde_json::{Map, Value};

use super::request;
use super::send;
use super::{AskArgs, require_configured};
use crate::config::{Config, ProviderConfig};
use crate::paths::Paths;
use crate::target::Target;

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
    let params = merge_params(&provider.default_params, parse_params(params.as_deref())?);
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
) -> anyhow::Result<request::Inputs> {
    let title = title_for(&prompt);
    let attachments_dir = paths.data_dir.join("attachments");
    let images = request::import_images(images, attachments_dir.clone()).await?;
    Ok(request::Inputs {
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
async fn preview(config: &Config, inputs: request::Inputs) -> anyhow::Result<()> {
    let config = config.clone();
    let preview = tokio::task::spawn_blocking(move || request::dry_run_preview(&config, inputs))
        .await
        .context("waiting for the preview")??;
    print!("{preview}");
    Ok(())
}

/// Create the chat and send its first prompt, saving the reply and exchange.
async fn save_chat(config: &Config, paths: &Paths, inputs: request::Inputs) -> anyhow::Result<()> {
    let prepare_config = config.clone();
    let data_dir = paths.data_dir.clone();
    let prepared = tokio::task::spawn_blocking(move || {
        request::prepare_saved(&prepare_config, &data_dir, inputs)
    })
    .await
    .context("waiting for the saved chat")??;
    send::send_saved(config.clone(), prepared).await
}

/// Send without saving the chat or exchange.
async fn send_unsaved(
    config: &Config,
    inputs: request::Inputs,
    provider: ProviderConfig,
) -> anyhow::Result<()> {
    let prepare_config = config.clone();
    let (chat, wire, body) =
        tokio::task::spawn_blocking(move || request::prepare_unsaved(&prepare_config, inputs))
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

/// The provider's default params with `-p` merged on top.
///
/// The merge is one level deep, like the config loader's: a key given on the
/// command line replaces the default key entirely.
fn merge_params(
    defaults: &Map<String, Value>,
    overrides: Map<String, Value>,
) -> Map<String, Value> {
    let mut params = defaults.clone();
    for (key, value) in overrides {
        params.insert(key, value);
    }
    params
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
    use serde_json::{Map, json};

    use super::{merge_params, parse_params, title_for};

    #[test]
    fn params_must_be_an_object() {
        assert!(parse_params(Some("[1, 2]")).is_err());
        assert!(parse_params(Some("not json")).is_err());
        assert!(parse_params(Some("{\"max_tokens\": 10}")).is_ok());
        assert!(parse_params(None).is_ok());
    }

    #[test]
    fn params_start_from_the_provider_defaults() {
        let mut defaults = Map::new();
        defaults.insert("max_tokens".to_string(), json!(16000));
        defaults.insert("stream".to_string(), json!(true));
        let mut overrides = Map::new();
        overrides.insert("max_tokens".to_string(), json!(5));

        let params = merge_params(&defaults, overrides);

        assert_eq!(params["max_tokens"], json!(5));
        assert_eq!(params["stream"], json!(true));
        assert_eq!(defaults["max_tokens"], json!(16000));
    }

    #[test]
    fn no_params_keeps_the_defaults() {
        let mut defaults = Map::new();
        defaults.insert("max_tokens".to_string(), json!(16000));
        assert_eq!(merge_params(&defaults, Map::new()), defaults);
    }

    #[test]
    fn a_title_uses_the_first_non_empty_line() {
        assert_eq!(title_for("\n  hello world  \nsecond"), "hello world");
        assert_eq!(title_for(""), "ask");
    }
}
