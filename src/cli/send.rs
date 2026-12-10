//! Sending and output for `ask`: unsaved and saved sends, and stdout writes.
//!
//! The actual HTTP request is made by the engine; this module only drives it,
//! prints text deltas and hands a finished saved send to the generation
//! registry.

use std::io::Write;

use anyhow::{Context, bail};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::config::{Config, ProviderConfig};
use crate::engine::{self, AppEvent, SendOutcome, SendResult};
use crate::generation::{self, GenerationTask, Generations};
use crate::providers::{self, StreamEvent};
use crate::storage::{Chat, ChatId};
use crate::wire::WireRequest;

use super::request::SavedSend;

/// Send without saving, printing text deltas as they arrive.
pub(super) async fn send_unsaved(
    provider: &ProviderConfig,
    chat: &Chat,
    wire: &WireRequest,
    body: String,
) -> anyhow::Result<()> {
    let client = engine::new_client()?;
    let accumulator = providers::adapter_for(provider.provider_type).new_accumulator();
    let (events, mut receiver) = mpsc::unbounded_channel();
    let send = engine::send(
        &client,
        wire,
        body,
        accumulator,
        CancellationToken::new(),
        events,
        chat.id,
    );
    tokio::pin!(send);
    let outcome = loop {
        tokio::select! {
            outcome = &mut send => break outcome,
            Some(event) = receiver.recv() => report_event(event)?,
        }
    };
    // Events the send queued before it returned are already in the channel.
    while let Ok(event) = receiver.try_recv() {
        report_event(event)?;
    }
    match outcome.result {
        SendResult::Error { message } => bail!(message),
        SendResult::Completed | SendResult::Stopped => {
            print_stdout("\n")?;
            Ok(())
        }
    }
}

/// Send and persist the reply and exchange through the generation registry.
pub(super) async fn send_saved(config: Config, mut prepared: SavedSend) -> anyhow::Result<()> {
    let provider = config
        .providers
        .get(&prepared.chat.provider)
        .ok_or_else(|| {
            anyhow::anyhow!("provider `{}` is not configured", prepared.chat.provider)
        })?;
    let client = engine::new_client()?;
    let accumulator = providers::adapter_for(provider.provider_type).new_accumulator();
    let (events, mut receiver) = mpsc::unbounded_channel();
    let mut generations = Generations::new();
    generation::start(
        GenerationTask {
            client,
            wire: prepared.wire,
            body: prepared.body,
            accumulator,
            chat_id: prepared.chat.id,
            exchange_id: prepared.exchange_id,
            events,
        },
        &mut generations,
    )?;

    let chat_id = prepared.chat.id;
    let outcome = wait_for_outcome(&mut receiver, &generations, chat_id).await?;
    let result = outcome.result.clone();
    tokio::task::spawn_blocking(move || {
        generations.finish(
            &mut prepared.store,
            &prepared.chat,
            prepared.exchange_id,
            outcome,
            &prepared.secrets,
        )
    })
    .await
    .context("waiting for the reply to be saved")??;
    print_stdout("\n")?;
    match result {
        SendResult::Error { message } => bail!(message),
        SendResult::Completed | SendResult::Stopped => Ok(()),
    }
}

/// Print deltas until the generation reports its finished outcome.
async fn wait_for_outcome(
    receiver: &mut mpsc::UnboundedReceiver<AppEvent>,
    generations: &Generations,
    chat_id: ChatId,
) -> anyhow::Result<SendOutcome> {
    loop {
        match receiver.recv().await {
            Some(AppEvent::Finished { outcome, .. }) => return Ok(outcome),
            Some(event) => {
                if let Err(error) = report_event(event) {
                    generations.cancel(chat_id);
                    return Err(error);
                }
            }
            None => {
                generations.cancel(chat_id);
                bail!("the send ended without reporting an outcome");
            }
        }
    }
}

/// Print a streamed event; thinking and usage stay out of the CLI's stdout.
fn report_event(event: AppEvent) -> anyhow::Result<()> {
    match event {
        AppEvent::Stream {
            event: StreamEvent::TextDelta(text),
            ..
        } => print_stdout(&text),
        AppEvent::Stream {
            event: StreamEvent::ProviderError(value),
            ..
        } => {
            eprintln!("provider error: {value}");
            Ok(())
        }
        AppEvent::Stream { .. } | AppEvent::Finished { .. } => Ok(()),
    }
}

/// Write text to stdout and flush it, so a stream is visible as it arrives.
fn print_stdout(text: &str) -> anyhow::Result<()> {
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .context("writing the reply to stdout")?;
    stdout.flush().context("flushing stdout")?;
    Ok(())
}
