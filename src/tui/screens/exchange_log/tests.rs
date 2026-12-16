//! Tests for the exchange log screen: navigation, drawing and snapshots.

use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::*;

fn summary(id: ExchangeId, outcome: Option<Outcome>, status_code: Option<u16>) -> ExchangeSummary {
    ExchangeSummary {
        id,
        chat_id: 1,
        message_id: Some(id * 2),
        started_at: 1_000 * id,
        finished_at: Some(1_000 * id + 250),
        edited: false,
        status_code,
        outcome,
    }
}

fn exchange() -> Exchange {
    Exchange {
        id: 7,
        chat_id: 1,
        message_id: Some(3),
        started_at: 1_000,
        finished_at: Some(1_250),
        request: concat!(
            r#"{"method":"POST","url":"https://example.test/v1/messages","#,
            r#""headers":[["x-api-key","sk-ant…wxyz"],"#,
            r#"["content-type","application/json"]],"#,
            r#""body":{"model":"claude-opus-5-5"}}"#
        )
        .to_string(),
        edited: true,
        status_code: Some(200),
        response_headers: Some("content-type: text/event-stream".to_string()),
        response_raw: Some(
            "event: message_start\ndata: {\"type\":\"message_start\"}\n\n".to_string(),
        ),
        outcome: Some(Outcome::Ok),
        first_token_at: Some(1_100),
        cost_usd: Some(0.01),
    }
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn render(log: &ExchangeLog, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend)
        .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
    terminal
        .draw(|frame| log.draw(frame, frame.area(), Theme::Dark))
        .unwrap_or_else(|error| panic!("failed to draw the log: {error}"));
    terminal.backend().to_string()
}

#[test]
fn the_list_is_oldest_first_and_shows_each_outcome() {
    let log = ExchangeLog::new(
        "Test chat",
        vec![
            summary(1, Some(Outcome::Ok), Some(200)),
            summary(2, Some(Outcome::Error), Some(500)),
            summary(3, Some(Outcome::Stopped), Some(200)),
            summary(4, None, None),
        ],
    );

    let screen = render(&log, 100, 24);
    let rows = screen
        .lines()
        .filter(|line| line.contains("│#") && !line.contains("Outcome"))
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 4, "screen:\n{screen}");
    assert!(
        rows[0].contains("#1") && rows[0].contains("ok"),
        "screen:\n{screen}"
    );
    assert!(
        rows[1].contains("#2") && rows[1].contains("error") && rows[1].contains("500"),
        "screen:\n{screen}"
    );
    assert!(
        rows[2].contains("#3") && rows[2].contains("stopped"),
        "screen:\n{screen}"
    );
    assert!(
        rows[3].contains("#4") && rows[3].contains("running"),
        "screen:\n{screen}"
    );
}

#[test]
fn the_list_scrolls_to_keep_the_selection_visible() {
    let exchanges = (1..=30)
        .map(|id| summary(id, Some(Outcome::Ok), Some(200)))
        .collect();
    let mut log = ExchangeLog::new("Test chat", exchanges);

    let first = render(&log, 80, 12);
    assert!(has_row(&first, 1), "screen:\n{first}");
    assert!(!has_row(&first, 30), "screen:\n{first}");

    log.handle_key(key(KeyCode::End));
    let last = render(&log, 80, 12);
    assert!(has_row(&last, 30), "screen:\n{last}");
    assert!(!has_row(&last, 1), "screen:\n{last}");

    log.handle_key(key(KeyCode::Home));
    let back = render(&log, 80, 12);
    assert!(has_row(&back, 1), "screen:\n{back}");
    assert!(!has_row(&back, 30), "screen:\n{back}");
}

fn has_row(screen: &str, id: usize) -> bool {
    screen
        .lines()
        .any(|line| line.contains(&format!("│#{id} ")))
}

#[test]
fn enter_opens_the_selected_exchange_and_arrows_stay_inside_the_list() {
    let mut log = ExchangeLog::new(
        "Test chat",
        vec![
            summary(1, Some(Outcome::Ok), Some(200)),
            summary(2, Some(Outcome::Ok), Some(200)),
        ],
    );

    log.handle_key(key(KeyCode::Up));
    assert_eq!(
        log.handle_key(key(KeyCode::Enter)),
        Some(ExchangeLogEvent::Open(1))
    );
    log.handle_key(key(KeyCode::Down));
    log.handle_key(key(KeyCode::Down));
    assert_eq!(
        log.handle_key(key(KeyCode::Enter)),
        Some(ExchangeLogEvent::Open(2))
    );
    log.handle_key(key(KeyCode::End));
    assert_eq!(
        log.handle_key(key(KeyCode::Enter)),
        Some(ExchangeLogEvent::Open(2))
    );
}

#[test]
fn an_empty_list_has_nothing_to_open_and_esc_closes() {
    let mut log = ExchangeLog::new("Test chat", Vec::new());
    assert_eq!(log.handle_key(key(KeyCode::Enter)), None);
    assert_eq!(
        log.handle_key(key(KeyCode::Esc)),
        Some(ExchangeLogEvent::Cancel)
    );
    assert!(render(&log, 80, 24).contains("No exchanges yet"));
}

#[test]
fn esc_leaves_the_detail_and_then_closes_the_list() {
    let mut log = ExchangeLog::new("Test chat", vec![summary(1, Some(Outcome::Ok), Some(200))]);
    log.show_detail(exchange());
    assert!(log.detail_open());

    assert_eq!(log.handle_key(key(KeyCode::Esc)), None);
    assert!(!log.detail_open());
    assert_eq!(
        log.handle_key(key(KeyCode::Esc)),
        Some(ExchangeLogEvent::Cancel)
    );
}

#[test]
fn the_detail_shows_the_masked_request_and_the_raw_response() {
    let mut log = ExchangeLog::new("Test chat", vec![summary(7, Some(Outcome::Ok), Some(200))]);
    log.show_detail(exchange());

    let screen = render(&log, 120, 40);
    assert!(screen.contains("Exchange #7"), "screen:\n{screen}");
    assert!(screen.contains("POST"), "screen:\n{screen}");
    assert!(screen.contains("claude-opus-5-5"), "screen:\n{screen}");
    assert!(screen.contains("sk-ant…wxyz"), "screen:\n{screen}");
    assert!(screen.contains("text/event-stream"), "screen:\n{screen}");
    assert!(screen.contains("message_start"), "screen:\n{screen}");
    assert!(screen.contains("edited"), "screen:\n{screen}");
    assert!(screen.contains("250 ms"), "screen:\n{screen}");
}

#[test]
fn a_missing_response_body_says_it_was_not_logged() {
    let mut stored = exchange();
    stored.response_headers = None;
    stored.response_raw = None;
    let mut log = ExchangeLog::new("Test chat", vec![summary(7, Some(Outcome::Ok), Some(200))]);
    log.show_detail(stored);

    assert!(render(&log, 100, 24).contains("(no response body logged)"));
}

#[test]
fn the_detail_panes_scroll_and_clamp() {
    let mut stored = exchange();
    stored.request = (0..40)
        .map(|line| format!("request line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut log = ExchangeLog::new("Test chat", vec![summary(7, Some(Outcome::Ok), Some(200))]);
    log.show_detail(stored);
    // The draw reports how far the wrapped text can scroll.
    render(&log, 100, 24);

    log.handle_key(key(KeyCode::PageDown));
    let detail = log
        .detail
        .as_ref()
        .unwrap_or_else(|| panic!("detail is open"));
    assert!(detail.request_scroll > 0);

    log.handle_key(key(KeyCode::End));
    let detail = log
        .detail
        .as_ref()
        .unwrap_or_else(|| panic!("detail is open"));
    assert_eq!(detail.request_scroll, detail.max_request_scroll.get());

    log.handle_key(key(KeyCode::Tab));
    log.handle_key(key(KeyCode::Home));
    let detail = log
        .detail
        .as_ref()
        .unwrap_or_else(|| panic!("detail is open"));
    assert_eq!(detail.response_scroll, 0);
}

#[test]
fn ctrl_and_alt_chords_are_left_to_the_app() {
    let mut log = ExchangeLog::new("Test chat", vec![summary(1, Some(Outcome::Ok), Some(200))]);
    let ctrl_l = KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL);
    assert_eq!(log.handle_key(ctrl_l), None);
}

#[test]
fn step_stops_at_zero_and_the_maximum() {
    assert_eq!(step(0, -1, 10), 0);
    assert_eq!(step(5, 100, 10), 10);
    assert_eq!(step(5, -100, 10), 0);
    assert_eq!(step(5, 2, 10), 7);
}

#[test]
fn exchange_log_snapshot_at_120x40() {
    let log = ExchangeLog::new(
        "Test chat",
        vec![
            summary(1, Some(Outcome::Ok), Some(200)),
            summary(2, Some(Outcome::Error), Some(429)),
            summary(3, Some(Outcome::Stopped), None),
        ],
    );
    insta::assert_snapshot!("exchange_log_120x40", render(&log, 120, 40));
}

#[test]
fn exchange_detail_snapshot_at_80x24() {
    let mut log = ExchangeLog::new("Test chat", vec![summary(7, Some(Outcome::Ok), Some(200))]);
    log.show_detail(exchange());
    insta::assert_snapshot!("exchange_detail_80x24", render(&log, 80, 24));
}

#[test]
fn the_wheel_scrolls_the_list_without_moving_the_selection() {
    let exchanges = (1..=30)
        .map(|id| summary(id, Some(Outcome::Ok), Some(200)))
        .collect();
    let mut log = ExchangeLog::new("Test chat", exchanges);
    render(&log, 100, 12);
    let before = log.drawn_top.get();

    let event = log.handle_mouse(
        MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 50,
            row: 5,
            modifiers: KeyModifiers::NONE,
        },
        Rect::new(0, 0, 100, 12),
    );

    assert_eq!(event, None);
    assert_eq!(log.selected, 0);
    render(&log, 100, 12);
    assert_eq!(log.drawn_top.get(), before + 3);
    assert_eq!(
        log.handle_key(key(KeyCode::Enter)),
        Some(ExchangeLogEvent::Open(1))
    );
}

#[test]
fn a_click_outside_the_log_closes_it_or_returns_from_detail() {
    let mut log = ExchangeLog::new("Test chat", vec![summary(1, Some(Outcome::Ok), Some(200))]);
    let area = Rect::new(0, 0, 100, 24);
    let outside = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    assert_eq!(
        log.handle_mouse(outside, area),
        Some(ExchangeLogEvent::Cancel)
    );
    log.show_detail(exchange());
    assert_eq!(log.handle_mouse(outside, area), None);
    assert!(!log.detail_open());
}

#[test]
fn every_listed_list_key_is_handled() {
    for (label, _) in LIST_KEYS {
        for event in crate::tui::screens::key_events_for_label(label) {
            let mut log = ExchangeLog::new(
                "Test chat",
                vec![
                    summary(1, Some(Outcome::Ok), Some(200)),
                    summary(2, Some(Outcome::Error), Some(500)),
                ],
            );
            let handled = match event.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    log.selected = 1;
                    log.handle_key(event);
                    log.selected == 0
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    log.handle_key(event);
                    log.selected == 1
                }
                KeyCode::Home => {
                    log.selected = 1;
                    log.handle_key(event);
                    log.selected == 0
                }
                KeyCode::End => {
                    log.handle_key(event);
                    log.selected == 1
                }
                KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                    log.handle_key(event).is_some()
                }
                KeyCode::Esc => log.handle_key(event).is_some(),
                _ => false,
            };
            assert!(handled, "{label}: {event:?}");
        }
    }
}

#[test]
fn every_listed_detail_key_is_handled() {
    for (label, _) in DETAIL_KEYS {
        for event in crate::tui::screens::key_events_for_label(label) {
            let mut log = ExchangeLog::new("Test chat", vec![]);
            log.show_detail(exchange());
            if let Some(detail) = log.detail.as_mut() {
                detail.max_request_scroll.set(30);
            }
            let handled = match event.code {
                KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => {
                    log.handle_key(event);
                    log.detail.is_none()
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    log.handle_key(event);
                    log.detail
                        .as_ref()
                        .is_some_and(|detail| detail.pane == Pane::Response)
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if let Some(detail) = log.detail.as_mut() {
                        detail.request_scroll = 5;
                    }
                    log.handle_key(event);
                    log.detail
                        .as_ref()
                        .is_some_and(|detail| detail.request_scroll == 4)
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    log.handle_key(event);
                    log.detail
                        .as_ref()
                        .is_some_and(|detail| detail.request_scroll == 1)
                }
                KeyCode::PageUp => {
                    if let Some(detail) = log.detail.as_mut() {
                        detail.request_scroll = 20;
                    }
                    log.handle_key(event);
                    log.detail
                        .as_ref()
                        .is_some_and(|detail| detail.request_scroll == 10)
                }
                KeyCode::PageDown => {
                    log.handle_key(event);
                    log.detail
                        .as_ref()
                        .is_some_and(|detail| detail.request_scroll == 10)
                }
                KeyCode::Home => {
                    if let Some(detail) = log.detail.as_mut() {
                        detail.request_scroll = 5;
                    }
                    log.handle_key(event);
                    log.detail
                        .as_ref()
                        .is_some_and(|detail| detail.request_scroll == 0)
                }
                KeyCode::End => {
                    log.handle_key(event);
                    log.detail
                        .as_ref()
                        .is_some_and(|detail| detail.request_scroll == 30)
                }
                _ => false,
            };
            assert!(handled, "{label}: {event:?}");
        }
    }
}
