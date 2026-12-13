use super::{
    error::{UpdateError, UpdateErrorKind},
    github::GitHubAsset,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::Path};
use tokio::io::AsyncWriteExt;

pub(crate) const SERVER_WINDOWS_ASSET_NAME: &str = "stream-server-windows-amd64.exe";
pub(crate) const STREMIO_RUNTIME_WINDOWS_ASSET_NAME: &str = "stremio-runtime-windows-amd64.exe";
pub(crate) const UPDATER_WINDOWS_ASSET_NAME: &str = "stream-server-updater-windows-amd64.exe";
pub(crate) const CHECKSUMS_ASSET_NAME: &str = "SHA256SUMS.txt";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReleaseAssetInfo {
    pub name: String,
    pub download_url: String,
    pub size: u64,
}

impl From<&GitHubAsset> for ReleaseAssetInfo {
    fn from(asset: &GitHubAsset) -> Self {
        Self {
            name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            size: asset.size,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RequiredAssets {
    pub server: ReleaseAssetInfo,
    pub runtime: ReleaseAssetInfo,
    pub updater: ReleaseAssetInfo,
    pub checksums: ReleaseAssetInfo,
    pub msi: Option<ReleaseAssetInfo>,
}

pub(crate) fn select_required_assets(
    assets: &[GitHubAsset],
) -> Result<RequiredAssets, UpdateError> {
    let server = find_asset(assets, SERVER_WINDOWS_ASSET_NAME)?;
    let runtime = find_asset(assets, STREMIO_RUNTIME_WINDOWS_ASSET_NAME)?;
    let updater = find_asset(assets, UPDATER_WINDOWS_ASSET_NAME)?;
    let checksums = find_asset(assets, CHECKSUMS_ASSET_NAME)?;
    let msi = assets
        .iter()
        .find(|asset| asset.name.to_ascii_lowercase().ends_with(".msi"))
        .map(ReleaseAssetInfo::from);

    Ok(RequiredAssets {
        server,
        runtime,
        updater,
        checksums,
        msi,
    })
}

fn find_asset(assets: &[GitHubAsset], name: &str) -> Result<ReleaseAssetInfo, UpdateError> {
    assets
        .iter()
        .find(|asset| asset.name == name)
        .map(ReleaseAssetInfo::from)
        .ok_or_else(|| {
            UpdateError::invalid_release(format!("release is missing required asset {name}"))
        })
}

pub(crate) fn parse_sha256sums(text: &str) -> HashMap<String, String> {
    let mut checksums = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        // BSD style: `SHA256(name)= hash` or `SHA256 (name) = hash`.
        if let Some(rest) = line.strip_prefix("SHA256") {
            if let Some((left, hash)) = rest.split_once('=')
                && let Some(name) = left
                    .trim()
                    .strip_prefix('(')
                    .and_then(|name| name.strip_suffix(')'))
                && is_sha256(hash.trim())
            {
                checksums.insert(name.to_string(), hash.trim().to_ascii_lowercase());
            }
            continue;
        }

        // Coreutils style: the hash is separated from the name by
        // whitespace; binary mode marks the name with a leading '*'.
        let Some(separator) = line.find(char::is_whitespace) else {
            continue;
        };
        let hash = &line[..separator];
        let name = line[separator..].trim().trim_start_matches('*').trim();
        if is_sha256(hash) && !name.is_empty() {
            checksums.insert(name.to_string(), hash.to_ascii_lowercase());
        }
    }
    checksums
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(crate) async fn fetch_checksum_text(
    client: &reqwest::Client,
    asset: &ReleaseAssetInfo,
) -> Result<String, UpdateError> {
    let text = client
        .get(&asset.download_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    Ok(text)
}

pub(crate) async fn download_asset(
    client: &reqwest::Client,
    asset: &ReleaseAssetInfo,
    dest: &Path,
) -> Result<(), UpdateError> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let response = client
        .get(&asset.download_url)
        .send()
        .await?
        .error_for_status()?;

    // Enforce the declared release size (when the release provides one):
    // a lying or compromised origin must not fill the disk before the
    // checksum check ever runs.
    if asset.size > 0
        && let Some(content_length) = response.content_length()
        && content_length > asset.size
    {
        return Err(UpdateError::new(
            UpdateErrorKind::InvalidRelease,
            format!(
                "asset {} declares {} bytes but upstream sent {}",
                asset.name, asset.size, content_length
            ),
        ));
    }

    let result = async {
        let mut stream = response.bytes_stream();
        let mut file = tokio::fs::File::create(dest).await?;
        let mut written: u64 = 0;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            written = written.saturating_add(u64::try_from(chunk.len()).unwrap_or(u64::MAX));
            if asset.size > 0 && written > asset.size {
                return Err(UpdateError::new(
                    UpdateErrorKind::InvalidRelease,
                    format!(
                        "asset {} exceeded its declared size of {} bytes",
                        asset.name, asset.size
                    ),
                ));
            }
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        Ok(())
    }
    .await;

    if result.is_err() {
        // Never leave a partial download behind at the destination.
        let _ = tokio::fs::remove_file(dest).await;
    }
    result
}

pub(crate) async fn sha256_file(path: &Path) -> Result<String, UpdateError> {
    let data = tokio::fs::read(path).await?;
    let digest = Sha256::digest(&data);
    Ok(hex::encode(digest))
}

pub(crate) async fn verify_file_checksum(
    asset: &ReleaseAssetInfo,
    path: &Path,
    checksums: &HashMap<String, String>,
) -> Result<String, UpdateError> {
    let expected = checksums.get(&asset.name).ok_or_else(|| {
        UpdateError::new(
            UpdateErrorKind::InvalidRelease,
            format!("checksum file does not contain {}", asset.name),
        )
    })?;
    let actual = sha256_file(path).await?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(UpdateError::new(
            UpdateErrorKind::InvalidRelease,
            format!(
                "checksum mismatch for {}: expected {}, got {}",
                asset.name, expected, actual
            ),
        ));
    }
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gh_asset(name: &str) -> GitHubAsset {
        GitHubAsset {
            name: name.to_string(),
            browser_download_url: format!("https://example.test/{name}"),
            size: 1,
        }
    }

    #[test]
    fn asset_selector_requires_all_windows_assets() {
        let assets = vec![
            gh_asset(SERVER_WINDOWS_ASSET_NAME),
            gh_asset(STREMIO_RUNTIME_WINDOWS_ASSET_NAME),
            gh_asset(CHECKSUMS_ASSET_NAME),
        ];

        let err = select_required_assets(&assets).unwrap_err();
        assert!(err.to_string().contains(UPDATER_WINDOWS_ASSET_NAME));
    }

    #[test]
    fn parses_sha256sum_file() {
        let hash = "a".repeat(64);
        let text = format!("{hash}  {SERVER_WINDOWS_ASSET_NAME}\n");
        let parsed = parse_sha256sums(&text);
        assert_eq!(
            parsed.get(SERVER_WINDOWS_ASSET_NAME),
            Some(&hash.to_ascii_lowercase())
        );
    }

    #[test]
    fn sha256sums_accept_coreutils_separators_and_uppercase_hashes() {
        // `sha256sum` separates hash and name with a space plus a mode
        // char (' ' for text, '*' for binary); hand-written release
        // scripts often emit a single space. Blank lines, comments and
        // malformed lines must not poison the usable entries.
        let text = format!(
            "# generated release checksums\n\
             \n\
             {} {}\n\
             {} *{}\n\
             not-a-hash  {}\n",
            "A".repeat(64),
            SERVER_WINDOWS_ASSET_NAME,
            "b".repeat(64),
            STREMIO_RUNTIME_WINDOWS_ASSET_NAME,
            UPDATER_WINDOWS_ASSET_NAME,
        );

        let parsed = parse_sha256sums(&text);

        assert_eq!(parsed.get(SERVER_WINDOWS_ASSET_NAME), Some(&"a".repeat(64)));
        assert_eq!(
            parsed.get(STREMIO_RUNTIME_WINDOWS_ASSET_NAME),
            Some(&"b".repeat(64))
        );
        assert!(!parsed.contains_key(UPDATER_WINDOWS_ASSET_NAME));
    }

    #[tokio::test]
    async fn hash_mismatch_is_rejected() {
        let root =
            std::env::temp_dir().join(format!("stream-server-assets-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join(SERVER_WINDOWS_ASSET_NAME);
        std::fs::write(&path, b"not-the-release-asset").unwrap();

        let asset = ReleaseAssetInfo {
            name: SERVER_WINDOWS_ASSET_NAME.to_string(),
            download_url: "https://example.test/server.exe".to_string(),
            size: 1,
        };
        let mut checksums = HashMap::new();
        checksums.insert(SERVER_WINDOWS_ASSET_NAME.to_string(), "b".repeat(64));

        let err = verify_file_checksum(&asset, &path, &checksums)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("checksum mismatch"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
