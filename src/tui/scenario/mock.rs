//! Mock providers for a scenario.
//!
//! wiremock answers complete replies; the slow socket writes the fixture in two
//! halves so a test can act while a reply is still arriving.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, Request, ResponseTemplate};

use crate::config::ProviderType;

use super::Scenario;

/// Connections a slow stream server accepts, so one mock serves several sends.
const SLOW_CONNECTIONS: usize = 4;
/// The pause between the two halves of a slow stream.
const SLOW_PAUSE: Duration = Duration::from_millis(500);

impl Scenario {
    /// Answer every POST for this provider type with a complete SSE fixture.
    pub(crate) async fn mock_stream(&self, provider_type: ProviderType, fixture: &'static str) {
        Mock::given(method("POST"))
            .and(path_regex(request_path(provider_type)))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(fixture),
            )
            .mount(&self.server)
            .await;
    }

    /// Answer every POST with an error status and its body.
    pub(crate) async fn mock_error(&self, status: u16, body: &str) {
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_string(body))
            .mount(&self.server)
            .await;
    }

    /// Serve this provider type from a socket that pauses mid-reply.
    ///
    /// wiremock sends a response body in one write, so a test cannot act while a
    /// reply is still arriving; this server writes the fixture's second half
    /// after a pause.
    pub(crate) fn mock_slow_stream(&mut self, provider_type: ProviderType, fixture: &'static str) {
        let (head, tail) = split_fixture(fixture);
        let url = slow_server(head, tail);
        self.app.set_provider_base_url_for_test(provider_type, &url);
    }

    /// What the mock server received, in order.
    pub(crate) async fn requests(&self) -> Vec<Request> {
        match self.server.received_requests().await {
            Some(requests) => requests,
            None => panic!("the mock server recorded no requests"),
        }
    }
}

/// The request path a provider type streams on.
fn request_path(provider_type: ProviderType) -> &'static str {
    match provider_type {
        ProviderType::Anthropic => r"^/v1/messages$",
        ProviderType::OpenAi => r"/chat/completions$",
        ProviderType::Gemini => r":streamGenerateContent$",
    }
}

/// Split a fixture at the event boundary nearest its middle.
///
/// The boundary is the first one after the middle, so the first reply text is
/// in the head and a test can act while the rest is still to arrive.
fn split_fixture(fixture: &'static str) -> (&'static str, &'static str) {
    let middle = fixture.len() / 2;
    let boundaries: Vec<usize> = fixture
        .match_indices("\n\n")
        .map(|(index, _)| index + 2)
        .collect();
    let split = boundaries
        .iter()
        .copied()
        .find(|end| *end >= middle)
        .or_else(|| boundaries.last().copied())
        .unwrap_or(0);
    assert!(
        split > 0 && split < fixture.len(),
        "the fixture cannot be split"
    );
    (&fixture[..split], &fixture[split..])
}

/// A socket that serves `head`, pauses, then serves `tail` on each connection.
fn slow_server(head: &'static str, tail: &'static str) -> String {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) => panic!("failed to bind the slow stream server: {error}"),
    };
    let address = match listener.local_addr() {
        Ok(address) => address,
        Err(error) => panic!("failed to read the slow stream address: {error}"),
    };
    std::thread::spawn(move || {
        for _ in 0..SLOW_CONNECTIONS {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            std::thread::spawn(move || serve_slow_stream(stream, head, tail));
        }
    });
    format!("http://{address}")
}

fn serve_slow_stream(mut stream: TcpStream, head: &'static str, tail: &'static str) {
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
    let head_ok = write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{head}"
    )
    .and_then(|()| stream.flush());
    if head_ok.is_err() {
        return;
    }
    std::thread::sleep(SLOW_PAUSE);
    // The client may have cancelled; a failed write just ends this thread.
    let _ = write!(stream, "{tail}");
    let _ = stream.flush();
}
