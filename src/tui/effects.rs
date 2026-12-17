//! Performs the effects returned by `App::update`.
//! Spawns background work; must not render or block the UI loop.

use std::path::{Path, PathBuf};

use tokio::sync::mpsc;

use crate::engine::{self, AppEvent, ModelListError};
use crate::generation::{self, GenerationTask};
use crate::storage::ChatId;

use super::app::App;
use super::app::export;
use super::clipboard;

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
    Copied {
        copy: Result<clipboard::PendingCopy, String>,
        selection: bool,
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
        /// Prefix the status with `Selection: `.
        selection: bool,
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
        Effect::CopyToClipboard { text, selection } => {
            start_copy(app, context, &text, selection);
        }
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

/// Runs the planned tools on a blocking thread; OSC 52 is written by the UI loop.
fn start_copy(app: &mut App, context: &Context, text: &str, selection: bool) {
    let routes = clipboard::plan(app.clipboard_env(), &app.config().settings);
    let text = text.to_string();
    let events = context.events.clone();
    tokio::spawn(async move {
        let result = tokio::task::spawn_blocking(move || clipboard::run_processes(&text, &routes))
            .await
            .map_err(|error| format!("clipboard task failed: {error}"));
        let _ = events.send(UiEvent::Copied {
            copy: result,
            selection,
        });
    });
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

    #[cfg(unix)]
    #[tokio::test]
    async fn the_copy_effect_runs_the_configured_command_and_reports_back() {
        let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
        let output = directory.path().join("out.txt");
        let mut config = crate::test_support::test_config("anthropic");
        config.settings.clipboard = crate::config::ClipboardMode::Command;
        config.settings.clipboard_command = Some(vec![
            "sh".to_string(),
            "-c".to_string(),
            "cat > \"$1\"".to_string(),
            "sh".to_string(),
            output.display().to_string(),
        ]);
        let store = crate::storage::Store::open_in_memory()
            .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
        let mut app = App::test_app_with(config, store, directory.path().to_path_buf());
        app.set_clipboard_env_for_test(clipboard::ClipboardEnv::none());
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let context = Context {
            client: crate::engine::new_client()
                .unwrap_or_else(|error| panic!("failed to build the test client: {error}")),
            events: sender,
            generation_events: mpsc::unbounded_channel().0,
        };

        perform(
            vec![Effect::CopyToClipboard {
                text: "hello".to_string(),
                selection: false,
            }],
            &mut app,
            &context,
        );

        match tokio::time::timeout(std::time::Duration::from_secs(5), receiver.recv()).await {
            Ok(Some(UiEvent::Copied { copy, .. })) => {
                let pending = copy.unwrap_or_else(|error| panic!("copy task failed: {error}"));
                let report = clipboard::complete(pending, &mut |_| Ok(()));
                assert_eq!(clipboard::status_line(&report), "Copied 5 characters (sh)");
            }
            other => panic!("expected a copy event, got {other:?}"),
        }
        assert_eq!(
            std::fs::read_to_string(&output).unwrap_or_else(|error| panic!("read output: {error}")),
            "hello"
        );
    }
}
