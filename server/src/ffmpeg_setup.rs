use anyhow::{Context, Result};
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;
use tracing::{error, info, warn};

const JELLYFIN_FFMPEG_DIR_URL: &str =
    "https://repo.jellyfin.org/files/ffmpeg/windows/latest-7.x/win64/";
const POINTER_URL: &str =
    "https://repo.jellyfin.org/files/ffmpeg/windows/latest-7.x/win64/win64-clang-gpl.txt";

/// Error returned when a usable `ffmpeg` binary cannot be located or installed.
#[derive(Debug)]
pub struct MissingFfmpegError {
    details: String,
}

impl MissingFfmpegError {
    fn new(details: impl Into<String>) -> Self {
        Self {
            details: details.into(),
        }
    }

    /// Returns the human-readable failure details.
    pub fn details(&self) -> &str {
        &self.details
    }
}

impl fmt::Display for MissingFfmpegError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.details)
    }
}

impl Error for MissingFfmpegError {}

/// Orchestrate the setup: check, download, verify, extract, configure path.
pub(crate) async fn setup_ffmpeg() -> Result<()> {
    if ffmpeg_tools_available() {
        info!("FFmpeg and FFprobe are already available in PATH.");
        return Ok(());
    }

    if !cfg!(target_os = "windows") {
        return Err(MissingFfmpegError::new(
            "FFmpeg and FFprobe were not found in PATH. Install FFmpeg and restart Stream Server.",
        )
        .into());
    }

    info!("FFmpeg not found. Attempting auto-download...");

    let install_dirs = install_dir_candidates();

    // Check if we already installed it but it's just not in PATH
    for install_dir in &install_dirs {
        let bin_dir = install_dir.join("bin");
        if ffmpeg_tools_exist(&bin_dir) {
            info!(
                "FFmpeg binaries found in {:?}, valid but not in PATH. Adding to PATH.",
                bin_dir
            );
            add_to_path(&bin_dir);
            return Ok(());
        }
    }

    let install_dir = select_writable_install_dir(&install_dirs).map_err(|err| {
        MissingFfmpegError::new(format!(
            "FFmpeg and FFprobe were not found, and Stream Server could not find a writable install directory for automatic setup: {err}"
        ))
    })?;
    let bin_dir = install_dir.join("bin");

    match download_and_install(&install_dir).await {
        Ok(()) => {
            info!("FFmpeg installed successfully to {:?}", install_dir);
            add_to_path(&bin_dir);
            Ok(())
        }
        Err(e) => {
            error!(
                "Failed to auto-download FFmpeg: {}. Transcoding may fail.",
                e
            );
            Err(MissingFfmpegError::new(format!(
                "FFmpeg and FFprobe were not found, and automatic FFmpeg setup failed: {e}"
            ))
            .into())
        }
    }
}

fn install_dir_candidates() -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(parent) = exe_path.parent() {
            dirs.push(parent.join("tools").join("ffmpeg"));
        } else {
            warn!("Could not determine executable parent directory for FFmpeg install");
        }
    } else {
        warn!("Could not determine executable path for FFmpeg install");
    }

    if let Some(data_dir) = dirs::data_local_dir() {
        dirs.push(data_dir.join("stremio-server").join("tools").join("ffmpeg"));
    }

    if let Some(cache_dir) = dirs::cache_dir() {
        dirs.push(
            cache_dir
                .join("stremio-server")
                .join("tools")
                .join("ffmpeg"),
        );
    }

    dirs.push(
        std::env::temp_dir()
            .join("stremio-server")
            .join("tools")
            .join("ffmpeg"),
    );

    dedupe_paths(dirs)
}

fn dedupe_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut deduped = Vec::new();
    for path in paths {
        if !deduped.iter().any(|existing| existing == &path) {
            deduped.push(path);
        }
    }
    deduped
}

fn select_writable_install_dir(candidates: &[PathBuf]) -> Result<PathBuf> {
    let mut failures = Vec::new();

    for candidate in candidates {
        match ensure_writable_dir(candidate) {
            Ok(()) => return Ok(candidate.clone()),
            Err(err) => {
                warn!(
                    install_dir = %candidate.display(),
                    error = %err,
                    "FFmpeg install directory is not writable; trying next candidate"
                );
                failures.push(format!("{} ({})", candidate.display(), err));
            }
        }
    }

    Err(anyhow::anyhow!(
        "No writable FFmpeg install directory found. Tried: {}",
        failures.join(", ")
    ))
}

fn ensure_writable_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| {
        format!(
            "Failed to create FFmpeg install directory {}",
            dir.display()
        )
    })?;

    let probe_path = dir.join(format!(".write-test-{}.tmp", std::process::id()));
    std::fs::write(&probe_path, b"write test").with_context(|| {
        format!(
            "Failed to write to FFmpeg install directory {}",
            dir.display()
        )
    })?;
    let _ = std::fs::remove_file(probe_path);

    Ok(())
}

pub(crate) fn ffmpeg_tools_available() -> bool {
    command_available("ffmpeg") && command_available("ffprobe")
}

fn command_available(command: &str) -> bool {
    Command::new(command)
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn ffmpeg_tools_exist(bin_dir: &Path) -> bool {
    bin_dir.join("ffmpeg.exe").exists() && bin_dir.join("ffprobe.exe").exists()
}

async fn download_and_install(install_dir: &Path) -> Result<()> {
    let temp_dir = tempfile::Builder::new().prefix("ffmpeg_dl").tempdir()?;

    info!("Fetching Jellyfin FFmpeg pointer from {}...", POINTER_URL);
    let pointer_response = reqwest::get(POINTER_URL).await?.error_for_status()?;
    let pointer_text = pointer_response.text().await?;
    let zip_filename = pointer_text.trim();
    if zip_filename.is_empty()
        || !std::path::Path::new(zip_filename)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        return Err(anyhow::anyhow!(
            "Invalid zip filename in pointer file: '{zip_filename}'"
        ));
    }

    let zip_url = format!("{JELLYFIN_FFMPEG_DIR_URL}{zip_filename}");
    let zip_path = temp_dir.path().join("ffmpeg.zip");

    info!("Downloading Jellyfin FFmpeg from {}...", zip_url);
    download_file(&zip_url, &zip_path)
        .await
        .context("Failed to download zip")?;

    info!("Extracting...");
    extract_ffmpeg(&zip_path, install_dir)?;

    Ok(())
}

async fn download_file(url: &str, target_path: &Path) -> Result<()> {
    let response = reqwest::get(url).await?.error_for_status()?;
    let content = response.bytes().await?;
    std::fs::write(target_path, content)?;
    Ok(())
}

fn extract_ffmpeg(zip_path: &Path, target_dir: &Path) -> Result<()> {
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;

    std::fs::create_dir_all(target_dir)?;

    let mut extracted_ffmpeg = false;
    let mut extracted_ffprobe = false;

    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        let name = file.name()?.into_owned();

        let path = Path::new(&name);
        if let Some(file_name) = path.file_name() {
            let file_name_str = file_name.to_string_lossy();

            // Check if it's an executable or library we want to extract
            let is_target_file = file_name_str == "ffmpeg.exe"
                || file_name_str == "ffprobe.exe"
                || file_name_str.ends_with(".dll");

            // Or if it was inside a bin/ directory in the archive
            let is_in_bin = path.components().any(|c| c.as_os_str() == "bin");

            if (is_target_file || is_in_bin) && !file.is_dir() {
                let dest_path = target_dir.join("bin").join(file_name);
                if let Some(parent) = dest_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut outfile = std::fs::File::create(&dest_path)?;
                std::io::copy(&mut file, &mut outfile)?;

                if file_name_str == "ffmpeg.exe" {
                    extracted_ffmpeg = true;
                } else if file_name_str == "ffprobe.exe" {
                    extracted_ffprobe = true;
                }
            }
        }
    }

    if extracted_ffmpeg && extracted_ffprobe {
        Ok(())
    } else {
        Err(anyhow::anyhow!(
            "FFmpeg archive did not contain required binaries: ffmpeg={extracted_ffmpeg}, ffprobe={extracted_ffprobe}"
        ))
    }
}

fn add_to_path(path: &Path) {
    let new_path_os = path.as_os_str();
    if let Ok(current_path) = std::env::var("PATH") {
        // Simple append, better join management would be nice but this suffices
        let mut paths = std::env::split_paths(&current_path).collect::<Vec<_>>();
        paths.push(path.to_path_buf());
        if let Ok(new_path) = std::env::join_paths(paths) {
            // SAFETY: mutating process PATH during startup before multi-threaded worker pools are active.
            unsafe {
                std::env::set_var("PATH", new_path);
            }
            info!("Added {:?} to process PATH", path);
        }
    } else {
        // SAFETY: mutating process PATH during startup before multi-threaded worker pools are active.
        unsafe {
            std::env::set_var("PATH", new_path_os);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).expect("create zip");
        let mut writer = zip::ZipWriter::new(file);
        for (name, data) in entries {
            if name.ends_with('/') {
                writer
                    .add_directory(*name, SimpleFileOptions::default())
                    .expect("add dir");
            } else {
                writer
                    .start_file(*name, SimpleFileOptions::default())
                    .expect("start file");
                writer.write_all(data).expect("write zip entry");
            }
        }
        writer.finish().expect("finish zip");
    }

    #[test]
    fn dedupe_paths_preserves_first_seen_order() {
        let input = vec![
            PathBuf::from("/b"),
            PathBuf::from("/a"),
            PathBuf::from("/b"),
            PathBuf::from("/c"),
            PathBuf::from("/a"),
        ];
        assert_eq!(
            dedupe_paths(input),
            vec![
                PathBuf::from("/b"),
                PathBuf::from("/a"),
                PathBuf::from("/c")
            ]
        );
    }

    #[test]
    fn select_writable_install_dir_skips_unwritable_and_cleans_probe_file() {
        let temp = tempfile::tempdir().expect("tempdir");
        let blocker = temp.path().join("not-a-dir");
        std::fs::write(&blocker, b"file").expect("create blocker");
        let nested = temp.path().join("writable/sub");

        let selected =
            select_writable_install_dir(&[blocker.clone(), nested.clone()]).expect("select");
        assert_eq!(selected, nested);
        let probe_leftovers: Vec<_> = std::fs::read_dir(&nested).expect("read nested").collect();
        assert!(
            probe_leftovers.is_empty(),
            "write probe temp file must be removed"
        );

        let err = select_writable_install_dir(&[blocker]).expect_err("all unwritable");
        assert!(err.to_string().contains("not-a-dir"));
    }

    #[test]
    fn ffmpeg_tools_exist_requires_both_binaries() {
        let temp = tempfile::tempdir().expect("tempdir");
        assert!(!ffmpeg_tools_exist(temp.path()));
        std::fs::write(temp.path().join("ffmpeg.exe"), b"bin").expect("write ffmpeg");
        assert!(!ffmpeg_tools_exist(temp.path()));
        std::fs::write(temp.path().join("ffprobe.exe"), b"bin").expect("write ffprobe");
        assert!(ffmpeg_tools_exist(temp.path()));
    }

    #[test]
    fn extract_ffmpeg_flattens_targets_ignores_unrelated_and_blocks_traversal() {
        let temp = tempfile::tempdir().expect("tempdir");
        let zip_path = temp.path().join("ffmpeg.zip");
        let target = temp.path().join("install");
        write_zip(
            &zip_path,
            &[
                ("ffmpeg-7.1/bin/", b""),
                ("ffmpeg.exe", b"FFMPEG"),
                ("ffmpeg-7.1/bin/ffprobe.exe", b"FFPROBE"),
                ("ffmpeg-7.1/bin/helper.txt", b"IN_BIN"),
                ("ffmpeg-7.1/README.txt", b"IGNORE"),
                ("../../evil.dll", b"DLL"),
            ],
        );

        extract_ffmpeg(&zip_path, &target).expect("extract ok");
        let bin = target.join("bin");
        assert_eq!(
            std::fs::read(bin.join("ffmpeg.exe")).expect("ffmpeg"),
            b"FFMPEG"
        );
        assert_eq!(
            std::fs::read(bin.join("ffprobe.exe")).expect("ffprobe"),
            b"FFPROBE"
        );
        assert_eq!(
            std::fs::read(bin.join("helper.txt")).expect("in bin"),
            b"IN_BIN"
        );
        assert_eq!(
            std::fs::read(bin.join("evil.dll")).expect("flattened dll"),
            b"DLL"
        );
        assert!(!bin.join("README.txt").exists());
        assert!(!temp.path().join("evil.dll").exists());
    }

    #[test]
    fn extract_ffmpeg_rejects_archive_missing_either_binary() {
        let temp = tempfile::tempdir().expect("tempdir");
        let missing_probe = temp.path().join("no_probe.zip");
        let missing_ffmpeg = temp.path().join("no_ffmpeg.zip");
        write_zip(
            &missing_probe,
            &[("bin/ffmpeg.exe", b"1"), ("bin/helper.txt", b"x")],
        );
        write_zip(&missing_ffmpeg, &[("bin/ffprobe.exe", b"2")]);

        let err1 = extract_ffmpeg(&missing_probe, &temp.path().join("out1")).expect_err("no probe");
        assert!(err1.to_string().contains("ffprobe=false"));

        let err2 =
            extract_ffmpeg(&missing_ffmpeg, &temp.path().join("out2")).expect_err("no ffmpeg");
        assert!(err2.to_string().contains("ffmpeg=false"));
    }
}
