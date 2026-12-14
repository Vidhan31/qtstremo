//! Error types for `async-rar`.

use thiserror::Error;

/// Result type alias for `async-rar` operations.
pub type Result<T> = std::result::Result<T, RarError>;

/// Errors that can occur when working with RAR archives.
#[derive(Debug, Error)]
pub enum RarError {
    /// Failed to open the archive.
    #[error("Failed to open archive: {0}")]
    OpenFailed(String),

    /// Archive requires a password to read or extract.
    #[error("Archive requires a password")]
    PasswordRequired,

    /// Supplied password was rejected.
    #[error("Incorrect password")]
    BadPassword,

    /// Archive data failed CRC or integrity checks.
    #[error("Archive data is corrupted")]
    BadData,

    /// Archive header or structure is invalid.
    #[error("Invalid or damaged archive")]
    BadArchive,

    /// File is not a recognized RAR archive.
    #[error("Unknown archive format")]
    UnknownFormat,

    /// Failed to open a file during archive processing.
    #[error("Failed to open file: {0}")]
    FileOpenError(String),

    /// Failed to create an output file during extraction.
    #[error("Failed to create file: {0}")]
    FileCreateError(String),

    /// Underlying read failure from `UnRAR`.
    #[error("Read error")]
    ReadError,

    /// Underlying write failure from `UnRAR`.
    #[error("Write error")]
    WriteError,

    /// Provided buffer was too small for the operation.
    #[error("Buffer too small")]
    SmallBuffer,

    /// Missing a required reference volume for a split archive.
    #[error("Missing reference volume")]
    MissingReference,

    /// Reached the end of the archive.
    #[error("End of archive reached")]
    EndOfArchive,

    /// `UnRAR` ran out of memory.
    #[error("Out of memory")]
    NoMemory,

    /// Operation attempted after the archive handle was already consumed or closed.
    #[error("Archive handle is closed")]
    ArchiveClosed,

    /// Unmapped native `UnRAR` error code.
    #[error("Unknown error (code: {0})")]
    Unknown(i32),

    /// The consumer callback aborted the operation (channel closed or the
    /// caller returned false). Distinct from native failures: `UnRAR` itself
    /// only sees the callback's -1 sentinel.
    #[error("Operation aborted by consumer")]
    AbortedByConsumer,

    /// The requested entry does not exist in the archive.
    #[error("Entry not found in archive")]
    EntryNotFound,

    /// Standard I/O error.
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    /// Blocking task panicked or was cancelled.
    #[error("Task join error: {0}")]
    JoinError(#[from] tokio::task::JoinError),

    /// Archive or destination path was not valid UTF-8 or contained interior NULs.
    #[error("Invalid path encoding")]
    InvalidPath,

    /// An archive entry name would escape the extraction destination
    /// (absolute path, drive prefix, or `..` component).
    #[error("Unsafe entry path in archive: {0}")]
    UnsafeEntryPath(String),

    /// Total unpacked size exceeds the extraction limit.
    #[error("Archive unpacked size exceeds extraction limit: {0} bytes")]
    ArchiveTooLarge(u64),
}

impl RarError {
    /// Converts a native `UnRAR` error code into [`RarError`].
    pub fn from_code(code: i32) -> Self {
        use crate::ffi::{
            RAR_BAD_ARCHIVE, RAR_BAD_DATA, RAR_BAD_PASSWORD, RAR_ECREATE, RAR_END_ARCHIVE,
            RAR_EOPEN, RAR_EREAD, RAR_EREFERENCE, RAR_EWRITE, RAR_MISSING_PASSWORD, RAR_NO_MEMORY,
            RAR_SMALL_BUF, RAR_UNKNOWN_FORMAT,
        };
        match code {
            // -1 is our own callback-abort sentinel (rar_callback returns
            // it when the consumer stops accepting chunks), not a native
            // UnRAR code — mapping it to Unknown misled diagnostics.
            -1 => RarError::AbortedByConsumer,
            RAR_END_ARCHIVE => RarError::EndOfArchive,
            RAR_NO_MEMORY => RarError::NoMemory,
            RAR_BAD_DATA => RarError::BadData,
            RAR_BAD_ARCHIVE => RarError::BadArchive,
            RAR_UNKNOWN_FORMAT => RarError::UnknownFormat,
            // UnRAR's silent mode reports no path for these; say so plainly
            // instead of inventing an "unknown" filename.
            RAR_EOPEN => RarError::FileOpenError("unspecified by UnRAR".into()),
            RAR_ECREATE => RarError::FileCreateError("unspecified by UnRAR".into()),
            RAR_EREAD => RarError::ReadError,
            RAR_EWRITE => RarError::WriteError,
            RAR_SMALL_BUF => RarError::SmallBuffer,
            RAR_MISSING_PASSWORD => RarError::PasswordRequired,
            RAR_EREFERENCE => RarError::MissingReference,
            RAR_BAD_PASSWORD => RarError::BadPassword,
            _ => RarError::Unknown(code),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RarError;

    #[test]
    fn callback_abort_sentinel_maps_to_aborted_not_unknown() {
        assert!(matches!(
            RarError::from_code(-1),
            RarError::AbortedByConsumer
        ));
        assert!(matches!(RarError::from_code(9999), RarError::Unknown(9999)));
        // Unrelated native code 21 stays Unknown; only a tracked
        // callback cancellation in stream_entry maps to AbortedByConsumer.
        assert!(matches!(RarError::from_code(21), RarError::Unknown(21)));
        assert!(
            RarError::EntryNotFound.to_string().contains("not found"),
            "entry-not-found must be distinguishable from unknown codes"
        );
    }
}
