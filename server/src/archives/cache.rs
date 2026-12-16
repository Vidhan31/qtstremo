use std::future::Future as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::Waker;
use std::task::{Context, Poll};
use tempfile::NamedTempFile;
use tokio::fs::File;
use tokio::io::{self, AsyncRead, AsyncSeek, AsyncWrite};
use tokio::sync::watch;

#[derive(Clone, Debug)]
struct StateSnapshot {
    written_bytes: u64,
    is_complete: bool,
    error: Option<String>,
}

/// Wakers of tasks currently blocked reading from a `ProgressiveCache`,
/// keyed by a per-reader id.
///
/// A fresh `Notify::notified()` future per poll does not work here:
/// dropping the future at the end of `poll_read` deregisters its
/// waiter, so a later `notify_waiters` wakes nobody and the reader
/// sleeps forever. Writers drain this slot after updating the shared
/// state, which makes the wakeup reliable.
///
/// Each reader keeps exactly one entry: re-polling replaces its waker
/// instead of appending another, and dropping a reader removes its
/// entry, so a stalled extraction cannot grow this list with
/// duplicate or dead wakers.
type ReaderWakers = Arc<Mutex<Vec<(u64, Waker)>>>;

fn wake_readers(slot: &ReaderWakers) {
    let wakers: Vec<Waker> = slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .drain(..)
        .map(|(_, waker)| waker)
        .collect();
    for waker in wakers {
        waker.wake();
    }
}

/// The core cache controller
#[derive(Clone)]
pub(crate) struct ProgressiveCache {
    state_rx: watch::Receiver<StateSnapshot>,
    temp_path: PathBuf,
    // Keep the temp file struct alive
    _temp_file_handle: Arc<NamedTempFile>,
    total_size: Option<u64>,
    reader_wakers: ReaderWakers,
    next_reader_id: Arc<AtomicU64>,
}

impl ProgressiveCache {
    /// Create a new `ProgressiveCache` using system temp directory
    pub(crate) fn new(total_size: Option<u64>) -> io::Result<(Self, CacheWriter)> {
        let temp_file = NamedTempFile::new()?;
        Self::from_temp_file(temp_file, total_size)
    }

    /// Create a new `ProgressiveCache` in a specific directory
    /// This allows respecting the user's `cache_root` setting
    pub(crate) fn new_in_dir(
        dir: &std::path::Path,
        total_size: Option<u64>,
    ) -> io::Result<(Self, CacheWriter)> {
        // Ensure directory exists
        if !dir.exists() {
            std::fs::create_dir_all(dir)?;
        }
        let temp_file = tempfile::Builder::new()
            .prefix("archive_extract_")
            .tempfile_in(dir)?;
        Self::from_temp_file(temp_file, total_size)
    }

    fn from_temp_file(
        temp_file: NamedTempFile,
        total_size: Option<u64>,
    ) -> io::Result<(Self, CacheWriter)> {
        let temp_path = temp_file.path().to_path_buf();
        let handle = Arc::new(temp_file);

        let initial_state = StateSnapshot {
            written_bytes: 0,
            is_complete: false,
            error: None,
        };

        let (tx, rx) = watch::channel(initial_state);
        let reader_wakers: ReaderWakers = Arc::new(Mutex::new(Vec::new()));

        // Open file for writer. Writes are offloaded via `spawn_blocking`
        // in `CacheWriter` rather than using `tokio::fs::File`, because
        // `tokio::fs::File::poll_write` returns `Ready(Ok(n))` after
        // merely buffering bytes internally, which would publish
        // `written_bytes` before the write actually hits the file.
        let writer_file = std::fs::OpenOptions::new()
            .write(true)
            .create(false) // Created by NamedTempFile
            .open(&temp_path)?;

        let writer = CacheWriter {
            state_tx: tx,
            state: WriterState::Idle(writer_file),
            reader_wakers: Arc::clone(&reader_wakers),
            path: temp_path.clone(),
            // Writers keep the temp file alive: sync writers are opened
            // by path from spawned extraction tasks, which may not run
            // until after the owning ProgressiveCache (and any reader
            // handed out) has been dropped.
            _temp_file_handle: Arc::clone(&handle),
        };

        Ok((
            ProgressiveCache {
                state_rx: rx,
                temp_path,
                _temp_file_handle: handle,
                total_size,
                reader_wakers,
                next_reader_id: Arc::new(AtomicU64::new(1)),
            },
            writer,
        ))
    }

    #[expect(
        clippy::used_underscore_binding,
        reason = "_temp_file_handle is cloned precisely so the reader keeps the temp file alive"
    )]
    pub(crate) async fn reader(&self) -> io::Result<ProgressiveReader> {
        let file = File::open(&self.temp_path).await?;
        let reader_id = self.next_reader_id.fetch_add(1, Ordering::SeqCst);
        Ok(ProgressiveReader {
            state_rx: self.state_rx.clone(),
            file,
            pos: 0,
            total_size: self.total_size,
            reader_wakers: Arc::clone(&self.reader_wakers),
            reader_id,
            // The reader keeps the temp file alive for exactly as long
            // as the reader itself can be polled.
            _temp_file_handle: Arc::clone(&self._temp_file_handle),
        })
    }
}

enum WriterState {
    Idle(std::fs::File),
    Writing(tokio::task::JoinHandle<(std::fs::File, io::Result<usize>)>),
    Flushing(tokio::task::JoinHandle<(std::fs::File, io::Result<()>)>),
    Poisoned,
}

pub(crate) struct CacheWriter {
    state_tx: watch::Sender<StateSnapshot>,
    // Managed blocking writes instead of `tokio::fs::File`: `tokio::fs::File`
    // returns `Ready(Ok(n))` after merely buffering bytes and spawning the
    // write, so publishing `written_bytes` from that result races the actual
    // file write and readers can observe a short file and mistake it for EOF.
    state: WriterState,
    reader_wakers: ReaderWakers,
    path: PathBuf, // kept for sync writer creation
    _temp_file_handle: Arc<NamedTempFile>,
}

impl CacheWriter {
    fn publish_written(&self, n: usize) {
        if n > 0 {
            self.state_tx.send_modify(|state| {
                state.written_bytes += u64::try_from(n).unwrap_or(u64::MAX);
            });
            wake_readers(&self.reader_wakers);
        }
    }

    fn poll_in_flight(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<Option<usize>>> {
        let current = std::mem::replace(&mut self.state, WriterState::Poisoned);
        match current {
            WriterState::Idle(file) => {
                self.state = WriterState::Idle(file);
                Poll::Ready(Ok(None))
            }
            WriterState::Writing(mut handle) => match Pin::new(&mut handle).poll(cx) {
                Poll::Pending => {
                    self.state = WriterState::Writing(handle);
                    Poll::Pending
                }
                Poll::Ready(Ok((file, res))) => {
                    self.state = WriterState::Idle(file);
                    let n = res?;
                    self.publish_written(n);
                    Poll::Ready(Ok(Some(n)))
                }
                Poll::Ready(Err(join_err)) => Poll::Ready(Err(io::Error::other(join_err))),
            },
            WriterState::Flushing(mut handle) => match Pin::new(&mut handle).poll(cx) {
                Poll::Pending => {
                    self.state = WriterState::Flushing(handle);
                    Poll::Pending
                }
                Poll::Ready(Ok((file, res))) => {
                    self.state = WriterState::Idle(file);
                    res?;
                    Poll::Ready(Ok(None))
                }
                Poll::Ready(Err(join_err)) => Poll::Ready(Err(io::Error::other(join_err))),
            },
            WriterState::Poisoned => {
                Poll::Ready(Err(io::Error::other("cache writer task is unavailable")))
            }
        }
    }
}

impl AsyncWrite for CacheWriter {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.poll_in_flight(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
            Poll::Ready(Ok(Some(n))) => return Poll::Ready(Ok(n)),
            Poll::Ready(Ok(None)) => {}
        }

        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }

        let WriterState::Idle(mut file) = std::mem::replace(&mut self.state, WriterState::Poisoned)
        else {
            return Poll::Ready(Err(io::Error::other("cache writer task is unavailable")));
        };
        let data = buf.to_vec();
        let handle = tokio::task::spawn_blocking(move || {
            let res = file.write(&data);
            (file, res)
        });
        self.state = WriterState::Writing(handle);

        match self.poll_in_flight(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => Poll::Ready(Err(error)),
            Poll::Ready(Ok(Some(n))) => Poll::Ready(Ok(n)),
            Poll::Ready(Ok(None)) => Poll::Ready(Err(io::Error::other(
                "cache writer finished without result",
            ))),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.poll_in_flight(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
            Poll::Ready(Ok(Some(_) | None)) => {}
        }

        let WriterState::Idle(mut file) = std::mem::replace(&mut self.state, WriterState::Poisoned)
        else {
            return Poll::Ready(Err(io::Error::other("cache writer task is unavailable")));
        };
        let handle = tokio::task::spawn_blocking(move || {
            let res = file.flush();
            (file, res)
        });
        self.state = WriterState::Flushing(handle);

        match self.poll_in_flight(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => Poll::Ready(Err(error)),
            Poll::Ready(Ok(Some(_) | None)) => Poll::Ready(Ok(())),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(cx)
    }
}

impl CacheWriter {
    pub(crate) fn finish(&self) {
        self.state_tx.send_modify(|state| {
            state.is_complete = true;
        });
        wake_readers(&self.reader_wakers);
    }

    pub(crate) fn set_error(&self, err: String) {
        self.state_tx.send_modify(|state| {
            state.error = Some(err);
            state.is_complete = true;
        });
        wake_readers(&self.reader_wakers);
    }

    /// Create a synchronous writer that shares the same state.
    /// Useful for legacy/sync libraries like 7z or unrar.
    #[expect(
        clippy::used_underscore_binding,
        reason = "_temp_file_handle is cloned precisely so the sync writer keeps the temp file alive"
    )]
    pub(crate) fn try_clone_sync(&self) -> io::Result<SyncCacheWriter> {
        let file = std::fs::OpenOptions::new().write(true).open(&self.path)?;

        Ok(SyncCacheWriter {
            state_tx: self.state_tx.clone(),
            file,
            reader_wakers: Arc::clone(&self.reader_wakers),
            _temp_file_handle: Arc::clone(&self._temp_file_handle),
        })
    }
}

/// A synchronous writer that updates the Async Cache state
pub(crate) struct SyncCacheWriter {
    state_tx: watch::Sender<StateSnapshot>,
    file: std::fs::File,
    reader_wakers: ReaderWakers,
    _temp_file_handle: Arc<NamedTempFile>,
}

impl SyncCacheWriter {
    pub(crate) fn finish(&self) {
        self.state_tx.send_modify(|state| {
            state.is_complete = true;
        });
        wake_readers(&self.reader_wakers);
    }

    pub(crate) fn set_error(&self, err: String) {
        self.state_tx.send_modify(|state| {
            state.error = Some(err);
            state.is_complete = true;
        });
        wake_readers(&self.reader_wakers);
    }
}

impl std::io::Write for SyncCacheWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.file.write(buf)?;
        if n > 0 {
            self.state_tx.send_modify(|state| {
                state.written_bytes += u64::try_from(n).unwrap_or(u64::MAX);
            });
            wake_readers(&self.reader_wakers);
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

pub(crate) struct ProgressiveReader {
    state_rx: watch::Receiver<StateSnapshot>,
    file: File,
    pos: u64,
    total_size: Option<u64>,
    reader_wakers: ReaderWakers,
    reader_id: u64,
    _temp_file_handle: Arc<NamedTempFile>,
}

impl Drop for ProgressiveReader {
    fn drop(&mut self) {
        self.reader_wakers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|(id, _)| *id != self.reader_id);
    }
}

impl AsyncRead for ProgressiveReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        loop {
            // 1. Snapshot state
            let current_state = self.state_rx.borrow().clone();

            // Check errors
            if let Some(err) = current_state.error {
                return Poll::Ready(Err(io::Error::other(err)));
            }

            // Check if data available
            if self.pos < current_state.written_bytes {
                let available = current_state.written_bytes - self.pos;
                let needed = buf
                    .remaining()
                    .min(usize::try_from(available).unwrap_or(usize::MAX));

                if needed == 0 && buf.remaining() == 0 {
                    return Poll::Ready(Ok(()));
                }

                // Read into a scratch buffer bounded by `needed`,
                // then copy the filled bytes into the caller's
                // buffer: the file must never be polled with a
                // borrowed view of the caller's uninitialized
                // capacity beyond what this read actually filled.
                let mut scratch = vec![0u8; needed];
                let mut scratch_buf = tokio::io::ReadBuf::new(&mut scratch);
                let poll = Pin::new(&mut self.file).poll_read(cx, &mut scratch_buf);

                match poll {
                    Poll::Ready(Ok(())) => {
                        let bytes_read = scratch_buf.filled().len();
                        if bytes_read == 0 && needed > 0 {
                            // Should theoretically not happen if written_bytes > pos
                            // But could happen if seek pointer is messed up?
                            // Or filesystem lag? Fall through to wait.
                        } else {
                            buf.put_slice(scratch_buf.filled());
                            self.pos += u64::try_from(bytes_read).unwrap_or(u64::MAX);
                            return Poll::Ready(Ok(()));
                        }
                    }
                    Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                    Poll::Pending => return Poll::Pending,
                }
            }

            // No data or read returned 0 despite claiming data availability
            if current_state.is_complete {
                return Poll::Ready(Ok(()));
            }

            // Nothing to read yet: register the waker, then re-check
            // the snapshot. A writer that updated state between the
            // first snapshot and registration is caught by the
            // re-check; a writer that updates after registration
            // drains and wakes this slot. Either way the wakeup
            // cannot be lost.
            {
                let mut slot = self
                    .reader_wakers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                match slot.iter_mut().find(|(id, _)| *id == self.reader_id) {
                    Some(entry) => entry.1.clone_from(cx.waker()),
                    None => slot.push((self.reader_id, cx.waker().clone())),
                }
            }
            let rechecked = self.state_rx.borrow().clone();
            if rechecked.written_bytes != current_state.written_bytes
                || rechecked.is_complete != current_state.is_complete
                || rechecked.error.is_some() != current_state.error.is_some()
            {
                continue;
            }
            return Poll::Pending;
        }
    }
}

impl AsyncSeek for ProgressiveReader {
    fn start_seek(mut self: Pin<&mut Self>, position: io::SeekFrom) -> io::Result<()> {
        let pos = match position {
            io::SeekFrom::Start(p) => p,
            io::SeekFrom::End(p) => {
                if let Some(total) = self.total_size {
                    total.checked_add_signed(p).ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, "Negative seek")
                    })?
                } else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "SeekFrom::End requires known total size",
                    ));
                }
            }
            io::SeekFrom::Current(p) => self
                .pos
                .checked_add_signed(p)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Negative seek"))?,
        };

        Pin::new(&mut self.file).start_seek(io::SeekFrom::Start(pos))
    }

    fn poll_complete(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<u64>> {
        let poll = Pin::new(&mut self.file).poll_complete(cx);
        if let Poll::Ready(Ok(new_pos)) = poll {
            self.pos = new_pos;
        }
        poll
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

    #[tokio::test]
    async fn written_bytes_are_readable_before_finish() {
        let (cache, mut writer) = ProgressiveCache::new(Some(11)).expect("cache");
        writer.write_all(b"hello").await.expect("write");

        let mut reader = cache.reader().await.expect("reader");
        let mut first = [0u8; 5];
        tokio::time::timeout(Duration::from_secs(2), reader.read_exact(&mut first))
            .await
            .expect("read written must not hang")
            .expect("read written");
        assert_eq!(&first, b"hello");

        writer.write_all(b" world").await.expect("write more");
        writer.finish();
        let mut rest = Vec::new();
        tokio::time::timeout(Duration::from_secs(2), reader.read_to_end(&mut rest))
            .await
            .expect("read rest must not hang")
            .expect("read rest");
        assert_eq!(rest, b" world");
    }

    #[tokio::test]
    async fn pending_read_wakes_when_writer_writes() {
        let (cache, mut writer) = ProgressiveCache::new(Some(5)).expect("cache");
        let mut reader = cache.reader().await.expect("reader");
        let read_task = tokio::spawn(async move {
            let mut buf = [0u8; 5];
            reader.read_exact(&mut buf).await.map(|_| buf)
        });

        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!read_task.is_finished(), "read must wait for written bytes");

        writer.write_all(b"hello").await.expect("write");
        let buf = tokio::time::timeout(Duration::from_secs(2), read_task)
            .await
            .expect("read must wake after write")
            .expect("read task")
            .expect("read succeeds");
        assert_eq!(&buf, b"hello");
    }

    #[tokio::test]
    async fn pending_read_wakes_with_error_when_writer_fails() {
        let (cache, writer) = ProgressiveCache::new(Some(16)).expect("cache");
        let mut reader = cache.reader().await.expect("reader");
        let read_task = tokio::spawn(async move {
            let mut buf = [0u8; 4];
            reader.read(&mut buf).await
        });

        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!read_task.is_finished());

        writer.set_error("extractor exploded".to_string());
        let result = tokio::time::timeout(Duration::from_secs(2), read_task)
            .await
            .expect("read must wake after the error")
            .expect("read task");
        let err = result.expect_err("reader must surface the writer error");
        assert!(err.to_string().contains("extractor exploded"), "{err}");
    }

    #[tokio::test]
    async fn pending_read_wakes_with_eof_when_writer_finishes_early() {
        let (cache, mut writer) = ProgressiveCache::new(Some(5)).expect("cache");
        writer.write_all(b"abc").await.expect("write");
        let mut reader = cache.reader().await.expect("reader");
        let read_task = tokio::spawn(async move {
            let mut buf = [0u8; 5];
            reader.read_exact(&mut buf).await
        });

        tokio::time::sleep(Duration::from_millis(50)).await;
        writer.finish();
        let result = tokio::time::timeout(Duration::from_secs(2), read_task)
            .await
            .expect("read must wake at EOF")
            .expect("read task");
        assert_eq!(
            result.expect_err("short read at EOF must fail").kind(),
            io::ErrorKind::UnexpectedEof
        );
    }

    #[tokio::test]
    async fn repeated_pending_polls_keep_one_waker_and_drop_removes_it() {
        use std::{
            pin::Pin,
            sync::{
                Arc,
                atomic::{AtomicUsize, Ordering},
            },
            task::Wake,
        };
        use tokio::io::AsyncRead as _;

        struct CountingWaker(Arc<AtomicUsize>);

        impl Wake for CountingWaker {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let (cache, mut writer) = ProgressiveCache::new(Some(6)).expect("cache");
        let mut reader = cache.reader().await.expect("reader");
        let wake_total = Arc::new(AtomicUsize::new(0));
        let waker = Waker::from(Arc::new(CountingWaker(Arc::clone(&wake_total))));
        let mut cx = Context::from_waker(&waker);

        // Poll the same pending reader repeatedly, as a stalled
        // extraction with a retrying consumer would.
        for _ in 0..5 {
            let mut buf = [0u8; 4];
            let mut read_buf = tokio::io::ReadBuf::new(&mut buf);
            assert!(matches!(
                Pin::new(&mut reader).poll_read(&mut cx, &mut read_buf),
                Poll::Pending
            ));
        }

        writer.write_all(b"hello").await.expect("write");
        assert_eq!(
            wake_total.load(Ordering::SeqCst),
            1,
            "one reader must be woken once per write, not once per poll"
        );

        // Drain the written bytes, poll pending again, then drop the
        // reader: a later write must not wake the dropped reader.
        let mut drained = [0u8; 5];
        reader.read_exact(&mut drained).await.expect("drain");
        let mut buf = [0u8; 4];
        let mut read_buf = tokio::io::ReadBuf::new(&mut buf);
        assert!(matches!(
            Pin::new(&mut reader).poll_read(&mut cx, &mut read_buf),
            Poll::Pending
        ));
        drop(reader);

        writer.write_all(b"!").await.expect("write after drop");
        assert_eq!(
            wake_total.load(Ordering::SeqCst),
            1,
            "a dropped reader's waker must be removed, not woken"
        );
    }

    #[tokio::test]
    async fn finish_makes_reads_hit_eof() {
        let (cache, mut writer) = ProgressiveCache::new(Some(3)).expect("cache");
        writer.write_all(b"abc").await.expect("write");
        writer.finish();

        let mut reader = cache.reader().await.expect("reader");
        let mut buf = Vec::new();
        let read = tokio::time::timeout(Duration::from_secs(2), reader.read_to_end(&mut buf))
            .await
            .expect("finished cache must reach EOF, not hang");
        read.expect("read to end");
        assert_eq!(buf, b"abc");
        assert_eq!(reader.read(&mut [0u8; 4]).await.expect("read at EOF"), 0);
    }

    #[tokio::test]
    async fn writer_error_propagates_to_reader() {
        let (cache, writer) = ProgressiveCache::new(Some(16)).expect("cache");
        writer.set_error("extractor exploded".to_string());

        let mut reader = cache.reader().await.expect("reader");
        let result = tokio::time::timeout(Duration::from_secs(2), reader.read(&mut [0u8; 4]))
            .await
            .expect("errored cache must fail fast, not hang");
        let err = result.expect_err("reader must surface the writer error");
        assert!(err.to_string().contains("extractor exploded"), "{err}");
    }

    #[tokio::test]
    async fn sync_writer_bytes_are_readable() {
        use std::io::Write as _;

        let (cache, writer) = ProgressiveCache::new(Some(5)).expect("cache");
        let mut sync_writer = writer.try_clone_sync().expect("sync writer");
        sync_writer.write_all(b"sync!").expect("sync write");
        writer.finish();

        let mut reader = cache.reader().await.expect("reader");
        let mut buf = Vec::new();
        tokio::time::timeout(Duration::from_secs(2), reader.read_to_end(&mut buf))
            .await
            .expect("sync read must not hang")
            .expect("read");
        assert_eq!(buf, b"sync!");
    }

    #[tokio::test]
    async fn seek_end_requires_a_known_total_size() {
        let (cache, _writer) = ProgressiveCache::new(None).expect("cache");
        let mut reader = cache.reader().await.expect("reader");

        let err = reader
            .seek(io::SeekFrom::End(0))
            .await
            .expect_err("SeekFrom::End without total size must fail");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[tokio::test]
    async fn seek_bounds_are_checked_and_seek_back_reads_again() {
        let (cache, mut writer) = ProgressiveCache::new(Some(20)).expect("cache");
        writer.write_all(b"0123456789").await.expect("write");
        writer.finish();

        let mut reader = cache.reader().await.expect("reader");
        assert_eq!(
            reader.seek(io::SeekFrom::End(-5)).await.expect("seek end"),
            15
        );
        assert_eq!(
            reader
                .seek(io::SeekFrom::End(-25))
                .await
                .expect_err("seek before start must fail")
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            reader
                .seek(io::SeekFrom::Current(-999))
                .await
                .expect_err("relative seek before start must fail")
                .kind(),
            io::ErrorKind::InvalidInput
        );

        assert_eq!(
            reader
                .seek(io::SeekFrom::Start(5))
                .await
                .expect("seek back"),
            5
        );
        let mut buf = [0u8; 5];
        tokio::time::timeout(Duration::from_secs(2), reader.read_exact(&mut buf))
            .await
            .expect("re-read must not hang")
            .expect("re-read");
        assert_eq!(&buf, b"56789");
    }
}
