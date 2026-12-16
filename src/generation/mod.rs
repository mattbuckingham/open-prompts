//! Per-chat streaming tasks and their registry.
//! Tasks report results as events; never touches SQLite, the UI loop persists.

use std::collections::HashMap;

use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::config::ModelInfo;
use crate::engine::{self, AppEvent, SendOutcome, SendResult};
use crate::providers::{Accumulator, StreamEvent};
use crate::storage::{
    Chat, ChatId, ExchangeId, ExchangeUpdate, MessageId, MessageStatus, NewMessage, Outcome,
    StorageError, Store, now_millis,
};
use crate::wire::WireRequest;

#[derive(Debug)]
pub struct Generation {
    pub chat_id: ChatId,
    pub exchange_id: ExchangeId,
    /// Stops the task; Esc calls it.
    pub cancel: CancellationToken,
    pub text: String,
    pub thinking: String,
    /// Unix milliseconds of the first text or thinking delta.
    first_token_at: Option<i64>,
    /// Kept so a task that ends without reporting can be noticed instead of locking the chat.
    task: JoinHandle<()>,
}

impl Generation {
    /// `true` before [`AppEvent::Finished`] means the task died without reporting,
    /// so the UI can unlock the chat.
    pub fn has_ended(&self) -> bool {
        self.task.is_finished()
    }
}

#[derive(Debug, Default)]
pub struct Generations {
    by_chat: HashMap<ChatId, Generation>,
}

impl Generations {
    pub fn new() -> Generations {
        Generations::default()
    }

    pub fn is_streaming(&self, chat_id: ChatId) -> bool {
        self.by_chat.contains_key(&chat_id)
    }

    pub fn get(&self, chat_id: ChatId) -> Option<&Generation> {
        self.by_chat.get(&chat_id)
    }

    /// Usage and stop events stay only in the finished outcome, so they do not
    /// change the live message.
    pub fn apply(&mut self, chat_id: ChatId, event: &StreamEvent) {
        let Some(generation) = self.by_chat.get_mut(&chat_id) else {
            return;
        };
        match event {
            StreamEvent::TextDelta(text) => {
                if generation.first_token_at.is_none() {
                    generation.first_token_at = Some(now_millis());
                }
                generation.text.push_str(text);
            }
            StreamEvent::ThinkingDelta(text) => {
                if generation.first_token_at.is_none() {
                    generation.first_token_at = Some(now_millis());
                }
                generation.thinking.push_str(text);
            }
            StreamEvent::Usage { .. }
            | StreamEvent::Stop { .. }
            | StreamEvent::ProviderError(_) => {}
        }
    }

    pub fn cancel(&self, chat_id: ChatId) {
        if let Some(generation) = self.by_chat.get(&chat_id) {
            generation.cancel.cancel();
        }
    }

    pub fn active_count(&self) -> usize {
        self.by_chat.len()
    }

    pub fn cancel_all(&self) {
        for generation in self.by_chat.values() {
            generation.cancel.cancel();
        }
    }

    pub fn remove(&mut self, chat_id: ChatId) -> Option<Generation> {
        self.by_chat.remove(&chat_id)
    }

    /// Removal happens before the write, so a storage error cannot leave the chat
    /// marked as streaming. The caller reports the returned error.
    pub fn finish(
        &mut self,
        store: &mut Store,
        chat: &Chat,
        exchange_id: ExchangeId,
        outcome: SendOutcome,
        secrets: &[String],
        model: Option<&ModelInfo>,
    ) -> Result<MessageId, StorageError> {
        let first_token_at = self.remove(chat.id).and_then(|g| g.first_token_at);
        persist_finished(
            store,
            chat,
            exchange_id,
            outcome,
            secrets,
            model,
            first_token_at,
        )
    }

    fn insert(&mut self, generation: Generation) -> bool {
        if self.by_chat.contains_key(&generation.chat_id) {
            return false;
        }
        self.by_chat.insert(generation.chat_id, generation);
        true
    }
}

pub struct GenerationTask {
    pub client: reqwest::Client,
    pub wire: WireRequest,
    /// The body with attachment placeholders expanded.
    pub body: String,
    pub accumulator: Accumulator,
    pub chat_id: ChatId,
    pub exchange_id: ExchangeId,
    pub events: mpsc::UnboundedSender<AppEvent>,
}

#[derive(Debug, thiserror::Error)]
#[error("chat {chat_id} is already streaming")]
pub struct AlreadyStreaming {
    pub chat_id: ChatId,
}

/// Reports deltas and the final outcome through `task.events`; the caller applies
/// them to the registry and persists the outcome.
pub fn start(task: GenerationTask, generations: &mut Generations) -> Result<(), AlreadyStreaming> {
    let chat_id = task.chat_id;
    let exchange_id = task.exchange_id;
    if generations.is_streaming(chat_id) {
        return Err(AlreadyStreaming { chat_id });
    }
    let cancel = CancellationToken::new();
    let task = spawn(task, cancel.clone());
    generations.insert(Generation {
        chat_id,
        exchange_id,
        cancel,
        text: String::new(),
        thinking: String::new(),
        first_token_at: None,
        task,
    });
    Ok(())
}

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
            outcome: Box::new(outcome),
        });
    })
}

/// Called after removing the live entry; both rows are written in one transaction.
fn persist_finished(
    store: &mut Store,
    chat: &Chat,
    exchange_id: ExchangeId,
    outcome: SendOutcome,
    secrets: &[String],
    model: Option<&ModelInfo>,
    first_token_at: Option<i64>,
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
        SendResult::Error { message } => {
            let content = if finished.text.is_empty() {
                message
            } else {
                format!("{}\n\n{message}", finished.text)
            };
            (MessageStatus::Error, content)
        }
    };
    let cost_usd = model.and_then(|info| engine::cost(&finished.usage, info));

    let mut message = NewMessage::assistant(content, chat.provider.clone(), chat.model.clone());
    message.status = status;
    message.stop_reason = finished.stop_reason;
    message.input_tokens = token_count(finished.usage.input_tokens);
    message.cached_tokens = token_count(finished.usage.cached_tokens);
    message.cache_write_tokens = token_count(finished.usage.cache_write_tokens);
    message.cache_write_1h_tokens = token_count(finished.usage.cache_write_1h_tokens);
    message.output_tokens = token_count(finished.usage.output_tokens);
    message.reasoning_tokens = token_count(finished.usage.reasoning_tokens);
    message.cost_usd = cost_usd;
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
        first_token_at,
        cost_usd,
    };
    store.record_generation(chat.id, &message, exchange_id, &update, secrets)
}

fn exchange_outcome(result: &SendResult) -> Outcome {
    match result {
        SendResult::Completed => Outcome::Ok,
        SendResult::Error { .. } => Outcome::Error,
        SendResult::Stopped => Outcome::Stopped,
    }
}

/// Drops values a `u32` column cannot hold.
fn token_count(value: Option<u64>) -> Option<u32> {
    value.and_then(|count| u32::try_from(count).ok())
}

#[cfg(test)]
mod tests;
