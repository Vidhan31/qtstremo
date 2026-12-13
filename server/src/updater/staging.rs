use super::{
    assets::{
        ReleaseAssetInfo, download_asset, fetch_checksum_text, parse_sha256sums,
        verify_file_checksum,
    },
    error::{UpdateError, UpdateErrorKind},
    state::UpdateCandidate,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StagedAssetPaths {
    pub server: PathBuf,
    pub runtime: PathBuf,
    pub updater: PathBuf,
    pub checksums: PathBuf,
    pub msi: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StagedUpdate {
    pub version: String,
    pub tag: String,
    pub release_url: String,
    pub dir: PathBuf,
    pub assets: StagedAssetPaths,
    pub hashes: HashMap<String, String>,
}

pub(crate) async fn stage_update(
    client: &reqwest::Client,
    staging_root: PathBuf,
    candidate: &UpdateCandidate,
) -> Result<StagedUpdate, UpdateError> {
    let dir = staging_root.join(format!("v{}", candidate.version));
    if dir.exists() {
        tokio::fs::remove_dir_all(&dir).await?;
    }
    tokio::fs::create_dir_all(&dir).await?;

    let checksum_text = fetch_checksum_text(client, &candidate.assets.checksums).await?;
    let checksums = parse_sha256sums(&checksum_text);
    if checksums.is_empty() {
        return Err(UpdateError::new(
            UpdateErrorKind::InvalidRelease,
            "SHA256SUMS.txt did not contain any usable checksums",
        ));
    }

    let checksum_path = safe_asset_dest(&dir, &candidate.assets.checksums.name)?;
    tokio::fs::write(&checksum_path, checksum_text).await?;

    let server = download_and_verify(client, &dir, &candidate.assets.server, &checksums).await?;
    let runtime = download_and_verify(client, &dir, &candidate.assets.runtime, &checksums).await?;
    let updater = download_and_verify(client, &dir, &candidate.assets.updater, &checksums).await?;
    let msi = if let Some(msi) = &candidate.assets.msi {
        Some(download_and_verify(client, &dir, msi, &checksums).await?)
    } else {
        None
    };

    let staged = StagedUpdate {
        version: candidate.version.clone(),
        tag: candidate.tag.clone(),
        release_url: candidate.release_url.clone(),
        dir: dir.clone(),
        assets: StagedAssetPaths {
            server,
            runtime,
            updater,
            checksums: checksum_path,
            msi,
        },
        hashes: checksums,
    };
    let manifest = serde_json::to_string_pretty(&staged)
        .map_err(|err| UpdateError::new(UpdateErrorKind::Unexpected, err.to_string()))?;
    tokio::fs::write(dir.join("staged-update.json"), manifest).await?;

    Ok(staged)
}

/// Join an asset name onto the staging directory, refusing names with any
/// path separators or parent components. Asset names come from the release
/// metadata: a crafted `../../evil.msi` must never escape the staging dir
/// (the old plain `join` happily wrote outside it).
fn safe_asset_dest(dir: &std::path::Path, name: &str) -> Result<PathBuf, UpdateError> {
    let path = std::path::Path::new(name);
    match (path.file_name(), path.components().count()) {
        (Some(file_name), 1) => Ok(dir.join(file_name)),
        _ => Err(UpdateError::new(
            UpdateErrorKind::InvalidRelease,
            format!("refusing unsafe release asset name: {name}"),
        )),
    }
}

async fn download_and_verify(
    client: &reqwest::Client,
    dir: &std::path::Path,
    asset: &ReleaseAssetInfo,
    checksums: &HashMap<String, String>,
) -> Result<PathBuf, UpdateError> {
    let dest = safe_asset_dest(dir, &asset.name)?;
    download_asset(client, asset, &dest).await?;
    if let Err(err) = verify_file_checksum(asset, &dest, checksums).await {
        // Do not leave unverified bytes at the destination.
        let _ = tokio::fs::remove_file(&dest).await;
        return Err(err);
    }
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updater::assets::RequiredAssets;
    use sha2::{Digest, Sha256};
    use std::collections::HashMap as StdHashMap;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const SERVER_NAME: &str = "stream-server-windows-amd64.exe";
    const RUNTIME_NAME: &str = "stream-server-runtime-windows-amd64.exe";
    const UPDATER_NAME: &str = "stream-server-updater-windows-amd64.exe";

    fn sha256_hex(data: &[u8]) -> String {
        hex::encode(Sha256::digest(data))
    }

    fn spawn_upstream(
        listener: tokio::net::TcpListener,
        bodies: StdHashMap<String, Vec<u8>>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut request = [0_u8; 4096];
                let read = stream.read(&mut request).await.unwrap_or(0);
                let request_text = String::from_utf8_lossy(&request[..read]);
                let path = request_text
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_owned();
                let (status, body) = match bodies.get(&path) {
                    Some(body) => ("200 OK", body.clone()),
                    None => ("404 Not Found", b"missing".to_vec()),
                };
                let mut response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .into_bytes();
                response.extend_from_slice(&body);
                if stream.write_all(&response).await.is_err() {
                    break;
                }
            }
        })
    }

    async fn bind_upstream() -> (tokio::net::TcpListener, u16) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind upstream");
        let port = listener.local_addr().expect("upstream addr").port();
        (listener, port)
    }

    struct Fixture {
        candidate: UpdateCandidate,
        bodies: StdHashMap<String, Vec<u8>>,
        server_body: Vec<u8>,
        runtime_body: Vec<u8>,
    }

    /// Builds a candidate + upstream bodies for `port`. `tamper_runtime`
    /// serves different runtime bytes than the checksums describe;
    /// `declared_server_size` overrides the server asset's declared size.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Test fixture builder flags mirror the scenario knobs it sets"
    )]
    fn build_fixture(
        port: u16,
        msi_name: Option<&str>,
        declared_server_size: Option<u64>,
        tamper_runtime: bool,
    ) -> Fixture {
        let server_body = b"server-bytes".to_vec();
        let runtime_body = b"runtime-bytes".to_vec();
        let updater_body = b"updater-bytes".to_vec();
        let msi_body = b"msi-bytes".to_vec();
        let served_runtime = if tamper_runtime {
            // Same length as `runtime_body` (13 bytes) with different
            // content, so the declared-size check passes and only the
            // checksum verification can reject it.
            b"runtime-byteZ".to_vec()
        } else {
            runtime_body.clone()
        };

        let mut sums = format!(
            "{}  {SERVER_NAME}\n{}  {RUNTIME_NAME}\n{}  {UPDATER_NAME}\n",
            sha256_hex(&server_body),
            sha256_hex(&runtime_body),
            sha256_hex(&updater_body),
        );
        if let Some(name) = msi_name {
            use std::fmt::Write as _;
            writeln!(sums, "{}  {name}", sha256_hex(&msi_body)).expect("write to String");
        }

        let asset = |name: &str, path: &str, body: &[u8]| ReleaseAssetInfo {
            name: name.to_owned(),
            download_url: format!("http://127.0.0.1:{port}{path}"),
            size: u64::try_from(body.len()).expect("body len"),
        };
        let mut server_asset = asset(SERVER_NAME, "/server.bin", &server_body);
        if let Some(size) = declared_server_size {
            server_asset.size = size;
        }
        let candidate = UpdateCandidate {
            version: "9.9.9".to_owned(),
            tag: "v9.9.9".to_owned(),
            release_url: "http://example.invalid/release".to_owned(),
            prerelease: false,
            assets: RequiredAssets {
                server: server_asset,
                runtime: asset(RUNTIME_NAME, "/runtime.bin", &runtime_body),
                updater: asset(UPDATER_NAME, "/updater.bin", &updater_body),
                checksums: asset("SHA256SUMS.txt", "/SHA256SUMS.txt", sums.as_bytes()),
                msi: msi_name.map(|name| asset(name, "/evil.msi", &msi_body)),
            },
        };

        let mut bodies = StdHashMap::new();
        bodies.insert("/server.bin".to_owned(), server_body.clone());
        bodies.insert("/runtime.bin".to_owned(), served_runtime);
        bodies.insert("/updater.bin".to_owned(), updater_body);
        bodies.insert("/SHA256SUMS.txt".to_owned(), sums.into_bytes());
        if msi_name.is_some() {
            bodies.insert("/evil.msi".to_owned(), msi_body);
        }

        Fixture {
            candidate,
            bodies,
            server_body,
            runtime_body,
        }
    }

    #[tokio::test]
    async fn stage_update_happy_path_writes_verified_assets() {
        let root = tempfile::tempdir().expect("temp root");
        let (listener, port) = bind_upstream().await;
        let fixture = build_fixture(port, None, None, false);
        let server = spawn_upstream(listener, fixture.bodies.clone());

        let staged = stage_update(
            &reqwest::Client::new(),
            root.path().join("staging"),
            &fixture.candidate,
        )
        .await
        .expect("staging succeeds");
        assert_eq!(staged.version, "9.9.9");
        assert_eq!(
            tokio::fs::read(&staged.assets.server)
                .await
                .expect("server asset"),
            fixture.server_body
        );
        assert_eq!(
            tokio::fs::read(&staged.assets.runtime)
                .await
                .expect("runtime asset"),
            fixture.runtime_body
        );
        assert_eq!(staged.hashes.len(), 3);
        server.abort();
    }

    #[tokio::test]
    async fn stage_update_refuses_traversal_asset_name() {
        let root = tempfile::tempdir().expect("temp root");
        let (listener, port) = bind_upstream().await;
        let fixture = build_fixture(port, Some("../evil.msi"), None, false);
        let server = spawn_upstream(listener, fixture.bodies.clone());

        let error = stage_update(
            &reqwest::Client::new(),
            root.path().join("staging"),
            &fixture.candidate,
        )
        .await
        .expect_err("traversal asset name must be refused");
        assert_eq!(error.kind, UpdateErrorKind::InvalidRelease);
        assert!(
            !root.path().join("evil.msi").exists(),
            "asset must never be written outside the staging dir"
        );
        server.abort();
    }

    #[tokio::test]
    async fn stage_update_aborts_oversized_asset_and_removes_dest() {
        let root = tempfile::tempdir().expect("temp root");
        let (listener, port) = bind_upstream().await;
        // Declared size 4 while the body is 12 bytes (with a matching
        // checksum, so only the size cap can reject it).
        let fixture = build_fixture(port, None, Some(4), false);
        let server = spawn_upstream(listener, fixture.bodies.clone());
        let staging_root = root.path().join("staging");

        let error = stage_update(
            &reqwest::Client::new(),
            staging_root.clone(),
            &fixture.candidate,
        )
        .await
        .expect_err("oversized asset must abort staging");
        assert_eq!(error.kind, UpdateErrorKind::InvalidRelease);
        assert!(
            !staging_root.join("v9.9.9").join(SERVER_NAME).exists(),
            "partial oversized download must be removed"
        );
        server.abort();
    }

    #[tokio::test]
    async fn stage_update_removes_file_on_checksum_mismatch() {
        let root = tempfile::tempdir().expect("temp root");
        let (listener, port) = bind_upstream().await;
        let fixture = build_fixture(port, None, None, true);
        let server = spawn_upstream(listener, fixture.bodies.clone());
        let staging_root = root.path().join("staging");

        let error = stage_update(
            &reqwest::Client::new(),
            staging_root.clone(),
            &fixture.candidate,
        )
        .await
        .expect_err("tampered runtime bytes must fail verification");
        assert_eq!(error.kind, UpdateErrorKind::InvalidRelease);
        assert!(
            error.message.contains("checksum mismatch"),
            "same-length tampered bytes must fail checksum verification \
             specifically (not the size cap): {}",
            error.message
        );
        assert!(
            !staging_root.join("v9.9.9").join(RUNTIME_NAME).exists(),
            "unverified download must not be left at the destination"
        );
        server.abort();
    }
}
