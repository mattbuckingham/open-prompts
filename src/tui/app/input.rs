//! Terminal input: key routing, the keymap and the actions it produces.
//!
//! This is the only place that turns an `Event` into state changes and
//! `Effect`s. It must not perform HTTP.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::{Map, Value};

use crate::engine::{ModelListError, UserDraft};
use crate::storage::ExchangeId;
use crate::wire::WireRequest;

use super::super::action::Action;
use super::super::effects::Effect;
use super::super::keymap;
use super::super::screens::attach_path::{self, AttachPathEvent};
use super::super::screens::confirm::{Confirm, ConfirmEvent, ConfirmKind};
use super::super::screens::exchange_log::ExchangeLogEvent;
use super::super::screens::model_picker::{ModelPicker, PickerEvent, PickerPurpose};
use super::super::screens::palette::{Palette, PaletteEvent};
use super::super::screens::params_editor::{ParamsEdits, ParamsEvent};
use super::super::screens::request_preview::PreviewEvent;
use super::super::screens::text_input::{TextEvent, TextPurpose};
use super::{App, Focus, NON_CONVERSATION_ROWS, Screen};

/// How long the search box waits after the last key before querying messages.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);

/// What a modal key press asks the app to do next.
enum ScreenOutcome {
    /// Keep the screen open.
    Keep,
    /// Close the screen and do nothing else.
    Close,
    /// Use a validated target.
    Target(PickerPurpose, String),
    /// Apply submitted dialog text.
    Text(TextPurpose, String),
    /// Perform a confirmed action.
    Confirmed(ConfirmKind),
    /// Perform a two-choice dialog's alternative action.
    AlternateConfirm(ConfirmKind),
    /// Leave a confirmation without doing anything.
    CancelConfirm(ConfirmKind),
    /// Save the params editor's validated contents.
    Params(ParamsEdits),
    /// Send the preview's edited body once.
    PreviewSend {
        /// The request with the edited body in place.
        wire: WireRequest,
        /// The user turn that produced it, if any.
        draft: Option<UserDraft>,
    },
    /// Attach the path typed into the attach dialog.
    AttachPath(String),
    /// Keep the preview's non-reserved body fields as the chat params.
    PreviewParams(Map<String, Value>),
    /// Copy the preview's curl command.
    PreviewCurl(String),
    /// Load one exchange into the open log screen.
    ExchangeOpen(ExchangeId),
    /// Run one command chosen from the palette.
    PaletteRun(Action),
}

impl App {
    /// Apply one terminal event, returning the effects it requires.
    ///
    /// Only key presses are acted on; repeats and releases are ignored so a
    /// held key does not repeat a command.
    pub(crate) fn update(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => self.handle_key(key),
            Event::Resize(_, height) => {
                self.set_screen_height(height);
                // Cached renderings include the pane width.
                self.clear_render_cache();
                self.needs_redraw = true;
                Vec::new()
            }
            Event::Paste(text) => {
                self.paste(text);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Put pasted text in the path dialog, offer to attach one image path, or
    /// insert it in the prompt.
    fn paste(&mut self, text: String) {
        if let Some(Screen::AttachPath(path)) = &mut self.screen {
            path.paste(&text);
            self.needs_redraw = true;
            return;
        }
        if self.screen.is_some() || self.focus != Focus::Prompt {
            return;
        }
        if let Some(path) = attach_path::pasted_image(&text) {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            self.screen = Some(Screen::Confirm(Confirm::with_verb(
                "Attach image",
                format!("Attach \"{name}\"?\nEnter/y attach · Esc/n paste the path."),
                "attach",
                ConfirmKind::AttachPastedImage(path),
            )));
            self.needs_redraw = true;
            return;
        }
        self.prompt.insert_str(text);
        self.needs_redraw = true;
    }

    /// Apply a live model list to the open picker, if any.
    pub(crate) fn models_loaded(
        &mut self,
        provider: String,
        result: Result<Vec<String>, ModelListError>,
    ) {
        let Some(Screen::Picker(picker)) = &mut self.screen else {
            return;
        };
        match result {
            Ok(models) => picker.add_live(&provider, models),
            Err(error) => picker.add_fetch_error(&provider, &error.to_string()),
        }
        self.needs_redraw = true;
    }

    /// Run the debounced sidebar search once its deadline has passed.
    pub(crate) fn refresh_due_search(&mut self, now: Instant) {
        let Some(due) = self.search_due else {
            return;
        };
        if now < due {
            return;
        }
        self.search_due = None;
        self.reload_chats();
        self.needs_redraw = true;
    }

    /// Map a key press through the active screen, the sidebar or the keymap.
    fn handle_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        // Quitting and help stay available behind every modal.
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('q' | 'Q'))
        {
            self.needs_redraw = true;
            return vec![Effect::Quit];
        }
        if key.code == KeyCode::F(1) {
            self.help_visible = !self.help_visible;
            self.needs_redraw = true;
            return Vec::new();
        }
        if self.screen.is_some() {
            return self.handle_screen_key(key);
        }
        if self.focus == Focus::Sidebar {
            return self.handle_sidebar_key(key);
        }
        if self.focus == Focus::Prompt {
            return self.handle_prompt_key(key);
        }
        if self.focus == Focus::Attachments {
            return self.handle_attachment_key(key);
        }
        match keymap::action_for_key(key, self.focus) {
            Some(action) => self.apply(action),
            None => Vec::new(),
        }
    }

    /// Route one key press to the chat list or its search box.
    fn handle_sidebar_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        match key.code {
            KeyCode::Up => {
                self.move_selection(-1);
                return Vec::new();
            }
            KeyCode::Down => {
                self.move_selection(1);
                return Vec::new();
            }
            KeyCode::Enter => {
                self.open_selected();
                return Vec::new();
            }
            KeyCode::Esc => {
                self.leave_sidebar_or_search();
                return Vec::new();
            }
            _ => {}
        }
        if self.search_focused && self.search_key(key) {
            return Vec::new();
        }
        match keymap::action_for_key(key, Focus::Sidebar) {
            Some(action) => self.apply(action),
            None => Vec::new(),
        }
    }

    /// Route one key press to the prompt box or a prompt command.
    fn handle_prompt_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        match keymap::action_for_key(key, Focus::Prompt) {
            Some(action) => self.apply(action),
            None => {
                self.prompt.input(ratatui_textarea::Input::from(key));
                self.needs_redraw = true;
                Vec::new()
            }
        }
    }

    /// Route one key press to the attachment chip row.
    fn handle_attachment_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        match key.code {
            KeyCode::Esc => {
                self.focus = Focus::Prompt;
                self.needs_redraw = true;
                Vec::new()
            }
            KeyCode::Left => {
                self.select_image(-1);
                Vec::new()
            }
            KeyCode::Right => {
                self.select_image(1);
                Vec::new()
            }
            KeyCode::Delete => {
                self.remove_selected_image();
                Vec::new()
            }
            _ => match keymap::action_for_key(key, Focus::Attachments) {
                Some(action) => self.apply(action),
                None => Vec::new(),
            },
        }
    }

    /// Esc in the sidebar: clear the search, leave its box, or leave the list.
    fn leave_sidebar_or_search(&mut self) {
        // Esc abandons a search edit that has not queried the store yet.
        self.search_due = None;
        if self.search_focused && self.search.is_empty() {
            self.search_focused = false;
        } else if self.search_focused {
            self.search.clear();
            self.reload_chats();
        } else {
            self.focus = Focus::Conversation;
        }
        self.needs_redraw = true;
    }

    /// Put a printable character or backspace into the search box.
    ///
    /// Returns false for keys the sidebar does not own so they can fall through
    /// to the global keymap.
    fn search_key(&mut self, key: KeyEvent) -> bool {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return false;
        }
        match key.code {
            KeyCode::Char(character) => {
                self.search.push(character);
            }
            KeyCode::Backspace => {
                self.search.pop();
            }
            _ => return false,
        }
        self.needs_redraw = true;
        if self.search.trim().is_empty() {
            self.search_due = None;
            self.reload_chats();
        } else {
            self.search_due = Some(Instant::now() + SEARCH_DEBOUNCE);
        }
        true
    }

    /// Route one key press to the open modal.
    fn handle_screen_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        // The screen is taken so the outcome handlers can borrow all of `self`.
        let Some(mut screen) = self.screen.take() else {
            return Vec::new();
        };
        let outcome = match &mut screen {
            Screen::Picker(picker) => match picker.handle_key(key) {
                None => ScreenOutcome::Keep,
                Some(PickerEvent::Cancel) => ScreenOutcome::Close,
                Some(PickerEvent::Target(target)) => {
                    ScreenOutcome::Target(picker.purpose(), target)
                }
            },
            Screen::Text(input) => match input.handle_key(key) {
                None => ScreenOutcome::Keep,
                Some(TextEvent::Cancel) => ScreenOutcome::Close,
                Some(TextEvent::Submit(value)) => ScreenOutcome::Text(input.purpose(), value),
            },
            Screen::Confirm(confirm) => match confirm.handle_key(key) {
                None => ScreenOutcome::Keep,
                Some(ConfirmEvent::Cancel) => ScreenOutcome::CancelConfirm(confirm.kind()),
                Some(ConfirmEvent::Confirmed) => ScreenOutcome::Confirmed(confirm.kind()),
                Some(ConfirmEvent::Alternate) => match confirm.alternate_kind() {
                    Some(kind) => ScreenOutcome::AlternateConfirm(kind),
                    None => ScreenOutcome::CancelConfirm(confirm.kind()),
                },
            },
            Screen::AttachPath(path) => match path.handle_key(key) {
                None => ScreenOutcome::Keep,
                Some(AttachPathEvent::Cancel) => ScreenOutcome::Close,
                Some(AttachPathEvent::Submit(value)) => ScreenOutcome::AttachPath(value),
            },
            Screen::Params(editor) => match editor.handle_key(key) {
                None => ScreenOutcome::Keep,
                Some(ParamsEvent::Cancel) => ScreenOutcome::Close,
                Some(ParamsEvent::Save(edits)) => ScreenOutcome::Params(edits),
            },
            Screen::Preview(preview) => match preview.handle_key(key) {
                None => ScreenOutcome::Keep,
                Some(PreviewEvent::Cancel) => ScreenOutcome::Close,
                Some(PreviewEvent::Send { wire, draft }) => {
                    ScreenOutcome::PreviewSend { wire, draft }
                }
                Some(PreviewEvent::KeepParams(params)) => ScreenOutcome::PreviewParams(params),
                Some(PreviewEvent::CopyCurl(command)) => ScreenOutcome::PreviewCurl(command),
            },
            Screen::ExchangeLog(log) => match log.handle_key(key) {
                None => ScreenOutcome::Keep,
                Some(ExchangeLogEvent::Cancel) => ScreenOutcome::Close,
                Some(ExchangeLogEvent::Open(id)) => ScreenOutcome::ExchangeOpen(id),
            },
            Screen::Palette(palette) => match palette.handle_key(key) {
                None => ScreenOutcome::Keep,
                Some(PaletteEvent::Cancel) => ScreenOutcome::Close,
                Some(PaletteEvent::Run(action)) => ScreenOutcome::PaletteRun(action),
            },
        };

        let effects = self.apply_outcome(outcome, screen);
        self.needs_redraw = true;
        effects
    }

    /// Apply what a modal key press chose.
    ///
    /// `screen` is the modal that was taken above; only outcomes that keep it
    /// put it back, so a closed screen is dropped rather than restored.
    fn apply_outcome(&mut self, outcome: ScreenOutcome, screen: Screen) -> Vec<Effect> {
        match outcome {
            ScreenOutcome::Keep => {
                self.screen = Some(screen);
                Vec::new()
            }
            ScreenOutcome::Close => {
                self.screen = None;
                // A preview or another modal closed without sending, so any
                // rewind it was carrying is abandoned.
                self.pending_rewind = None;
                Vec::new()
            }
            ScreenOutcome::Target(purpose, target) => {
                self.choose_target(purpose, &target);
                Vec::new()
            }
            ScreenOutcome::Text(purpose, value) => {
                self.apply_text(purpose, &value);
                Vec::new()
            }
            ScreenOutcome::Confirmed(kind) => self.confirm_action(kind),
            ScreenOutcome::AlternateConfirm(kind) => self.confirm_action(kind),
            ScreenOutcome::CancelConfirm(kind) => {
                self.cancel_confirm(kind);
                Vec::new()
            }
            ScreenOutcome::AttachPath(value) => {
                self.submit_attach_path(&value);
                Vec::new()
            }
            ScreenOutcome::Params(edits) => {
                self.save_params(edits);
                Vec::new()
            }
            ScreenOutcome::PreviewSend { wire, draft } => self.send_previewed(wire, draft),
            ScreenOutcome::PreviewParams(params) => {
                self.keep_preview_params(params);
                Vec::new()
            }
            ScreenOutcome::PreviewCurl(command) => {
                // Copying leaves the preview open, so the user can still send.
                self.screen = Some(screen);
                vec![Effect::CopyToClipboard { text: command }]
            }
            ScreenOutcome::ExchangeOpen(id) => {
                self.screen = Some(screen);
                self.show_exchange(id);
                Vec::new()
            }
            ScreenOutcome::PaletteRun(action) => {
                // The palette closes first, so the command it runs can open a
                // screen of its own.
                self.screen = None;
                self.apply(action)
            }
        }
    }

    /// Undo whatever a cancelled confirmation was carrying.
    fn cancel_confirm(&mut self, kind: ConfirmKind) {
        match kind {
            ConfirmKind::Rewind(_) => self.pending_rewind = None,
            ConfirmKind::AttachPastedImage(path) => {
                self.prompt.insert_str(path.display().to_string());
                self.needs_redraw = true;
            }
            _ => {}
        }
    }

    /// Change state for `action` and return the effects it needs.
    pub(super) fn apply(&mut self, action: Action) -> Vec<Effect> {
        self.needs_redraw = true;
        match action {
            Action::Quit => vec![Effect::Quit],
            Action::ToggleHelp => self.toggle_help(),
            Action::ShowPalette => self.open_palette(),
            Action::ToggleSidebar => self.toggle_sidebar(),
            Action::ToggleRawView => self.toggle_raw_view(),
            Action::ScrollPageUp
            | Action::ScrollPageDown
            | Action::ScrollTop
            | Action::ScrollBottom => self.scroll(action),
            Action::FocusNext => self.focus_next(),
            Action::FocusSearch => self.focus_search(),
            Action::SelectPreviousMessage => self.select_previous_message(),
            Action::SelectNextMessage => self.select_next_message(),
            Action::EditMessage => self.edit_selected_message(),
            Action::RegenerateMessage => self.regenerate_selected_message(),
            Action::DeleteMessage => self.delete_selected_message(),
            Action::CopyMessage => self.copy_selected_message(),
            Action::OpenImage => self.open_selected_image(),
            Action::ShowMessageExchange => self.show_selected_exchange(),
            Action::NewChat => self.open_picker(PickerPurpose::NewChat),
            Action::ChangeTarget => self.open_picker(PickerPurpose::ChangeTarget),
            Action::RenameChat => self.open_rename(),
            Action::TogglePin => self.toggle_pin(),
            Action::DuplicateChat => self.duplicate_selected(),
            Action::DeleteChat => self.confirm_delete(),
            Action::ExportChat => self.export_selected(),
            Action::Send => self.request_send(),
            Action::AttachImage => self.open_attach_path(),
            Action::PreviewRequest => self.preview_request(),
            Action::ShowExchangeLog => self.open_exchange_log(),
            Action::InsertNewline => self.insert_newline(),
            Action::StopSend => self.stop_send(),
            Action::EditPrompt => vec![Effect::EditPrompt],
            Action::EditParams => self.open_params_editor(),
            Action::EditPromptFile => self.edit_prompt_file(),
            Action::ChoosePromptFile => self.open_prompt_file_dialog(),
            Action::ClearPromptFile => self.clear_prompt_file(),
        }
    }

    /// Show or hide the help overlay.
    fn toggle_help(&mut self) -> Vec<Effect> {
        self.help_visible = !self.help_visible;
        Vec::new()
    }

    /// Open the command palette.
    fn open_palette(&mut self) -> Vec<Effect> {
        self.screen = Some(Screen::Palette(Palette::new()));
        Vec::new()
    }

    /// Hide or show the sidebar, moving focus out of it when it disappears.
    fn toggle_sidebar(&mut self) -> Vec<Effect> {
        self.sidebar_visible = !self.sidebar_visible;
        if !self.sidebar_visible && self.focus == Focus::Sidebar {
            self.focus = Focus::Conversation;
        }
        if !self.sidebar_visible {
            self.search_focused = false;
            self.search_due = None;
        }
        Vec::new()
    }

    /// Move to the next pane in the Tab cycle.
    fn focus_next(&mut self) -> Vec<Effect> {
        let mut next = self.focus.next();
        // A hidden sidebar and an empty chip row are not part of the cycle.
        while (next == Focus::Sidebar && !self.sidebar_visible)
            || (next == Focus::Attachments && self.pending_images.is_empty())
        {
            next = next.next();
        }
        self.focus = next;
        self.search_focused = false;
        self.search_due = None;
        Vec::new()
    }

    /// Add a line to the prompt instead of sending it.
    fn insert_newline(&mut self) -> Vec<Effect> {
        self.prompt.insert_newline();
        Vec::new()
    }

    /// Toggle raw Markdown and drop cached renderings that no longer apply.
    fn toggle_raw_view(&mut self) -> Vec<Effect> {
        self.raw_view = !self.raw_view;
        self.clear_render_cache();
        Vec::new()
    }

    /// Move the conversation by one of the four scroll actions.
    fn scroll(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::ScrollPageUp => {
                self.scroll_back = self
                    .scroll_back
                    .saturating_add(self.page_lines())
                    .min(self.max_scroll_back());
            }
            Action::ScrollPageDown => {
                self.scroll_back = self
                    .scroll_back
                    .min(self.max_scroll_back())
                    .saturating_sub(self.page_lines());
            }
            Action::ScrollTop => self.scroll_back = self.max_scroll_back(),
            Action::ScrollBottom => self.scroll_back = 0,
            _ => {}
        }
        Vec::new()
    }

    /// Focus the sidebar's search box so typed characters filter the list.
    fn focus_search(&mut self) -> Vec<Effect> {
        self.focus = Focus::Sidebar;
        self.search_focused = true;
        Vec::new()
    }

    /// Start an export of the selected chat, or say why there is none.
    fn export_selected(&mut self) -> Vec<Effect> {
        match self.selected_chat_id() {
            Some(chat_id) => vec![Effect::ExportChat { chat_id }],
            None => {
                self.set_status("No chat selected".to_string());
                Vec::new()
            }
        }
    }

    /// Cancel an edit first, or stop the open chat's running reply.
    fn stop_send(&mut self) -> Vec<Effect> {
        if self.edit.is_some() {
            return self.cancel_edit();
        }
        if let Some(conversation) = &self.conversation {
            self.generations.cancel(conversation.chat.id);
        }
        Vec::new()
    }

    /// The number of rows one page scroll moves: the visible conversation rows.
    fn page_lines(&self) -> u16 {
        self.screen_height
            .saturating_sub(NON_CONVERSATION_ROWS)
            .max(1)
    }

    /// Open the target picker and ask for every configured provider's models.
    fn open_picker(&mut self, purpose: PickerPurpose) -> Vec<Effect> {
        let configured: BTreeSet<String> = self
            .config
            .providers
            .iter()
            .filter(|(_, provider)| provider.is_configured())
            .map(|(name, _)| name.clone())
            .collect();
        if configured.is_empty() {
            self.status = Some(super::target::no_provider_notice(&self.config));
            return Vec::new();
        }
        if purpose == PickerPurpose::ChangeTarget && self.selected_chat_id().is_none() {
            self.status = Some("No chat selected".to_string());
            return Vec::new();
        }

        let suggestions = super::target::model_suggestions(&self.config, &configured);
        let effects = configured
            .iter()
            .cloned()
            .map(|provider| Effect::ListModels { provider })
            .collect();
        self.screen = Some(Screen::Picker(ModelPicker::new(
            purpose,
            configured,
            suggestions,
        )));
        effects
    }
}
