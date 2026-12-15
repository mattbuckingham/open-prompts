//! Performs the effects returned by `App::update`.
//! Spawns background work; must not render or block the UI loop.

use std::path::{Path, PathBuf};

use tokio::sync::mpsc;

use crate::engine::{self, AppEvent, ModelListError};
use crate::generation::{self, GenerationTask};
use crate::storage::ChatId;

use super::app::App;
use super::app::export;

/// A finished background job reported to the UI loop.
#[derive(Debug)]
pub(crate) enum UiEvent {
    Models {
        provider: String,
        result: Result<Vec<String>, ModelListError>,
    },
    Exported {
        /// The two written paths, or the error to show.
        result: Result<(PathBuf, PathBuf), String>,
    },
}

/// Work that must happen outside the `App::update` state change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Effect {
    Quit,
    ListModels {
        provider: String,
    },
    /// Write the chat to Markdown and JSON without blocking the UI.
    ExportChat {
        chat_id: ChatId,
    },
    Send,
    CopyToClipboard {
        text: String,
    },
    OpenImage {
        path: PathBuf,
    },
    EditPrompt,
    EditPromptFile {
        path: PathBuf,
    },
}

pub(crate) struct Context {
    pub(crate) client: reqwest::Client,
    pub(crate) events: mpsc::UnboundedSender<UiEvent>,
    pub(crate) generation_events: mpsc::UnboundedSender<AppEvent>,
}

pub(crate) fn perform(effects: Vec<Effect>, app: &mut App, context: &Context) {
    for effect in effects {
        perform_one(effect, app, context);
    }
}

/// Like [`perform`], but records effects that need the terminal or the OS.
/// Scenario tests use this so they never start an editor or a viewer.
#[cfg(test)]
pub(crate) fn perform_recording(
    effects: Vec<Effect>,
    app: &mut App,
    context: &Context,
    recorded: &mut Vec<Effect>,
) {
    for effect in effects {
        match effect {
            Effect::OpenImage { .. } | Effect::EditPrompt | Effect::EditPromptFile { .. } => {
                recorded.push(effect);
            }
            other => perform_one(other, app, context),
        }
    }
}

fn perform_one(effect: Effect, app: &mut App, context: &Context) {
    match effect {
        Effect::Quit => app.should_quit = true,
        Effect::ExportChat { chat_id } => start_export(app, context, chat_id),
        Effect::ListModels { provider } => start_model_list(app, context, provider),
        Effect::Send => start_send(app, context),
        Effect::CopyToClipboard { text } => copy_to_clipboard(app, &text),
        Effect::OpenImage { path } => open_image(app, &path),
        Effect::EditPrompt => edit_prompt(app),
        Effect::EditPromptFile { path } => edit_prompt_file(app, &path),
    }
}

/// A send from the request preview is already prepared and checked; anything
/// else is assembled here from the prompt.
fn start_send(app: &mut App, context: &Context) {
    let prepared = match app.take_pending_send() {
        Some(prepared) => prepared,
        None => match app.prepare_send() {
            Some(prepared) => prepared,
            None => return,
        },
    };
    let task = GenerationTask {
        client: context.client.clone(),
        wire: prepared.wire,
        body: prepared.body,
        accumulator: prepared.accumulator,
        chat_id: prepared.chat_id,
        exchange_id: prepared.exchange_id,
        events: context.generation_events.clone(),
    };
    if let Err(error) = generation::start(task, app.generations_mut()) {
        app.set_status(error.to_string());
    }
}

fn copy_to_clipboard(app: &mut App, text: &str) {
    match super::clipboard::copy(text) {
        Ok(()) => app.set_status("Sent to the terminal clipboard (OSC 52)".to_string()),
        Err(error) => app.set_status(format!("Cannot copy: {error}")),
    }
}

/// Opens the viewer detached so a slow viewer does not block the UI.
fn open_image(app: &mut App, path: &Path) {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    match open::that_detached(path) {
        Ok(()) => app.set_status(format!("Opened {name}")),
        Err(error) => app.set_status(format!("Cannot open {name}: {error}")),
    }
}

fn edit_prompt(app: &mut App) {
    let text = app.prompt_text();
    match super::editor::edit(&text) {
        Ok(edited) => app.set_prompt(&edited),
        Err(error) => app.set_status(format!("editor failed: {error}")),
    }
    // The alternate screen was left and re-entered, so the old frame is gone.
    app.request_full_redraw();
}

fn edit_prompt_file(app: &mut App, path: &Path) {
    let result = super::editor::edit_file(path);
    app.refresh_prompt_state();
    match result {
        Ok(()) => app.set_status(format!("System prompt saved: {}", path.display())),
        Err(error) => app.set_status(format!("editor failed: {error}")),
    }
    // The alternate screen was left and re-entered, so the old frame is gone.
    app.request_full_redraw();
}

/// Load the chat on the UI loop, then write its files on a blocking thread.
fn start_export(app: &mut App, context: &Context, chat_id: ChatId) {
    let payload = match app.export_payload(chat_id) {
        Ok(payload) => payload,
        Err(error) => {
            app.set_status(error);
            return;
        }
    };
    let data_dir = app.data_dir().to_path_buf();
    let events = context.events.clone();
    tokio::spawn(async move {
        let result = tokio::task::spawn_blocking(move || export::write(payload, &data_dir))
            .await
            .unwrap_or_else(|error| Err(format!("Export task failed: {error}")));
        let _ = events.send(UiEvent::Exported { result });
    });
}

fn start_model_list(app: &App, context: &Context, provider: String) {
    let Some(config) = app.config().providers.get(&provider).cloned() else {
        return;
    };
    let client = context.client.clone();
    let events = context.events.clone();
    tokio::spawn(async move {
        let result = engine::list_models(&client, &config).await;
        let _ = events.send(UiEvent::Models { provider, result });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copying_says_it_went_to_the_terminal_clipboard() {
        let mut app = App::test_app();
        copy_to_clipboard(&mut app, "hello");
        assert_eq!(
            app.status(),
            Some("Sent to the terminal clipboard (OSC 52)")
        );
    }
}
