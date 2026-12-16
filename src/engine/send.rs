//! HTTP sending: the only code that performs a provider request.
//! Streams a response and reports what arrived; never touches SQLite or renders.

use std::time::Duration;

use futures_util::{Stream, StreamExt};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::providers::{Accumulator, Finished, StreamEvent};
use crate::sse::{SseEvent, SseParser};
use crate::storage::{ChatId, ExchangeId};
use crate::wire::WireRequest;

#[derive(Debug, Clone, PartialEq)]
pub enum AppEvent {
    Stream {
        chat_id: ChatId,
        event: StreamEvent,
    },
    Finished {
        chat_id: ChatId,
        exchange_id: ExchangeId,
        outcome: Box<SendOutcome>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SendOutcome {
    pub finished: Finished,
    /// `None` for a network or pre-send error.
    pub status_code: Option<u16>,
    /// Raw response headers as `name: value` lines.
    pub response_headers: Option<String>,
    /// Raw SSE text or the provider's error body; a failed transfer ends with
    /// the error text so the exchange log shows why it stopped.
    pub response_raw: String,
    pub result: SendResult,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendResult {
    Completed,
    /// The message is safe to show to the user.
    Error {
        /// The provider's error body or the network error.
        message: String,
    },
    Stopped,
}

/// No default headers, redirects or decompression, so the wire contains only what
/// the preview shows. `HTTPS_PROXY` is the only proxy honoured.
pub fn new_client() -> Result<reqwest::Client, reqwest::Error> {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(600))
        .no_proxy();
    if let Ok(proxy) = std::env::var("HTTPS_PROXY") {
        builder = builder.proxy(reqwest::Proxy::https(&proxy)?);
    }
    builder.build()
}

/// Forwards every complete SSE frame as [`AppEvent::Stream`]; only performs HTTP.
pub async fn send(
    client: &reqwest::Client,
    wire: &WireRequest,
    body: String,
    accumulator: Accumulator,
    cancel: CancellationToken,
    events: mpsc::UnboundedSender<AppEvent>,
    chat_id: ChatId,
) -> SendOutcome {
    let headers = match header_map(&wire.headers) {
        Ok(headers) => headers,
        Err(message) => {
            return failed(accumulator, None, None, message.clone(), message);
        }
    };

    let request = client.post(&wire.url).headers(headers).body(body).send();
    let response = tokio::select! {
        result = request => match result {
            Ok(response) => response,
            Err(error) => {
                let message = error_message(&error);
                return failed(accumulator, None, None, message.clone(), message);
            }
        },
        _ = cancel.cancelled() => {
            return stopped(accumulator, None, None, String::new());
        }
    };

    let status_code = response.status().as_u16();
    let response_headers = format_response_headers(&response);
    if status_code >= 400 {
        return read_error_body(response, accumulator, cancel, status_code, response_headers).await;
    }

    let chunks = response
        .bytes_stream()
        .map(|chunk| chunk.map(|bytes| bytes.to_vec()));
    read_chunks(
        chunks,
        accumulator,
        &cancel,
        &events,
        chat_id,
        status_code,
        response_headers,
    )
    .await
}

/// The error never includes a header value, because one of them is the API key.
pub(super) fn header_map(headers: &[(String, String)]) -> Result<HeaderMap, String> {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| format!("invalid header name `{name}`"))?;
        let header_value = HeaderValue::from_bytes(value.as_bytes())
            .map_err(|_| format!("invalid value for header `{name}`"))?;
        map.append(header_name, header_value);
    }
    Ok(map)
}

async fn read_error_body(
    response: reqwest::Response,
    accumulator: Accumulator,
    cancel: CancellationToken,
    status_code: u16,
    response_headers: Option<String>,
) -> SendOutcome {
    let body = tokio::select! {
        result = response.text() => match result {
            Ok(body) => body,
            Err(error) => error_message(&error),
        },
        _ = cancel.cancelled() => {
            return stopped(accumulator, Some(status_code), response_headers, String::new());
        }
    };
    let message = format!("HTTP {status_code}: {body}");
    failed(
        accumulator,
        Some(status_code),
        response_headers,
        body,
        message,
    )
}

/// Takes a byte-vector stream so the cancellation path can be tested with synthetic chunks.
pub(super) async fn read_chunks<S>(
    mut chunks: S,
    mut accumulator: Accumulator,
    cancel: &CancellationToken,
    events: &mpsc::UnboundedSender<AppEvent>,
    chat_id: ChatId,
    status_code: u16,
    response_headers: Option<String>,
) -> SendOutcome
where
    S: Stream<Item = reqwest::Result<Vec<u8>>> + Unpin,
{
    let mut parser = SseParser::new();
    let mut raw = Vec::new();
    let mut result = SendResult::Completed;

    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => {
                result = SendResult::Stopped;
                break;
            }
            chunk = chunks.next() => chunk,
        };
        let Some(chunk) = chunk else {
            break;
        };
        let bytes = match chunk {
            Ok(bytes) => bytes,
            Err(error) => {
                let message = error_message(&error);
                // Keep the raw bytes received so far and add why the transfer
                // stopped, so the exchange log explains the failure too.
                if !raw.is_empty() {
                    raw.extend_from_slice(b"\n\n");
                }
                raw.extend_from_slice(message.as_bytes());
                result = SendResult::Error { message };
                break;
            }
        };
        raw.extend_from_slice(&bytes);
        match parser.feed(&bytes) {
            Ok(frames) => {
                if let Some(message) = forward_frames(frames, &mut accumulator, events, chat_id) {
                    result = SendResult::Error { message };
                    break;
                }
            }
            Err(error) => {
                result = SendResult::Error {
                    message: format!("SSE parse error: {error}"),
                };
                break;
            }
        }
    }

    // A stopped or failed stream may still hold one complete final frame.
    if let Some(message) = forward_frames(parser.finish(), &mut accumulator, events, chat_id)
        && result == SendResult::Completed
    {
        result = SendResult::Error { message };
    }
    SendOutcome {
        finished: accumulator.finish(),
        status_code: Some(status_code),
        response_headers,
        response_raw: String::from_utf8_lossy(&raw).into_owned(),
        result,
    }
}

/// Returns the provider's error JSON verbatim when a frame reports an in-stream
/// error, so the send can end as an error instead of an empty successful reply.
fn forward_frames(
    frames: Vec<SseEvent>,
    accumulator: &mut Accumulator,
    events: &mpsc::UnboundedSender<AppEvent>,
    chat_id: ChatId,
) -> Option<String> {
    for frame in frames {
        if frame.is_done() {
            continue;
        }
        for event in accumulator.on_sse(&frame) {
            let provider_error = match &event {
                StreamEvent::ProviderError(value) => Some(value.to_string()),
                _ => None,
            };
            // A closed receiver means the UI is gone; the raw log still records
            // what arrived.
            let _ = events.send(AppEvent::Stream { chat_id, event });
            if let Some(message) = provider_error {
                return Some(message);
            }
        }
    }
    None
}

/// The chain gives the cause the outer reqwest message hides: connection
/// refused, a DNS or TLS failure, or a body cut off mid-stream.
fn error_message(error: &reqwest::Error) -> String {
    let mut message = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

fn format_response_headers(response: &reqwest::Response) -> Option<String> {
    let headers = response.headers();
    if headers.is_empty() {
        return None;
    }
    let mut lines = Vec::with_capacity(headers.len());
    for (name, value) in headers {
        lines.push(format!(
            "{name}: {}",
            String::from_utf8_lossy(value.as_bytes())
        ));
    }
    Some(lines.join("\n"))
}

fn failed(
    accumulator: Accumulator,
    status_code: Option<u16>,
    response_headers: Option<String>,
    response_raw: String,
    message: String,
) -> SendOutcome {
    SendOutcome {
        finished: accumulator.finish(),
        status_code,
        response_headers,
        response_raw,
        result: SendResult::Error { message },
    }
}

fn stopped(
    accumulator: Accumulator,
    status_code: Option<u16>,
    response_headers: Option<String>,
    response_raw: String,
) -> SendOutcome {
    SendOutcome {
        finished: accumulator.finish(),
        status_code,
        response_headers,
        response_raw,
        result: SendResult::Stopped,
    }
}
