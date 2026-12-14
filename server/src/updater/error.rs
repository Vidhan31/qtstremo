use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateErrorKind {
    NotFound,
    Conflict,
    InvalidRelease,
    Unsupported,
    Io,
    Network,
    Unexpected,
}

#[derive(Debug)]
pub struct UpdateError {
    pub kind: UpdateErrorKind,
    pub message: String,
}

/// Redact one whitespace-delimited token for [`UpdateError::summary_for_log`]:
/// URLs collapse to their origin (no userinfo/path/query), absolute local
/// paths to their basename, `key=value` URL/path values likewise.
fn redact_token_for_log(token: &str) -> String {
    let prefix_len = token.len()
        - token
            .trim_start_matches(['"', '\'', '(', '[', '{', '<'])
            .len();
    let suffix_len = token[prefix_len..].len()
        - token[prefix_len..]
            .trim_end_matches(['"', '\'', ')', ']', '}', '>', ',', ';', ':'])
            .len();
    let (prefix, core, suffix) = (
        &token[..prefix_len],
        &token[prefix_len..token.len() - suffix_len],
        &token[token.len() - suffix_len..],
    );
    // URL check first: a query `?token=...` is not a `key=value` token.
    // The scheme-start scan preserves a `key=` prefix when one precedes
    // the URL.
    let redacted = if let Some(scheme_end) = core.find("://") {
        let scheme_start = core[..scheme_end]
            .rfind(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')))
            .map_or(0, |idx| idx + 1);
        let url_part = &core[scheme_start..];
        let origin = match url::Url::parse(url_part) {
            Ok(parsed) => {
                let origin = parsed.origin().ascii_serialization();
                if origin != "null" {
                    origin
                } else if let Some(host) = parsed.host_str() {
                    let host = if host.contains(':') && !host.starts_with('[') {
                        format!("[{host}]")
                    } else {
                        host.to_owned()
                    };
                    match parsed.port() {
                        Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
                        None => format!("{}://{host}", parsed.scheme()),
                    }
                } else {
                    "<redacted-url>".to_owned()
                }
            }
            Err(_) => "<redacted-url>".to_owned(),
        };
        format!("{}{origin}", &core[..scheme_start])
    } else if let Some((head, rest)) = core
        .split_once('=')
        .filter(|(head, _)| !head.contains(['/', '?', ':', '\\']))
    {
        if rest.starts_with('/') || rest.starts_with('\\') {
            format!("{head}={}", redact_token_for_log(rest))
        } else {
            core.to_owned()
        }
    } else if core.starts_with('/') || core.starts_with('\\') {
        let without_query = core.split('?').next().unwrap_or(core);
        std::path::Path::new(without_query).file_name().map_or_else(
            || "<path>".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        )
    } else if core.len() >= 3
        && core.as_bytes()[1] == b':'
        && (core.as_bytes()[2] == b'/' || core.as_bytes()[2] == b'\\')
    {
        let without_query = core.split('?').next().unwrap_or(core);
        without_query
            .split(['/', '\\'])
            .rfind(|part| !part.is_empty())
            .unwrap_or("<path>")
            .to_owned()
    } else {
        core.to_owned()
    };
    format!("{prefix}{redacted}{suffix}")
}

fn sanitize_for_log(message: &str) -> String {
    message
        .split_whitespace()
        .map(redact_token_for_log)
        .collect::<Vec<_>>()
        .join(" ")
}

impl UpdateError {
    /// Log-safe summary: the kind plus the message with URLs reduced to
    /// origins and full local paths reduced to basenames, so neither
    /// query strings/credentials nor filesystem layout reach shareable
    /// logs. The stored message (shown in UI status) is unchanged.
    pub fn summary_for_log(&self) -> String {
        format!("{:?}: {}", self.kind, sanitize_for_log(&self.message))
    }

    pub fn new(kind: UpdateErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(UpdateErrorKind::NotFound, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(UpdateErrorKind::Conflict, message)
    }

    pub fn invalid_release(message: impl Into<String>) -> Self {
        Self::new(UpdateErrorKind::InvalidRelease, message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(UpdateErrorKind::Unsupported, message)
    }
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UpdateError {}

impl From<anyhow::Error> for UpdateError {
    fn from(value: anyhow::Error) -> Self {
        Self::new(UpdateErrorKind::Unexpected, value.to_string())
    }
}

impl From<std::io::Error> for UpdateError {
    fn from(value: std::io::Error) -> Self {
        Self::new(UpdateErrorKind::Io, value.to_string())
    }
}

impl From<reqwest::Error> for UpdateError {
    fn from(value: reqwest::Error) -> Self {
        Self::new(UpdateErrorKind::Network, value.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::{UpdateError, UpdateErrorKind};

    #[test]
    fn log_summary_redacts_paths_urls_and_credentials_but_status_keeps_message() {
        let helper = UpdateError::new(
            UpdateErrorKind::Io,
            "failed to spawn updater helper /home/alice/.cache/stremio/stream-server-updater.exe: \
             No such file or directory (os error 2)",
        );
        let summary = helper.summary_for_log();
        assert!(!summary.contains("/home/alice"), "{summary}");
        assert!(!summary.contains(".cache"), "{summary}");
        assert!(summary.contains("stream-server-updater.exe"), "{summary}");
        assert!(
            helper.to_string().contains("/home/alice"),
            "status message stays untouched"
        );

        let asset = UpdateError::new(
            UpdateErrorKind::Network,
            "error sending request for url (https://user:pw@github.com/owner/repo/releases/download/v1/x.exe?token=sekrit)",
        );
        let summary = asset.summary_for_log();
        assert!(!summary.contains("sekrit"), "{summary}");
        assert!(!summary.contains("pw"), "{summary}");
        assert!(!summary.contains("owner/repo"), "{summary}");
        assert!(summary.contains("https://github.com"), "{summary}");
    }
}
