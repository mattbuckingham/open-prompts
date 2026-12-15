//! Opening the exchange log and loading one exchange's detail.
//!
//! The rows are read on the UI loop, which owns the store; the screen only
//! holds them. This module must not render or perform HTTP.

use crate::storage::ExchangeId;

use super::super::effects::Effect;
use super::super::screens::exchange_log::ExchangeLog;
use super::{App, Screen};

impl App {
    /// Show the open chat's raw request/response log (F7).
    pub(super) fn open_exchange_log(&mut self) -> Vec<Effect> {
        let Some(conversation) = self.view.conversation.as_ref() else {
            self.set_status(super::no_chat_status());
            return Vec::new();
        };
        let chat = conversation.chat.clone();
        match self.store.list_exchanges(chat.id) {
            Ok(exchanges) => {
                self.screen = Some(Screen::ExchangeLog(ExchangeLog::new(
                    &chat.title,
                    exchanges,
                )));
            }
            Err(error) => self.set_status(format!("Cannot read the exchange log: {error}")),
        }
        self.needs_redraw = true;
        Vec::new()
    }

    /// Load one exchange into the open log screen.
    pub(super) fn show_exchange(&mut self, id: ExchangeId) {
        let exchange = match self.store.exchange(id) {
            Ok(Some(exchange)) => exchange,
            Ok(None) => {
                self.set_status(format!("Exchange {id} is gone"));
                return;
            }
            Err(error) => {
                self.set_status(format!("Cannot read the exchange: {error}"));
                return;
            }
        };
        if let Some(Screen::ExchangeLog(log)) = &mut self.screen {
            log.show_detail(exchange);
        }
        self.needs_redraw = true;
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

    use crate::storage::{NewChat, NewExchange, Store};

    use super::super::{Conversation, PromptState, Screen};
    use super::*;

    /// An app over a store holding one chat and two running exchanges.
    fn app_with_exchanges() -> App {
        let mut store = Store::open_in_memory()
            .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
        let chat_id = store
            .create_chat(&NewChat {
                title: "Log chat".to_string(),
                provider: "anthropic".to_string(),
                model: "claude-opus-5-5".to_string(),
                ..NewChat::default()
            })
            .unwrap_or_else(|error| panic!("failed to create the chat: {error}"));
        for id in 1..=2 {
            store
                .start_exchange(&NewExchange {
                    chat_id,
                    message_id: None,
                    request: format!(r#"{{"method":"POST","url":"https://example.test/{id}"}}"#),
                    edited: false,
                })
                .unwrap_or_else(|error| panic!("failed to start an exchange: {error}"));
        }
        let chat = store
            .chat(chat_id)
            .unwrap_or_else(|error| panic!("failed to load the chat: {error}"))
            .unwrap_or_else(|| panic!("the chat should exist"));

        let mut app = App::test_app_with(
            crate::test_support::test_config("anthropic"),
            store,
            PathBuf::from("/nonexistent"),
        );
        app.view.conversation = Some(Conversation {
            chat,
            messages: Vec::new(),
            prompt: PromptState::None,
        });
        app
    }

    fn press(app: &mut App, code: KeyCode) {
        app.update(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    #[test]
    fn ctrl_l_opens_the_log_with_the_chats_exchanges() {
        let mut app = app_with_exchanges();
        press(&mut app, KeyCode::Char('l')); // plain `l` does nothing while typing
        assert!(app.screen().is_none());

        app.update(Event::Key(KeyEvent::new(
            KeyCode::Char('l'),
            KeyModifiers::CONTROL,
        )));
        match app.screen() {
            Some(Screen::ExchangeLog(log)) => assert_eq!(log.listed(), 2),
            _ => panic!("expected the exchange log"),
        }
    }

    #[test]
    fn enter_loads_the_stored_exchange_and_esc_closes_the_log() {
        let mut app = app_with_exchanges();
        app.update(Event::Key(KeyEvent::new(
            KeyCode::Char('l'),
            KeyModifiers::CONTROL,
        )));
        press(&mut app, KeyCode::Enter);
        match app.screen() {
            Some(Screen::ExchangeLog(log)) => assert!(log.detail_open()),
            _ => panic!("expected the exchange log"),
        }

        press(&mut app, KeyCode::Esc);
        match app.screen() {
            Some(Screen::ExchangeLog(log)) => assert!(!log.detail_open()),
            _ => panic!("expected the exchange log"),
        }
        press(&mut app, KeyCode::Esc);
        assert!(app.screen().is_none());
    }

    #[test]
    fn ctrl_l_without_an_open_chat_only_sets_a_status() {
        let mut app = App::test_app();
        app.update(Event::Key(KeyEvent::new(
            KeyCode::Char('l'),
            KeyModifiers::CONTROL,
        )));
        assert!(app.screen().is_none());
        assert_eq!(app.status(), Some(super::super::no_chat_status().as_str()));
    }
}
