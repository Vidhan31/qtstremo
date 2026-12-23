use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::{DateTime, Utc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SleepMode {
    After(Duration),
    EndOfCurrent,
    EndOfNext,
}

impl SleepMode {
    #[must_use]
    pub fn from_ui_value(value: i32) -> Option<Self> {
        match value {
            -2 => Some(Self::EndOfNext),
            -1 => Some(Self::EndOfCurrent),
            15 | 30 | 45 | 60 | 120 | 180 | 240 | 360 => Some(Self::After(Duration::from_secs(
                u64::try_from(value).expect("matched sleep duration is non-negative") * 60,
            ))),
            _ => None,
        }
    }

    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::After(duration) => format!("{} min", duration.as_secs() / 60),
            Self::EndOfCurrent => "End of episode".to_owned(),
            Self::EndOfNext => "End of next episode".to_owned(),
        }
    }
}

pub fn prepare_capture_directory() -> std::io::Result<PathBuf> {
    let preferred =
        dirs::picture_dir().map(|pictures| pictures.join("Stremio Native").join("Captures"));
    let fallback = crate::paths::get().root().join("captures");

    if let Some(preferred) = preferred
        && fs::create_dir_all(&preferred).is_ok()
    {
        return Ok(preferred);
    }

    fs::create_dir_all(&fallback)?;
    Ok(fallback)
}

#[must_use]
pub fn capture_path(
    directory: &Path,
    title: &str,
    episode: Option<&str>,
    timestamp: DateTime<Utc>,
    request_id: u64,
) -> PathBuf {
    capture_path_with_format(directory, title, episode, timestamp, request_id, "png")
}

#[must_use]
pub fn capture_path_with_format(
    directory: &Path,
    title: &str,
    episode: Option<&str>,
    timestamp: DateTime<Utc>,
    request_id: u64,
    format: &str,
) -> PathBuf {
    let mut stem = sanitize_filename_component(title);
    if let Some(episode) = episode.filter(|episode| !episode.trim().is_empty()) {
        stem.push('-');
        stem.push_str(&sanitize_filename_component(episode));
    }
    stem.push('-');
    stem.push_str(&timestamp.format("%Y%m%d-%H%M%S").to_string());
    stem.push('-');
    stem.push_str(&request_id.to_string());
    let ext = crate::config::normalize_screenshot_format(format);
    directory.join(format!("{stem}.{ext}"))
}

fn sanitize_filename_component(value: &str) -> String {
    let mut sanitized = String::with_capacity(value.len().min(80));
    let mut previous_was_separator = false;

    for character in value.chars().take(80) {
        if character.is_alphanumeric() || matches!(character, '-' | '_') {
            sanitized.push(character);
            previous_was_separator = false;
        } else if !previous_was_separator && !sanitized.is_empty() {
            sanitized.push('_');
            previous_was_separator = true;
        }
    }

    let sanitized = sanitized.trim_matches('_');
    if sanitized.is_empty() {
        "capture".to_owned()
    } else {
        sanitized.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_filename_is_sanitized_and_unique() {
        let timestamp = DateTime::parse_from_rfc3339("2026-07-28T12:30:45Z")
            .expect("valid timestamp")
            .with_timezone(&Utc);

        assert_eq!(
            capture_path(Path::new("captures"), "Show: S01/E02?", None, timestamp, 7),
            Path::new("captures").join("Show_S01_E02-20260728-123045-7.png")
        );
    }
}
