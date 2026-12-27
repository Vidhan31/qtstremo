//! Async Rust bindings for 7-Zip (`async-sevenz`).

#![allow(
    unreachable_pub,
    clippy::unwrap_used,
    reason = "Re-exports FFI module items and uses unwrap in tests"
)]

mod ffi;

use crate::ffi::{ReaderRequest, ReaderResponse, RustReaderContext};
use std::ffi::{CStr, c_void};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncSeekExt};
use tokio::sync::mpsc;
use tokio::task;

// SAFETY: SevenZArchive is owned and transferred between threads safely across await points.
// SevenZArchive is NOT Sync because concurrent operations on the stateful C++ archive
// and shared stream reader context would cause data races.
unsafe impl Send for ffi::SevenZArchive {}

/// Metadata for an entry inside a 7-Zip archive.
#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    /// Entry path inside the archive.
    pub name: String,
    /// Uncompressed size in bytes.
    pub size: u64,
    /// Whether this entry is a directory.
    pub is_dir: bool,
    /// Zero-based entry index within the archive.
    pub index: u32,
}

/// Errors returned by the 7-Zip bindings.
///
/// Display strings match the messages the former
/// `Box<dyn Error + Send + Sync>` API produced, so callers logging or
/// forwarding them observe unchanged text.
#[derive(Debug, thiserror::Error)]
pub enum SevenZError {
    /// The native archive failed to open (HRESULT from the C++ layer).
    #[error("Failed to open archive (HRESULT 0x{0:08x})")]
    OpenFailed(i32),
    /// The archive mutex was poisoned by a panicked blocking task.
    #[error("Archive mutex poisoned: {0}")]
    MutexPoisoned(String),
    /// Native extraction returned a failure code.
    #[error("Extraction failed with code {0}")]
    ExtractionFailed(String),
    /// An entry name contained an interior NUL byte.
    #[error(transparent)]
    Nul(#[from] std::ffi::NulError),
    /// The blocking task running the native call failed to complete.
    #[error(transparent)]
    Join(#[from] tokio::task::JoinError),
}

impl SevenZError {
    fn mutex_poisoned(error: &std::sync::PoisonError<impl Sized>) -> Self {
        Self::MutexPoisoned(error.to_string())
    }
}

/// Result type for the 7-Zip bindings.
pub type Result<T> = std::result::Result<T, SevenZError>;

/// Path-free summary of a reader io error safe to log and to return:
/// the underlying reader's Display text may embed local file paths.
fn io_error_summary(error: &std::io::Error) -> String {
    format!(
        "kind={:?} os_error={:?}",
        error.kind(),
        error.raw_os_error()
    )
}

struct NativeArchive {
    archive: *mut ffi::SevenZArchive,
    // Context must be kept alive as long as archive uses it
    _context: Arc<RustReaderContext>,
}

// SAFETY: NativeArchive uniquely owns the archive handle and context and can be safely transferred between threads.
unsafe impl Send for NativeArchive {}

impl Drop for NativeArchive {
    fn drop(&mut self) {
        if !self.archive.is_null() {
            // SAFETY: archive is non-null, valid, and dropped only when all references have finished.
            unsafe {
                ffi::CloseArchive(self.archive);
            }
        }
    }
}

/// Async handle to an opened 7-Zip archive.
pub struct SevenZ {
    inner: Arc<Mutex<NativeArchive>>,
}

impl std::fmt::Debug for SevenZ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SevenZ").finish_non_exhaustive()
    }
}

impl SevenZ {
    /// Opens a 7-Zip archive from an async seekable reader.
    ///
    /// # Errors
    ///
    /// Returns an error if the native archive fails to open or the blocking task fails.
    pub async fn open<R>(mut reader: R) -> Result<Self>
    where
        R: AsyncRead + AsyncSeek + Unpin + Send + 'static,
    {
        let (tx, mut rx) =
            mpsc::unbounded_channel::<(ReaderRequest, std::sync::mpsc::Sender<ReaderResponse>)>();

        // Spawn the driver task
        task::spawn(async move {
            while let Some((req, resp_tx)) = rx.recv().await {
                match req {
                    ReaderRequest::Read(size) => {
                        // Cap the allocation per read request: `size` is
                        // archive-controlled (a crafted header can claim
                        // huge blocks), while the SDK happily accepts short
                        // reads and calls us again for the remainder.
                        const MAX_READ_CHUNK: usize = 1 << 20;
                        let capped = usize::try_from(size)
                            .unwrap_or(usize::MAX)
                            .min(MAX_READ_CHUNK);
                        let mut buf = vec![0u8; capped];
                        let result = reader.read(&mut buf).await;
                        match result {
                            Ok(n) => {
                                buf.truncate(n);
                                let _ = resp_tx.send(ReaderResponse::Read(buf));
                            }
                            Err(error) => {
                                let summary = io_error_summary(&error);
                                tracing::warn!(error = %summary, "7z underlying reader read failed");
                                let _ = resp_tx.send(ReaderResponse::Error(summary));
                            }
                        }
                    }
                    ReaderRequest::Seek(offset, origin) => {
                        let seek_from = match origin {
                            0 => {
                                let Ok(pos) = u64::try_from(offset) else {
                                    let _ = resp_tx.send(ReaderResponse::Error(
                                        "seek position out of range".to_owned(),
                                    ));
                                    continue;
                                };
                                std::io::SeekFrom::Start(pos)
                            }
                            1 => std::io::SeekFrom::Current(offset),
                            2 => std::io::SeekFrom::End(offset),
                            _ => {
                                let _ = resp_tx.send(ReaderResponse::Error(format!(
                                    "unsupported seek origin {origin}"
                                )));
                                continue;
                            }
                        };
                        match reader.seek(seek_from).await {
                            Ok(pos) => {
                                let _ = resp_tx.send(ReaderResponse::Seek(pos));
                            }
                            Err(error) => {
                                let summary = io_error_summary(&error);
                                tracing::warn!(error = %summary, "7z underlying reader seek failed");
                                let _ = resp_tx.send(ReaderResponse::Error(summary));
                            }
                        }
                    }
                }
            }
        });

        // Create context. The Arc is cloned into the blocking task so
        // the raw pointer handed to C++ is backed by a live allocation
        // owned by the task for the duration of the call; NativeArchive
        // keeps the original Arc alive afterwards.
        let context = Arc::new(RustReaderContext { tx });
        let task_context = Arc::clone(&context);

        // Call OpenArchive in blocking task and wrap the pointer in
        // NativeArchive immediately so cancelling this future cannot leak it.
        let (native, hr) = task::spawn_blocking(move || {
            let ctx_ptr = Arc::as_ptr(&task_context)
                .cast_mut()
                .cast::<autocxx::c_void>();
            // SAFETY: task_context keeps the RustReaderContext alive
            // across this call, and OpenArchive only stores the pointer
            // into the archive the context is moved into afterwards.
            unsafe {
                let archive = ffi::OpenArchive(ctx_ptr);
                // The error is thread-local: read it on this blocking
                // thread immediately after the open, not later on the
                // async executor thread that happens to await the task.
                let hr = ffi::GetLastOpenArchiveError().0;
                let native = (!archive.is_null()).then(|| NativeArchive {
                    archive,
                    _context: task_context,
                });
                (native, hr)
            }
        })
        .await?;

        let Some(native) = native else {
            tracing::warn!(hresult = format!("0x{hr:08x}"), "7z archive open failed");
            return Err(SevenZError::OpenFailed(hr));
        };

        Ok(Self {
            inner: Arc::new(Mutex::new(native)),
        })
    }

    /// Lists all entries in the archive.
    ///
    /// # Errors
    ///
    /// Returns an error if the archive mutex is poisoned or the blocking task fails.
    pub async fn entries(&mut self) -> Result<Vec<ArchiveEntry>> {
        let inner = Arc::clone(&self.inner);

        task::spawn_blocking(move || {
            let guard = inner.lock().map_err(|e| SevenZError::mutex_poisoned(&e))?;
            let archive = guard.archive;

            // SAFETY: guard holds mutual exclusion on the valid SevenZArchive pointer.
            let count = unsafe { ffi::GetArchiveItemCount(archive).0 };
            let mut unnamed: u64 = 0;
            let mut entries = Vec::with_capacity(usize::try_from(count).unwrap_or(0));

            for i in 0..count {
                // SAFETY: archive is valid and `i < count`.
                let name_ptr = unsafe { ffi::GetArchiveItemName(archive, autocxx::c_uint(i)) };
                let name = if name_ptr.is_null() {
                    unnamed += 1;
                    format!("{i}")
                } else {
                    // SAFETY: `name_ptr` is a non-null C string allocated by `GetArchiveItemName`.
                    let s = unsafe { CStr::from_ptr(name_ptr) }
                        .to_string_lossy()
                        .to_string();
                    // SAFETY: `name_ptr` is freed once after copying.
                    unsafe { ffi::FreeString(name_ptr) };
                    s
                };

                // SAFETY: archive is valid and `i < count`.
                let is_dir = unsafe { ffi::IsArchiveItemFolder(archive, autocxx::c_uint(i)) }
                    != autocxx::c_int(0);
                // SAFETY: archive is valid and `i < count`.
                let size = unsafe { ffi::GetArchiveItemSize(archive, autocxx::c_uint(i)).0 };

                entries.push(ArchiveEntry {
                    name,
                    size,
                    is_dir,
                    index: i,
                });
            }
            if unnamed > 0 {
                tracing::warn!(
                    unnamed,
                    total = count,
                    "7z archive entries without readable names were given synthetic names"
                );
            }
            Ok(entries)
        })
        .await?
    }

    /// Looks up the entry index for `name`, if present.
    ///
    /// # Errors
    ///
    /// Returns an error if `name` contains NUL bytes, the mutex is poisoned, or the task fails.
    pub async fn get_entry_index(&mut self, name: &str) -> Result<Option<u32>> {
        let inner = Arc::clone(&self.inner);
        let name_c = std::ffi::CString::new(name)?;

        task::spawn_blocking(move || {
            let guard = inner.lock().map_err(|e| SevenZError::mutex_poisoned(&e))?;
            let archive = guard.archive;

            // SAFETY: archive is valid and name_c is a valid null-terminated C string.
            let idx = unsafe { ffi::GetArchiveItemIndex(archive, name_c.as_ptr()) };
            Ok(u32::try_from(idx.0).ok())
        })
        .await?
    }

    /// Gets the uncompressed size of an entry by its index.
    ///
    /// # Errors
    ///
    /// Returns an error if the archive mutex is poisoned or the blocking task fails.
    pub async fn get_entry_size(&mut self, index: u32) -> Result<u64> {
        let inner = Arc::clone(&self.inner);

        task::spawn_blocking(move || {
            let guard = inner.lock().map_err(|e| SevenZError::mutex_poisoned(&e))?;
            let archive = guard.archive;

            // SAFETY: archive is valid under mutex guard.
            unsafe {
                let size = ffi::GetArchiveItemSize(archive, autocxx::c_uint(index));
                Ok(size.0)
            }
        })
        .await?
    }
}

// Structs must be outside impl blocks
struct RustWriterContext {
    writer: Box<dyn std::io::Write + Send>,
}

#[unsafe(no_mangle)]
/// Writes a buffer supplied by the native 7-Zip callback into the Rust writer.
///
/// # Safety
///
/// `ctx` must point to a live [`RustWriterContext`], `buf` must be readable for
/// `size` bytes, and a non-null `processed` pointer must be writable.
pub unsafe extern "C" fn rust_write_cb(
    ctx: *mut c_void,
    buf: *const c_void,
    size: autocxx::c_uint,
    processed: *mut autocxx::c_uint,
) -> autocxx::c_int {
    if ctx.is_null() || buf.is_null() {
        return autocxx::c_int(1);
    }
    // SAFETY: Caller contract requires ctx points to a live RustWriterContext.
    let ctx = unsafe { &mut *ctx.cast::<RustWriterContext>() };
    // SAFETY: Caller contract requires buf is readable for `size` bytes.
    let buf_slice = unsafe {
        std::slice::from_raw_parts(
            buf.cast::<u8>(),
            usize::try_from(size.0).unwrap_or(usize::MAX),
        )
    };
    // A panicking writer must not unwind into C++; report failure as
    // the error code instead.
    let write_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ctx.writer.write_all(buf_slice)
    }));
    let Ok(write_result) = write_result else {
        tracing::warn!("7z writer callback panicked");
        return autocxx::c_int(1);
    };
    match write_result {
        Ok(()) => {
            if !processed.is_null() {
                // SAFETY: Caller contract requires non-null `processed` to be writable.
                unsafe {
                    *processed = size;
                }
            }
            autocxx::c_int(0)
        }
        Err(error) => {
            tracing::warn!(error = %io_error_summary(&error), "7z writer callback failed");
            autocxx::c_int(1)
        }
    }
}

impl SevenZ {
    /// Extracts the entry at `index` into `writer`.
    ///
    /// # Errors
    ///
    /// Returns an error if extraction fails, the mutex is poisoned, or the task fails.
    pub async fn extract<W>(&mut self, index: u32, writer: W) -> Result<()>
    where
        W: std::io::Write + Send + 'static,
    {
        let inner = Arc::clone(&self.inner);

        task::spawn_blocking(move || {
            let guard = inner.lock().map_err(|e| SevenZError::mutex_poisoned(&e))?;
            let archive = guard.archive;

            let mut context = RustWriterContext {
                writer: Box::new(writer),
            };
            let callback_ctx = (&raw mut context).cast::<autocxx::c_void>();

            // SAFETY: archive is valid and callback_ctx points to stack-allocated RustWriterContext during call.
            let res = unsafe { ffi::ExtractEntry(archive, autocxx::c_uint(index), callback_ctx) };

            if res == autocxx::c_int(0) {
                Ok(())
            } else {
                Err(SevenZError::ExtractionFailed(format!("{res:?}")))
            }
        })
        .await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::SeekFrom;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    // Fixtures generated with the system 7z (store method, no compression):
    //   normal.7z:     hello.txt        ("hello sevenz\n")
    //   backslash.7z:  ..\evil.txt      ("EVIL\n", literal backslash in name)
    //   encrypted.7z:  hello.txt with header encryption, password "secret"
    // The binding has no password support (CryptoGetTextPassword returns
    // E_NOTIMPL), so encrypted archives must fail cleanly, never extract.
    /// Owned writer that appends into shared storage (`extract` requires
    /// the writer to be `'static`).
    struct SharedVec(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for SharedVec {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!(
            "{}/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("fixture readable")
    }

    #[tokio::test]
    async fn lists_and_extracts_normal_archive() {
        let path = format!("{}/tests/fixtures/normal.7z", env!("CARGO_MANIFEST_DIR"));
        let file = tokio::fs::File::open(path).await.expect("fixture file");
        let mut archive = SevenZ::open(file).await.expect("open normal fixture");
        let entries = archive.entries().await.expect("entries");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "hello.txt");
        assert_eq!(entries[0].size, 13);
        assert!(!entries[0].is_dir);

        let out = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        archive
            .extract(0, SharedVec(Arc::clone(&out)))
            .await
            .expect("extract");
        assert_eq!(
            out.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_slice(),
            b"hello sevenz\n"
        );
    }

    #[tokio::test]
    async fn extracts_lzma2_compressed_archive() {
        let mut archive = SevenZ::open(std::io::Cursor::new(fixture("lzma2.7z")))
            .await
            .expect("open lzma2 fixture");
        let entries = archive.entries().await.expect("entries");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "hello.txt");
        let out = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        archive
            .extract(0, SharedVec(Arc::clone(&out)))
            .await
            .expect("extract lzma2");
        assert_eq!(
            out.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_slice(),
            b"hello sevenz\n"
        );
    }

    #[tokio::test]
    async fn backslash_entry_name_is_listed_verbatim() {
        let mut archive = SevenZ::open(std::io::Cursor::new(fixture("backslash.7z")))
            .await
            .expect("open backslash fixture");
        let entries = archive.entries().await.expect("entries");
        assert_eq!(entries.len(), 1);
        // Pin the raw name: callers extracting to disk must validate
        // separators themselves (this binding extracts to a writer).
        assert_eq!(entries[0].name, r"..\evil.txt");
        assert_eq!(
            archive
                .get_entry_index(&entries[0].name)
                .await
                .expect("lookup backslash entry"),
            Some(0),
            "listed entry name must round-trip through get_entry_index"
        );
    }

    #[tokio::test]
    async fn encrypted_archive_fails_cleanly_without_password_support() {
        // Header-encrypted archives either fail to open with OpenFailed or
        // hide entry names / fail extraction; verify we get the expected
        // SevenZError variant rather than an unrelated failure or plaintext.
        match SevenZ::open(std::io::Cursor::new(fixture("encrypted.7z"))).await {
            Err(SevenZError::OpenFailed(_)) => {}
            Err(other) => panic!("unexpected error opening encrypted archive: {other:?}"),
            Ok(mut archive) => match archive.get_entry_index("hello.txt").await {
                // names hidden by header encryption or refused without password
                Ok(None) | Err(SevenZError::OpenFailed(_)) => {}
                Err(other) => panic!("unexpected error inspecting encrypted archive: {other:?}"),
                Ok(Some(index)) => {
                    let out = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
                    let result = archive.extract(index, SharedVec(out)).await;
                    assert!(
                        result.is_err(),
                        "encrypted entry must not extract without password support"
                    );
                }
            },
        }
    }

    /// Reader that serves `budget` bytes total, then errors. Seeks are
    /// delegated to the inner cursor and do not consume the budget.
    struct BudgetReader {
        cursor: std::io::Cursor<Vec<u8>>,
        budget: usize,
    }

    impl AsyncRead for BudgetReader {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            if self.budget == 0 {
                return Poll::Ready(Err(std::io::Error::other("reader budget exhausted")));
            }
            // The inner cursor is in-memory and never pends, so a plain
            // synchronous read is a faithful poll_read for this fixture.
            let allowed = buf.remaining().min(self.budget);
            let initialized = buf.initialize_unfilled_to(allowed);
            match std::io::Read::read(&mut self.cursor, initialized) {
                Ok(n) => {
                    buf.advance(n);
                    self.budget -= n;
                    Poll::Ready(Ok(()))
                }
                Err(error) => Poll::Ready(Err(error)),
            }
        }
    }

    impl AsyncSeek for BudgetReader {
        fn start_seek(mut self: Pin<&mut Self>, position: SeekFrom) -> std::io::Result<()> {
            Pin::new(&mut self.cursor).start_seek(position)
        }

        fn poll_complete(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
        ) -> Poll<std::io::Result<u64>> {
            Pin::new(&mut self.cursor).poll_complete(cx)
        }
    }

    #[tokio::test]
    async fn reader_error_mid_stream_terminates_instead_of_hanging() {
        let bytes = fixture("normal.7z");
        // Budget covers the initial reads (archive signature + header
        // seek/read at the tail) but runs out during extraction data.
        let reader = BudgetReader {
            cursor: std::io::Cursor::new(bytes.clone()),
            budget: bytes.len().saturating_sub(8),
        };
        let outcome = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let mut archive = SevenZ::open(reader).await?;
            let index = archive
                .get_entry_index("hello.txt")
                .await?
                .expect("entry index");
            let out = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            archive.extract(index, SharedVec(out)).await
        })
        .await;
        let result = outcome.expect("extraction must terminate, not hang on a dead driver");
        assert!(
            result.is_err(),
            "truncated/erroring reader must surface as an error, got success"
        );
    }
}
