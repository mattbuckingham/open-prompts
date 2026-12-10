//! Per-chat streaming tasks and their registry.
//!
//! Generation tasks report results as events. This module must not touch
//! SQLite; the UI loop persists finished generations.

use std::collections::HashMap;

use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::engine::{self, AppEvent, SendOutcome, SendResult};
use crate::providers::{Accumulator, StreamEvent};
use crate::storage::{
    Chat, ChatId, ExchangeId, ExchangeUpdate, MessageId, MessageStatus, NewMessage, Outcome,
    StorageError, Store,
};
use crate::wire::WireRequest;

/// One chat's send that is still running.
#[derive(Debug)]
pub struct Generation {
    /// The chat being answered.
    pub chat_id: ChatId,
    /// The exchange row this send updates.
    pub exchange_id: ExchangeId,
    /// Stops the task; Esc calls it.
    pub cancel: CancellationToken,
    /// Reply text received so far, for the live message.
    pub text: String,
    /// Thinking text received so far.
    pub thinking: String,
}

/// Every running generation, keyed by chat.
#[derive(Debug, Default)]
pub struct Generations {
    by_chat: HashMap<ChatId, Generation>,
}

impl Generations {
    /// An empty registry.
    pub fn new() -> Generations {
        Generations::default()
    }

    /// Whether this chat is already streaming.
    pub fn is_streaming(&self, chat_id: ChatId) -> bool {
        self.by_chat.contains_key(&chat_id)
    }

    /// The chat's running generation, when it has one.
    pub fn get(&self, chat_id: ChatId) -> Option<&Generation> {
        self.by_chat.get(&chat_id)
    }

    /// Apply a streamed event to the chat's live buffers.
    ///
    /// Usage and stop events are kept only in the finished outcome, so they do
    /// not change the live message.
    pub fn apply(&mut self, chat_id: ChatId, event: &StreamEvent) {
        let Some(generation) = self.by_chat.get_mut(&chat_id) else {
            return;
        };
        match event {
            StreamEvent::TextDelta(text) => generation.text.push_str(text),
            StreamEvent::ThinkingDelta(text) => generation.thinking.push_str(text),
            StreamEvent::Usage { .. }
            | StreamEvent::Stop { .. }
            | StreamEvent::ProviderError(_) => {}
        }
    }

    /// Ask the chat's send to stop, if it is running.
    pub fn cancel(&self, chat_id: ChatId) {
        if let Some(generation) = self.by_chat.get(&chat_id) {
            generation.cancel.cancel();
        }
    }

    /// Forget a finished generation and return its buffers.
    pub fn remove(&mut self, chat_id: ChatId) -> Option<Generation> {
        self.by_chat.remove(&chat_id)
    }

    /// Add a generation unless the chat is already streaming.
    fn insert(&mut self, generation: Generation) -> bool {
        if self.by_chat.contains_key(&generation.chat_id) {
            return false;
        }
        self.by_chat.insert(generation.chat_id, generation);
        true
    }
}

/// Everything one generation task needs.
pub struct GenerationTask {
    /// The shared HTTP client.
    pub client: reqwest::Client,
    /// The request, already assembled and previewed.
    pub wire: WireRequest,
    /// The body with attachment placeholders expanded.
    pub body: String,
    /// Collects this provider's stream.
    pub accumulator: Accumulator,
    /// The chat the reply belongs to.
    pub chat_id: ChatId,
    /// The exchange row this send updates.
    pub exchange_id: ExchangeId,
    /// Where stream and finished events are sent.
    pub events: mpsc::UnboundedSender<AppEvent>,
}

/// Why a generation could not start.
#[derive(Debug, thiserror::Error)]
#[error("chat {chat_id} is already streaming")]
pub struct AlreadyStreaming {
    /// The chat that already has a send running.
    pub chat_id: ChatId,
}

/// Start a send and register it, refusing a chat that is already streaming.
///
/// The task reports deltas and the final outcome through `task.events`; the
/// caller applies them to the registry and persists the outcome.
pub fn start(task: GenerationTask, generations: &mut Generations) -> Result<(), AlreadyStreaming> {
    let chat_id = task.chat_id;
    let exchange_id = task.exchange_id;
    let cancel = CancellationToken::new();
    let generation = Generation {
        chat_id,
        exchange_id,
        cancel: cancel.clone(),
        text: String::new(),
        thinking: String::new(),
    };
    if !generations.insert(generation) {
        return Err(AlreadyStreaming { chat_id });
    }
    // Detach: the registry owns the send's lifetime, and Esc cancels it.
    let _task = spawn(task, cancel);
    Ok(())
}

/// Spawn the send task that reports its outcome when it ends.
fn spawn(task: GenerationTask, cancel: CancellationToken) -> JoinHandle<()> {
    tokio::spawn(async move {
        let outcome = engine::send(
            &task.client,
            &task.wire,
            task.body,
            task.accumulator,
            cancel,
            task.events.clone(),
            task.chat_id,
        )
        .await;
        let _ = task.events.send(AppEvent::Finished {
            chat_id: task.chat_id,
            exchange_id: task.exchange_id,
            outcome,
        });
    })
}

/// Save a finished generation: the assistant message and its exchange.
///
/// The UI loop calls this and then removes the [`Generation`]. Both rows are
/// written in one transaction.
pub fn persist_finished(
    store: &mut Store,
    chat: &Chat,
    exchange_id: ExchangeId,
    outcome: SendOutcome,
    secrets: &[String],
) -> Result<MessageId, StorageError> {
    let SendOutcome {
        finished,
        status_code,
        response_headers,
        response_raw,
        result,
    } = outcome;
    let exchange_outcome = exchange_outcome(&result);
    let (status, content) = match result {
        SendResult::Completed => (MessageStatus::Ok, finished.text),
        SendResult::Stopped => (MessageStatus::Stopped, finished.text),
        SendResult::Error { message } => (MessageStatus::Error, message),
    };

    let mut message = NewMessage::assistant(content, chat.provider.clone(), chat.model.clone());
    message.status = status;
    message.stop_reason = finished.stop_reason;
    message.input_tokens = token_count(finished.usage.input_tokens);
    message.output_tokens = token_count(finished.usage.output_tokens);
    if !finished.thinking.is_empty() {
        message.thinking = Some(finished.thinking);
    }
    // An error reply is the provider's error body, not a reply to replay.
    if status != MessageStatus::Error {
        message.native = finished.native;
    }

    let update = ExchangeUpdate {
        status_code,
        response_headers,
        response_raw: Some(response_raw),
        outcome: exchange_outcome,
    };
    store.record_generation(chat.id, &message, exchange_id, &update, secrets)
}

/// Map the send result to the value stored in the exchange's `outcome` column.
fn exchange_outcome(result: &SendResult) -> Outcome {
    match result {
        SendResult::Completed => Outcome::Ok,
        SendResult::Error { .. } => Outcome::Error,
        SendResult::Stopped => Outcome::Stopped,
    }
}

/// Store a token count, dropping values a `u32` column cannot hold.
fn token_count(value: Option<u64>) -> Option<u32> {
    value.and_then(|count| u32::try_from(count).ok())
}

#[cfg(test)]
mod tests;
