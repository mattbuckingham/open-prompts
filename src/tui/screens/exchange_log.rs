//! Exchange log viewer: a chat's sends as a list, then one exchange's raw text.
//!
//! The screen owns display state only. The app loads the rows from the store and
//! the view draws them; this module must not read SQLite or perform HTTP. The
//! stored request is already masked, so the detail shows it exactly as logged.

use std::cell::Cell;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Text;
use ratatui::widgets::{Block, Cell as TableCell, Paragraph, Row, Table};

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::storage::{Exchange, ExchangeId, ExchangeSummary, Outcome};

use super::super::theme::{self, Theme};
use super::text_input::centred_popup;
use super::{WHEEL_LINES, WHEEL_ROWS, keys_hint};

/// How many lines PageUp and PageDown move in the detail panes.
const DETAIL_PAGE: u16 = 10;

/// The keys the exchange list handles itself.
pub(crate) const LIST_KEYS: &[(&str, &str)] = &[
    ("↑/↓/k/j", "move"),
    ("Home/End", "first/last"),
    ("Enter/→/l", "open detail"),
    ("Esc", "close"),
];

/// The keys the exchange detail handles itself.
pub(crate) const DETAIL_KEYS: &[(&str, &str)] = &[
    ("Esc/←/h", "back"),
    ("Tab/Shift+Tab", "pane"),
    ("↑/↓/k/j", "scroll"),
    ("PgUp/PgDn", "page"),
    ("Home/End", "ends"),
];

/// What the user chose in the log viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExchangeLogEvent {
    /// Esc in the list: close the viewer.
    Cancel,
    /// Enter, Right or `l` on a row: load and show this exchange's detail.
    Open(ExchangeId),
}

/// Which detail pane has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    /// The stored request.
    Request,
    /// The raw response headers and body.
    Response,
}

/// One open exchange and the scroll position of each pane.
struct Detail {
    exchange: Exchange,
    pane: Pane,
    request_scroll: u16,
    response_scroll: u16,
    /// The furthest each pane scrolls, reported by the latest draw.
    ///
    /// The screen is drawn more often than it is keyed, and only the draw knows
    /// how the wrapped text fits the terminal, so it records the limits.
    max_request_scroll: Cell<u16>,
    max_response_scroll: Cell<u16>,
    /// Each pane's rectangle as the latest draw placed it, for the wheel.
    request_area: Cell<Rect>,
    response_area: Cell<Rect>,
}

impl Detail {
    /// Start at the top of the request pane.
    fn new(exchange: Exchange) -> Detail {
        Detail {
            exchange,
            pane: Pane::Request,
            request_scroll: 0,
            response_scroll: 0,
            max_request_scroll: Cell::new(0),
            max_response_scroll: Cell::new(0),
            request_area: Cell::new(Rect::default()),
            response_area: Cell::new(Rect::default()),
        }
    }

    /// Move the focused pane by `delta` lines, staying inside its content.
    fn scroll(&mut self, delta: i32) {
        self.scroll_pane(self.pane, delta);
    }

    /// Move `pane` by `delta` lines, staying inside its content.
    fn scroll_pane(&mut self, pane: Pane, delta: i32) {
        match pane {
            Pane::Request => {
                self.request_scroll =
                    step(self.request_scroll, delta, self.max_request_scroll.get());
            }
            Pane::Response => {
                self.response_scroll =
                    step(self.response_scroll, delta, self.max_response_scroll.get());
            }
        }
    }

    /// Give the keyboard to the other pane.
    fn toggle_pane(&mut self) {
        self.pane = match self.pane {
            Pane::Request => Pane::Response,
            Pane::Response => Pane::Request,
        };
    }
}

/// A chat's exchange list and, once a row is opened, that exchange's detail.
pub(crate) struct ExchangeLog {
    /// The chat title, shown in the title bar.
    title: String,
    /// The chat's exchanges oldest first, as stored.
    exchanges: Vec<ExchangeSummary>,
    /// Index into `exchanges`.
    selected: usize,
    /// First exchange the list window shows, so the selection stays visible.
    list_top: usize,
    /// How many exchange rows fit below the header, reported by the latest draw.
    visible_rows: Cell<u16>,
    /// The first exchange row and the body rows as the latest draw placed them.
    drawn_top: Cell<usize>,
    list_area: Cell<Rect>,
    /// The open exchange, when the list is not showing.
    detail: Option<Detail>,
}

impl ExchangeLog {
    /// Show `exchanges` for the chat called `title`.
    pub(crate) fn new(title: &str, exchanges: Vec<ExchangeSummary>) -> ExchangeLog {
        ExchangeLog {
            title: title.to_string(),
            exchanges,
            selected: 0,
            list_top: 0,
            visible_rows: Cell::new(0),
            drawn_top: Cell::new(0),
            list_area: Cell::new(Rect::default()),
            detail: None,
        }
    }

    /// Replace the list with one loaded exchange's detail.
    pub(crate) fn show_detail(&mut self, exchange: Exchange) {
        self.detail = Some(Detail::new(exchange));
    }

    /// Apply one key press, or return what the user chose.
    ///
    /// Every other chord is the app's; the viewer never acts on Ctrl or Alt
    /// keys, so Ctrl+L pressed again does not reopen the list.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Option<ExchangeLogEvent> {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        if self.detail.is_some() {
            self.handle_detail_key(key);
            return None;
        }
        match key.code {
            KeyCode::Esc => Some(ExchangeLogEvent::Cancel),
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected = self.selected.saturating_sub(1);
                self.keep_selection_visible();
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.selected = (self.selected + 1).min(self.last_index());
                self.keep_selection_visible();
                None
            }
            KeyCode::Home => {
                self.selected = 0;
                self.keep_selection_visible();
                None
            }
            KeyCode::End => {
                self.selected = self.last_index();
                self.keep_selection_visible();
                None
            }
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => self
                .exchanges
                .get(self.selected)
                .map(|exchange| ExchangeLogEvent::Open(exchange.id)),
            _ => None,
        }
    }

    /// Move the list window so the selected row stays on screen.
    fn keep_selection_visible(&mut self) {
        let visible = usize::from(self.visible_rows.get()).max(1);
        if self.selected < self.list_top {
            self.list_top = self.selected;
        }
        if self.selected >= self.list_top.saturating_add(visible) {
            self.list_top = self.selected + 1 - visible;
        }
    }

    /// Esc and Left return to the list; Tab and the arrow keys work the panes.
    fn handle_detail_key(&mut self, key: KeyEvent) {
        if matches!(key.code, KeyCode::Esc | KeyCode::Left | KeyCode::Char('h')) {
            self.detail = None;
            return;
        }
        let Some(detail) = self.detail.as_mut() else {
            return;
        };
        match key.code {
            KeyCode::Tab | KeyCode::BackTab => detail.toggle_pane(),
            KeyCode::Up | KeyCode::Char('k') => detail.scroll(-1),
            KeyCode::Down | KeyCode::Char('j') => detail.scroll(1),
            KeyCode::PageUp => detail.scroll(-i32::from(DETAIL_PAGE)),
            KeyCode::PageDown => detail.scroll(i32::from(DETAIL_PAGE)),
            KeyCode::Home => detail.scroll(-i32::from(u16::MAX)),
            KeyCode::End => detail.scroll(i32::from(u16::MAX)),
            _ => {}
        }
    }

    /// The last selectable row; zero when the list is empty.
    fn last_index(&self) -> usize {
        self.exchanges.len().saturating_sub(1)
    }

    /// Draw the list or the open detail over `area`.
    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        let popup = centred_popup(area, 100, area.height);
        super::clear(frame, popup);
        theme::fill(frame, popup, theme);
        match &self.detail {
            Some(detail) => self.draw_detail(frame, popup, detail, theme),
            None => self.draw_list(frame, popup, theme),
        }
    }

    /// The first visible row, keeping the selection inside the window.
    fn visible_top(&self, visible: usize) -> usize {
        let max_top = self.exchanges.len().saturating_sub(visible);
        let mut top = self.list_top.min(max_top).min(self.selected);
        if self.selected >= top.saturating_add(visible) {
            top = (self.selected + 1 - visible).min(max_top);
        }
        top
    }

    /// Apply one mouse event over `area`, or return what the user chose.
    ///
    /// In the list the wheel moves the selection and a click selects a row; a
    /// click on the selected row opens it, as Enter does. In a detail the wheel
    /// scrolls whichever pane is under the pointer.
    pub(crate) fn handle_mouse(
        &mut self,
        mouse: MouseEvent,
        area: Rect,
    ) -> Option<ExchangeLogEvent> {
        let popup = centred_popup(area, 100, area.height);
        let point = Position::new(mouse.column, mouse.row);
        if !popup.contains(point) {
            return None;
        }
        if let Some(detail) = self.detail.as_mut() {
            let pane = if detail.request_area.get().contains(point) {
                Pane::Request
            } else if detail.response_area.get().contains(point) {
                Pane::Response
            } else {
                return None;
            };
            match mouse.kind {
                MouseEventKind::ScrollUp => detail.scroll_pane(pane, -i32::from(WHEEL_LINES)),
                MouseEventKind::ScrollDown => detail.scroll_pane(pane, i32::from(WHEEL_LINES)),
                _ => {}
            }
            return None;
        }
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.selected = self.selected.saturating_sub(WHEEL_ROWS);
                self.keep_selection_visible();
            }
            MouseEventKind::ScrollDown => {
                self.selected = self
                    .selected
                    .saturating_add(WHEEL_ROWS)
                    .min(self.last_index());
                self.keep_selection_visible();
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let index = self.row_at(point)?;
                if index == self.selected {
                    return self
                        .exchanges
                        .get(index)
                        .map(|e| ExchangeLogEvent::Open(e.id));
                }
                self.selected = index;
                self.keep_selection_visible();
            }
            _ => {}
        }
        None
    }

    /// The exchange row under `point`, from the rows the last draw showed.
    fn row_at(&self, point: Position) -> Option<usize> {
        let area = self.list_area.get();
        if !area.contains(point) {
            return None;
        }
        let index = self.drawn_top.get() + usize::from(point.y - area.y);
        (index < self.exchanges.len()).then_some(index)
    }

    /// The list of exchanges, oldest first.
    fn draw_list(&self, frame: &mut Frame, popup: Rect, theme: Theme) {
        let block = Block::bordered()
            .title(format!(
                " Exchange log · {} · {} ",
                self.title,
                self.exchanges.len()
            ))
            .style(theme.base());
        let inner = block.inner(popup);
        frame.render_widget(block, popup);

        if self.exchanges.is_empty() {
            frame.render_widget(
                Paragraph::new(" No exchanges yet. Send a prompt to create one.")
                    .style(theme.base()),
                inner,
            );
            return;
        }

        let sections = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
        // The table's header takes one row; the rest show exchanges.
        let visible = usize::from(sections[0].height.saturating_sub(1)).max(1);
        self.visible_rows
            .set(u16::try_from(visible).unwrap_or(u16::MAX));
        let top = self.visible_top(visible);
        self.drawn_top.set(top);
        self.list_area.set(Rect {
            y: sections[0].y.saturating_add(1),
            height: sections[0].height.saturating_sub(1),
            ..sections[0]
        });
        let selected = self.selected;
        let rows = self
            .exchanges
            .iter()
            .enumerate()
            .skip(top)
            .map(|(index, exchange)| summary_row(exchange, index == selected))
            .collect::<Vec<_>>();
        let widths = [
            Constraint::Length(6),
            Constraint::Length(8),
            Constraint::Length(7),
            Constraint::Length(9),
            Constraint::Length(8),
            Constraint::Length(7),
        ];
        let table = Table::new(rows, widths)
            .header(Row::new([
                "#", "Outcome", "Status", "Duration", "Message", "Edited",
            ]))
            .style(theme.base());
        frame.render_widget(table, sections[0]);
        frame.render_widget(
            Paragraph::new(format!(" {}", keys_hint(LIST_KEYS))).style(theme.muted()),
            sections[1],
        );
    }

    /// One exchange's request and raw response.
    fn draw_detail(&self, frame: &mut Frame, popup: Rect, detail: &Detail, theme: Theme) {
        let block = Block::bordered()
            .title(format!(
                " Exchange #{} · {} ",
                detail.exchange.id, self.title
            ))
            .style(theme.base());
        let inner = block.inner(popup);
        frame.render_widget(block, popup);

        let rows = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .split(inner);
        frame.render_widget(
            Paragraph::new(summary_line(detail)).style(theme.base()),
            rows[0],
        );

        let panes = Layout::vertical([Constraint::Min(1), Constraint::Min(1)]).split(rows[1]);
        detail.request_area.set(panes[0]);
        detail.response_area.set(panes[1]);
        let request = pane_block("Request (masked)", detail.pane == Pane::Request, theme);
        draw_pane(
            frame,
            panes[0],
            request,
            &request_text(&detail.exchange),
            detail.request_scroll,
            &detail.max_request_scroll,
            theme,
        );
        let response = pane_block("Response (raw)", detail.pane == Pane::Response, theme);
        draw_pane(
            frame,
            panes[1],
            response,
            &response_text(&detail.exchange),
            detail.response_scroll,
            &detail.max_response_scroll,
            theme,
        );

        let hint = crate::tui::markdown::wrap_text(
            ratatui::text::Text::raw(format!(" {}", keys_hint(DETAIL_KEYS))),
            rows[2].width.max(1),
        );
        frame.render_widget(Paragraph::new(hint).style(theme.muted()), rows[2]);
    }

    /// The number of listed exchanges, for tests.
    #[cfg(test)]
    pub(crate) fn listed(&self) -> usize {
        self.exchanges.len()
    }

    /// Whether a detail is showing, for tests.
    #[cfg(test)]
    pub(crate) fn detail_open(&self) -> bool {
        self.detail.is_some()
    }
}

/// A row for the list; the selected one is highlighted.
fn summary_row(exchange: &ExchangeSummary, selected: bool) -> Row<'static> {
    let style = if selected {
        Style::new().add_modifier(Modifier::REVERSED)
    } else {
        Style::new()
    };
    Row::new([
        TableCell::from(format!("#{}", exchange.id)),
        TableCell::from(outcome_label(exchange.outcome)),
        TableCell::from(status_label(exchange.status_code)),
        TableCell::from(duration_label(exchange.started_at, exchange.finished_at)),
        TableCell::from(
            exchange
                .message_id
                .map(|id| format!("#{id}"))
                .unwrap_or_else(|| "—".to_string()),
        ),
        TableCell::from(if exchange.edited { "edited" } else { "" }),
    ])
    .style(style)
}

/// The one-line summary above the detail panes.
fn summary_line(detail: &Detail) -> String {
    let exchange = &detail.exchange;
    let mut parts = vec![
        format!(" outcome {}", outcome_label(exchange.outcome)),
        status_label(exchange.status_code),
        duration_label(exchange.started_at, exchange.finished_at),
    ];
    if let Some(message_id) = exchange.message_id {
        parts.push(format!("message #{message_id}"));
    }
    if exchange.edited {
        parts.push("edited".to_string());
    }
    format!(" {}", parts.join(" · "))
}

/// A pane's block, marking the one that owns the keyboard.
fn pane_block(title: &str, focused: bool, theme: Theme) -> Block<'static> {
    let title = if focused {
        format!(" ▸ {title} ")
    } else {
        format!(" {title} ")
    };
    let style = if focused {
        theme.accent()
    } else {
        theme.muted()
    };
    Block::bordered()
        .title(title)
        .border_style(style)
        .style(theme.base())
}

/// Draw wrapped text in one pane and record how far it can scroll.
fn draw_pane(
    frame: &mut Frame,
    area: Rect,
    block: Block<'static>,
    text: &str,
    scroll: u16,
    max_scroll: &Cell<u16>,
    theme: Theme,
) {
    let inner = block.inner(area);
    let lines = crate::tui::markdown::wrap_text(Text::raw(text.to_string()), inner.width);
    let max = u16::try_from(lines.lines.len().saturating_sub(usize::from(inner.height)))
        .unwrap_or(u16::MAX);
    max_scroll.set(max);
    frame.render_widget(
        Paragraph::new(lines)
            .style(theme.base())
            .block(block)
            .scroll((scroll.min(max), 0)),
        area,
    );
}

/// The stored request, pretty-printed when it is JSON.
fn request_text(exchange: &Exchange) -> String {
    match serde_json::from_str::<serde_json::Value>(&exchange.request) {
        Ok(value) => {
            serde_json::to_string_pretty(&value).unwrap_or_else(|_| exchange.request.clone())
        }
        Err(_) => exchange.request.clone(),
    }
}

/// The response headers and the raw response body, in that order.
fn response_text(exchange: &Exchange) -> String {
    let mut text = String::new();
    if let Some(headers) = &exchange.response_headers {
        text.push_str(headers);
        text.push('\n');
    }
    match &exchange.response_raw {
        Some(raw) => {
            text.push('\n');
            text.push_str(raw);
        }
        None => text.push_str("\n(no response body logged)"),
    }
    text
}

/// The outcome as the list and detail show it.
fn outcome_label(outcome: Option<Outcome>) -> &'static str {
    match outcome {
        Some(Outcome::Ok) => "ok",
        Some(Outcome::Error) => "error",
        Some(Outcome::Stopped) => "stopped",
        None => "running",
    }
}

/// The HTTP status code, or a dash when no response arrived.
fn status_label(status_code: Option<u16>) -> String {
    match status_code {
        Some(code) => code.to_string(),
        None => "—".to_string(),
    }
}

/// How long the exchange took, or `running` while it has no finish time.
fn duration_label(started_at: i64, finished_at: Option<i64>) -> String {
    let Some(finished_at) = finished_at else {
        return "running".to_string();
    };
    let millis = (finished_at - started_at).max(0);
    if millis < 1_000 {
        format!("{millis} ms")
    } else {
        format!("{:.1} s", millis as f64 / 1_000.0)
    }
}

/// Move `current` by `delta` lines without leaving `0..=max`.
fn step(current: u16, delta: i32, max: u16) -> u16 {
    let amount = u16::try_from(delta.unsigned_abs()).unwrap_or(u16::MAX);
    if delta >= 0 {
        current.saturating_add(amount).min(max)
    } else {
        current.saturating_sub(amount)
    }
}

#[cfg(test)]
mod tests;
