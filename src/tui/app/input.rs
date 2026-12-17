//! Terminal events, modal key routing and action dispatch.
//!
//! Pane keys are routed in `keys`. Must not perform HTTP.

use std::collections::BTreeSet;
use std::time::Instant;

use ratatui::crossterm::event::{Event, KeyEvent, KeyEventKind};

use crate::engine::ModelListError;

use super::super::action::Action;
use super::super::effects::Effect;
use super::super::screens::attach_path::{self, AttachPath, AttachPathEvent};
use super::super::screens::code_blocks::{CodeBlocks, CodeBlocksEvent};
use super::super::screens::confirm::{Confirm, ConfirmEvent, ConfirmKind};
use super::super::screens::exchange_log::{ExchangeLog, ExchangeLogEvent};
use super::super::screens::model_picker::{ModelPicker, PickerEvent, PickerPurpose};
use super::super::screens::palette::{Palette, PaletteEvent};
use super::super::screens::params_editor::{ParamsEditor, ParamsEvent};
use super::super::screens::request_preview::{PreviewEvent, RequestPreview};
use super::super::screens::text_input::{TextEvent, TextInput};
use super::{App, Focus, Screen, non_conversation_rows};

impl App {
    /// Key repeats and releases are ignored so a held key does not repeat a
    /// command; a mouse event is ignored unless the settings capture the mouse.
    pub(crate) fn update(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => self.handle_key(key),
            Event::Resize(width, height) => {
                self.set_screen_size(width, height);
                self.set_text_selection(None);
                // Cached renderings include the pane width.
                self.clear_render_cache();
                self.needs_redraw = true;
                Vec::new()
            }
            Event::Mouse(mouse) if self.mouse_enabled() => self.handle_mouse(mouse),
            Event::Paste(text) => {
                self.paste(text);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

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
        self.composer.prompt.insert_str(text);
        self.needs_redraw = true;
    }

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

    pub(crate) fn refresh_due_search(&mut self, now: Instant) {
        let Some(due) = self.list.search_due else {
            return;
        };
        if now < due {
            return;
        }
        self.list.search_due = None;
        self.reload_chats();
        self.needs_redraw = true;
    }

    /// The screen is taken so its handler can borrow all of `self`. A screen
    /// that keeps the key is put back; one that acts is dropped or replaced.
    pub(super) fn handle_screen_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let Some(screen) = self.screen.take() else {
            return Vec::new();
        };
        let effects = match screen {
            Screen::Picker(picker) => self.handle_picker_key(picker, key),
            Screen::Text(input) => self.handle_text_key(input, key),
            Screen::Confirm(confirm) => self.handle_confirm_key(confirm, key),
            Screen::AttachPath(path) => self.handle_attach_path_key(path, key),
            Screen::Params(editor) => self.handle_params_key(editor, key),
            Screen::Preview(preview) => self.handle_preview_key(preview, key),
            Screen::ExchangeLog(log) => self.handle_exchange_log_key(log, key),
            Screen::Palette(palette) => self.handle_palette_key(palette, key),
            Screen::CodeBlocks(blocks) => self.handle_code_blocks_key(blocks, key),
        };
        self.needs_redraw = true;
        effects
    }

    fn handle_picker_key(&mut self, mut picker: ModelPicker, key: KeyEvent) -> Vec<Effect> {
        match picker.handle_key(key) {
            None => {
                self.screen = Some(Screen::Picker(picker));
                Vec::new()
            }
            Some(PickerEvent::Cancel) => self.close_screen(),
            Some(PickerEvent::Target(target)) => {
                self.choose_target(picker.purpose(), &target);
                Vec::new()
            }
        }
    }

    fn handle_text_key(&mut self, mut input: TextInput, key: KeyEvent) -> Vec<Effect> {
        match input.handle_key(key) {
            None => {
                self.screen = Some(Screen::Text(input));
                Vec::new()
            }
            Some(TextEvent::Cancel) => self.close_screen(),
            Some(TextEvent::Submit(value)) => {
                self.apply_text(input.purpose(), &value);
                Vec::new()
            }
        }
    }

    fn handle_confirm_key(&mut self, confirm: Confirm, key: KeyEvent) -> Vec<Effect> {
        let kind = confirm.kind();
        let alternate = confirm.alternate_kind();
        match confirm.handle_key(key) {
            None => {
                self.screen = Some(Screen::Confirm(confirm));
                Vec::new()
            }
            Some(ConfirmEvent::Cancel) => {
                self.cancel_confirm(kind);
                Vec::new()
            }
            Some(ConfirmEvent::Confirmed) => self.confirm_action(kind),
            Some(ConfirmEvent::Alternate) => match alternate {
                Some(kind) => self.confirm_action(kind),
                None => {
                    self.cancel_confirm(kind);
                    Vec::new()
                }
            },
        }
    }

    fn handle_attach_path_key(&mut self, mut path: Box<AttachPath>, key: KeyEvent) -> Vec<Effect> {
        match path.handle_key(key) {
            None => {
                self.screen = Some(Screen::AttachPath(path));
                Vec::new()
            }
            Some(AttachPathEvent::Cancel) => self.close_screen(),
            Some(AttachPathEvent::Submit(value)) => {
                self.submit_attach_path(&value);
                Vec::new()
            }
        }
    }

    fn handle_params_key(&mut self, mut editor: Box<ParamsEditor>, key: KeyEvent) -> Vec<Effect> {
        match editor.handle_key(key) {
            None => {
                self.screen = Some(Screen::Params(editor));
                Vec::new()
            }
            Some(ParamsEvent::Cancel) => self.close_screen(),
            Some(ParamsEvent::Save(edits)) => {
                self.save_params(edits);
                Vec::new()
            }
        }
    }

    fn handle_preview_key(
        &mut self,
        mut preview: Box<RequestPreview>,
        key: KeyEvent,
    ) -> Vec<Effect> {
        match preview.handle_key(key) {
            None => {
                self.screen = Some(Screen::Preview(preview));
                Vec::new()
            }
            Some(PreviewEvent::Cancel) => self.close_screen(),
            Some(PreviewEvent::Send { wire, draft }) => self.send_previewed(wire, draft),
            Some(PreviewEvent::KeepParams(params)) => {
                self.keep_preview_params(params);
                Vec::new()
            }
            Some(PreviewEvent::CopyCurl(command)) => {
                // Copying leaves the preview open, so the user can still send.
                self.screen = Some(Screen::Preview(preview));
                vec![Effect::CopyToClipboard {
                    text: command,
                    selection: false,
                }]
            }
        }
    }

    fn handle_exchange_log_key(&mut self, mut log: ExchangeLog, key: KeyEvent) -> Vec<Effect> {
        match log.handle_key(key) {
            None => {
                self.screen = Some(Screen::ExchangeLog(log));
                Vec::new()
            }
            Some(ExchangeLogEvent::Cancel) => self.close_screen(),
            Some(ExchangeLogEvent::Open(id)) => {
                self.screen = Some(Screen::ExchangeLog(log));
                self.show_exchange(id);
                Vec::new()
            }
        }
    }

    fn handle_palette_key(&mut self, mut palette: Palette, key: KeyEvent) -> Vec<Effect> {
        match palette.handle_key(key) {
            None => {
                self.screen = Some(Screen::Palette(palette));
                Vec::new()
            }
            Some(PaletteEvent::Cancel) => self.close_screen(),
            Some(PaletteEvent::Run(action)) => {
                // The palette closes first, so the command it runs can open a
                // screen of its own.
                self.screen = None;
                self.apply(action)
            }
        }
    }

    fn handle_code_blocks_key(&mut self, mut blocks: CodeBlocks, key: KeyEvent) -> Vec<Effect> {
        match blocks.handle_key(key) {
            None => {
                self.screen = Some(Screen::CodeBlocks(blocks));
                Vec::new()
            }
            Some(CodeBlocksEvent::Cancel) => self.close_screen(),
            Some(CodeBlocksEvent::Copy(text)) => vec![Effect::CopyToClipboard {
                text,
                selection: false,
            }],
        }
    }

    /// Also abandons any pending rewind.
    pub(super) fn close_screen(&mut self) -> Vec<Effect> {
        self.screen = None;
        self.composer.pending_rewind = None;
        Vec::new()
    }

    fn cancel_confirm(&mut self, kind: ConfirmKind) {
        match kind {
            ConfirmKind::Rewind(_) => self.composer.pending_rewind = None,
            ConfirmKind::AttachPastedImage(path) => {
                self.composer.prompt.insert_str(path.display().to_string());
                self.needs_redraw = true;
            }
            _ => {}
        }
    }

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
            Action::StepPreviousMessage => self.step_previous_message(),
            Action::StepNextMessage => self.step_next_message(),
            Action::EditMessage => self.edit_selected_message(),
            Action::RegenerateMessage => self.regenerate_selected_message(),
            Action::DeleteMessage => self.delete_selected_message(),
            Action::CopyMessage => self.copy_selected_message(),
            Action::CopyCodeBlock => self.copy_selected_code_block(),
            Action::ToggleThinking => self.toggle_selected_thinking(),
            Action::OpenImage => self.open_selected_image(),
            Action::ShowMessageExchange => self.show_selected_exchange(),
            Action::NewChat => self.open_picker(PickerPurpose::NewChat),
            Action::ChangeTarget => self.open_picker(PickerPurpose::ChangeTarget),
            Action::RenameChat => self.open_rename(),
            Action::NextUnreadChat => self.next_unread_chat(),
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

    fn scroll(&mut self, action: Action) -> Vec<Effect> {
        let page_lines = self.page_lines();
        self.view.scroll(action, page_lines);
        Vec::new()
    }

    fn export_selected(&mut self) -> Vec<Effect> {
        match self.selected_chat_id() {
            Some(chat_id) => vec![Effect::ExportChat { chat_id }],
            None => {
                self.set_status("No chat selected".to_string());
                Vec::new()
            }
        }
    }

    /// Esc: stop a running reply, cancel an edit, or focus the prompt (PRODUCT_SPEC F10).
    fn stop_send(&mut self) -> Vec<Effect> {
        if let Some(conversation) = &self.view.conversation
            && self.generations.is_streaming(conversation.chat.id)
        {
            self.generations.cancel(conversation.chat.id);
            return Vec::new();
        }
        if self.composer.edit.is_some() {
            return self.cancel_edit();
        }
        self.focus = Focus::Prompt;
        Vec::new()
    }

    fn page_lines(&self) -> u16 {
        self.screen_height
            .saturating_sub(non_conversation_rows(self.prompt_box_height()))
            .max(1)
    }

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
        let recent = match self.store.recent_targets(5) {
            Ok(recent) => recent,
            Err(error) => {
                self.status = Some(format!("Cannot load recent targets: {error}"));
                Vec::new()
            }
        };
        let effects = configured
            .iter()
            .cloned()
            .map(|provider| Effect::ListModels { provider })
            .collect();
        self.screen = Some(Screen::Picker(ModelPicker::new(
            purpose,
            configured,
            recent,
            suggestions,
        )));
        effects
    }
}
