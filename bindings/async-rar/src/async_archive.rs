//! Async RAR archive operations.
//!
//! Provides async wrappers using `tokio::spawn_blocking` for non-blocking operations.

use std::path::Path;
use tokio::sync::mpsc;
use tokio::task;

use crate::archive::{OpenMode, RarArchive, RarEntry};
use crate::error::{RarError, Result};

/// Async handle to a RAR archive
///
/// This type wraps the synchronous `RarArchive` and runs all blocking
/// operations on Tokio's blocking thread pool.
#[derive(Debug)]
pub struct AsyncRarArchive {
    inner: Option<RarArchive>,
}

impl AsyncRarArchive {
    /// Open a RAR archive asynchronously.
    ///
    /// # Errors
    ///
    /// Returns [`RarError`] if opening the archive or joining the blocking task fails.
    ///
    /// # Example
    /// ```no_run
    /// use async_rar::AsyncRarArchive;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let archive = AsyncRarArchive::open("test.rar").await.unwrap();
    /// }
    /// ```
    pub async fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_owned();
        let archive =
            task::spawn_blocking(move || RarArchive::open(&path, OpenMode::Extract)).await??;

        Ok(Self {
            inner: Some(archive),
        })
    }

    /// Open a RAR archive for listing only.
    ///
    /// # Errors
    ///
    /// Returns [`RarError`] if opening the archive or joining the blocking task fails.
    pub async fn open_for_list(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_owned();
        let archive =
            task::spawn_blocking(move || RarArchive::open(&path, OpenMode::List)).await??;

        Ok(Self {
            inner: Some(archive),
        })
    }

    /// Set password for encrypted archives.
    ///
    /// # Errors
    ///
    /// Returns [`RarError`] if the archive is closed, the password is invalid, or the task fails.
    pub async fn set_password(&mut self, password: String) -> Result<()> {
        let mut archive = self.take_inner()?;

        let (archive, result) = task::spawn_blocking(move || {
            let result = archive.set_password(&password);
            (archive, result)
        })
        .await?;

        self.inner = Some(archive);
        result
    }

    /// List all entries in the archive.
    ///
    /// # Errors
    ///
    /// Returns [`RarError`] if the archive is closed or listing entries fails.
    pub async fn list_entries(&mut self) -> Result<Vec<RarEntry>> {
        let mut archive = self.take_inner()?;

        let (archive, entries) = task::spawn_blocking(move || {
            let entries = archive.list_entries();
            // Listing consumes the native handle to EOF; re-open so later
            // operations (stream/extract) on this handle still work. On
            // re-open failure keep the listed (exhausted) handle rather
            // than losing the archive entirely.
            let restored = match archive.reopen() {
                Ok(fresh) => fresh,
                Err(error) => {
                    if entries.is_ok() {
                        tracing::warn!(
                            error = %error,
                            "failed to re-open RAR archive after listing; keeping the exhausted handle"
                        );
                    }
                    archive
                }
            };
            (restored, entries)
        })
        .await?;

        self.inner = Some(archive);
        entries
    }

    /// Extract all files to a destination directory.
    ///
    /// # Errors
    ///
    /// Returns [`RarError`] if the archive is closed or extraction fails.
    pub async fn extract_all(&mut self, dest: impl AsRef<Path>) -> Result<()> {
        let mut archive = self.take_inner()?;
        let dest = dest.as_ref().to_owned();

        let (archive, result) = task::spawn_blocking(move || {
            let result = archive.extract_all(&dest);
            (archive, result)
        })
        .await?;

        self.inner = Some(archive);
        result
    }

    /// Get the path to the archive
    pub fn path(&self) -> Option<&Path> {
        self.inner.as_ref().map(super::archive::RarArchive::path)
    }

    /// Take the inner archive, returning an error if already taken
    fn take_inner(&mut self) -> Result<RarArchive> {
        self.inner.take().ok_or(RarError::ArchiveClosed)
    }

    /// Stream an entry's data as a sequence of chunks. A mid-stream
    /// failure (corrupt data, wrong password, unsupported compression) is
    /// delivered as an `Err` item before the channel closes — never as a
    /// clean EOF that looks like complete data.
    ///
    /// # Errors
    ///
    /// Returns [`RarError::ArchiveClosed`] if the inner archive handle was already consumed.
    /// Per-item errors arrive on the receiver stream itself.
    #[expect(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "Async signature kept for API consistency with other AsyncRarArchive methods"
    )]
    pub async fn stream_entry(
        &mut self,
        entry_name: String,
    ) -> Result<mpsc::Receiver<std::result::Result<Vec<u8>, RarError>>> {
        let mut archive = self.take_inner()?;
        let (tx, rx) = mpsc::channel(32);

        // The UnRAR callback is synchronous; bridge it with blocking_send
        // from the spawn_blocking task. The archive handle is consumed by
        // this one-off streaming operation and closed when the task ends.
        task::spawn_blocking(move || {
            let result = archive.stream_entry(&entry_name, |data| {
                tx.blocking_send(Ok(data.to_vec())).is_ok()
            });
            if let Err(error) = result
                && tx.blocking_send(Err(error)).is_err()
            {
                tracing::debug!(
                    "RAR stream consumer dropped before the terminal error could be delivered"
                );
            }
        });

        Ok(rx)
    }
}

/// List entries in a RAR archive without keeping it open.
///
/// # Errors
///
/// Returns [`RarError`] if opening or listing the archive fails.
pub async fn list_entries(path: impl AsRef<Path>) -> Result<Vec<RarEntry>> {
    let path = path.as_ref().to_owned();
    task::spawn_blocking(move || {
        let mut archive = RarArchive::open(&path, OpenMode::List)?;
        archive.list_entries()
    })
    .await?
}

/// Extract all files from a RAR archive to a destination.
///
/// # Errors
///
/// Returns [`RarError`] if opening or extracting the archive fails.
pub async fn extract_all(archive_path: impl AsRef<Path>, dest: impl AsRef<Path>) -> Result<()> {
    let archive_path = archive_path.as_ref().to_owned();
    let dest = dest.as_ref().to_owned();

    task::spawn_blocking(move || {
        let mut archive = RarArchive::open(&archive_path, OpenMode::Extract)?;
        archive.extract_all(&dest)
    })
    .await?
}

/// Extract all files from a password-protected RAR archive.
///
/// # Errors
///
/// Returns [`RarError`] if opening, unlocking, or extracting the archive fails.
pub async fn extract_all_with_password(
    archive_path: impl AsRef<Path>,
    dest: impl AsRef<Path>,
    password: &str,
) -> Result<()> {
    let archive_path = archive_path.as_ref().to_owned();
    let dest = dest.as_ref().to_owned();
    let password = password.to_string();

    task::spawn_blocking(move || {
        let mut archive = RarArchive::open(&archive_path, OpenMode::Extract)?;
        archive.set_password(&password)?;
        archive.extract_all(&dest)
    })
    .await?
}
