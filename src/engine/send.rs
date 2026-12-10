//! HTTP sending: the only code that performs a provider request.
//!
//! This module streams a response and reports what arrived. It must not touch
//! SQLite or render anything; the caller persists the outcome.

use std::time::Duration;

use futures_util::{Stream, StreamExt};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::providers::{Accumulator, Finished, StreamEvent};
use crate::sse::{SseEvent, SseParser};
use crate::storage::{ChatId, ExchangeId};
use crate::wire::WireRequest;

/// A report from a running generation task.
#[derive(Debug, Clone, PartialEq)]
pub enum AppEvent {
    /// A piece of the reply arrived.
    Stream {
        /// The chat the generation belongs to.
        chat_id: ChatId,
        /// What the provider sent.
        event: StreamEvent,
    },
    /// The send ended; the UI loop persists the outcome.
    Finished {
        /// The chat the generation belongs to.
        chat_id: ChatId,
        /// The exchange row this send updated.
        exchange_id: ExchangeId,
        /// Everything the send produced.
        outcome: SendOutcome,
    },
}

/// How a send finished.
#[derive(Debug, Clone, PartialEq)]
pub struct SendOutcome {
    /// The assistant content accumulated before the send ended.
    pub finished: Finished,
    /// The HTTP status, or `None` for a network or pre-send error.
    pub status_code: Option<u16>,
    /// Raw response headers as `name: value` lines.
    pub response_headers: Option<String>,
    /// Raw SSE text, or the provider's error body.
    pub response_raw: String,
    /// Which kind of ending this was.
    pub result: SendResult,
}

/// The ending of a send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendResult {
    /// The provider finished the stream.
    Completed,
    /// The send failed; the message is safe to show to the user.
    Error {
        /// The provider's error body or the network error.
        message: String,
    },
    /// The user stopped the send.
    Stopped,
}

/// Build the shared HTTP client.
///
/// It has no default headers, follows no redirects and does not decompress, so
/// the wire contains only what the preview shows. `HTTPS_PROXY` is the only
/// proxy honoured; other proxy variables are ignored.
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

/// Send one request and stream its response.
///
/// Every complete SSE frame is forwarded as [`AppEvent::Stream`]. The caller
/// persists the reply and the exchange; this function only performs HTTP.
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
        Err(message) => return failed(accumulator, None, None, String::new(), message),
    };

    let request = client.post(&wire.url).headers(headers).body(body).send();
    let response = tokio::select! {
        result = request => match result {
            Ok(response) => response,
            Err(error) => {
                return failed(accumulator, None, None, String::new(), error.to_string());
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

/// Convert the wire headers, naming any value that would break the request.
///
/// The error never includes a header value: one of them is the API key.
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

/// Read a status ≥ 400 body and turn it into the message the user sees.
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
            Err(error) => error.to_string(),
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

/// Read the SSE chunks, forwarding each frame and keeping the raw text.
///
/// The stream is a byte-vector stream rather than a `reqwest` response so the
/// cancellation path can be tested with synthetic chunks.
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
                result = SendResult::Error {
                    message: error.to_string(),
                };
                break;
            }
        };
        raw.extend_from_slice(&bytes);
        match parser.feed(&bytes) {
            Ok(frames) => forward_frames(frames, &mut accumulator, events, chat_id),
            Err(error) => {
                result = SendResult::Error {
                    message: format!("SSE parse error: {error}"),
                };
                break;
            }
        }
    }

    // A stopped or failed stream may still hold one complete final frame.
    forward_frames(parser.finish(), &mut accumulator, events, chat_id);
    SendOutcome {
        finished: accumulator.finish(),
        status_code: Some(status_code),
        response_headers,
        response_raw: String::from_utf8_lossy(&raw).into_owned(),
        result,
    }
}

/// Feed each frame to the accumulator and forward what it reports.
fn forward_frames(
    frames: Vec<SseEvent>,
    accumulator: &mut Accumulator,
    events: &mpsc::UnboundedSender<AppEvent>,
    chat_id: ChatId,
) {
    for frame in frames {
        if frame.is_done() {
            continue;
        }
        for event in accumulator.on_sse(&frame) {
            // A closed receiver means the UI is gone; the raw log still records
            // what arrived.
            let _ = events.send(AppEvent::Stream { chat_id, event });
        }
    }
}

/// Format the response headers as the lines the exchange log stores.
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

/// An error outcome, carrying whatever the accumulator had already seen.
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

/// A stopped outcome, carrying the partial reply.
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
