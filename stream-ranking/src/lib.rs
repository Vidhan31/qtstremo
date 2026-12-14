//! Stream metadata parsing and quality/seeder/debrid ranking.

use std::cmp::Ordering;
use std::fmt::Write;

use serde::{Deserialize, Serialize};

/// Ordering strategy applied when ranking candidate streams.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RankingMode {
    /// Combined heuristic score across quality, source, audio, seeders, size, and debrid cache.
    #[default]
    Smart,
    /// Sort primarily by detected video resolution height.
    Quality,
    /// Sort primarily by smallest file size.
    Smallest,
    /// Sort primarily by highest seeder count.
    Seeders,
    /// Preserve the original addon-returned order.
    Original,
}

/// Debrid cache status for a candidate stream.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DebridAvailability {
    /// Stream is cached and ready for instant playback.
    Cached,
    /// Stream is not cached on the debrid provider.
    Uncached,
    /// Cache status could not be determined.
    Unknown,
    /// Debrid provider was unavailable during lookup.
    ProviderUnavailable,
}

/// Raw stream metadata passed into [`rank_streams`].
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct RankInput {
    /// Unique stream identifier.
    pub id: String,
    /// Display name or title reported by the addon.
    pub name: String,
    /// Detailed stream description text.
    pub description: String,
    /// Name of the addon that provided the stream.
    pub addon: String,
    /// Zero-based position in the original addon list.
    pub original_index: usize,
    /// Optional explicit file size in bytes.
    pub size_bytes: Option<u64>,
    /// Optional explicit seeder count.
    pub seeders: Option<u32>,
    /// Optional debrid cache status.
    pub debrid: Option<DebridAvailability>,
}

/// Polarity of a [`ScoreReason`] contribution.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReasonKind {
    /// Positive score contribution.
    Positive,
    /// Negative score penalty.
    Negative,
    /// Informational entry with zero score impact.
    Neutral,
}

/// Individual factor explaining part of a stream's total score.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ScoreReason {
    /// Whether this factor helped, hurt, or was neutral.
    pub kind: ReasonKind,
    /// Human-readable label for the factor.
    pub label: String,
    /// Signed point adjustment applied to the stream score.
    pub points: i32,
}

/// Structured attributes extracted from a stream's name and description.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ParsedStream {
    /// Detected vertical resolution in pixels (e.g., `1080`, `2160`).
    pub quality_height: Option<u16>,
    /// Normalized release source (e.g., `"BluRay"`, `"WEB-DL"`).
    pub source: Option<String>,
    /// Normalized video codec (e.g., `"HEVC"`, `"AV1"`).
    pub codec: Option<String>,
    /// Whether HDR metadata was detected.
    pub hdr: bool,
    /// Whether Dolby Vision metadata was detected.
    pub dolby_vision: bool,
    /// Detected audio format label.
    pub audio: Option<String>,
    /// Detected audio or subtitle languages.
    pub languages: Vec<String>,
    /// Extracted release group suffix, if present.
    pub release_group: Option<String>,
    /// Whether the stream matched known scam/fake heuristics.
    pub suspicious: bool,
}

/// Ranked stream entry produced by [`rank_streams`].
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct RankedStream {
    /// Original input metadata.
    pub input: RankInput,
    /// Parsed attributes extracted from `input`.
    pub parsed: ParsedStream,
    /// Total computed ranking score.
    pub score: i32,
    /// Breakdown of score adjustments.
    pub reasons: Vec<ScoreReason>,
    /// Whether the stream was flagged as suspicious/filtered.
    pub filtered: bool,
}

/// Parses, scores, and sorts candidate streams according to `mode`.
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "Simple filter toggle matching user preference flag"
)]
pub fn rank_streams(
    inputs: impl IntoIterator<Item = RankInput>,
    mode: RankingMode,
    show_filtered: bool,
) -> Vec<RankedStream> {
    let all_streams = inputs.into_iter().map(rank_one).collect::<Vec<_>>();
    let filtered_count = all_streams.iter().filter(|stream| stream.filtered).count();
    let total_count = all_streams.len();
    let mut streams = all_streams
        .into_iter()
        .filter(|stream| show_filtered || !stream.filtered)
        .collect::<Vec<_>>();
    // Aggregate counts only — never per-stream lines in the scoring loop.
    tracing::debug!(
        total = total_count,
        filtered = filtered_count,
        shown = streams.len(),
        show_filtered,
        mode = ?mode,
        "stream ranking complete"
    );

    match mode {
        RankingMode::Original => streams.sort_by_key(|stream| stream.input.original_index),
        RankingMode::Quality => streams.sort_by(|left, right| {
            right
                .parsed
                .quality_height
                .cmp(&left.parsed.quality_height)
                .then_with(|| left.input.original_index.cmp(&right.input.original_index))
        }),
        RankingMode::Smallest => streams.sort_by(|left, right| {
            let left_size = left
                .input
                .size_bytes
                .or_else(|| parse_size_bytes_from_text(&left.input.description))
                .or_else(|| parse_size_bytes_from_text(&left.input.name));
            let right_size = right
                .input
                .size_bytes
                .or_else(|| parse_size_bytes_from_text(&right.input.description))
                .or_else(|| parse_size_bytes_from_text(&right.input.name));
            left_size
                .unwrap_or(u64::MAX)
                .cmp(&right_size.unwrap_or(u64::MAX))
                .then_with(|| left.input.original_index.cmp(&right.input.original_index))
        }),
        RankingMode::Seeders => streams.sort_by(|left, right| {
            let left_seeds = left
                .input
                .seeders
                .or_else(|| parse_seeders_from_text(&left.input.description))
                .or_else(|| parse_seeders_from_text(&left.input.name));
            let right_seeds = right
                .input
                .seeders
                .or_else(|| parse_seeders_from_text(&right.input.description))
                .or_else(|| parse_seeders_from_text(&right.input.name));
            right_seeds
                .unwrap_or_default()
                .cmp(&left_seeds.unwrap_or_default())
                .then_with(|| left.input.original_index.cmp(&right.input.original_index))
        }),
        RankingMode::Smart => streams.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| compare_quality(right, left))
                .then_with(|| left.input.original_index.cmp(&right.input.original_index))
        }),
    }
    streams
}

fn compare_quality(left: &RankedStream, right: &RankedStream) -> Ordering {
    left.parsed.quality_height.cmp(&right.parsed.quality_height)
}

#[expect(
    clippy::cast_precision_loss,
    clippy::as_conversions,
    reason = "Byte sizes are converted to f64 only for coarse GiB/MiB display and scoring"
)]
fn bytes_to_f64(bytes: u64) -> f64 {
    bytes as f64
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::as_conversions,
    reason = "Validated finite non-negative byte count before converting to u64"
)]
fn f64_to_u64_checked(value: f64) -> Option<u64> {
    (value.is_finite() && value >= 0.0).then_some(value as u64)
}

fn score_parsed_attributes(
    parsed: &ParsedStream,
    reason: &mut impl FnMut(ReasonKind, String, i32),
) {
    if let Some(height) = parsed.quality_height {
        let points = match height {
            2160.. => 50,
            1440..=2159 => 42,
            1080..=1439 => 34,
            720..=1079 => 22,
            480..=719 => 10,
            _ => 2,
        };
        reason(ReasonKind::Positive, format!("{height}p video"), points);
    }
    if let Some(source) = parsed.source.as_deref() {
        let points = match source {
            "BluRay" | "REMUX" => 18,
            "WEB-DL" => 13,
            "WEBRip" => 8,
            "HDTV" => 4,
            "CAM" | "TS" => -35,
            _ => 0,
        };
        reason(
            if points >= 0 {
                ReasonKind::Positive
            } else {
                ReasonKind::Negative
            },
            format!("{source} source"),
            points,
        );
    }
    if let Some(codec) = parsed.codec.as_deref() {
        let points = match codec {
            "AV1" => 10,
            "HEVC" => 8,
            "H.264" => 4,
            _ => 0,
        };
        reason(ReasonKind::Positive, format!("{codec} codec"), points);
    }
    if parsed.dolby_vision {
        reason(ReasonKind::Positive, "Dolby Vision".to_owned(), 8);
    } else if parsed.hdr {
        reason(ReasonKind::Positive, "HDR video".to_owned(), 6);
    }
    if let Some(audio) = parsed.audio.as_deref() {
        let points = if audio.contains("Atmos") || audio.contains("TrueHD") {
            8
        } else if audio.contains("DTS") {
            6
        } else {
            2
        };
        reason(ReasonKind::Positive, format!("{audio} audio"), points);
    }
}

fn rank_one(input: RankInput) -> RankedStream {
    let parsed = parse_stream(&input);
    let mut score = 0;
    let mut reasons = Vec::new();
    let mut reason = |kind, label: String, points| {
        score += points;
        reasons.push(ScoreReason {
            kind,
            label,
            points,
        });
    };

    score_parsed_attributes(&parsed, &mut reason);

    let effective_seeders = input
        .seeders
        .or_else(|| parse_seeders_from_text(&input.description))
        .or_else(|| parse_seeders_from_text(&input.name));
    if let Some(seeders) = effective_seeders {
        let points = match seeders {
            500.. => 18,
            100..=499 => 14,
            25..=99 => 9,
            5..=24 => 4,
            1..=4 => 0,
            0 => -18,
        };
        reason(
            if points >= 0 {
                ReasonKind::Positive
            } else {
                ReasonKind::Negative
            },
            format!("{seeders} seeders"),
            points,
        );
    }
    let effective_size = input
        .size_bytes
        .or_else(|| parse_size_bytes_from_text(&input.description))
        .or_else(|| parse_size_bytes_from_text(&input.name));
    if let Some(size) = effective_size {
        let gib = bytes_to_f64(size) / 1_073_741_824.0;
        let points = if gib <= 0.15 {
            -10
        } else if gib <= 8.0 {
            6
        } else if gib >= 80.0 {
            -12
        } else {
            0
        };
        reason(
            if points >= 0 {
                ReasonKind::Positive
            } else {
                ReasonKind::Negative
            },
            format!("{gib:.1} GiB"),
            points,
        );
    }
    match input.debrid {
        Some(DebridAvailability::Cached) => reason(
            ReasonKind::Positive,
            "Instant on debrid provider".to_owned(),
            32,
        ),
        Some(DebridAvailability::Uncached) => reason(
            ReasonKind::Neutral,
            "Not cached on debrid provider".to_owned(),
            0,
        ),
        Some(DebridAvailability::Unknown | DebridAvailability::ProviderUnavailable) | None => {
            reason(
                ReasonKind::Neutral,
                "Debrid availability unknown".to_owned(),
                0,
            );
        }
    }
    if parsed.suspicious {
        reason(
            ReasonKind::Negative,
            "Potential fake, password, or scam result".to_owned(),
            -1_000,
        );
    }

    let filtered = parsed.suspicious;
    RankedStream {
        input,
        parsed,
        score,
        reasons,
        filtered,
    }
}

/// Extracts structured video, audio, language, and safety metadata from `input`.
pub fn parse_stream(input: &RankInput) -> ParsedStream {
    let combined = format!("{} {}", input.name, input.description);
    let upper = combined.to_ascii_uppercase();
    let quality_height = [4320_u16, 2160, 1440, 1080, 720, 576, 540, 480, 360]
        .into_iter()
        .find(|height| {
            upper.contains(&format!("{height}P"))
                || (*height == 2160 && upper.contains("4K"))
                || (*height == 4320 && upper.contains("8K"))
        });
    let source = [
        ("REMUX", "REMUX"),
        ("BLURAY", "BluRay"),
        ("BLU-RAY", "BluRay"),
        ("WEB-DL", "WEB-DL"),
        ("WEBDL", "WEB-DL"),
        ("WEBRIP", "WEBRip"),
        ("HDTV", "HDTV"),
        ("CAM", "CAM"),
        ("TELESYNC", "TS"),
    ]
    .into_iter()
    .find_map(|(marker, normalized)| upper.contains(marker).then(|| normalized.to_owned()));
    let codec = [
        (&["AV1", "AV01"][..], "AV1"),
        (&["HEVC", "H265", "H.265", "X265"][..], "HEVC"),
        (&["H264", "H.264", "X264", "AVC"][..], "H.264"),
    ]
    .into_iter()
    .find_map(|(markers, normalized)| {
        markers
            .iter()
            .any(|marker| upper.contains(marker))
            .then(|| normalized.to_owned())
    });
    let dolby_vision = ["DOLBY VISION", "DOVI", " DV "]
        .iter()
        .any(|marker| upper.contains(marker));
    let hdr = dolby_vision
        || ["HDR10+", "HDR10", " HDR ", "HLG"]
            .iter()
            .any(|marker| upper.contains(marker));
    let audio = [
        "TRUEHD ATMOS",
        "ATMOS",
        "TRUEHD",
        "DTS-HD",
        "DTS",
        "EAC3",
        "DDP",
        "AAC",
    ]
    .into_iter()
    .find(|marker| upper.contains(marker))
    .map(ToOwned::to_owned);
    let languages = [
        ("ENGLISH", "English"),
        ("HINDI", "Hindi"),
        ("PORTUGUESE", "Portuguese"),
        ("ARABIC", "Arabic"),
        ("SPANISH", "Spanish"),
        ("FRENCH", "French"),
        ("JAPANESE", "Japanese"),
        ("MULTI", "Multi"),
    ]
    .into_iter()
    .filter(|(marker, _)| upper.contains(marker))
    .map(|(_, language)| language.to_owned())
    .collect();
    let release_group = combined
        .split_whitespace()
        .rev()
        .find_map(|token| token.strip_prefix('-'))
        .filter(|group| !group.is_empty() && group.len() <= 24)
        .map(ToOwned::to_owned);
    let suspicious = [
        "PASSWORD",
        "PASSW0RD",
        "CLICK HERE",
        "FREE BITCOIN",
        "INSTALL CODEC",
        "EXE INCLUDED",
        "SCAM",
        "FAKE",
    ]
    .iter()
    .any(|marker| upper.contains(marker));

    ParsedStream {
        quality_height,
        source,
        codec,
        hdr,
        dolby_vision,
        audio,
        languages,
        release_group,
        suspicious,
    }
}

/// Attempts to parse a byte size from stream text (e.g., `"1.24 GB"`).
pub fn parse_size_bytes_from_text(text: &str) -> Option<u64> {
    if let Some(idx) = text.find('💾') {
        let after = &text[idx + '💾'.len_utf8()..];
        if let Some(bytes) = parse_first_size(after) {
            return Some(bytes);
        }
    }
    parse_first_size(text)
}

fn parse_first_size(text: &str) -> Option<u64> {
    let words: Vec<&str> = text.split_whitespace().collect();
    for (i, word) in words.iter().enumerate() {
        let clean_word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.');
        if let Some(bytes) = parse_size_token(clean_word) {
            return Some(bytes);
        }
        if let Ok(num) = clean_word.parse::<f64>()
            && let Some(unit) = words.get(i + 1)
            && let Some(multiplier) =
                unit_multiplier(unit.trim_matches(|c: char| !c.is_ascii_alphabetic()))
        {
            return f64_to_u64_checked(num * multiplier);
        }
    }
    None
}

fn unit_multiplier(unit: &str) -> Option<f64> {
    match unit.to_ascii_uppercase().as_str() {
        "TB" | "TIB" => Some(1_099_511_627_776.0),
        "GB" | "GIB" => Some(1_073_741_824.0),
        "MB" | "MIB" => Some(1_048_576.0),
        "KB" | "KIB" => Some(1_024.0),
        "B" | "BYTES" => Some(1.0),
        _ => None,
    }
}

fn parse_size_token(token: &str) -> Option<u64> {
    let upper = token.to_ascii_uppercase();
    for (unit, mult) in [
        ("TIB", 1_099_511_627_776.0),
        ("TB", 1_099_511_627_776.0),
        ("GIB", 1_073_741_824.0),
        ("GB", 1_073_741_824.0),
        ("MIB", 1_048_576.0),
        ("MB", 1_048_576.0),
        ("KIB", 1_024.0),
        ("KB", 1_024.0),
    ] {
        if let Some(num_part) = upper.strip_suffix(unit)
            && let Ok(num) = num_part.parse::<f64>()
        {
            return f64_to_u64_checked(num * mult);
        }
    }
    None
}

/// Attempts to parse a seeder count from stream text.
pub fn parse_seeders_from_text(text: &str) -> Option<u32> {
    if let Some(idx) = text.find('👤') {
        let after = &text[idx + '👤'.len_utf8()..];
        let num_str: String = after
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(val) = num_str.parse::<u32>() {
            return Some(val);
        }
    }
    let upper = text.to_ascii_uppercase();
    for part in upper.split(['\n', '/', '|', '•', ',', ';']) {
        let tokens: Vec<&str> = part.split_whitespace().collect();
        for (i, token) in tokens.iter().enumerate() {
            let clean = token.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if matches!(clean, "S" | "SEEDS" | "SEEDERS")
                && let Some(next) = tokens.get(i + 1)
                && let Ok(val) = next
                    .trim_matches(|c: char| !c.is_ascii_digit())
                    .parse::<u32>()
            {
                return Some(val);
            }
            if clean.ends_with("SEEDS") || clean.ends_with("SEEDERS") {
                let num_part = clean.trim_end_matches(|c: char| c.is_ascii_alphabetic());
                if let Ok(val) = num_part.parse::<u32>() {
                    return Some(val);
                }
            }
            if let Ok(val) = clean.parse::<u32>()
                && tokens.get(i + 1).is_some_and(|next| {
                    matches!(
                        next.trim_matches(|c: char| !c.is_ascii_alphabetic()),
                        "SEEDS" | "SEEDERS" | "PEERS" | "S"
                    )
                })
            {
                return Some(val);
            }
        }
    }
    None
}

/// Formats a byte count as a human-readable `GB` or `MB` string.
pub fn format_size(bytes: u64) -> String {
    let gib = bytes_to_f64(bytes) / 1_073_741_824.0;
    if gib >= 1.0 {
        format!("{gib:.2} GB")
    } else {
        let mib = bytes_to_f64(bytes) / 1_048_576.0;
        format!("{mib:.1} MB")
    }
}

/// Formats a concise two-line stream description with normalized seeders and size.
pub fn format_stream_description(
    name: &str,
    description: &str,
    size_bytes: Option<u64>,
    seeders: Option<u32>,
) -> String {
    let seeders = seeders
        .or_else(|| parse_seeders_from_text(description))
        .or_else(|| parse_seeders_from_text(name));
    let size_bytes = size_bytes
        .or_else(|| parse_size_bytes_from_text(description))
        .or_else(|| parse_size_bytes_from_text(name));

    let raw_lines: Vec<&str> = description
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();

    if raw_lines.is_empty() {
        let mut stats = Vec::new();
        if let Some(s) = seeders {
            stats.push(format!("👤 {s}"));
        }
        if let Some(sz) = size_bytes {
            stats.push(format!("💾 {}", format_size(sz)));
        }
        return stats.join(" ");
    }

    let mut title_lines = Vec::new();
    let mut meta_lines = Vec::new();

    for line in &raw_lines {
        let is_meta = line.contains('👤')
            || line.contains('💾')
            || line.contains('⚙')
            || line.contains('≡')
            || line.contains('🗓')
            || line.contains('📺')
            || line.contains('⚡')
            || line.to_ascii_uppercase().contains("SEEDERS")
            || line.to_ascii_uppercase().contains("SEEDS");
        if is_meta {
            meta_lines.push((*line).to_string());
        } else {
            title_lines.push((*line).to_string());
        }
    }

    let title = if title_lines.is_empty() {
        raw_lines[0].to_string()
    } else {
        title_lines[0].clone()
    };

    let mut meta_line = meta_lines.join(" ");
    let meta_upper = meta_line.to_ascii_uppercase();
    if let Some(s) = seeders
        && !meta_line.contains('👤')
        && !meta_upper.contains("SEED")
    {
        if !meta_line.is_empty() {
            meta_line.push(' ');
        }
        let _ = write!(meta_line, "👤 {s}");
    }
    if let Some(sz) = size_bytes
        && !meta_line.contains('💾')
        && !meta_upper.contains("GB")
        && !meta_upper.contains("MB")
        && !meta_upper.contains("GIB")
        && !meta_upper.contains("MIB")
    {
        if !meta_line.is_empty() {
            meta_line.push(' ');
        }
        let _ = write!(meta_line, "💾 {}", format_size(sz));
    }

    if meta_line.is_empty() {
        title
    } else {
        format!("{title}\n{meta_line}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(index: usize, name: &str, size: u64, seeders: u32) -> RankInput {
        RankInput {
            id: index.to_string(),
            name: name.to_owned(),
            description: String::new(),
            addon: "Fixture".to_owned(),
            original_index: index,
            size_bytes: Some(size),
            seeders: Some(seeders),
            debrid: None,
        }
    }

    #[test]
    fn original_mode_exactly_preserves_addon_order() {
        let ranked = rank_streams(
            [
                input(2, "2160p REMUX", 50, 10),
                input(0, "720p WEBRip", 1, 100),
                input(1, "1080p WEB-DL", 2, 50),
            ],
            RankingMode::Original,
            false,
        );
        assert_eq!(
            ranked
                .iter()
                .map(|stream| stream.input.original_index)
                .collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
    }

    #[test]
    fn smart_ranking_is_deterministic_and_uses_original_order_as_final_tie_breaker() {
        let fixture = [
            input(1, "1080p WEB-DL x265", 2_000_000_000, 50),
            input(0, "1080p WEB-DL x265", 2_000_000_000, 50),
        ];
        let first = rank_streams(fixture.clone(), RankingMode::Smart, false);
        let second = rank_streams(fixture, RankingMode::Smart, false);
        assert_eq!(first, second);
        assert_eq!(first[0].input.original_index, 0);
    }

    #[test]
    fn suspicious_streams_are_hidden_but_recoverable() {
        let fake = input(0, "2160p FAKE install codec", 1, 9999);
        assert_eq!(rank_streams([fake.clone()], RankingMode::Smart, false), []);
        let visible = rank_streams([fake], RankingMode::Smart, true);
        assert!(visible[0].filtered);
    }

    #[test]
    fn provider_outage_is_neutral() {
        let mut unavailable = input(0, "1080p", 2_000_000_000, 20);
        unavailable.debrid = Some(DebridAvailability::ProviderUnavailable);
        let mut unknown = unavailable.clone();
        unknown.debrid = Some(DebridAvailability::Unknown);
        assert_eq!(
            rank_streams([unavailable], RankingMode::Smart, false)[0].score,
            rank_streams([unknown], RankingMode::Smart, false)[0].score
        );
    }

    #[test]
    fn parses_seeders_and_size_correctly() {
        let desc = "Musafir.Cafe.2026.S01.1080p.NF.WEB-DL.Multi..DD+.5.1.Atmos.x264-KiN\nMusafir Cafe-S01E01-Arrival.1080p.Multi.WEB-DL.DD+.5.1.Atmos.x264-KiN..mkv\n👤 5 💾 1.24 GB ≡ EZTV";
        assert_eq!(parse_seeders_from_text(desc), Some(5));
        assert_eq!(
            parse_size_bytes_from_text(desc),
            f64_to_u64_checked(1.24 * 1_073_741_824.0)
        );

        let formatted = format_stream_description("Torrentio 1080p", desc, None, None);
        assert!(formatted.contains("👤 5"));
        assert!(formatted.contains("💾 1.24 GB"));
        assert_eq!(formatted.lines().count(), 2);
    }

    #[test]
    fn ensures_seeds_and_size_when_only_in_behavior_hints() {
        let formatted = format_stream_description(
            "HTTP Stream",
            "Big Buck Bunny 1080p",
            Some(1_331_691_520),
            Some(12),
        );
        assert!(formatted.contains("👤 12"));
        assert!(formatted.contains("💾 1.24 GB"));
        assert_eq!(formatted.lines().count(), 2);
    }

    /// Bare input with no explicit size/seeders/debrid and a neutral name:
    /// isolates exactly one scoring factor per test below.
    fn bare(index: usize, name: &str) -> RankInput {
        RankInput {
            id: index.to_string(),
            name: name.to_owned(),
            description: String::new(),
            addon: "Fixture".to_owned(),
            original_index: index,
            size_bytes: None,
            seeders: None,
            debrid: None,
        }
    }

    fn smart_score(input: RankInput) -> i32 {
        rank_streams([input], RankingMode::Smart, true)[0].score
    }

    fn ranked_ids(inputs: Vec<RankInput>, mode: RankingMode) -> Vec<String> {
        rank_streams(inputs, mode, false)
            .iter()
            .map(|stream| stream.input.id.clone())
            .collect()
    }

    #[test]
    fn quality_mode_orders_by_height_descending_with_unknown_last() {
        // original_index deliberately conflicts with quality order (and
        // the unknown-quality stream sits at index 0) so a sort that
        // fell back to input order could not pass this accidentally.
        let ids = ranked_ids(
            vec![
                bare(3, "720p WEB-DL"),
                bare(2, "2160p BluRay"),
                bare(0, "Some Stream"),
                bare(1, "1080p WEB-DL"),
            ],
            RankingMode::Quality,
        );
        assert_eq!(ids, ["2", "1", "3", "0"]);
    }

    #[test]
    fn smallest_mode_uses_explicit_then_description_then_name_size() {
        let mut explicit = bare(0, "💾 9 GB");
        explicit.id = "explicit".to_owned();
        explicit.size_bytes = Some(10);
        let mut from_description = bare(1, "Release");
        from_description.id = "description".to_owned();
        from_description.description = "💾 2 GB".to_owned();
        let mut from_name = bare(2, "💾 1 GB");
        from_name.id = "name".to_owned();
        let mut unknown = bare(3, "Mystery");
        unknown.id = "unknown".to_owned();

        let ids = ranked_ids(
            vec![unknown, from_description, from_name, explicit],
            RankingMode::Smallest,
        );
        assert_eq!(ids, ["explicit", "name", "description", "unknown"]);
    }

    #[test]
    fn seeders_mode_unknown_ties_with_zero_by_original_index() {
        // Characterization: Seeders mode treats unknown as 0 (Smart mode
        // treats unknown as neutral and known-0 as -18; pinned separately
        // in smart_seeder_tiers_are_exact).
        let mut unknown = bare(2, "Mystery");
        unknown.id = "unknown".to_owned();
        let mut zero = bare(3, "Dead Stream");
        zero.id = "zero".to_owned();
        zero.seeders = Some(0);
        let mut explicit = bare(1, "Popular");
        explicit.id = "explicit".to_owned();
        explicit.seeders = Some(5);
        let mut from_text = bare(0, "Trusted");
        from_text.id = "text".to_owned();
        from_text.description = "👤 100".to_owned();

        let ids = ranked_ids(
            vec![zero, unknown, explicit, from_text],
            RankingMode::Seeders,
        );
        assert_eq!(ids, ["text", "explicit", "unknown", "zero"]);
    }

    #[test]
    fn smart_quality_tiers_are_exact() {
        for (name, expected) in [
            ("4320p", 50),
            ("2160p", 50),
            ("1440p", 42),
            ("1080p", 34),
            ("720p", 22),
            ("576p", 10),
            ("480p", 10),
            ("360p", 2),
        ] {
            assert_eq!(smart_score(bare(0, name)), expected, "{name} tier");
        }
    }

    #[test]
    fn smart_seeder_tiers_are_exact() {
        for (seeders, expected) in [
            (500_u32, 18),
            (499_u32, 14),
            (100_u32, 14),
            (99_u32, 9),
            (25_u32, 9),
            (24_u32, 4),
            (5_u32, 4),
            (4_u32, 0),
            (1_u32, 0),
            (0_u32, -18),
        ] {
            let mut stream = bare(0, "Plain Release");
            stream.seeders = Some(seeders);
            assert_eq!(smart_score(stream), expected, "{seeders} seeders tier");
        }
        assert_eq!(
            smart_score(bare(0, "Plain Release")),
            0,
            "unknown seeders are neutral, unlike known zero"
        );
    }

    #[test]
    fn smart_size_boundaries_are_exact() {
        // 0.15 GiB, 8 GiB and 80 GiB edges from the scoring table, probed
        // with the exact byte counts straddling each edge.
        for (size_bytes, expected) in [
            (161_061_273_u64, -10),    // just under 0.15 GiB
            (161_061_274_u64, 6),      // just over 0.15 GiB
            (8_589_934_592_u64, 6),    // exactly 8 GiB
            (8_589_934_593_u64, 0),    // just over 8 GiB
            (85_899_345_919_u64, 0),   // just under 80 GiB
            (85_899_345_920_u64, -12), // exactly 80 GiB
        ] {
            let mut stream = bare(0, "Plain Release");
            stream.size_bytes = Some(size_bytes);
            assert_eq!(smart_score(stream), expected, "{size_bytes} bytes");
        }
    }

    #[test]
    fn cached_720p_outranks_uncached_2160p_in_smart_mode() {
        // Cached (+32) outweighs the 720p->2160p quality gap (+28).
        let mut cached = bare(1, "720p");
        cached.id = "cached".to_owned();
        cached.debrid = Some(DebridAvailability::Cached);
        let mut plain = bare(0, "2160p");
        plain.id = "plain".to_owned();

        let ids = ranked_ids(vec![plain, cached], RankingMode::Smart);
        assert_eq!(ids, ["cached", "plain"]);
    }

    #[test]
    fn uncached_debrid_scores_like_unknown() {
        let mut uncached = bare(0, "1080p");
        uncached.debrid = Some(DebridAvailability::Uncached);
        let mut unknown = bare(0, "1080p");
        unknown.debrid = Some(DebridAvailability::Unknown);
        assert_eq!(smart_score(uncached), smart_score(unknown.clone()));
        assert_eq!(
            smart_score(unknown),
            34,
            "1080p points only, debrid neutral"
        );
    }

    #[test]
    fn explicit_seeders_override_text_in_scoring_and_seeders_mode() {
        // The same precedence (explicit > description > name) must hold in
        // the Smart score and in Seeders mode; a drift in either copy of
        // the resolution chain flips one of these assertions.
        let mut misleading = bare(0, "Release");
        misleading.description = "👤 999".to_owned();
        misleading.seeders = Some(0);
        let mut honest = bare(1, "Release");
        honest.seeders = Some(10);

        let ranked = rank_streams(
            [misleading.clone(), honest.clone()],
            RankingMode::Smart,
            false,
        );
        let misleading_ranked = ranked
            .iter()
            .find(|stream| stream.input.seeders == Some(0))
            .expect("explicit-zero stream ranked");
        assert!(
            misleading_ranked
                .reasons
                .iter()
                .any(|reason| reason.label == "0 seeders" && reason.points == -18),
            "Smart score must use explicit 0 seeders, not the text 999: {:?}",
            misleading_ranked.reasons
        );

        let ids = ranked_ids(vec![misleading, honest], RankingMode::Seeders);
        // misleading keeps original_index 0, honest 1: seeders 10 beats 0.
        assert_eq!(ids, ["1", "0"]);
    }

    #[test]
    fn description_size_overrides_name_size_in_smallest_mode() {
        let mut described = bare(0, "💾 9 GB");
        described.description = "💾 1 GB".to_owned();
        let mut explicit = bare(1, "Other");
        explicit.size_bytes = Some(2 * 1_073_741_824);

        let ids = ranked_ids(vec![explicit, described], RankingMode::Smallest);
        assert_eq!(
            ids,
            ["0", "1"],
            "description size (1 GB) must win over name size (9 GB)"
        );
    }
}
