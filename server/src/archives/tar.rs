use super::{ArchiveEntry, ArchiveReader, AsyncSeekableReader};
use anyhow::{Result, anyhow};
use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::fs::File;
use tokio::io::{AsyncRead, AsyncSeek, AsyncSeekExt};

pub(crate) struct TarHandler {
    path: PathBuf,
}

impl TarHandler {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

#[async_trait::async_trait]
impl ArchiveReader for TarHandler {
    async fn list_files(&self) -> Result<Vec<ArchiveEntry>> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let file = std::fs::File::open(&path)?;
            let mut archive = tar::Archive::new(file);
            let mut entries = Vec::new();

            for file in archive.entries()? {
                let file = file?;
                entries.push(ArchiveEntry {
                    path: file.path()?.to_string_lossy().to_string(),
                    size: file.size(),
                    is_dir: file.header().entry_type().is_dir(),
                });
            }
            Ok(entries)
        })
        .await?
    }

    async fn open_file(&self, path: &str) -> Result<Box<dyn AsyncSeekableReader>> {
        // For TAR, we need to find the offset and size.
        // We can't jump directly without index.
        // Linear scan is needed (unfortunately, typical for TAR).
        // Optimization: Cache index? For now, scan.

        let path_clone = self.path.clone();
        let target_path = path.to_string();

        // Use spawn_blocking to scan because `tar` crate is sync
        let (offset, size) = tokio::task::spawn_blocking(move || -> Result<(u64, u64)> {
            let file = std::fs::File::open(&path_clone)?;
            let mut archive = tar::Archive::new(file);
            for file in archive.entries()? {
                let file = file?;
                if file.path()?.to_string_lossy() == target_path {
                    return Ok((file.raw_file_position(), file.size()));
                }
            }
            Err(anyhow!("File not found in TAR archive"))
        })
        .await??;

        let slice = AsyncRawFileSlice::new(self.path.clone(), offset, size).await?;
        Ok(Box::new(slice))
    }
}

pub(crate) struct AsyncRawFileSlice {
    file: File,
    offset: u64,
    size: u64,
    pos: u64,
}

impl AsyncRawFileSlice {
    pub(crate) async fn new(path: PathBuf, offset: u64, size: u64) -> Result<Self> {
        let mut file = File::open(path).await?;
        file.seek(tokio::io::SeekFrom::Start(offset)).await?;
        Ok(Self {
            file,
            offset,
            size,
            pos: 0,
        })
    }
}

impl AsyncRead for AsyncRawFileSlice {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.pos >= self.size {
            return Poll::Ready(Ok(()));
        }

        let remaining = usize::try_from(self.size - self.pos).unwrap_or(usize::MAX);
        let want = buf.remaining().min(remaining);

        if want == 0 {
            return Poll::Ready(Ok(()));
        }

        let mut sub_buf = buf.take(want);
        match Pin::new(&mut self.file).poll_read(cx, &mut sub_buf) {
            Poll::Ready(Ok(())) => {
                let n = sub_buf.filled().len();
                let initialized = sub_buf.initialized().len();
                // SAFETY: `sub_buf` wraps `buf`'s unfilled region, so bytes up
                // to `initialized` were initialized by `self.file.poll_read`.
                unsafe {
                    buf.assume_init(initialized);
                }
                buf.advance(n);
                self.pos += u64::try_from(n).unwrap_or(u64::MAX);
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl AsyncSeek for AsyncRawFileSlice {
    fn start_seek(mut self: Pin<&mut Self>, position: std::io::SeekFrom) -> std::io::Result<()> {
        let new_pos = match position {
            std::io::SeekFrom::Start(p) => p,
            std::io::SeekFrom::End(p) => self.size.checked_add_signed(p).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "Negative seek")
            })?,
            std::io::SeekFrom::Current(p) => self.pos.checked_add_signed(p).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "Negative seek")
            })?,
        };

        let target = self.offset.checked_add(new_pos).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek target overflow")
        })?;
        match Pin::new(&mut self.file).start_seek(std::io::SeekFrom::Start(target)) {
            Ok(()) => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn poll_complete(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<u64>> {
        match Pin::new(&mut self.file).poll_complete(cx) {
            Poll::Ready(Ok(actual_abs_pos)) => {
                // actual_abs_pos is relative to physical file start.
                // We map back to slice relative.
                if actual_abs_pos < self.offset {
                    // This creates a weird state, but ok.
                    self.pos = 0;
                } else {
                    self.pos = actual_abs_pos - self.offset;
                }
                Poll::Ready(Ok(self.pos))
            }
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AsyncRawFileSlice;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn raw_file_slice_commits_filled_bytes_to_caller_buffer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("slice.bin");
        let mut file = tokio::fs::File::create(&path).await.expect("create file");
        file.write_all(b"0123456789abcdef")
            .await
            .expect("write data");
        file.flush().await.expect("flush data");
        drop(file);

        let mut slice = AsyncRawFileSlice::new(path, 4, 6)
            .await
            .expect("open slice");
        let mut out = Vec::new();
        slice.read_to_end(&mut out).await.expect("read slice");
        assert_eq!(out, b"456789");
    }
}
