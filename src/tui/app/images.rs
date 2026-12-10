//! Images attached to the next prompt, and the bytes a send must expand.
//!
//! A chip holds the imported metadata until the user sends the prompt. The
//! message row and its attachment links are written together when that happens.
//! This module never performs HTTP.

use std::collections::HashMap;
use std::path::Path;

use crate::attachments::{self, ImportedImage};
use crate::engine::DraftImage;
use crate::storage::{Attachment, MessageAttachment};

use super::super::effects::Effect;
use super::super::screens::attach_path::AttachPath;
use super::{App, Focus, Screen};

/// An image attached to the prompt but not yet sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingImage {
    /// Lowercase hex SHA-256 of the stored bytes.
    pub(crate) sha256: String,
    /// Media type detected from the file signature.
    pub(crate) mime: String,
    /// Stored-file extension without the dot.
    pub(crate) ext: String,
    /// The filename the user attached.
    pub(crate) filename: String,
    /// File size in bytes.
    pub(crate) bytes: u32,
    /// Image width in pixels.
    pub(crate) width: u32,
    /// Image height in pixels.
    pub(crate) height: u32,
}

impl PendingImage {
    /// Build a chip from an imported image and its source path.
    fn from_import(image: ImportedImage, source: &Path) -> PendingImage {
        let filename = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| source.display().to_string());
        PendingImage {
            sha256: image.sha256,
            mime: image.format.mime().to_string(),
            ext: image.format.ext().to_string(),
            filename,
            bytes: image.bytes,
            width: image.width,
            height: image.height,
        }
    }

    /// The metadata row this chip records when its message is saved.
    pub(crate) fn attachment(&self) -> Attachment {
        Attachment {
            sha256: self.sha256.clone(),
            mime: self.mime.clone(),
            ext: self.ext.clone(),
            bytes: self.bytes,
            width: Some(self.width),
            height: Some(self.height),
        }
    }

    /// Rebuild a chip from an image already linked to a stored message.
    ///
    /// Stored dimensions are always present because our importer records them;
    /// `unwrap_or(0)` only covers a row written before that was true.
    fn from_stored(attachment: &MessageAttachment) -> PendingImage {
        PendingImage {
            sha256: attachment.sha256.clone(),
            mime: attachment.mime.clone(),
            ext: attachment.ext.clone(),
            filename: attachment.filename.clone(),
            bytes: attachment.bytes,
            width: attachment.width.unwrap_or(0),
            height: attachment.height.unwrap_or(0),
        }
    }

    /// Whether this image is over `limit` bytes.
    fn is_large(&self, limit: u64) -> bool {
        u64::from(self.bytes) > limit
    }
}

impl App {
    /// The images attached to the next message, in chip order.
    pub(crate) fn pending_images(&self) -> &[PendingImage] {
        &self.pending_images
    }

    /// The chip index the attachment row highlights.
    pub(crate) fn selected_image(&self) -> usize {
        self.selected_image
    }

    /// The size above which an image triggers a warning.
    pub(crate) fn image_warn_bytes(&self) -> u64 {
        self.config.settings.image_warn_bytes
    }

    /// Open the path dialog for Ctrl+A.
    pub(super) fn open_attach_path(&mut self) -> Vec<Effect> {
        if self.conversation.is_none() {
            self.set_status("No chat open".to_string());
            return Vec::new();
        }
        self.screen = Some(Screen::AttachPath(Box::new(AttachPath::new())));
        self.needs_redraw = true;
        Vec::new()
    }

    /// Import the path submitted by the dialog.
    pub(super) fn submit_attach_path(&mut self, text: &str) {
        let path = super::super::screens::attach_path::input_path(text);
        self.add_image(&path);
    }

    /// Import one image and add it as a chip.
    ///
    /// Importing copies the bytes into the store, so the original may move or
    /// disappear afterwards (F9.3). A rejected file leaves the chips untouched.
    pub(super) fn add_image(&mut self, source: &Path) {
        let directory = self.store.attachments_dir().map(Path::to_path_buf);
        let Some(directory) = directory else {
            self.set_status("This store has no attachment directory".to_string());
            return;
        };
        let image = match attachments::import(source, &directory) {
            Ok(image) => image,
            Err(error) => {
                self.set_status(error.to_string());
                return;
            }
        };
        let image = PendingImage::from_import(image, source);

        if let Some(index) = self
            .pending_images
            .iter()
            .position(|pending| pending.sha256 == image.sha256)
        {
            self.selected_image = index;
            self.set_status(format!("Already attached: {}", image.filename));
            return;
        }

        let large = image.is_large(self.config.settings.image_warn_bytes);
        let filename = image.filename.clone();
        self.pending_images.push(image);
        self.selected_image = self.pending_images.len() - 1;
        if large {
            let limit = format_bytes(self.config.settings.image_warn_bytes);
            self.set_status(format!(
                "Attached {filename}; it is larger than the {limit} warning limit"
            ));
        } else {
            self.set_status(format!("Attached {filename}"));
        }
    }

    /// Remove the highlighted chip and keep the selection in range.
    pub(super) fn remove_selected_image(&mut self) {
        if self.pending_images.is_empty() {
            return;
        }
        let index = self.selected_image.min(self.pending_images.len() - 1);
        let removed = self.pending_images.remove(index);
        if self.pending_images.is_empty() {
            self.selected_image = 0;
            if self.focus == Focus::Attachments {
                self.focus = Focus::Prompt;
            }
        } else if self.selected_image >= self.pending_images.len() {
            self.selected_image = self.pending_images.len() - 1;
        }
        self.set_status(format!("Removed {}", removed.filename));
    }

    /// Move the chip selection by `delta`, clamped to the row.
    pub(super) fn select_image(&mut self, delta: isize) {
        if self.pending_images.is_empty() {
            self.focus = Focus::Prompt;
            return;
        }
        let last = self.pending_images.len() as isize - 1;
        let index = (self.selected_image as isize + delta).clamp(0, last);
        self.selected_image = index as usize;
        self.needs_redraw = true;
    }

    /// The chips as the neutral draft images the engine assembles.
    pub(super) fn draft_images(&self) -> Vec<DraftImage> {
        self.pending_images
            .iter()
            .map(|image| DraftImage {
                sha256: image.sha256.clone(),
                mime: image.mime.clone(),
            })
            .collect()
    }

    /// The confirmation message for an oversized send, if one is needed.
    pub(super) fn large_image_warning(&self) -> Option<String> {
        let limit = self.config.settings.image_warn_bytes;
        let count = self
            .pending_images
            .iter()
            .filter(|image| image.is_large(limit))
            .count();
        if count == 0 {
            return None;
        }
        let plural = if count == 1 { "" } else { "s" };
        Some(format!(
            "Send {count} image{plural} over {}? Images are never resized or re-encoded.",
            format_bytes(limit)
        ))
    }

    /// The stored bytes for every attachment this app knows about.
    ///
    /// The wire body keeps placeholders; sending expands them from this map.
    /// Stored history is included because every request re-sends its images.
    pub(super) fn attachment_bytes(&self) -> Result<HashMap<String, Vec<u8>>, String> {
        let Some(directory) = self.store.attachments_dir() else {
            return Ok(HashMap::new());
        };
        let pending = self
            .pending_images
            .iter()
            .map(|image| (image.sha256.clone(), image.ext.clone()));
        let stored = self
            .conversation
            .iter()
            .flat_map(|conversation| &conversation.messages)
            .flat_map(|message| &message.attachments)
            .map(|attachment| (attachment.sha256.clone(), attachment.ext.clone()));

        let mut bytes = HashMap::new();
        for (sha256, ext) in pending.chain(stored) {
            if bytes.contains_key(&sha256) {
                continue;
            }
            let data =
                attachments::load(directory, &sha256, &ext).map_err(|error| error.to_string())?;
            bytes.insert(sha256, data);
        }
        Ok(bytes)
    }

    /// Drop every chip, for a send that has consumed them.
    pub(super) fn clear_pending_images(&mut self) {
        self.pending_images.clear();
        self.selected_image = 0;
    }

    /// Replace the chips with the images stored on one message.
    ///
    /// Editing a user message restores its own attachments, so the replacement
    /// keeps them unless the user removes a chip. An assistant reply has none.
    pub(super) fn restore_images(&mut self, attachments: &[MessageAttachment]) {
        self.clear_pending_images();
        for attachment in attachments {
            self.pending_images
                .push(PendingImage::from_stored(attachment));
        }
        self.selected_image = 0;
    }

    /// Open the highlighted chip or the selected message's first image.
    pub(super) fn open_selected_image(&mut self) -> Vec<Effect> {
        let Some((sha256, ext)) = self.image_to_open() else {
            return Vec::new();
        };
        let Some(path) = self.store.attachment_path(&sha256, &ext) else {
            self.set_status("This store has no attachment directory".to_string());
            return Vec::new();
        };
        vec![Effect::OpenImage { path }]
    }

    /// The stored file name of the image `o` would open.
    fn image_to_open(&mut self) -> Option<(String, String)> {
        if self.focus == Focus::Attachments {
            return match self.pending_images.get(self.selected_image) {
                Some(image) => Some((image.sha256.clone(), image.ext.clone())),
                None => {
                    self.set_status("No image is selected".to_string());
                    None
                }
            };
        }
        let Some(message) = self.selected_message() else {
            self.set_status("Select a message first".to_string());
            return None;
        };
        let Some(attachment) = message.attachments.first() else {
            self.set_status("That message has no images".to_string());
            return None;
        };
        Some((attachment.sha256.clone(), attachment.ext.clone()))
    }
}

/// A byte count in the compact form the chip row uses.
pub(crate) fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else if bytes >= 1_000 {
        format!("{:.0} KB", bytes as f64 / 1_000.0)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::format_bytes;

    #[test]
    fn bytes_are_shortened_for_the_chip_row() {
        assert_eq!(format_bytes(12), "12 B");
        assert_eq!(format_bytes(340_000), "340 KB");
        assert_eq!(format_bytes(1_250_000), "1.2 MB");
    }
}
