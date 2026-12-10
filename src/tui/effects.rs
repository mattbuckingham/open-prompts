//! Performs the effects returned by `App::update`.
//!
//! This is where generation and model-list tasks are spawned, files are
//! exported and the editor runs. It must not render.

use tokio::sync::mpsc;

use crate::engine::{self, ModelListError};
use crate::storage::ChatId;

use super::app::App;

/// A finished live model-list request.
pub(crate) type ModelUpdate = (String, Result<Vec<String>, ModelListError>);

/// Work that must happen outside the `App::update` state change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Leave the event loop after the current iteration.
    Quit,
    /// Fetch one provider's live model list and report it back.
    ListModels {
        /// The configured provider to ask.
        provider: String,
    },
    /// Write the chat to Markdown and JSON.
    ExportChat {
        /// The chat to export.
        chat_id: ChatId,
    },
}

/// What effects need: a shared HTTP client and a way to report model lists.
pub(crate) struct Context {
    /// The one client every request uses.
    pub(crate) client: reqwest::Client,
    /// Sends a finished model list back to the UI loop.
    pub(crate) events: mpsc::UnboundedSender<ModelUpdate>,
}

/// Apply `effects` in order.
pub(crate) fn perform(effects: Vec<Effect>, app: &mut App, context: &Context) {
    for effect in effects {
        match effect {
            Effect::Quit => app.should_quit = true,
            Effect::ExportChat { chat_id } => app.export_chat(chat_id),
            Effect::ListModels { provider } => {
                let Some(config) = app.config().providers.get(&provider).cloned() else {
                    continue;
                };
                let client = context.client.clone();
                let events = context.events.clone();
                tokio::spawn(async move {
                    let result = engine::list_models(&client, &config).await;
                    let _ = events.send((provider, result));
                });
            }
        }
    }
}
