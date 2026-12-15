use super::{
    assets::{RequiredAssets, select_required_assets},
    error::{UpdateError, UpdateErrorKind},
    state::UpdateCandidate,
    version::{UpdateChannel, is_newer, parse_release_tag},
};
use semver::Version;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GitHubRelease {
    pub tag_name: String,
    pub html_url: String,
    pub draft: bool,
    pub prerelease: bool,
    #[serde(default)]
    #[expect(dead_code, reason = "Deserialized from GitHub release API payload")]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    pub assets: Vec<GitHubAsset>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GitHubAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

pub(crate) async fn fetch_releases(
    client: &reqwest::Client,
) -> Result<Vec<GitHubRelease>, UpdateError> {
    let releases = client
        .get("https://api.github.com/repos/perpetus/stream-server/releases")
        .send()
        .await?
        .error_for_status()?
        .json::<Vec<GitHubRelease>>()
        .await?;
    Ok(releases)
}

pub(crate) fn select_latest_candidate(
    releases: &[GitHubRelease],
    channel: UpdateChannel,
    current: &Version,
) -> Result<Option<UpdateCandidate>, UpdateError> {
    let mut selected: Option<(Version, UpdateCandidate)> = None;
    let mut last_asset_error: Option<UpdateError> = None;

    for release in releases {
        if release.draft {
            continue;
        }
        if channel == UpdateChannel::Stable && release.prerelease {
            continue;
        }

        let Some(version) = parse_release_tag(&release.tag_name) else {
            continue;
        };
        if !is_newer(&version, current) {
            continue;
        }

        let assets = match select_required_assets(&release.assets) {
            Ok(assets) => assets,
            Err(err) => {
                last_asset_error = Some(err);
                continue;
            }
        };

        let candidate = UpdateCandidate {
            version: release.tag_name.trim_start_matches('v').to_string(),
            tag: release.tag_name.clone(),
            release_url: release.html_url.clone(),
            prerelease: release.prerelease,
            assets,
        };

        let should_replace = selected
            .as_ref()
            .is_none_or(|(selected_version, _)| version > *selected_version);
        if should_replace {
            selected = Some((version, candidate));
        }
    }

    if let Some((_, candidate)) = selected {
        Ok(Some(candidate))
    } else if let Some(err) = last_asset_error {
        Err(UpdateError::new(
            UpdateErrorKind::InvalidRelease,
            format!("latest eligible release is missing required assets: {err}"),
        ))
    } else {
        Ok(None)
    }
}

pub(crate) fn make_client() -> Result<reqwest::Client, UpdateError> {
    reqwest::Client::builder()
        .user_agent(format!(
            "stream-server-updater/{}",
            env!("CARGO_PKG_VERSION")
        ))
        // Bounded connect and total request time: the operation mutex is
        // held across check/download/install, so an indefinitely hung
        // connection would wedge every updater action behind it.
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(UpdateError::from)
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<RequiredAssets>();
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updater::assets::{
        CHECKSUMS_ASSET_NAME, SERVER_WINDOWS_ASSET_NAME, STREMIO_RUNTIME_WINDOWS_ASSET_NAME,
        UPDATER_WINDOWS_ASSET_NAME,
    };

    fn asset(name: &str) -> GitHubAsset {
        GitHubAsset {
            name: name.to_string(),
            browser_download_url: format!("https://example.test/{name}"),
            size: 1,
        }
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Test fixture helper matching GitHubRelease prerelease flag"
    )]
    fn release(tag: &str, prerelease: bool) -> GitHubRelease {
        GitHubRelease {
            tag_name: tag.to_string(),
            html_url: format!("https://example.test/releases/{tag}"),
            draft: false,
            prerelease,
            name: None,
            body: None,
            published_at: None,
            assets: vec![
                asset(SERVER_WINDOWS_ASSET_NAME),
                asset(STREMIO_RUNTIME_WINDOWS_ASSET_NAME),
                asset(UPDATER_WINDOWS_ASSET_NAME),
                asset(CHECKSUMS_ASSET_NAME),
            ],
        }
    }

    #[test]
    fn stable_channel_ignores_prereleases() {
        let releases = vec![release("v0.2.0-beta.1", true), release("v0.1.3", false)];
        let selected = select_latest_candidate(
            &releases,
            UpdateChannel::Stable,
            // Production passes normalize_current_version(): 0.1.2
            // encoded in release-tag space (patch * 10000).
            &Version::new(0, 1, 20_000),
        )
        .unwrap()
        .unwrap();

        assert_eq!(selected.version, "0.1.3");
    }

    fn broken_release(tag: &str) -> GitHubRelease {
        let mut release = release(tag, false);
        release
            .assets
            .retain(|asset| asset.name != UPDATER_WINDOWS_ASSET_NAME);
        release
    }

    #[test]
    fn older_valid_release_wins_when_newer_is_missing_assets() {
        // A newest release with missing assets must not block updates forever:
        // selection falls back to the newest release that actually
        // carries every required asset.
        let releases = vec![broken_release("v0.2.0"), release("v0.1.3", false)];
        let selected = select_latest_candidate(
            &releases,
            UpdateChannel::Stable,
            // Production passes normalize_current_version(): 0.1.2
            // encoded in release-tag space (patch * 10000).
            &Version::new(0, 1, 20_000),
        )
        .unwrap()
        .unwrap();

        assert_eq!(selected.version, "0.1.3");
    }

    #[test]
    fn only_broken_newer_release_is_an_error_not_silence() {
        let releases = vec![broken_release("v0.2.0")];
        let err = select_latest_candidate(
            &releases,
            UpdateChannel::Stable,
            // Production passes normalize_current_version(): 0.1.2
            // encoded in release-tag space (patch * 10000).
            &Version::new(0, 1, 20_000),
        )
        .expect_err("newer release without required assets must surface");

        assert!(err.to_string().contains("missing required assets"), "{err}");
        assert!(
            err.to_string().contains(UPDATER_WINDOWS_ASSET_NAME),
            "{err}"
        );
    }

    #[test]
    fn drafts_and_older_releases_are_skipped() {
        let mut draft = release("v9.9.9", false);
        draft.draft = true;
        let releases = vec![draft, release("v0.1.1", false), release("v0.1.3", false)];
        let selected = select_latest_candidate(
            &releases,
            UpdateChannel::Stable,
            // Production passes normalize_current_version(): 0.1.2
            // encoded in release-tag space (patch * 10000).
            &Version::new(0, 1, 20_000),
        )
        .unwrap()
        .unwrap();
        assert_eq!(selected.version, "0.1.3");

        let older_only = vec![release("v0.1.1", false)];
        let none = select_latest_candidate(
            &older_only,
            UpdateChannel::Stable,
            // Production passes normalize_current_version(): 0.1.2
            // encoded in release-tag space (patch * 10000).
            &Version::new(0, 1, 20_000),
        )
        .unwrap();
        assert!(none.is_none());
    }

    #[test]
    fn equal_version_duplicate_keeps_the_first_listing() {
        // GitHub returns releases newest-first; for two tags that
        // parse to the same version the first listing wins.
        let releases = vec![release("v0.1.3", false), release("0.1.3", false)];
        let selected = select_latest_candidate(
            &releases,
            UpdateChannel::Stable,
            // Production passes normalize_current_version(): 0.1.2
            // encoded in release-tag space (patch * 10000).
            &Version::new(0, 1, 20_000),
        )
        .unwrap()
        .unwrap();

        assert_eq!(selected.tag, "v0.1.3");
        assert_eq!(selected.version, "0.1.3");
        assert!(selected.release_url.ends_with("/v0.1.3"));
    }

    #[test]
    fn prerelease_candidate_keeps_its_tag_and_flag() {
        let releases = vec![release("v0.2.0-beta.1", true)];
        let selected = select_latest_candidate(
            &releases,
            UpdateChannel::Prerelease,
            // Production passes normalize_current_version(): 0.1.2
            // encoded in release-tag space (patch * 10000).
            &Version::new(0, 1, 20_000),
        )
        .unwrap()
        .unwrap();

        assert!(selected.prerelease);
        assert_eq!(selected.tag, "v0.2.0-beta.1");
        assert_eq!(selected.version, "0.2.0-beta.1");
    }

    #[test]
    fn prerelease_channel_includes_beta_tags() {
        let releases = vec![release("v0.2.0-beta.1", true), release("v0.1.3", false)];
        let selected = select_latest_candidate(
            &releases,
            UpdateChannel::Prerelease,
            // Production passes normalize_current_version(): 0.1.2
            // encoded in release-tag space (patch * 10000).
            &Version::new(0, 1, 20_000),
        )
        .unwrap()
        .unwrap();

        assert_eq!(selected.version, "0.2.0-beta.1");
    }
}
