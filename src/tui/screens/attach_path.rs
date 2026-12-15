//! Path input for attaching an image, with filesystem completion.
//!
//! This screen only reads the filesystem to complete a path. Importing the
//! image happens in `app::images` on the UI loop, and nothing here touches
//! SQLite or the network.

use std::fs;
use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::widgets::{Block, Paragraph};
use ratatui_textarea::{CursorMove, Input, TextArea};

use super::super::theme::{self, Theme};
use super::keys_hint;

/// What the user did in the path dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AttachPathEvent {
    /// Esc: close without attaching anything.
    Cancel,
    /// Enter: try to attach this path.
    Submit(String),
}

/// The keys the attach-path dialog handles itself.
pub(crate) const KEYS: &[(&str, &str)] = &[
    ("type", "edit path"),
    ("Tab", "complete"),
    ("Enter", "attach"),
    ("Esc", "cancel"),
];

/// A one-line path input with matching directory entries below it.
pub(crate) struct AttachPath {
    input: TextArea<'static>,
    matches: Vec<PathBuf>,
}

impl AttachPath {
    /// Start with an empty path and no completions.
    pub(crate) fn new() -> AttachPath {
        AttachPath {
            input: TextArea::default(),
            matches: Vec::new(),
        }
    }

    /// Apply one key press, or return what the user chose.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Option<AttachPathEvent> {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        match key.code {
            KeyCode::Enter => Some(AttachPathEvent::Submit(self.text())),
            KeyCode::Esc => Some(AttachPathEvent::Cancel),
            KeyCode::Tab => {
                self.complete();
                None
            }
            _ => {
                self.input.input(Input::from(key));
                self.matches.clear();
                None
            }
        }
    }

    /// Insert one pasted path, ignoring a multi-line paste.
    pub(crate) fn paste(&mut self, text: &str) {
        let text = text.trim();
        if !text.is_empty() && !text.contains('\n') {
            self.input.insert_str(text);
            self.matches.clear();
        }
    }

    /// The current path text without surrounding whitespace.
    pub(crate) fn text(&self) -> String {
        self.input.lines().join("\n").trim().to_string()
    }

    /// Replace the path and put the cursor at its end.
    fn set_text(&mut self, text: &str) {
        let mut input = TextArea::new(vec![text.to_string()]);
        input.move_cursor(CursorMove::End);
        self.input = input;
    }

    /// Complete the current path from the filesystem.
    fn complete(&mut self) {
        let completion = complete_path(&self.text());
        if completion.value != self.text() {
            self.set_text(&completion.value);
        }
        self.matches = completion.matches;
    }

    /// Draw the dialog centred on `area`.
    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        let popup = centred(area, 100, 12);
        let block = Block::bordered()
            .title(" Attach image ")
            .style(theme.base());
        super::clear(frame, popup);
        theme::fill(frame, popup, theme);
        frame.render_widget(block.clone(), popup);
        let inner = block.inner(popup);
        let rows = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .split(inner);

        frame.render_widget(&self.input, rows[0]);
        frame.render_widget(
            Paragraph::new(format!(" {}", keys_hint(KEYS))).style(theme.muted()),
            rows[1],
        );
        let list = self
            .matches
            .iter()
            .take(usize::from(rows[2].height))
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        frame.render_widget(Paragraph::new(list).style(theme.base()), rows[2]);
    }
}

/// A path after one Tab press: the new text and, when ambiguous, the candidates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Completion {
    /// The path to show in the input.
    pub(crate) value: String,
    /// Matching entries when the path stayed ambiguous.
    pub(crate) matches: Vec<PathBuf>,
}

/// A centred popup, at most `width` and `height` cells inside `area`.
fn centred(area: Rect, width: u16, height: u16) -> Rect {
    let width = area.width.saturating_sub(4).min(width).max(1);
    let height = area.height.saturating_sub(2).min(height).max(1);
    let rows = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(height),
        Constraint::Fill(1),
    ])
    .split(area);
    let Some(row) = rows.get(1).copied() else {
        return area;
    };
    let columns = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(width),
        Constraint::Fill(1),
    ])
    .split(row);
    columns.get(1).copied().unwrap_or(area)
}

/// Complete `text` from the filesystem.
///
/// A trailing separator lists that directory. Otherwise the last component is
/// used as a prefix in its parent. One match replaces the path (directories get
/// a trailing separator); several matches extend the longest common prefix and
/// stay visible as candidates.
pub(crate) fn complete_path(text: &str) -> Completion {
    let (directory, prefix, expanded_is_absolute) = completion_target(text);
    let matches = matching_entries(&directory, &prefix);
    completion_from(text, &directory, expanded_is_absolute, matches)
}

/// The directory to list and the name prefix to match.
fn completion_target(text: &str) -> (PathBuf, String, bool) {
    let expanded = expand_home(text);
    let expanded_is_absolute = expanded.is_absolute();
    if text.is_empty() {
        return (PathBuf::from("."), String::new(), expanded_is_absolute);
    }
    if ends_with_separator(text) {
        return (expanded, String::new(), expanded_is_absolute);
    }
    let parent = expanded
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let prefix = expanded
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    (parent.to_path_buf(), prefix, expanded_is_absolute)
}

/// Entries in `directory` that start with `prefix`, sorted by name.
fn matching_entries(directory: &Path, prefix: &str) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut matches: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with(prefix) {
                return None;
            }
            // Hidden entries appear only when the user asked for them.
            if name.starts_with('.') && !prefix.starts_with('.') {
                return None;
            }
            Some((name, entry.path()))
        })
        .collect();
    matches.sort_by(|left, right| left.0.cmp(&right.0));
    matches
}

/// Turn the matches into the field value and the visible candidates.
fn completion_from(
    text: &str,
    directory: &Path,
    expanded_is_absolute: bool,
    matches: Vec<(String, PathBuf)>,
) -> Completion {
    match matches.as_slice() {
        [] => Completion {
            value: text.to_string(),
            matches: Vec::new(),
        },
        [(_name, path)] => {
            let mut value = path.display().to_string();
            if path.is_dir() {
                value.push(std::path::MAIN_SEPARATOR);
            }
            Completion {
                value,
                matches: Vec::new(),
            }
        }
        _ => {
            let common = common_prefix(matches.iter().map(|(name, _)| name.as_str()));
            let directory = if directory == Path::new(".") && !expanded_is_absolute {
                PathBuf::new()
            } else {
                directory.to_path_buf()
            };
            let value = if common.is_empty() {
                text.to_string()
            } else {
                directory.join(&common).display().to_string()
            };
            Completion {
                value,
                matches: matches.into_iter().map(|(_, path)| path).collect(),
            }
        }
    }
}

/// The longest common prefix of `names`, counted in characters.
fn common_prefix<'a>(mut names: impl Iterator<Item = &'a str>) -> String {
    let Some(first) = names.next() else {
        return String::new();
    };
    let mut prefix: Vec<char> = first.chars().collect();
    for name in names {
        let length = prefix
            .iter()
            .zip(name.chars())
            .take_while(|(left, right)| **left == *right)
            .count();
        prefix.truncate(length);
    }
    prefix.into_iter().collect()
}

/// Whether `text` ends with a path separator.
fn ends_with_separator(text: &str) -> bool {
    text.ends_with(std::path::MAIN_SEPARATOR) || text.ends_with('/') || text.ends_with('\\')
}

/// Expand a leading `~` to the home directory.
fn expand_home(text: &str) -> PathBuf {
    let Some(base) = directories::BaseDirs::new() else {
        return PathBuf::from(text);
    };
    if text == "~" {
        base.home_dir().to_path_buf()
    } else if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        base.home_dir().join(rest)
    } else {
        PathBuf::from(text)
    }
}

/// The path a typed or pasted value names, with quotes and `~` resolved.
pub(crate) fn input_path(text: &str) -> PathBuf {
    expand_home(unquote(text.trim()))
}

/// The image file a paste is asking about, if the text is one image path.
///
/// Surrounding quotes are accepted because some terminals quote dropped paths.
pub(crate) fn pasted_image(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    if text.is_empty() || text.contains('\n') {
        return None;
    }
    let path = input_path(text);
    if !path.is_file() {
        return None;
    }
    let header = read_header(&path)?;
    crate::attachments::sniff(&header)?;
    Some(path)
}

/// Drop one matching pair of single or double quotes.
fn unquote(text: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(inner) = text
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner;
        }
    }
    text
}

/// The first bytes of `path`, or `None` when it cannot be read.
fn read_header(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;

    let mut file = fs::File::open(path).ok()?;
    let mut header = [0u8; 12];
    let read = file.read(&mut header).ok()?;
    Some(header[..read].to_vec())
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use tempfile::tempdir;

    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("images")
            .join(name)
    }

    #[test]
    fn one_match_completes_the_path() -> Result<(), Box<dyn Error>> {
        let directory = tempdir()?;
        fs::write(directory.path().join("photo.png"), b"x")?;

        let completion = complete_path(&format!("{}/pho", directory.path().display()));

        assert_eq!(
            completion.value,
            directory.path().join("photo.png").display().to_string()
        );
        assert!(completion.matches.is_empty());
        Ok(())
    }

    #[test]
    fn a_directory_match_gets_a_trailing_separator() -> Result<(), Box<dyn Error>> {
        let directory = tempdir()?;
        fs::create_dir(directory.path().join("pictures"))?;

        let completion = complete_path(&format!("{}/pic", directory.path().display()));

        assert_eq!(
            completion.value,
            format!(
                "{}{}",
                directory.path().join("pictures").display(),
                std::path::MAIN_SEPARATOR
            )
        );
        Ok(())
    }

    #[test]
    fn ambiguous_matches_keep_their_common_prefix() -> Result<(), Box<dyn Error>> {
        let directory = tempdir()?;
        fs::write(directory.path().join("alpha.png"), b"x")?;
        fs::write(directory.path().join("alpine.png"), b"x")?;

        let completion = complete_path(&format!("{}/al", directory.path().display()));

        assert_eq!(
            completion.value,
            directory.path().join("alp").display().to_string()
        );
        assert_eq!(completion.matches.len(), 2);
        Ok(())
    }

    #[test]
    fn hidden_entries_are_listed_only_for_a_dot_prefix() -> Result<(), Box<dyn Error>> {
        let directory = tempdir()?;
        fs::write(directory.path().join(".hidden.png"), b"x")?;

        let without = complete_path(&format!("{}/", directory.path().display()));
        assert!(without.matches.is_empty());

        let with = complete_path(&format!("{}/.h", directory.path().display()));
        assert_eq!(
            with.value,
            directory.path().join(".hidden.png").display().to_string()
        );
        Ok(())
    }

    #[test]
    fn pasting_an_image_path_is_detected() {
        let path = fixture("tiny.png");
        assert_eq!(
            pasted_image(&path.display().to_string()),
            Some(path.clone())
        );
        assert_eq!(pasted_image(&format!("\"{}\"", path.display())), Some(path));
    }

    #[test]
    fn a_tilde_path_resolves_under_the_home_directory() {
        let base = directories::BaseDirs::new()
            .unwrap_or_else(|| panic!("the test environment has no home directory"));
        assert_eq!(input_path("~/x.md"), base.home_dir().join("x.md"));
        assert_eq!(input_path(" ~/x.md "), base.home_dir().join("x.md"));
        assert_eq!(input_path("\"~/x.md\""), base.home_dir().join("x.md"));
    }

    #[test]
    fn pasting_text_or_a_non_image_is_ignored() -> Result<(), Box<dyn Error>> {
        let directory = tempdir()?;
        let text = directory.path().join("notes.txt");
        fs::write(&text, "not an image")?;

        assert!(pasted_image("hello world").is_none());
        assert!(pasted_image(&text.display().to_string()).is_none());
        Ok(())
    }

    #[test]
    fn the_dialog_edits_and_submits_the_path() {
        let mut dialog = AttachPath::new();
        dialog.paste("/tmp/a.png");
        assert_eq!(dialog.text(), "/tmp/a.png");
        dialog.handle_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(
            dialog.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            Some(AttachPathEvent::Submit("/tmp/a.pn".to_string()))
        );
    }

    #[test]
    fn every_listed_key_is_handled() {
        for (label, _) in KEYS {
            for event in crate::tui::screens::key_events_for_label(label) {
                let mut dialog = AttachPath::new();
                let handled = match event.code {
                    KeyCode::Char(_) => {
                        dialog.handle_key(event);
                        dialog.text() == "a"
                    }
                    KeyCode::Tab => {
                        let directory = tempdir().unwrap_or_else(|error| panic!("{error}"));
                        fs::write(directory.path().join("photo.png"), b"x")
                            .unwrap_or_else(|error| panic!("{error}"));
                        let start = format!("{}/pho", directory.path().display());
                        dialog.set_text(&start);
                        dialog.handle_key(event);
                        dialog.text().ends_with("photo.png")
                    }
                    KeyCode::Enter => dialog.handle_key(event).is_some(),
                    KeyCode::Esc => dialog.handle_key(event).is_some(),
                    _ => false,
                };
                assert!(handled, "{label}: {event:?}");
            }
        }
    }
}
