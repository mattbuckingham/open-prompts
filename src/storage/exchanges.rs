//! Exchange log queries: masked request, raw response and outcome.
//!
//! Stored requests already have attachment placeholders and masked keys; this
//! module must not unmask them.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::messages::{NewMessage, insert_message};
use super::{
    ChatId, MessageId, Result, StorageError, Store, is_secret_header, mask_secret, now_millis,
};

/// The database ID of an exchange.
pub type ExchangeId = i64;

/// How a send finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// The provider completed the reply.
    Ok,
    /// The provider or the network returned an error.
    Error,
    /// The user stopped the reply.
    Stopped,
}

impl Outcome {
    /// The value stored in the `outcome` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::Error => "error",
            Outcome::Stopped => "stopped",
        }
    }

    /// Parse the `outcome` column.
    fn parse(value: &str) -> Result<Outcome> {
        match value {
            "ok" => Ok(Outcome::Ok),
            "error" => Ok(Outcome::Error),
            "stopped" => Ok(Outcome::Stopped),
            other => Err(StorageError::InvalidValue {
                column: "outcome",
                value: other.to_string(),
            }),
        }
    }
}

/// The request as it will be logged before the send starts.
#[derive(Debug, Clone)]
pub struct NewExchange {
    /// The chat the request belongs to.
    pub chat_id: ChatId,
    /// The assistant message this exchange produced, once it exists.
    pub message_id: Option<MessageId>,
    /// JSON `{method, url, headers (masked), body (placeholders)}`.
    pub request: String,
    /// Whether the user edited the preview before sending.
    pub edited: bool,
}

/// What a finished send recorded.
#[derive(Debug, Clone)]
pub struct ExchangeUpdate {
    /// The HTTP status, or `None` for a network error.
    pub status_code: Option<u16>,
    /// Raw response headers, when the provider sent them.
    pub response_headers: Option<String>,
    /// Raw SSE text or error body.
    pub response_raw: Option<String>,
    /// How the send finished.
    pub outcome: Outcome,
}

/// The fields the exchange log list shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExchangeSummary {
    /// The database ID.
    pub id: ExchangeId,
    /// The chat the request belongs to.
    pub chat_id: ChatId,
    /// The assistant message this exchange produced, once it exists.
    pub message_id: Option<MessageId>,
    /// Start time in unix milliseconds.
    pub started_at: i64,
    /// Finish time in unix milliseconds.
    pub finished_at: Option<i64>,
    /// Whether the user edited the preview before sending.
    pub edited: bool,
    /// The HTTP status, or `None` for a network error.
    pub status_code: Option<u16>,
    /// How the send finished, or `None` while it is running.
    pub outcome: Option<Outcome>,
}

/// A full exchange log detail row.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Exchange {
    /// The database ID.
    pub id: ExchangeId,
    /// The chat the request belongs to.
    pub chat_id: ChatId,
    /// The assistant message this exchange produced, once it exists.
    pub message_id: Option<MessageId>,
    /// Start time in unix milliseconds.
    pub started_at: i64,
    /// Finish time in unix milliseconds.
    pub finished_at: Option<i64>,
    /// JSON `{method, url, headers (masked), body (placeholders)}`.
    pub request: String,
    /// Whether the user edited the preview before sending.
    pub edited: bool,
    /// The HTTP status, or `None` for a network error.
    pub status_code: Option<u16>,
    /// Raw response headers, when the provider sent them.
    pub response_headers: Option<String>,
    /// Raw SSE text or error body.
    pub response_raw: Option<String>,
    /// How the send finished, or `None` while it is running.
    pub outcome: Option<Outcome>,
}

impl Store {
    /// Insert a running exchange and return its ID.
    pub fn start_exchange(&mut self, new: &NewExchange) -> Result<ExchangeId> {
        self.conn.execute(
            "INSERT INTO exchanges (chat_id, message_id, started_at, request, edited)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                new.chat_id,
                new.message_id,
                now_millis(),
                new.request,
                new.edited
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Record how a running exchange finished. Returns `false` when it is gone.
    ///
    /// `secrets` are the provider credential values (API keys and credential
    /// header values). They are masked in the response body, and
    /// credential-looking response headers are masked too. The engine must pass
    /// every secret it knows; storage can only mask what it is given.
    pub fn finish_exchange(
        &mut self,
        id: ExchangeId,
        update: &ExchangeUpdate,
        secrets: &[String],
    ) -> Result<bool> {
        finish_exchange_row(&self.conn, id, update, secrets)
    }

    /// Insert the assistant message and finish its exchange in one transaction.
    ///
    /// A generation's reply and the log entry that produced it either both
    /// exist or neither does, so the log never points at a missing message.
    /// Returns the new message's ID.
    ///
    /// `secrets` are redacted from the message text and the exchange response,
    /// so a provider that echoes a key in an error body cannot leave it in the
    /// database or replay it as history.
    pub fn record_generation(
        &mut self,
        chat_id: ChatId,
        message: &NewMessage,
        exchange_id: ExchangeId,
        update: &ExchangeUpdate,
        secrets: &[String],
    ) -> Result<MessageId> {
        let tx = self.conn.transaction()?;
        let message = redact_message(message, secrets);
        let message_id = insert_message(&tx, chat_id, &message)?;
        finish_exchange_row(&tx, exchange_id, update, secrets)?;
        tx.execute(
            "UPDATE exchanges SET message_id = ?2 WHERE id = ?1",
            params![exchange_id, message_id],
        )?;
        tx.commit()?;
        Ok(message_id)
    }

    /// Load one full exchange, or `None` when it does not exist.
    pub fn exchange(&self, id: ExchangeId) -> Result<Option<Exchange>> {
        let raw = self
            .conn
            .query_row(
                "SELECT id, chat_id, message_id, started_at, finished_at, request,
                        edited, status_code, response_headers, response_raw, outcome
                 FROM exchanges WHERE id = ?1",
                [id],
                raw_exchange,
            )
            .optional()?;
        match raw {
            Some(raw) => Ok(Some(raw.into_exchange()?)),
            None => Ok(None),
        }
    }

    /// List a chat's exchanges oldest first, without their bodies.
    pub fn list_exchanges(&self, chat_id: ChatId) -> Result<Vec<ExchangeSummary>> {
        let mut statement = self.conn.prepare(
            "SELECT id, chat_id, message_id, started_at, finished_at, edited,
                    status_code, outcome
             FROM exchanges WHERE chat_id = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map([chat_id], |row| {
            Ok(RawExchangeSummary {
                id: row.get(0)?,
                chat_id: row.get(1)?,
                message_id: row.get(2)?,
                started_at: row.get(3)?,
                finished_at: row.get(4)?,
                edited: row.get(5)?,
                status_code: row.get(6)?,
                outcome: row.get(7)?,
            })
        })?;
        let mut exchanges = Vec::new();
        for row in rows {
            exchanges.push(row?.into_summary()?);
        }
        Ok(exchanges)
    }
}

/// Write a finished exchange's metadata and bodies.
///
/// Takes a `Connection` so it can run inside the caller's transaction.
fn finish_exchange_row(
    conn: &Connection,
    id: ExchangeId,
    update: &ExchangeUpdate,
    secrets: &[String],
) -> Result<bool> {
    let response_headers = update.response_headers.as_deref().map(|headers| {
        let masked = mask_response_headers(headers);
        redact_secrets(&masked, secrets)
    });
    let response_raw = update
        .response_raw
        .as_deref()
        .map(|raw| redact_secrets(raw, secrets));
    let changed = conn.execute(
        "UPDATE exchanges
         SET finished_at = ?2, status_code = ?3, response_headers = ?4,
             response_raw = ?5, outcome = ?6
         WHERE id = ?1",
        params![
            id,
            now_millis(),
            update.status_code,
            response_headers,
            response_raw,
            update.outcome.as_str()
        ],
    )?;
    Ok(changed > 0)
}

/// The raw columns of an exchange without its bodies.
struct RawExchangeSummary {
    id: ExchangeId,
    chat_id: ChatId,
    message_id: Option<MessageId>,
    started_at: i64,
    finished_at: Option<i64>,
    edited: bool,
    status_code: Option<i64>,
    outcome: Option<String>,
}

impl RawExchangeSummary {
    /// Parse the outcome and status columns.
    fn into_summary(self) -> Result<ExchangeSummary> {
        let outcome = match self.outcome {
            Some(value) => Some(Outcome::parse(&value)?),
            None => None,
        };
        Ok(ExchangeSummary {
            id: self.id,
            chat_id: self.chat_id,
            message_id: self.message_id,
            started_at: self.started_at,
            finished_at: self.finished_at,
            edited: self.edited,
            status_code: parse_status_code(self.status_code)?,
            outcome,
        })
    }
}

/// The raw columns of a full exchange row.
struct RawExchange {
    id: ExchangeId,
    chat_id: ChatId,
    message_id: Option<MessageId>,
    started_at: i64,
    finished_at: Option<i64>,
    request: String,
    edited: bool,
    status_code: Option<i64>,
    response_headers: Option<String>,
    response_raw: Option<String>,
    outcome: Option<String>,
}

/// Read one full exchange row.
fn raw_exchange(row: &Row<'_>) -> rusqlite::Result<RawExchange> {
    Ok(RawExchange {
        id: row.get(0)?,
        chat_id: row.get(1)?,
        message_id: row.get(2)?,
        started_at: row.get(3)?,
        finished_at: row.get(4)?,
        request: row.get(5)?,
        edited: row.get(6)?,
        status_code: row.get(7)?,
        response_headers: row.get(8)?,
        response_raw: row.get(9)?,
        outcome: row.get(10)?,
    })
}

impl RawExchange {
    /// Parse the outcome column into an [`Exchange`].
    fn into_exchange(self) -> Result<Exchange> {
        let outcome = match self.outcome {
            Some(value) => Some(Outcome::parse(&value)?),
            None => None,
        };
        Ok(Exchange {
            id: self.id,
            chat_id: self.chat_id,
            message_id: self.message_id,
            started_at: self.started_at,
            finished_at: self.finished_at,
            request: self.request,
            edited: self.edited,
            status_code: parse_status_code(self.status_code)?,
            response_headers: self.response_headers,
            response_raw: self.response_raw,
            outcome,
        })
    }
}

/// Convert a stored status column to `u16`, naming bad values.
fn parse_status_code(value: Option<i64>) -> Result<Option<u16>> {
    match value {
        Some(code) => match u16::try_from(code) {
            Ok(code) => Ok(Some(code)),
            Err(_) => Err(StorageError::InvalidValue {
                column: "status_code",
                value: code.to_string(),
            }),
        },
        None => Ok(None),
    }
}

/// Mask credential-looking values in raw response header lines.
fn mask_response_headers(headers: &str) -> String {
    headers
        .lines()
        .map(|line| match line.split_once(':') {
            Some((name, value)) if is_secret_header(name.trim()) => {
                format!("{}: {}", name, mask_secret(value.trim()))
            }
            _ => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Copy a message with known secrets removed from its display text.
///
/// Provider errors can echo a key; the message is stored history and may be
/// replayed on the next send, so it gets the same redaction as the exchange.
fn redact_message(message: &NewMessage, secrets: &[String]) -> NewMessage {
    let mut redacted = message.clone();
    redacted.content = redact_secrets(&message.content, secrets);
    redacted.thinking = message
        .thinking
        .as_deref()
        .map(|thinking| redact_secrets(thinking, secrets));
    redacted
}

/// Replace each known secret in `text`. Very short values are ignored so a
/// one-character secret cannot rewrite ordinary prose.
fn redact_secrets(text: &str, secrets: &[String]) -> String {
    let mut redacted = text.to_string();
    for secret in secrets {
        if secret.len() < crate::wire::MIN_SECRET_LEN {
            continue;
        }
        let masked = mask_secret(secret);
        // A secret that already has the masked shape cannot be masked any
        // further, so replacing it with its own mask would leave it in place.
        let replacement = if masked == *secret {
            "…".to_string()
        } else {
            masked
        };
        redacted = redacted.replace(secret.as_str(), &replacement);
    }
    redacted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{NewChat, NewMessage};

    #[test]
    fn an_out_of_range_status_code_is_reported() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = store.create_chat(&NewChat::default())?;
        let id = store.start_exchange(&NewExchange {
            chat_id: chat,
            message_id: None,
            request: "{}".to_string(),
            edited: false,
        })?;
        store.conn.execute(
            "UPDATE exchanges SET status_code = 70000 WHERE id = ?1",
            [id],
        )?;

        let error = match store.list_exchanges(chat) {
            Ok(_) => panic!("an out-of-range status should be reported"),
            Err(error) => error,
        };
        assert!(
            matches!(
                error,
                StorageError::InvalidValue {
                    column: "status_code",
                    ..
                }
            ),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn a_secret_that_looks_masked_is_still_replaced() {
        let redacted = redact_secrets("data: abcdef…wxyz\n\n", &["abcdef…wxyz".to_string()]);
        assert_eq!(redacted, "data: …\n\n");
    }

    #[test]
    fn an_exchange_round_trips_and_cascades_with_its_chat() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = store.create_chat(&NewChat::default())?;
        let message = store.append_message(chat, &NewMessage::user("hi".to_string()), &[])?;
        let id = store.start_exchange(&NewExchange {
            chat_id: chat,
            message_id: Some(message),
            request: r#"{"method":"POST","url":"https://example.test"}"#.to_string(),
            edited: true,
        })?;

        let running = store.list_exchanges(chat)?;
        assert_eq!(running.len(), 1);
        assert_eq!(running[0].outcome, None);
        assert_eq!(running[0].finished_at, None);

        assert!(
            store.finish_exchange(
                id,
                &ExchangeUpdate {
                    status_code: Some(200),
                    response_headers: Some(
                        "content-type: text/event-stream\nset-cookie: session=abcdefghijklmnop"
                            .to_string(),
                    ),
                    response_raw: Some("data: echo abcdefghijklmnop\n\n".to_string()),
                    outcome: Outcome::Ok,
                },
                &["abcdefghijklmnop".to_string()]
            )?
        );
        assert!(!store.finish_exchange(
            999,
            &ExchangeUpdate {
                status_code: None,
                response_headers: None,
                response_raw: None,
                outcome: Outcome::Error,
            },
            &[]
        )?);

        let summary = store.list_exchanges(chat)?;
        assert_eq!(summary[0].status_code, Some(200));
        assert_eq!(summary[0].outcome, Some(Outcome::Ok));
        assert!(summary[0].edited);

        let exchange = match store.exchange(id)? {
            Some(exchange) => exchange,
            None => panic!("the exchange should exist"),
        };
        assert_eq!(
            exchange.request,
            r#"{"method":"POST","url":"https://example.test"}"#
        );
        assert_eq!(
            exchange.response_raw.as_deref(),
            Some("data: echo abcdef…mnop\n\n")
        );
        assert_eq!(exchange.message_id, Some(message));
        assert_eq!(
            exchange.response_headers.as_deref(),
            Some("content-type: text/event-stream\nset-cookie: sessio…mnop")
        );

        assert!(store.delete_chat(chat)?);
        assert!(store.list_exchanges(chat)?.is_empty());
        assert!(store.exchange(id)?.is_none());
        Ok(())
    }
}
