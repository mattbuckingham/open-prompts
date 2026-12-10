//! Image import and loading: signature sniffing, sha256, dimensions and copies.
//!
//! Images are stored exactly as received. This module must not resize or
//! re-encode them.

use std::fs::{self, File};
use std::io::{self, Read};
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
    /// The source or stored file could not be read.
    #[error("cannot read attachment `{}`: {source}", path.display())]
    Read {
        /// The file that failed.
        path: PathBuf,
        /// The operating-system error.
        #[source]
        source: io::Error,
    },
    /// The bytes are not a PNG, JPEG, GIF or WebP image.
    #[error("`{}` is not a PNG, JPEG, GIF or WebP image", path.display())]
    UnsupportedFormat {
        /// The rejected source file.
        path: PathBuf,
    },
    /// The signature is recognised but the image cannot be decoded, or the
    /// decoder and the signature sniffer disagree about the format.
    #[error("`{}` is not a decodable PNG, JPEG, GIF or WebP image", path.display())]
    NotDecodable {
        /// The rejected source file.
        path: PathBuf,
    },
    /// A dimension does not fit the stored `u32` column.
    #[error("image `{}` is too large to record", path.display())]
    DimensionsTooLarge {
        /// The rejected source file.
        path: PathBuf,
    },
    /// The file is larger than the stored `u32` byte count allows.
    #[error("image `{}` is larger than 4 GiB", path.display())]
    TooLarge {
        /// The rejected source file.
        path: PathBuf,
    },
    /// The attachment directory could not be created.
    #[error("cannot create the attachment directory `{}`: {source}", path.display())]
    CreateDir {
        /// The directory that failed.
        path: PathBuf,
        /// The operating-system error.
        #[source]
        source: io::Error,
    },
    /// A file already occupies the content-addressed name with other bytes.
    #[error("the attachment `{}` already exists with different contents", path.display())]
    Conflict {
        /// The path that is already occupied.
        path: PathBuf,
    },
    /// The content-addressed name is occupied by a directory, symlink or device.
    #[error("the attachment path `{}` is not a regular file", path.display())]
    NotRegularFile {
        /// The path that is already occupied.
        path: PathBuf,
    },
    /// The source changed while it was being imported.
    #[error("image `{}` changed while it was being imported", path.display())]
    SourceChanged {
        /// The source that changed.
        path: PathBuf,
    },
    /// A stored file no longer matches the hash in its name.
    #[error("stored attachment `{}` does not match its hash", path.display())]
    Corrupt {
        /// The stored file that failed verification.
        path: PathBuf,
    },
    /// The copied file could not be written.
    #[error("cannot write attachment `{}`: {source}", path.display())]
    Write {
        /// The target file that failed.
        path: PathBuf,
        /// The operating-system error.
        #[source]
        source: io::Error,
    },
    /// The stored file is no longer in the attachment directory.
    #[error("attachment `{}` is missing", path.display())]
    Missing {
        /// The path that no longer exists.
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
    let metadata = fs::metadata(source).map_err(|source_error| AttachmentError::Read {
        path: source.to_path_buf(),
        source: source_error,
    })?;
    // Refuse before reading a huge file: the stored byte count is a `u32`.
    if metadata.len() > u64::from(u32::MAX) {
        return Err(AttachmentError::TooLarge {
            path: source.to_path_buf(),
        });
    }
    // Hash and recognise the file in one streaming pass; the image is never
    // held in memory as a whole.
    let (sha256, header, length) = hash_and_header(source)?;
    let format = sniff(&header).ok_or_else(|| AttachmentError::UnsupportedFormat {
        path: source.to_path_buf(),
    })?;
    let bytes = u32::try_from(length).map_err(|_| AttachmentError::TooLarge {
        path: source.to_path_buf(),
    })?;

    fs::create_dir_all(attachments_dir).map_err(|source_error| AttachmentError::CreateDir {
        path: attachments_dir.to_path_buf(),
        source: source_error,
    })?;
    let stored = attachments_dir.join(format!("{sha256}.{}", format.ext()));
    write_once(&stored, source)?;
    // The source could have changed between the hash pass and the copy.
    // Verify the bytes that are actually stored under the content address.
    let stored_hash = hash_file(&stored).map_err(|source| AttachmentError::Read {
        path: stored.clone(),
        source,
    })?;
    if stored_hash != sha256 {
        let _ = fs::remove_file(&stored);
        return Err(AttachmentError::SourceChanged {
            path: source.to_path_buf(),
        });
    }
    // Read dimensions from the verified stored bytes, not the source, so they
    // cannot describe a different version of the file.
    let size = match imagesize::size(&stored) {
        Ok(size) => size,
        Err(_) => {
            let _ = fs::remove_file(&stored);
            return Err(AttachmentError::NotDecodable {
                path: source.to_path_buf(),
            });
        }
    };
    let width = match u32::try_from(size.width) {
        Ok(width) => width,
        Err(_) => {
            let _ = fs::remove_file(&stored);
            return Err(AttachmentError::DimensionsTooLarge {
                path: source.to_path_buf(),
            });
        }
    };
    let height = match u32::try_from(size.height) {
        Ok(height) => height,
        Err(_) => {
            let _ = fs::remove_file(&stored);
            return Err(AttachmentError::DimensionsTooLarge {
                path: source.to_path_buf(),
            });
        }
    };

    Ok(ImportedImage {
        sha256,
        format,
        bytes,
        width,
        height,
    })
}

/// Hash a file and keep just its leading bytes for format sniffing.
fn hash_and_header(path: &Path) -> Result<(String, Vec<u8>, u64), AttachmentError> {
    let mut file = File::open(path).map_err(|source| AttachmentError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let mut hasher = Sha256::new();
    let mut header = Vec::with_capacity(HEADER_BYTES);
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|source| AttachmentError::Read {
                path: path.to_path_buf(),
                source,
            })?;
        if read == 0 {
            break;
        }
        if header.len() < HEADER_BYTES {
            let take = (HEADER_BYTES - header.len()).min(read);
            header.extend_from_slice(&buffer[..take]);
        }
        hasher.update(&buffer[..read]);
        total = total
            .checked_add(read as u64)
            .ok_or_else(|| AttachmentError::TooLarge {
                path: path.to_path_buf(),
            })?;
    }
    Ok((hex_digest(&hasher.finalize()), header, total))
}

/// Hash a file in fixed-size chunks.
fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex_digest(&hasher.finalize()))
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
    let bytes = fs::read(&path).map_err(|source| read_error(path.clone(), source))?;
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
fn sha256_hex(data: &[u8]) -> String {
    hex_digest(&Sha256::digest(data))
}

/// Write the file only if it does not exist yet.
///
/// `create_new` refuses to replace an existing entry, so the store cannot
/// silently overwrite a file that appears after the check. An existing entry is
/// accepted only when it is a regular file holding exactly the expected bytes; a
/// process that crashes mid-write leaves a partial file that the next import
/// reports as a conflict instead of trusting.
fn write_once(path: &Path, source: &Path) -> Result<(), AttachmentError> {
    // Comparing contents is deliberate: a re-import must not trust a damaged
    // content-addressed file just because its name and size look right.
    match compare_entry(path, source) {
        Ok(ExistingEntry::SameBytes) => return Ok(()),
        Ok(ExistingEntry::OtherBytes) => {
            return Err(AttachmentError::Conflict {
                path: path.to_path_buf(),
            });
        }
        Ok(ExistingEntry::NotRegular) => {
            return Err(AttachmentError::NotRegularFile {
                path: path.to_path_buf(),
            });
        }
        Err(source) if source.kind() == io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(AttachmentError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    }
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut destination) => {
            let copied = (|| -> io::Result<()> {
                let mut input = File::open(source)?;
                io::copy(&mut input, &mut destination)?;
                destination.sync_all()
            })();
            if let Err(source) = copied {
                drop(destination);
                let _ = fs::remove_file(path);
                return Err(AttachmentError::Write {
                    path: path.to_path_buf(),
                    source,
                });
            }
            Ok(())
        }
        Err(error) => recovery_after_create(path, source, error),
    }
}

/// Decide what a failed `create_new` means.
///
/// Another process may have won the race with the same bytes. Every other
/// failure is a real write error.
fn recovery_after_create(
    path: &Path,
    source: &Path,
    error: io::Error,
) -> Result<(), AttachmentError> {
    // Only "the target appeared" is recoverable; a permission failure is real.
    if error.kind() != io::ErrorKind::AlreadyExists {
        return Err(AttachmentError::Write {
            path: path.to_path_buf(),
            source: error,
        });
    }
    match compare_entry(path, source) {
        Ok(ExistingEntry::SameBytes) => Ok(()),
        Ok(ExistingEntry::OtherBytes) => Err(AttachmentError::Conflict {
            path: path.to_path_buf(),
        }),
        Ok(ExistingEntry::NotRegular) => Err(AttachmentError::NotRegularFile {
            path: path.to_path_buf(),
        }),
        Err(io_error) => Err(AttachmentError::Read {
            path: path.to_path_buf(),
            source: io_error,
        }),
    }
}

/// What already occupies a content-addressed path.
enum ExistingEntry {
    /// A regular file with exactly the bytes we would store.
    SameBytes,
    /// A regular file with different bytes.
    OtherBytes,
    /// A directory, symlink or other non-regular entry.
    NotRegular,
}

/// Compare the directory entry at `path` with `source`.
///
/// `symlink_metadata` judges the entry itself, so a symlink is never followed.
fn compare_entry(path: &Path, source: &Path) -> io::Result<ExistingEntry> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.file_type().is_file() {
        return Ok(ExistingEntry::NotRegular);
    }
    if metadata.len() != fs::metadata(source)?.len() {
        return Ok(ExistingEntry::OtherBytes);
    }
    if files_equal(path, source)? {
        Ok(ExistingEntry::SameBytes)
    } else {
        Ok(ExistingEntry::OtherBytes)
    }
}

/// Whether two files hold the same bytes, compared in fixed-size chunks.
fn files_equal(left: &Path, right: &Path) -> io::Result<bool> {
    let mut left = File::open(left)?;
    let mut right = File::open(right)?;
    let mut left_buffer = [0u8; 64 * 1024];
    let mut right_buffer = [0u8; 64 * 1024];
    loop {
        let left_read = left.read(&mut left_buffer)?;
        let right_read = right.read(&mut right_buffer)?;
        if left_read != right_read {
            return Ok(false);
        }
        if left_read == 0 {
            return Ok(true);
        }
        if left_buffer[..left_read] != right_buffer[..right_read] {
            return Ok(false);
        }
    }
}

/// Distinguish a file that has gone away from one that cannot be read.
fn read_error(path: PathBuf, source: io::Error) -> AttachmentError {
    if source.kind() == io::ErrorKind::NotFound {
        AttachmentError::Missing { path }
    } else {
        AttachmentError::Read { path, source }
    }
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
            matches!(error, AttachmentError::UnsupportedFormat { ref path } if path == &source),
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
            matches!(error, AttachmentError::NotDecodable { ref path } if path == &source),
            "unexpected error: {error}"
        );
        assert_eq!(
            fs::read_dir(&attachments)?.count(),
            0,
            "a rejected import left a stored file"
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

    #[cfg(unix)]
    #[test]
    fn refuses_to_replace_a_symlink() -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::symlink;

        let directory = store()?;
        let data = fs::read(fixture("tiny.png"))?;
        let stored = directory.path().join(format!("{}.png", sha256_hex(&data)));
        symlink(directory.path().join("missing"), &stored)?;

        let error = match import(&fixture("tiny.png"), directory.path()) {
            Ok(_) => panic!("a symlink should be reported"),
            Err(error) => error,
        };

        assert!(
            matches!(error, AttachmentError::NotRegularFile { ref path } if path == &stored),
            "unexpected error: {error}"
        );
        assert!(
            fs::symlink_metadata(&stored)?.file_type().is_symlink(),
            "the import replaced the symlink"
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_symlink_to_matching_bytes() -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::symlink;

        let directory = store()?;
        let data = fs::read(fixture("tiny.png"))?;
        let real = directory.path().join("real.png");
        fs::write(&real, &data)?;
        let stored = directory.path().join(format!("{}.png", sha256_hex(&data)));
        symlink(&real, &stored)?;

        let error = match import(&fixture("tiny.png"), directory.path()) {
            Ok(_) => panic!("a symlink should be reported"),
            Err(error) => error,
        };

        assert!(
            matches!(error, AttachmentError::NotRegularFile { ref path } if path == &stored),
            "unexpected error: {error}"
        );
        assert!(fs::symlink_metadata(&stored)?.file_type().is_symlink());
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
    fn refuses_a_directory_at_the_stored_path() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let stored = directory.path().join("stored.png");
        fs::create_dir(&stored)?;

        let error = match write_once(&stored, &fixture("tiny.png")) {
            Ok(()) => panic!("a directory should be reported"),
            Err(error) => error,
        };

        assert!(
            matches!(error, AttachmentError::NotRegularFile { ref path } if path == &stored),
            "unexpected error: {error}"
        );
        assert!(stored.is_dir());
        Ok(())
    }

    #[test]
    fn writing_the_same_bytes_twice_is_a_no_op() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let stored = directory.path().join("stored.png");
        let source = fixture("tiny.png");

        write_once(&stored, &source)?;
        write_once(&stored, &source)?;

        assert_eq!(fs::read(&stored)?, fs::read(&source)?);
        Ok(())
    }

    #[test]
    fn a_matching_concurrent_write_is_accepted() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let stored = directory.path().join("stored.png");
        let source = fixture("tiny.png");
        fs::copy(&source, &stored)?;

        recovery_after_create(
            &stored,
            &source,
            io::Error::from(io::ErrorKind::AlreadyExists),
        )?;
        Ok(())
    }

    #[test]
    fn a_create_error_with_different_bytes_is_reported() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let stored = directory.path().join("stored.png");
        fs::write(&stored, b"other")?;

        let error = match recovery_after_create(
            &stored,
            &fixture("tiny.png"),
            io::Error::from(io::ErrorKind::AlreadyExists),
        ) {
            Ok(()) => panic!("different bytes should not be accepted"),
            Err(error) => error,
        };
        assert!(
            matches!(error, AttachmentError::Conflict { .. }),
            "unexpected error: {error}"
        );
        assert_eq!(fs::read(&stored)?, b"other");
        Ok(())
    }

    #[test]
    fn a_create_error_with_unrelated_kind_is_not_masked() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let stored = directory.path().join("stored.png");
        let source = fixture("tiny.png");
        fs::copy(&source, &stored)?;

        let error =
            match recovery_after_create(&stored, &source, io::Error::from(io::ErrorKind::Other)) {
                Ok(()) => panic!("an unrelated create error should surface"),
                Err(error) => error,
            };
        assert!(
            matches!(error, AttachmentError::Write { .. }),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn a_permission_error_is_not_masked() -> Result<(), Box<dyn Error>> {
        let directory = store()?;
        let stored = directory.path().join("stored.png");
        let source = fixture("tiny.png");
        fs::copy(&source, &stored)?;

        let error = match recovery_after_create(
            &stored,
            &source,
            io::Error::from(io::ErrorKind::PermissionDenied),
        ) {
            Ok(()) => panic!("a permission error should surface"),
            Err(error) => error,
        };
        assert!(
            matches!(error, AttachmentError::Write { .. }),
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

        let AttachmentError::Missing { path } = &error else {
            panic!("unexpected error: {error}");
        };
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.png")
        );
        Ok(())
    }
}
