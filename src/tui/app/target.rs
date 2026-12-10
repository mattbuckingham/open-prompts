//! Target choice: picker suggestions, validation and new or changed chats.

use std::collections::BTreeSet;

use crate::config::Config;
use crate::prompts;
use crate::storage::{ChatId, NewChat};
use crate::target::Target;

use super::super::screens::model_picker::PickerPurpose;
use super::App;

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
        let Some(provider) = self.config.providers.get(&target.provider) else {
            self.status = Some(format!("Provider `{}` is not configured", target.provider));
            return;
        };
        if !provider.is_configured() {
            self.status = Some(format!("Provider `{}` is not configured", target.provider));
            return;
        }
        let Some(chat_id) = self
            .conversation
            .as_ref()
            .map(|conversation| conversation.chat.id)
            .or_else(|| self.selected_chat_id())
        else {
            self.status = Some("No chat selected".to_string());
            return;
        };

        match self
            .store
            .set_chat_target(chat_id, &target.provider, &target.model)
        {
            Ok(_) => {
                if let Some(conversation) = &mut self.conversation
                    && conversation.chat.id == chat_id
                {
                    conversation.chat.provider = target.provider.clone();
                    conversation.chat.model = target.model.clone();
                }
                self.reload_chats();
                self.select_chat_id(chat_id);
                self.status = Some(format!("Target changed to {target}"));
            }
            Err(error) => self.status = Some(format!("Cannot change the target: {error}")),
        }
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

/// Add `entry` when it is not present yet, keeping the first position.
fn push_unique(entries: &mut Vec<String>, entry: String) {
    if !entries.contains(&entry) {
        entries.push(entry);
    }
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
    if variables.is_empty() {
        return "No provider is configured. Edit the config or enable a local provider."
            .to_string();
    }
    format!(
        "No provider is configured. Set one of {} or enable a local provider.",
        variables.join(", ")
    )
}
