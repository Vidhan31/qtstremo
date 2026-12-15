use axum::{
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use regex::RegexBuilder;

pub(crate) const LOCAL_BASE_URL: &str = "http://127.0.0.1:11470";
pub(crate) const DLNA_TRANSFER_MODE: &str = "Streaming";
pub(crate) const DLNA_CONTENT_FEATURES: &str =
    "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000";

/// A file offered for playback resolution. Borrows the entry name so
/// resolution does not clone every filename in the torrent/archive.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FileCandidate<'a> {
    pub index: usize,
    pub name: &'a str,
    pub length: u64,
}

pub(crate) fn query_values(query: Option<&str>, name: &str) -> Vec<String> {
    query.map_or_else(Vec::new, |q| {
        url::form_urlencoded::parse(q.as_bytes())
            .filter_map(|(k, v)| (k == name).then(|| v.into_owned()))
            .collect()
    })
}

pub(crate) fn normalize_tracker_sources(sources: Vec<String>) -> Vec<String> {
    sources
        .into_iter()
        .filter_map(|source| {
            let decoded = urlencoding::decode(&source)
                .map(std::borrow::Cow::into_owned)
                .unwrap_or(source);
            let trimmed = decoded.trim();
            if trimmed.is_empty() || trimmed.starts_with("dht:") {
                None
            } else if let Some(tracker) = trimmed.strip_prefix("tracker:") {
                (!tracker.is_empty()).then(|| tracker.to_string())
            } else {
                Some(trimmed.to_string())
            }
        })
        .collect()
}

pub(crate) fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty() && *part != "." && *part != "..")
        .unwrap_or("download")
}

fn clean_filename_component(name: &str) -> String {
    let cleaned = name
        .chars()
        .filter(|ch| !ch.is_control() && *ch != '"' && *ch != '\r' && *ch != '\n')
        .collect::<String>()
        .trim()
        .trim_matches('.')
        .to_string();

    if cleaned.is_empty() {
        "download".to_string()
    } else {
        cleaned
    }
}

fn ascii_fallback(name: &str) -> String {
    let fallback = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | ' ') {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim()
        .trim_matches('.')
        .to_string();

    if fallback.is_empty() {
        "download".to_string()
    } else {
        fallback
    }
}

pub(crate) fn content_disposition_attachment(path: &str) -> HeaderValue {
    let cleaned = clean_filename_component(basename(path));
    let fallback = ascii_fallback(&cleaned);
    let encoded = urlencoding::encode(&cleaned);
    HeaderValue::from_str(&format!(
        "attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static("attachment; filename=\"download\""))
}

#[expect(dead_code, reason = "Retained for inline response disposition routes")]
pub(crate) fn content_disposition_inline(path: &str) -> HeaderValue {
    let cleaned = clean_filename_component(basename(path));
    let fallback = ascii_fallback(&cleaned);
    HeaderValue::from_str(&format!("inline; filename=\"{fallback}\""))
        .unwrap_or_else(|_| HeaderValue::from_static("inline; filename=\"download\""))
}

pub(crate) fn add_dlna_headers(headers: &mut HeaderMap) {
    headers.insert(
        "transferMode.dlna.org",
        HeaderValue::from_static(DLNA_TRANSFER_MODE),
    );
    headers.insert(
        "contentFeatures.dlna.org",
        HeaderValue::from_static(DLNA_CONTENT_FEATURES),
    );
}

pub(crate) fn resolve_file_idx(
    requested_idx: &str,
    files: &[FileCandidate<'_>],
    filters: &[String],
) -> Result<usize, String> {
    if requested_idx != "-1" {
        let idx = requested_idx
            .parse::<usize>()
            .map_err(|_| format!("Invalid file index: {requested_idx}"))?;
        return files
            .iter()
            .any(|file| file.index == idx)
            .then_some(idx)
            .ok_or_else(|| "File index out of bounds".to_string());
    }

    if files.is_empty() {
        return Err("No files available".to_string());
    }

    if !filters.is_empty()
        && let Some(file) = files.iter().find(|file| {
            filters
                .iter()
                .any(|filter| file_matches_filter(file.name, filter))
        })
    {
        return Ok(file.index);
    }

    files
        .iter()
        .filter(|file| is_video_name(file.name))
        .max_by_key(|file| file.length)
        .or_else(|| files.iter().max_by_key(|file| file.length))
        .map(|file| file.index)
        .ok_or_else(|| "No playable file found".to_string())
}

pub(crate) fn is_video_name(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or_default();
    ["mkv", "mp4", "avi", "webm", "mov", "wmv", "m4v", "ts"]
        .iter()
        .any(|candidate| ext.eq_ignore_ascii_case(candidate))
}

/// Case-insensitive (ASCII) substring search without allocating
/// lowercase copies of either side.
fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.char_indices().any(|(start, _)| {
        haystack
            .get(start..start + needle.len())
            .is_some_and(|window| window.eq_ignore_ascii_case(needle))
    })
}

pub(crate) fn file_matches_filter(name: &str, filter: &str) -> bool {
    if let Some((pattern, flags)) = parse_regex_filter(filter) {
        return RegexBuilder::new(pattern)
            .case_insensitive(flags.contains('i'))
            .build()
            .is_ok_and(|regex| regex.is_match(name));
    }

    contains_ignore_ascii_case(name, filter)
}

fn parse_regex_filter(filter: &str) -> Option<(&str, &str)> {
    if !filter.starts_with('/') {
        return None;
    }
    let last_slash = filter.rfind('/')?;
    (last_slash > 0).then(|| (&filter[1..last_slash], &filter[last_slash + 1..]))
}

pub(crate) fn parse_media_url(media_url: &str) -> Result<(String, String), String> {
    let normalized = if media_url.starts_with('/') {
        format!("{LOCAL_BASE_URL}{media_url}")
    } else {
        media_url.to_string()
    };

    let parsed = url::Url::parse(normalized.trim_end_matches('?'))
        .map_err(|err| format!("Invalid media URL: {err}"))?;
    let segments = parsed
        .path_segments()
        .map_or_else(Vec::new, std::iter::Iterator::collect::<Vec<_>>);

    let info_pos = segments
        .iter()
        .position(|segment| is_info_hash(segment))
        .ok_or_else(|| "No info hash found in media URL".to_string())?;
    let file_idx = segments
        .get(info_pos + 1)
        .ok_or_else(|| "No file index found in media URL".to_string())?;

    Ok((
        segments[info_pos].to_ascii_lowercase(),
        (*file_idx).to_string(),
    ))
}

pub(crate) fn is_info_hash(value: &str) -> bool {
    value.len() == 40 && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

pub(crate) fn parse_hls_id(id: &str) -> Option<(String, usize)> {
    let decoded = urlencoding::decode(id).ok()?.into_owned();
    let (info_hash, file_idx) = decoded.rsplit_once('-')?;
    if !is_info_hash(info_hash) {
        return None;
    }
    let file_idx = file_idx.parse().ok()?;
    Some((info_hash.to_ascii_lowercase(), file_idx))
}

pub(crate) fn unsupported(feature: &str) -> Response {
    crate::error::AppError::unsupported(feature.to_string()).into_response()
}

pub(crate) fn empty_ok() -> Response {
    StatusCode::OK.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_header_uses_safe_basename_and_utf8_name() {
        let header = content_disposition_attachment(r#"C:\tmp\..\Movie "Final".mkv"#);
        let value = header.to_str().expect("valid header");

        assert!(value.starts_with("attachment;"));
        assert!(value.contains(r#"filename="Movie Final.mkv""#));
        assert!(value.contains("filename*=UTF-8''Movie%20Final.mkv"));
        assert!(!value.contains(".."));
    }

    #[test]
    fn resolves_minus_one_to_largest_video() {
        let files = vec![
            FileCandidate {
                index: 0,
                name: "sample.txt",
                length: 10_000,
            },
            FileCandidate {
                index: 1,
                name: "movie.mkv",
                length: 1_000,
            },
            FileCandidate {
                index: 2,
                name: "feature.mp4",
                length: 2_000,
            },
        ];

        assert_eq!(resolve_file_idx("-1", &files, &[]).unwrap(), 2);
    }

    #[test]
    fn resolves_minus_one_with_filter() {
        let files = vec![
            FileCandidate {
                index: 0,
                name: "episode.one.mkv",
                length: 1,
            },
            FileCandidate {
                index: 1,
                name: "episode.two.mkv",
                length: 1,
            },
        ];

        assert_eq!(
            resolve_file_idx("-1", &files, &["/two/i".to_string()]).unwrap(),
            1
        );
    }

    fn candidate(index: usize, name: &str, length: u64) -> FileCandidate<'_> {
        FileCandidate {
            index,
            name,
            length,
        }
    }

    #[test]
    fn tracker_sources_are_decoded_filtered_and_unwrapped() {
        let normalized = normalize_tracker_sources(vec![
            "udp%3A%2F%2Ftracker.example%3A1337".to_string(),
            " dht://node.example ".to_string(),
            "tracker:https://t2.example/announce".to_string(),
            "tracker:".to_string(),
            "  ".to_string(),
            "https://t3.example/announce".to_string(),
        ]);

        assert_eq!(
            normalized,
            [
                "udp://tracker.example:1337",
                "https://t2.example/announce",
                "https://t3.example/announce",
            ]
        );
    }

    #[test]
    fn basename_skips_dot_segments_and_falls_back() {
        assert_eq!(basename("a/b/movie.mkv"), "movie.mkv");
        assert_eq!(basename("a/b/.."), "b");
        assert_eq!(basename("a/b/."), "b");
        assert_eq!(basename(".."), "download");
        assert_eq!(basename("/"), "download");
        assert_eq!(basename(r"C:\media\movie.mkv"), "movie.mkv");
        assert_eq!(basename("movie.mkv/"), "movie.mkv");
    }

    #[test]
    fn attachment_header_sanitizes_unicode_control_and_edge_dots() {
        let value = content_disposition_attachment("Café-my.movie..mkv..")
            .to_str()
            .expect("valid header")
            .to_string();
        assert!(
            value.contains(r#"filename="Caf_-my.movie..mkv""#),
            "{value}"
        );
        assert!(!value.contains('é'), "{value}");
        let encoded = value
            .split(';')
            .map(str::trim)
            .find(|part| part.starts_with("filename*="))
            .expect("utf8 filename segment");
        assert!(encoded.contains("Caf%C3%A9"), "{encoded}");
        assert!(encoded.ends_with("mkv"), "trailing dots trimmed: {encoded}");

        let control = content_disposition_attachment("mov\u{1}ie.mkv")
            .to_str()
            .expect("valid header")
            .to_string();
        assert!(control.contains(r#"filename="movie.mkv""#), "{control}");
        assert!(!control.contains('\u{1}'), "{control}");
    }

    #[test]
    fn resolve_explicit_index_uses_the_index_field() {
        let files = vec![candidate(5, "a.mkv", 10), candidate(7, "b.mkv", 20)];
        assert_eq!(resolve_file_idx("5", &files, &[]).unwrap(), 5);
        assert_eq!(resolve_file_idx("7", &files, &[]).unwrap(), 7);
        assert!(
            resolve_file_idx("0", &files, &[])
                .unwrap_err()
                .contains("out of bounds")
        );
        assert!(resolve_file_idx("abc", &files, &[]).is_err());
        assert!(resolve_file_idx("-2", &files, &[]).is_err());
    }

    #[test]
    fn resolve_minus_one_filter_fallback_chain() {
        let files = vec![
            candidate(0, "episode.one.mkv", 5_000),
            candidate(1, "episode.two.mkv", 100),
            candidate(2, "notes.txt", 9_999),
        ];
        // A matching filter beats the largest video file.
        assert_eq!(
            resolve_file_idx("-1", &files, &["two".to_string()]).unwrap(),
            1
        );
        // No filter match falls back to the largest video file.
        assert_eq!(
            resolve_file_idx("-1", &files, &["zzz".to_string()]).unwrap(),
            0
        );

        // No video files at all: the largest file overall wins.
        let non_video = vec![
            candidate(3, "notes.txt", 100),
            candidate(4, "subs.srt", 200),
        ];
        assert_eq!(resolve_file_idx("-1", &non_video, &[]).unwrap(), 4);

        assert!(
            resolve_file_idx("-1", &[], &[])
                .unwrap_err()
                .contains("No files available")
        );
    }

    #[test]
    fn video_names_and_filters_match_case_insensitively() {
        assert!(is_video_name("Movie.MKV"));
        assert!(is_video_name("clip.WebM"));
        assert!(!is_video_name("movie.mkv.backup"));
        assert!(!is_video_name("movie"));

        assert!(file_matches_filter("Episode.TWO.mkv", "two"));
        assert!(file_matches_filter("Episode.TWO.mkv", "TWO"));
        assert!(file_matches_filter("Episode.TWO.mkv", "/two/i"));
        assert!(!file_matches_filter("Episode.TWO.mkv", "/two/"));
        assert!(!file_matches_filter("a[b.mkv", "/[/i"));
        // The closing slash is the LAST slash: pattern is "a/b".
        assert!(!file_matches_filter("alpha.mkv", "/a/b/i"));
        assert!(file_matches_filter("x/a/b.mkv", "/a/b/i"));
    }

    #[test]
    fn media_url_parsing_extracts_hash_and_raw_index() {
        let lower = "a".repeat(40);
        let upper = "A".repeat(40);
        assert_eq!(
            parse_media_url(&format!("/stream/{upper}/2?token=x")).unwrap(),
            (lower.clone(), "2".to_string())
        );
        assert_eq!(
            parse_media_url(&format!("http://host.invalid/prefix/{upper}/03")).unwrap(),
            (lower.clone(), "03".to_string())
        );
        assert!(parse_media_url("http://host.invalid/stream/movie/2").is_err());
        assert!(parse_media_url(&format!("http://host.invalid/{lower}")).is_err());
        assert!(parse_media_url(&format!("http://host.invalid/{}/2", "a".repeat(41))).is_err());
    }

    #[test]
    fn hls_id_parsing_decodes_and_validates() {
        let hash = "a".repeat(40);
        assert_eq!(parse_hls_id(&format!("{hash}-3")), Some((hash.clone(), 3)));
        assert_eq!(
            parse_hls_id(&format!("{}-3", "A".repeat(40))),
            Some((hash.clone(), 3))
        );
        assert_eq!(
            parse_hls_id(&format!("{hash}%2D3")),
            Some((hash.clone(), 3))
        );
        assert_eq!(parse_hls_id(&hash), None);
        assert_eq!(parse_hls_id(&format!("{hash}-x")), None);
        assert_eq!(parse_hls_id(&format!("{hash}--1")), None);
        assert_eq!(parse_hls_id("abc-3"), None);
    }

    #[test]
    fn query_values_match_the_name_exactly_and_decode() {
        assert_eq!(
            query_values(
                Some("tr=udp%3A%2F%2Fone&trx=bad&tr=two+words&f=Episode+02"),
                "tr"
            ),
            ["udp://one", "two words"]
        );
        assert_eq!(query_values(None, "tr"), Vec::<String>::new());
        assert_eq!(query_values(Some("x=1"), "tr"), Vec::<String>::new());
    }
}
