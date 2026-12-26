use super::{
    ArchiveEntry, ArchiveReader, AsyncSeekableReader, CacheConfig, cache::ProgressiveCache,
};
use anyhow::{Result, anyhow};
use async_sevenz::SevenZ;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

pub(crate) struct SevenZHandler {
    path: Option<PathBuf>,
    _reader: Arc<Mutex<Option<Box<dyn AsyncSeekableReader>>>>,
    cache_config: CacheConfig,
}

impl SevenZHandler {
    #[expect(
        dead_code,
        reason = "Convenience constructor retained for default cache config"
    )]
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path: Some(path),
            _reader: Arc::new(Mutex::new(None)),
            cache_config: CacheConfig::default(),
        }
    }

    pub(crate) fn new_with_config(path: PathBuf, cache_config: CacheConfig) -> Self {
        Self {
            path: Some(path),
            _reader: Arc::new(Mutex::new(None)),
            cache_config,
        }
    }

    pub(crate) fn new_with_reader(reader: Box<dyn AsyncSeekableReader>) -> Self {
        Self {
            path: None,
            _reader: Arc::new(Mutex::new(Some(reader))),
            cache_config: CacheConfig::default(),
        }
    }
}

#[async_trait::async_trait]
impl ArchiveReader for SevenZHandler {
    async fn list_files(&self) -> Result<Vec<ArchiveEntry>> {
        let mut archive = if let Some(path) = &self.path {
            let file = tokio::fs::File::open(path).await?;
            SevenZ::open(file)
                .await
                .map_err(|e| anyhow!("Failed to open 7z: {e}"))?
        } else {
            return Err(anyhow!(
                "Listing files from generic stream not supported yet"
            ));
        };

        let entries = archive
            .entries()
            .await
            .map_err(|e| anyhow!("Failed to list entries: {e}"))?;

        Ok(entries
            .into_iter()
            .map(|e| ArchiveEntry {
                path: e.name,
                size: e.size,
                is_dir: e.is_dir,
            })
            .collect())
    }

    async fn open_file(&self, path: &str) -> Result<Box<dyn AsyncSeekableReader>> {
        let path_string = path.to_string();

        if let Some(p) = &self.path {
            let archive_path = p.clone();

            let file = tokio::fs::File::open(&archive_path).await?;
            let mut archive = SevenZ::open(file)
                .await
                .map_err(|e| anyhow!("Failed to open 7z: {e}"))?;

            let index = archive
                .get_entry_index(&path_string)
                .await
                .map_err(|e| anyhow!("Failed to find file: {e}"))?;
            let idx = index.ok_or_else(|| anyhow!("File not found in archive: {path_string}"))?;
            let file_size = archive
                .get_entry_size(idx)
                .await
                .map_err(|e| anyhow!("Failed to get file size: {e}"))?;

            let cache_dir = self.cache_config.get_dir_or_temp();
            let (cache, writer) = ProgressiveCache::new_in_dir(&cache_dir, Some(file_size))?;

            // Create both sync writers before spawning so the task can
            // report every failure mode — including archive-open errors
            // (e.g. corrupt local headers) that happen before extract
            // is reached — through the cache state instead of leaving
            // the reader pending forever.
            let extract_writer = writer
                .try_clone_sync()
                .map_err(|e| anyhow!("Clone failed: {e}"))?;
            let controller = writer
                .try_clone_sync()
                .map_err(|e| anyhow!("Clone failed: {e}"))?;

            tokio::spawn(async move {
                let res: Result<()> = async {
                    // The metadata pass consumed its reader.
                    let file = tokio::fs::File::open(&archive_path).await?;
                    let mut archive = SevenZ::open(file)
                        .await
                        .map_err(|e| anyhow!("Failed to open 7z: {e}"))?;

                    archive
                        .extract(idx, extract_writer)
                        .await
                        .map_err(|e| anyhow!("Failed to extract file: {e}"))
                }
                .await;

                match res {
                    Ok(()) => controller.finish(),
                    Err(e) => {
                        tracing::error!("7z extraction failed: {}", e);
                        controller.set_error(e.to_string());
                    }
                }
            });

            let reader = cache.reader().await?;
            Ok(Box::new(reader))
        } else {
            Err(anyhow!("Streaming 7z from remote source not supported yet"))
        }
    }
}
