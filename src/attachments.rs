//! Image import and loading: signature sniffing, sha256, dimensions and copies.
//!
//! Images are stored exactly as received. This module must not resize or
//! re-encode them.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

/// Bytes needed to recognise every supported signature (WebP needs 12).
const HEADER_BYTES: usize = 12;

/// The image formats the app accepts.
///
/// The format comes from the file signature, never from the file extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    /// PNG (`image/png`).
    Png,
    /// JPEG (`image/jpeg`), including files named `.png`.
    Jpeg,
    /// GIF (`image/gif`).
    Gif,
    /// WebP (`image/webp`).
    WebP,
}

impl ImageFormat {
    /// The MIME type used when the image is sent to a provider.
    pub const fn mime(self) -> &'static str {
        match self {
            ImageFormat::Png => "image/png",
            ImageFormat::Jpeg => "image/jpeg",
            ImageFormat::Gif => "image/gif",
            ImageFormat::WebP => "image/webp",
        }
    }

    /// The stored-file extension, without a dot.
    pub const fn ext(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Gif => "gif",
            ImageFormat::WebP => "webp",
        }
    }

    /// Parse an extension previously stored by [`Self::ext`].
    pub fn from_extension(extension: &str) -> Option<ImageFormat> {
        match extension {
            "png" => Some(ImageFormat::Png),
            "jpg" => Some(ImageFormat::Jpeg),
            "gif" => Some(ImageFormat::Gif),
            "webp" => Some(ImageFormat::WebP),
            _ => None,
        }
    }
}

/// The metadata of an image copied into the attachment store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedImage {
    /// Lowercase hex SHA-256 of the file contents.
    pub sha256: String,
    /// The format detected from the file signature.
    pub format: ImageFormat,
    /// File size in bytes.
    pub bytes: u32,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
}

/// Why an image could not be imported or loaded.
#[derive(Debug, Error)]
pub enum AttachmentError {
    /// The source or stored file could not be read or written.
    #[error("cannot access attachment `{}`: {source}", path.display())]
    Io {
        /// The file or directory that failed.
        path: PathBuf,
        /// The operating-system error.
        #[source]
        source: io::Error,
    },
    /// The signature is unsupported or the bytes cannot be decoded.
    #[error("`{}` is not a readable PNG, JPEG, GIF or WebP image", path.display())]
    NotImage {
        /// The rejected source file.
        path: PathBuf,
    },
    /// The file or one of its dimensions does not fit the stored `u32` columns.
    #[error("image `{}` is too large to record", path.display())]
    TooLarge {
        /// The rejected source file.
        path: PathBuf,
    },
    /// A file already occupies the content-addressed name with other bytes.
    #[error("the attachment `{}` already exists with different contents", path.display())]
    Conflict {
        /// The path that is already occupied.
        path: PathBuf,
    },
    /// A stored file no longer matches the hash in its name.
    #[error("stored attachment `{}` does not match its hash", path.display())]
    Corrupt {
        /// The stored file that failed verification.
        path: PathBuf,
    },
    /// A stored hash or extension is not one this module writes.
    #[error("invalid attachment reference `{value}`")]
    InvalidReference {
        /// The rejected value.
        value: String,
    },
}

/// Copy an image into `attachments_dir` and return its metadata.
///
/// The file is stored as `<sha256>.<ext>`. Importing the same bytes again is a
/// no-op, and the original file can be deleted afterwards (PRODUCT_SPEC F9.3).
///
/// This function performs blocking file I/O, so callers in an async task must
/// run it through `spawn_blocking`.
pub fn import(source: &Path, attachments_dir: &Path) -> Result<ImportedImage, AttachmentError> {
    let metadata = fs::metadata(source).map_err(|source_error| AttachmentError::Io {
        path: source.to_path_buf(),
        source: source_error,
    })?;
    // Refuse before loading a huge file: images are small, but the stored byte
    // count is a `u32`.
    if metadata.len() > u64::from(u32::MAX) {
        return Err(AttachmentError::TooLarge {
            path: source.to_path_buf(),
        });
    }
    let data = fs::read(source).map_err(|source_error| AttachmentError::Io {
        path: source.to_path_buf(),
        source: source_error,
    })?;
    let bytes = u32::try_from(data.len()).map_err(|_| AttachmentError::TooLarge {
        path: source.to_path_buf(),
    })?;
    let header = &data[..data.len().min(HEADER_BYTES)];
    let format = sniff(header).ok_or_else(|| AttachmentError::NotImage {
        path: source.to_path_buf(),
    })?;
    let size = imagesize::blob_size(&data).map_err(|_| AttachmentError::NotImage {
        path: source.to_path_buf(),
    })?;
    let width = u32::try_from(size.width).map_err(|_| AttachmentError::TooLarge {
        path: source.to_path_buf(),
    })?;
    let height = u32::try_from(size.height).map_err(|_| AttachmentError::TooLarge {
        path: source.to_path_buf(),
    })?;
    let sha256 = sha256_hex(&data);

    // The directory appears only after the bytes are known to be a usable image.
    fs::create_dir_all(attachments_dir).map_err(|source| AttachmentError::Io {
        path: attachments_dir.to_path_buf(),
        source,
    })?;
    let stored = attachments_dir.join(format!("{sha256}.{}", format.ext()));
    store_image(&stored, &data, &sha256)?;

    Ok(ImportedImage {
        sha256,
        format,
        bytes,
        width,
        height,
    })
}

/// Write the bytes under their content address, accepting an identical copy.
///
/// `create_new` never replaces an existing entry, so a re-import or a race with
/// another process cannot overwrite the stored file. An existing entry is
/// trusted only when its bytes hash to the same name.
fn store_image(path: &Path, data: &[u8], sha256: &str) -> Result<(), AttachmentError> {
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => {
            if let Err(source) = file.write_all(data).and_then(|()| file.sync_all()) {
                drop(file);
                let _ = fs::remove_file(path);
                return Err(AttachmentError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => verify_existing(path, sha256),
        Err(source) => Err(AttachmentError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Accept an occupied path only when its contents still hash to `sha256`.
fn verify_existing(path: &Path, sha256: &str) -> Result<(), AttachmentError> {
    let data = fs::read(path).map_err(|source| AttachmentError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if sha256_hex(&data) == sha256 {
        Ok(())
    } else {
        Err(AttachmentError::Conflict {
            path: path.to_path_buf(),
        })
    }
}

/// Read a stored image by hash and extension.
///
/// The hash must be 64 lowercase hex characters and the extension must be one
/// this module writes, so a stored reference cannot reach outside
/// `attachments_dir`.
pub fn load(attachments_dir: &Path, sha256: &str, ext: &str) -> Result<Vec<u8>, AttachmentError> {
    let format =
        ImageFormat::from_extension(ext).ok_or_else(|| AttachmentError::InvalidReference {
            value: ext.to_string(),
        })?;
    if !is_sha256(sha256) {
        return Err(AttachmentError::InvalidReference {
            value: sha256.to_string(),
        });
    }
    let path = attachments_dir.join(format!("{sha256}.{}", format.ext()));
    let bytes = fs::read(&path).map_err(|source| AttachmentError::Io {
        path: path.clone(),
        source,
    })?;
    if hex_digest(&Sha256::digest(&bytes)) != sha256 {
        return Err(AttachmentError::Corrupt { path });
    }
    Ok(bytes)
}

/// Detect the image format from its leading bytes.
pub fn sniff(data: &[u8]) -> Option<ImageFormat> {
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if data.starts_with(PNG) {
        Some(ImageFormat::Png)
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some(ImageFormat::Gif)
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP".as_slice()) {
        Some(ImageFormat::WebP)
    } else {
        None
    }
}

/// A SHA-256 in the lowercase hex form used for stored file names.
fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The lowercase hex SHA-256 of `data`.
fn sha256_hex(data: &[u8]) -> String {
    hex_digest(&Sha256::digest(data))
}

/// Format a digest as lowercase hex without an extra dependency.
fn hex_digest(digest: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(digest.len() * 2);
    for byte in digest {
        text.push(HEX[usize::from(byte >> 4)] as char);
        text.push(HEX[usize::from(byte & 0x0F)] as char);
    }
    text
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use tempfile::{TempDir, tempdir};

    use super::*;

    /// A fixture image from `tests/fixtures/images`.
    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("images")
            .join(name)
    }

    /// A temporary directory to treat as the attachment store.
    fn store() -> Result<TempDir, Box<dyn Error>> {
        Ok(tempdir()?)
    }

    #[test]
    fn imports_a_png_and_records_its_metadata() -> Result<(), Box<dyn Error>> {
        let directory = store()?;

        let image = import(&fixture("tiny.png"), directory.path())?;

        assert_eq!(image.format, ImageFormat::Png);
        assert_eq!(image.format.mime(), "image/png");
        assert_eq!(image.format.ext(), "png");
        assert_eq!(image.width, 2);
        assert_eq!(image.height, 3);
        assert_eq!(
            image.bytes,
            u32::try_from(fs::metadata(fixture("tiny.png"))?.len())?
        );
        assert_eq!(image.sha256.len(), 64);
        assert!(
            image
                .sha256
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')),
            "the hash is not lowercase hex: {}",
            image.sha256
        );
        assert_eq!(
            fs::read(directory.path().join(format!("{}.png", image.sha256)))?,
            fs::read(fixture("tiny.png"))?
        );
        Ok(())
    }

    #[test]
    fn a_jpeg_named_png_is_stored_as_jpeg() -> Result<(), Box<dyn Error>> {
        let directory = store()?;

        let image = import(&fixture("jpeg_named.png"), directory.path())?;

        assert_eq!(image.format, ImageFormat::Jpeg);
        assert_eq!(image.format.mime(), "image/jpeg");
        assert_eq!(image.format.ext(), "jpg");
        assert!(
            directory
                .path()
                .join(format!("{}.jpg", image.sha256))
                .exists(),
            "the stored file did not use the sniffed extension"
        );
        Ok(())
    }

    #[test]
    fn rejects_a_file_that_is_not_an_image() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let source = directory.path().join("notes.txt");
        fs::write(&source, "this is not an image")?;
        let attachments = directory.path().join("attachments");

        let error = match import(&source, &attachments) {
            Ok(_) => panic!("a text file should be rejected"),
            Err(error) => error,
        };

        assert!(
            matches!(error, AttachmentError::NotImage { ref path } if path == &source),
            "unexpected error: {error}"
        );
        assert!(
            !attachments.exists(),
            "a rejected import created the attachment directory"
        );
        Ok(())
    }

    #[test]
    fn rejects_a_truncated_image_with_a_valid_signature() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let source = directory.path().join("broken.png");
        fs::write(&source, [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])?;
        let attachments = directory.path().join("attachments");

        let error = match import(&source, &attachments) {
            Ok(_) => panic!("a truncated image should be rejected"),
            Err(error) => error,
        };

        assert!(
            matches!(error, AttachmentError::NotImage { ref path } if path == &source),
            "unexpected error: {error}"
        );
        assert!(
            !attachments.exists(),
            "a rejected import created the attachment directory"
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_file_larger_than_the_store_can_record() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let source = directory.path().join("huge.png");
        let attachments = directory.path().join("attachments");
        let file = fs::File::create(&source)?;
        file.set_len(u64::from(u32::MAX) + 1)?;

        let error = match import(&source, &attachments) {
            Ok(_) => panic!("an oversized file should be refused"),
            Err(error) => error,
        };

        assert!(
            matches!(error, AttachmentError::TooLarge { ref path } if path == &source),
            "unexpected error: {error}"
        );
        assert!(!attachments.exists());
        Ok(())
    }

    #[test]
    fn refuses_to_replace_an_existing_file_with_other_bytes() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let image = import(&fixture("tiny.png"), directory.path())?;
        let stored = directory.path().join(format!("{}.png", image.sha256));
        fs::write(&stored, b"not the fixture")?;

        let error = match import(&fixture("tiny.png"), directory.path()) {
            Ok(_) => panic!("a conflicting file should be reported"),
            Err(error) => error,
        };

        assert!(
            matches!(error, AttachmentError::Conflict { ref path } if path == &stored),
            "unexpected error: {error}"
        );
        assert_eq!(fs::read(&stored)?, b"not the fixture");
        Ok(())
    }

    #[test]
    fn a_directory_at_the_stored_path_is_not_replaced() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let data = fs::read(fixture("tiny.png"))?;
        let stored = directory.path().join(format!("{}.png", sha256_hex(&data)));
        fs::create_dir(&stored)?;

        let error = match import(&fixture("tiny.png"), directory.path()) {
            Ok(_) => panic!("a directory should be reported"),
            Err(error) => error,
        };

        assert!(
            matches!(error, AttachmentError::Io { ref path, .. } if path == &stored),
            "unexpected error: {error}"
        );
        assert!(stored.is_dir());
        Ok(())
    }

    #[test]
    fn load_rejects_a_stored_file_that_does_not_match_its_hash() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let hash = "c".repeat(64);
        let stored = directory.path().join(format!("{hash}.png"));
        fs::write(&stored, b"tampered")?;

        let error = match load(directory.path(), &hash, "png") {
            Ok(_) => panic!("a mismatched stored file should fail"),
            Err(error) => error,
        };

        assert!(
            matches!(error, AttachmentError::Corrupt { ref path } if path == &stored),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn importing_the_same_bytes_reuses_the_stored_file() -> Result<(), Box<dyn Error>> {
        let directory = store()?;

        let first = import(&fixture("tiny.png"), directory.path())?;
        let second = import(&fixture("tiny.png"), directory.path())?;

        assert_eq!(first, second);
        assert_eq!(fs::read_dir(directory.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn deleting_the_original_keeps_the_attachment_loadable() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let source = directory.path().join("original.png");
        let expected = fs::read(fixture("tiny.png"))?;
        fs::write(&source, &expected)?;
        let attachments = directory.path().join("attachments");
        let image = import(&source, &attachments)?;

        fs::remove_file(&source)?;

        assert_eq!(
            load(&attachments, &image.sha256, image.format.ext())?,
            expected
        );
        Ok(())
    }

    #[test]
    fn imports_gif_and_webp_fixtures() -> Result<(), Box<dyn Error>> {
        let directory = store()?;

        let gif = import(&fixture("tiny.gif"), directory.path())?;
        let webp = import(&fixture("tiny.webp"), directory.path())?;

        assert_eq!(gif.format, ImageFormat::Gif);
        assert_eq!((gif.width, gif.height), (4, 5));
        assert_eq!(webp.format, ImageFormat::WebP);
        assert_eq!((webp.width, webp.height), (6, 7));
        Ok(())
    }

    #[test]
    fn sniff_detects_each_supported_signature() {
        assert_eq!(
            sniff(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00]),
            Some(ImageFormat::Png)
        );
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(ImageFormat::Jpeg));
        assert_eq!(sniff(b"GIF89a...."), Some(ImageFormat::Gif));
        assert_eq!(
            sniff(b"RIFF\x00\x00\x00\x00WEBPVP8 "),
            Some(ImageFormat::WebP)
        );
        assert_eq!(sniff(b"RIFF\x00\x00\x00\x00WAVE"), None);
        assert_eq!(sniff(b"not an image"), None);
    }

    #[test]
    fn load_rejects_references_outside_the_store() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let hash = "a".repeat(64);

        assert!(matches!(
            load(directory.path(), "../escape", "png"),
            Err(AttachmentError::InvalidReference { .. })
        ));
        assert!(matches!(
            load(directory.path(), &"A".repeat(64), "png"),
            Err(AttachmentError::InvalidReference { .. })
        ));
        assert!(matches!(
            load(directory.path(), &hash, "../png"),
            Err(AttachmentError::InvalidReference { .. })
        ));
        assert!(matches!(
            load(directory.path(), &hash, "tiff"),
            Err(AttachmentError::InvalidReference { .. })
        ));
        Ok(())
    }

    #[test]
    fn load_reports_a_missing_stored_file() -> Result<(), Box<dyn Error>> {
        let directory = store()?;

        let error = match load(directory.path(), &"b".repeat(64), "png") {
            Ok(_) => panic!("a missing attachment should fail"),
            Err(error) => error,
        };

        let AttachmentError::Io { path, source } = &error else {
            panic!("unexpected error: {error}");
        };
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.png")
        );
        assert_eq!(source.kind(), io::ErrorKind::NotFound);
        Ok(())
    }
}
