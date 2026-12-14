//! Target choice: picker suggestions, validation and new or changed chats.

use std::collections::BTreeSet;

use crate::config::Config;
use crate::prompts;
use crate::storage::{ChatId, NewChat};
use crate::target::Target;

use super::super::effects::Effect;
use super::super::screens::confirm::{Confirm, ConfirmKind};
use super::super::screens::model_picker::{PickerPurpose, push_unique};
use super::{App, Focus, Screen};

impl App {
    /// Use the target chosen in the picker.
    pub(super) fn choose_target(&mut self, purpose: PickerPurpose, target: &str) {
        match purpose {
            PickerPurpose::NewChat => self.create_chat(target),
            PickerPurpose::ChangeTarget => self.change_target(target),
        }
    }

    /// Create a chat, its prompt file and open it.
    fn create_chat(&mut self, target: &str) {
        let Ok(target) = Target::parse(target) else {
            self.status = Some("Invalid target".to_string());
            return;
        };
        let Some(provider) = self.config.providers.get(&target.provider).cloned() else {
            self.status = Some(format!("Provider `{}` is not configured", target.provider));
            return;
        };
        if !provider.is_configured() {
            self.status = Some(format!("Provider `{}` is not configured", target.provider));
            return;
        }

        let new = NewChat {
            title: "New chat".to_string(),
            provider: target.provider.clone(),
            model: target.model.clone(),
            params: provider.default_params.clone(),
            ..NewChat::default()
        };
        let chat_id = match self.store.create_chat(&new) {
            Ok(chat_id) => chat_id,
            Err(error) => {
                self.status = Some(format!("Cannot create the chat: {error}"));
                return;
            }
        };

        let warning = self.create_prompt_file(chat_id);
        self.reload_chats();
        self.select_chat_id(chat_id);
        self.open_chat(chat_id);
        // The user picked a model to start typing at once (F10).
        self.focus = Focus::Prompt;
        self.status = Some(warning.unwrap_or_else(|| format!("New chat · {target}")));
    }

    /// Give a new chat its prompt file and store the path.
    fn create_prompt_file(&mut self, chat_id: ChatId) -> Option<String> {
        let prompts_dir = self.config.settings.prompts_dir.clone();
        let default_file = self.config.settings.default_prompt_file.clone();
        let created =
            match prompts::create_for_chat(&prompts_dir, &default_file, chat_id, "New chat") {
                Ok(created) => created,
                Err(error) => {
                    return Some(format!("Chat created without a prompt file: {error}"));
                }
            };
        if let Err(error) = self
            .store
            .set_chat_prompt_path(chat_id, Some(&created.path))
        {
            return Some(format!("Prompt file created but not linked: {error}"));
        }
        None
    }

    /// Change the open (or selected) chat's target without touching its history.
    fn change_target(&mut self, target: &str) {
        let Ok(target) = Target::parse(target) else {
            self.status = Some("Invalid target".to_string());
            return;
        };
        let Some(provider) = self.config.providers.get(&target.provider).cloned() else {
            self.status = Some(format!("Provider `{}` is not configured", target.provider));
            return;
        };
        if !provider.is_configured() {
            self.status = Some(format!("Provider `{}` is not configured", target.provider));
            return;
        }
        let Some(chat_id) = self
            .view
            .conversation
            .as_ref()
            .map(|conversation| conversation.chat.id)
            .or_else(|| self.selected_chat_id())
        else {
            self.status = Some("No chat selected".to_string());
            return;
        };
        let chat = match self.store.chat(chat_id) {
            Ok(Some(chat)) => chat,
            Ok(None) => {
                self.status = Some("That chat is gone".to_string());
                return;
            }
            Err(error) => {
                self.status = Some(format!("Cannot load the chat: {error}"));
                return;
            }
        };

        if chat.provider != target.provider && chat.params != provider.default_params {
            let current = serde_json::to_string(&chat.params).unwrap_or_default();
            let defaults = serde_json::to_string(&provider.default_params).unwrap_or_default();
            let message = format!(
                "Switch from {} to {}?\nCurrent params: {current}\nNew defaults: {defaults}",
                chat.provider, target.provider
            );
            self.screen = Some(Screen::Confirm(
                Confirm::with_alternate(
                    "Change provider",
                    message,
                    "keep params",
                    ConfirmKind::ChangeTarget {
                        chat_id,
                        provider: target.provider.clone(),
                        model: target.model.clone(),
                        replace_params: false,
                    },
                    "replace with defaults",
                    ConfirmKind::ChangeTarget {
                        chat_id,
                        provider: target.provider.clone(),
                        model: target.model.clone(),
                        replace_params: true,
                    },
                )
                .with_key_choices('k', 'r'),
            ));
            self.needs_redraw = true;
            return;
        }
        self.change_target_to(chat_id, &target.provider, &target.model, false);
    }

    /// Apply a target change, optionally replacing the chat's params with the
    /// new provider's defaults.
    pub(super) fn change_target_to(
        &mut self,
        chat_id: ChatId,
        provider: &str,
        model: &str,
        replace_params: bool,
    ) -> Vec<Effect> {
        let defaults = if replace_params {
            let Some(provider_config) = self.config.providers.get(provider) else {
                self.status = Some(format!("Provider `{provider}` is not configured"));
                return Vec::new();
            };
            Some(provider_config.default_params.clone())
        } else {
            None
        };
        if let Some(defaults) = &defaults {
            let chat = match self.store.chat(chat_id) {
                Ok(Some(chat)) => chat,
                Ok(None) => {
                    self.status = Some("That chat is gone".to_string());
                    return Vec::new();
                }
                Err(error) => {
                    self.status = Some(format!("Cannot load the chat: {error}"));
                    return Vec::new();
                }
            };
            if let Err(error) = self.store.set_chat_request_settings(
                chat_id,
                defaults,
                &chat.headers,
                chat.preview_before_send,
            ) {
                self.status = Some(format!("Cannot replace the params: {error}"));
                return Vec::new();
            }
        }

        match self.store.set_chat_target(chat_id, provider, model) {
            Ok(_) => {
                if let Some(conversation) = &mut self.view.conversation
                    && conversation.chat.id == chat_id
                {
                    conversation.chat.provider = provider.to_string();
                    conversation.chat.model = model.to_string();
                    if let Some(defaults) = defaults {
                        conversation.chat.params = defaults;
                    }
                }
                self.reload_chats();
                self.select_chat_id(chat_id);
                let target = Target {
                    provider: provider.to_string(),
                    model: model.to_string(),
                };
                self.status = Some(if replace_params {
                    format!("Target changed to {target}; params replaced with its defaults")
                } else {
                    format!("Target changed to {target}")
                });
            }
            Err(error) => self.status = Some(format!("Cannot change the target: {error}")),
        }
        Vec::new()
    }
}

/// Config targets for the picker: the default target, then every configured
/// provider's suggestions, without duplicates.
pub(super) fn model_suggestions(config: &Config, configured: &BTreeSet<String>) -> Vec<String> {
    let mut suggestions = Vec::new();
    if let Ok(target) = Target::parse(&config.settings.default_target)
        && configured.contains(&target.provider)
    {
        push_unique(&mut suggestions, target.to_string());
    }
    for (name, provider) in &config.providers {
        if !configured.contains(name) {
            continue;
        }
        if let Some(model) = &provider.default_model {
            push_unique(&mut suggestions, format!("{name}:{model}"));
        }
        for model in &provider.models {
            push_unique(&mut suggestions, format!("{name}:{model}"));
        }
    }
    suggestions
}

/// The first-run notice: the env vars a user can set to make a provider usable.
pub(super) fn no_provider_notice(config: &Config) -> String {
    let mut variables: Vec<&str> = config
        .providers
        .values()
        .filter(|provider| provider.enabled && !provider.local)
        .filter_map(|provider| provider.api_key_env.as_deref())
        .collect();
    variables.sort_unstable();
    variables.dedup();
    let local = match config
        .providers
        .values()
        .find(|provider| provider.enabled && provider.local)
    {
        Some(provider) => format!(
            "A local provider ({}) is assumed at {}.",
            provider.name, provider.base_url
        ),
        None => "Enable a local provider to send without a key.".to_string(),
    };
    if variables.is_empty() {
        return format!("No provider is configured. {local}");
    }
    format!(
        "No API key is set. Set one of {}; {local}",
        variables.join(", ")
    )
}
