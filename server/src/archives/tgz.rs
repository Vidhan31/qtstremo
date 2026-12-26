use super::{ArchiveEntry, ArchiveReader, AsyncSeekableReader, cache::ProgressiveCache};
use anyhow::{Result, anyhow};
use std::path::PathBuf;

use flate2::read::GzDecoder;

pub(crate) struct TgzHandler {
    path: PathBuf,
}

impl TgzHandler {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

#[async_trait::async_trait]
impl ArchiveReader for TgzHandler {
    async fn list_files(&self) -> Result<Vec<ArchiveEntry>> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let file = std::fs::File::open(&path)?;
            let tar = GzDecoder::new(file);
            let mut archive = tar::Archive::new(tar);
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
        // TGZ entries require decompression from the start, so stream the selected entry into a progressive cache.

        let path_clone = self.path.clone();
        let target_path = path.to_string();

        let (cache, writer) = ProgressiveCache::new(None)?;

        std::thread::spawn(move || {
            let res = (|| -> Result<()> {
                let file = std::fs::File::open(&path_clone)?;
                let tar = GzDecoder::new(file);
                let mut archive = tar::Archive::new(tar);

                let mut found = false;

                let mut sync_writer = writer
                    .try_clone_sync()
                    .map_err(|e| anyhow!("Failed to clone writer: {e}"))?;

                for entry in archive.entries()? {
                    let mut entry = entry?;
                    if entry.path()?.to_string_lossy() == target_path {
                        found = true;
                        std::io::copy(&mut entry, &mut sync_writer)?;
                        break;
                    }
                }

                if !found {
                    return Err(anyhow!("File not found in TGZ"));
                }
                Ok(())
            })();

            if let Err(e) = res {
                writer.set_error(e.to_string());
            } else {
                writer.finish();
            }
        });

        Ok(Box::new(cache.reader().await?))
    }
}
