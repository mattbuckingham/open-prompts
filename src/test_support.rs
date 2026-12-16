//! Helpers shared by unit tests: mock-server configuration and stored chats.
//! Compiled only for tests; no production behaviour belongs here.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;

use wiremock::MockServer;

use crate::config::Config;
use crate::providers::{Accumulator, adapter_for};
use crate::storage::{Chat, NewChat, Store};

pub(crate) fn test_config(name: &str) -> Config {
    let mut config = Config::with_defaults(Path::new("/nonexistent"));
    configure_provider(&mut config, name, "https://example.test");
    config
}

pub(crate) fn config_for(server: &MockServer, name: &str) -> Config {
    let mut config = Config::with_defaults(Path::new("/nonexistent"));
    configure_provider(&mut config, name, &server.uri());
    config
}

// Give one provider a deterministic key and URL so tests never read the
// process environment.
fn configure_provider(config: &mut Config, name: &str, base_url: &str) {
    let provider = match config.providers.get_mut(name) {
        Some(provider) => provider,
        None => panic!("test config has no provider `{name}`"),
    };
    provider.base_url = base_url.to_string();
    provider.api_key = Some("test-key-0123456789".to_string());
    provider.api_key_env = None;
    provider.local = false;
}

// Create a chat and load it back, so it has a real id.
pub(crate) fn chat_for(store: &mut Store, provider: &str, model: &str) -> Chat {
    let id = match store.create_chat(&NewChat {
        provider: provider.to_string(),
        model: model.to_string(),
        ..NewChat::default()
    }) {
        Ok(id) => id,
        Err(error) => panic!("failed to create a chat: {error}"),
    };
    match store.chat(id) {
        Ok(Some(chat)) => chat,
        Ok(None) => panic!("a just-created chat is missing"),
        Err(error) => panic!("failed to load the chat: {error}"),
    }
}

/// Serves one response whose `content-length` promises more than the body it
/// sends, then closes, so the client sees a connection cut off mid-reply.
pub(crate) fn cut_stream_url(body: &'static str) -> String {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) => panic!("failed to bind the cut stream server: {error}"),
    };
    let address = match listener.local_addr() {
        Ok(address) => address,
        Err(error) => panic!("failed to read the cut stream address: {error}"),
    };
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let Ok(clone) = stream.try_clone() else {
            return;
        };
        let mut reader = BufReader::new(clone);
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) if line == "\r\n" => break,
                Ok(_) => {}
            }
        }
        let promised = body.len() + body.len();
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {promised}\r\n\r\n{body}"
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    });
    format!("http://{address}")
}

pub(crate) fn accumulator_for(config: &Config, provider: &str) -> Accumulator {
    let provider = match config.providers.get(provider) {
        Some(provider) => provider,
        None => panic!("test config has no provider `{provider}`"),
    };
    adapter_for(provider.provider_type).new_accumulator()
}
