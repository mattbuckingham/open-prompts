//! Tests for the background work `effects::perform` spawns.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;
use tokio::sync::mpsc;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::storage::Store;
use crate::test_support::config_for;
use crate::tui::effects::{self, Context, Effect, UiEvent};

use super::super::App;
use super::create_chat;

fn context() -> (Context, mpsc::UnboundedReceiver<UiEvent>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let context = Context {
        client: crate::engine::new_client()
            .unwrap_or_else(|error| panic!("failed to build the test client: {error}")),
        events: sender,
        generation_events: mpsc::unbounded_channel().0,
    };
    (context, receiver)
}

async fn next_event(receiver: &mut mpsc::UnboundedReceiver<UiEvent>) -> UiEvent {
    match tokio::time::timeout(Duration::from_secs(5), receiver.recv()).await {
        Ok(Some(event)) => event,
        Ok(None) => panic!("the effect channel closed"),
        Err(_) => panic!("timed out waiting for an effect event"),
    }
}

#[tokio::test]
async fn the_export_effect_writes_files_and_reports_back() {
    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat_id = create_chat(&mut store, "Effect export");
    let mut app = App::test_app_with(
        crate::test_support::test_config("anthropic"),
        store,
        directory.path().to_path_buf(),
    );
    let (context, mut receiver) = context();

    effects::perform(vec![Effect::ExportChat { chat_id }], &mut app, &context);

    match next_event(&mut receiver).await {
        UiEvent::Exported { result } => {
            result.unwrap_or_else(|error| panic!("the export failed: {error}"));
        }
        UiEvent::Models { .. } | UiEvent::Copied { .. } => {
            panic!("the export task sent the wrong event")
        }
    }
    assert!(
        directory
            .path()
            .join("exports")
            .join("1-effect-export.md")
            .exists()
    );
}

#[tokio::test]
async fn the_list_models_effect_reports_the_live_models() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "claude-new"}, {"id": "claude-old"}]
        })))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
    let store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let mut app = App::test_app_with(
        config_for(&server, "anthropic"),
        store,
        directory.path().to_path_buf(),
    );
    let (context, mut receiver) = context();

    effects::perform(
        vec![Effect::ListModels {
            provider: "anthropic".to_string(),
        }],
        &mut app,
        &context,
    );

    match next_event(&mut receiver).await {
        UiEvent::Models { provider, result } => {
            assert_eq!(provider, "anthropic");
            match result {
                Ok(models) => assert_eq!(models, ["claude-new", "claude-old"]),
                Err(error) => panic!("the model list failed: {error}"),
            }
        }
        UiEvent::Exported { .. } | UiEvent::Copied { .. } => {
            panic!("the model task sent the wrong event")
        }
    }
}

#[tokio::test]
async fn the_list_models_effect_reports_a_provider_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(500).set_body_string("models unavailable"))
        .mount(&server)
        .await;
    let store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let mut app = App::test_app_with(
        config_for(&server, "anthropic"),
        store,
        PathBuf::from("/nonexistent"),
    );
    let (context, mut receiver) = context();

    effects::perform(
        vec![Effect::ListModels {
            provider: "anthropic".to_string(),
        }],
        &mut app,
        &context,
    );

    match next_event(&mut receiver).await {
        UiEvent::Models { result, .. } => match result {
            Ok(models) => panic!("a 500 must fail, got {models:?}"),
            Err(error) => assert!(
                error.to_string().contains("HTTP 500: models unavailable"),
                "unexpected error: {error}"
            ),
        },
        UiEvent::Exported { .. } | UiEvent::Copied { .. } => {
            panic!("the model task sent the wrong event")
        }
    }
}
