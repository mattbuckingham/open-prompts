//! Live provider model lists.
//!
//! This module performs the models HTTP request, which is why it lives in the
//! engine: it must not be duplicated by the CLI or the TUI. It never builds a
//! chat request and never touches storage.

use serde_json::Value;
use thiserror::Error;

use crate::config::ProviderConfig;
use crate::providers::{self, Adapter};

use super::send::header_map;

/// Why a provider's model list could not be fetched.
#[derive(Debug, Error)]
pub enum ModelListError {
    /// The request failed before a response arrived.
    #[error("request to {url} failed: {message}")]
    Request {
        /// The models endpoint.
        url: String,
        /// The network or HTTP-layer error.
        message: String,
    },
    /// The provider answered with an error status.
    #[error("HTTP {status}: {body}")]
    Http {
        /// The status the provider returned.
        status: u16,
        /// The provider's error body, verbatim.
        body: String,
    },
    /// The response body was not JSON.
    #[error("the models response from {url} is not valid JSON: {message}")]
    Json {
        /// The models endpoint.
        url: String,
        /// The JSON parser's message.
        message: String,
    },
    /// A configured header would not convert to an HTTP header.
    #[error("cannot build the models request: {message}")]
    Headers {
        /// The invalid name or value, never the value itself for a secret.
        message: String,
    },
}

/// Fetch one provider's models from its live list endpoint.
///
/// Provider headers and the auth header are sent exactly as configured; the
/// adapter parses the response shape. The error body is shown verbatim, so a
/// provider rejection is never hidden behind a generic message.
pub async fn list_models(
    client: &reqwest::Client,
    provider: &ProviderConfig,
) -> Result<Vec<String>, ModelListError> {
    let adapter = providers::adapter_for(provider.provider_type);
    let url = adapter.models_url(provider);
    let headers = model_headers(adapter, provider)?;

    let response = client
        .get(&url)
        .headers(headers)
        .send()
        .await
        .map_err(|error| ModelListError::Request {
            url: url.clone(),
            message: error.to_string(),
        })?;
    let status = response.status().as_u16();
    let body = response
        .text()
        .await
        .map_err(|error| ModelListError::Request {
            url: url.clone(),
            message: error.to_string(),
        })?;
    if status >= 400 {
        return Err(ModelListError::Http { status, body });
    }
    let json: Value = serde_json::from_str(&body).map_err(|error| ModelListError::Json {
        url,
        message: error.to_string(),
    })?;
    Ok(adapter.parse_models(&json))
}

/// The headers a models request carries: version, provider headers and auth.
fn model_headers(
    adapter: &dyn Adapter,
    provider: &ProviderConfig,
) -> Result<reqwest::header::HeaderMap, ModelListError> {
    let mut headers = vec![(
        "user-agent".to_string(),
        format!("open-prompts/{}", env!("CARGO_PKG_VERSION")),
    )];
    headers.extend(
        provider
            .headers
            .iter()
            .map(|(name, value)| (name.clone(), value.clone())),
    );
    if let Some(key) = provider.resolved_api_key() {
        headers.extend(adapter.auth_headers(&key));
    }
    header_map(&headers).map_err(|message| ModelListError::Headers { message })
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::list_models;
    use crate::engine::new_client;
    use crate::test_support::config_for;

    #[tokio::test]
    async fn lists_anthropic_models_with_the_configured_key() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("x-api-key", "test-key-0123456789"))
            .and(header("anthropic-version", "2026-10-21"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [{"id": "claude-opus-5-5"}, {"id": "claude-haiku-5-5"}]
            })))
            .mount(&server)
            .await;
        let config = config_for(&server, "anthropic");
        let provider = config
            .providers
            .get("anthropic")
            .ok_or("test config has no anthropic provider")?;

        let models = list_models(&new_client()?, provider).await?;
        assert_eq!(models, ["claude-opus-5-5", "claude-haiku-5-5"]);
        Ok(())
    }

    #[tokio::test]
    async fn lists_deepseek_models_without_a_v1_path() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .and(header("authorization", "Bearer test-key-0123456789"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "object": "list",
                "data": [{"id": "deepseek-flash"}, {"id": "deepseek-v4-pro"}]
            })))
            .mount(&server)
            .await;
        let config = config_for(&server, "deepseek");
        let provider = config
            .providers
            .get("deepseek")
            .ok_or("test config has no deepseek provider")?;

        let models = list_models(&new_client()?, provider).await?;
        assert_eq!(models, ["deepseek-flash", "deepseek-v4-pro"]);
        Ok(())
    }

    #[tokio::test]
    async fn shows_the_provider_error_body() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(401).set_body_string("bad key"))
            .mount(&server)
            .await;
        let config = config_for(&server, "anthropic");
        let provider = config
            .providers
            .get("anthropic")
            .ok_or("test config has no anthropic provider")?;

        let error = match list_models(&new_client()?, provider).await {
            Ok(_) => return Err("a 401 must fail".into()),
            Err(error) => error,
        };
        assert!(
            error.to_string().contains("HTTP 401: bad key"),
            "unexpected error: {error}"
        );
        Ok(())
    }
}
