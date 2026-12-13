//! Integration test: the local addon streams archive entries via
//! `/zip/stream?archive=<path>&file=<entry>` without a prior `/create` call.
//!
//! This also pins the decided direct-path policy (see
//! `get_or_create_archive_session`): any existing file may be served by
//! direct path — no scanned-root restriction, no canonicalization
//! refusal of `..` segments — but a non-file path is a 404.

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0_u32; 256];
    for (index, entry) in table.iter_mut().enumerate() {
        let mut crc = u32::try_from(index).expect("crc table index fits in u32");
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
        *entry = crc;
    }
    let mut crc = 0xFFFF_FFFF_u32;
    for byte in data {
        let index = usize::try_from((crc ^ u32::from(*byte)) & 0xFF).unwrap_or_default();
        crc = table[index] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

/// Minimal single-entry stored (uncompressed) zip archive.
fn stored_zip(entry_name: &str, content: &[u8]) -> Vec<u8> {
    let crc = crc32(content);
    let name = entry_name.as_bytes();
    let size = u32::try_from(content.len()).expect("entry fits in u32");
    let name_len = u16::try_from(name.len()).expect("name fits in u16");

    let mut local = Vec::new();
    local.extend_from_slice(&0x0403_4B50_u32.to_le_bytes());
    local.extend_from_slice(&20_u16.to_le_bytes()); // version needed
    local.extend_from_slice(&0_u16.to_le_bytes()); // flags
    local.extend_from_slice(&0_u16.to_le_bytes()); // method: stored
    local.extend_from_slice(&0_u16.to_le_bytes()); // mod time
    local.extend_from_slice(&0_u16.to_le_bytes()); // mod date
    local.extend_from_slice(&crc.to_le_bytes());
    local.extend_from_slice(&size.to_le_bytes());
    local.extend_from_slice(&size.to_le_bytes());
    local.extend_from_slice(&name_len.to_le_bytes());
    local.extend_from_slice(&0_u16.to_le_bytes()); // extra len
    local.extend_from_slice(name);
    local.extend_from_slice(content);

    let central_offset = u32::try_from(local.len()).expect("archive fits in u32");
    let mut central = Vec::new();
    central.extend_from_slice(&0x0201_4B50_u32.to_le_bytes());
    central.extend_from_slice(&20_u16.to_le_bytes()); // version made by
    central.extend_from_slice(&20_u16.to_le_bytes()); // version needed
    central.extend_from_slice(&0_u16.to_le_bytes()); // flags
    central.extend_from_slice(&0_u16.to_le_bytes()); // method: stored
    central.extend_from_slice(&0_u16.to_le_bytes()); // mod time
    central.extend_from_slice(&0_u16.to_le_bytes()); // mod date
    central.extend_from_slice(&crc.to_le_bytes());
    central.extend_from_slice(&size.to_le_bytes());
    central.extend_from_slice(&size.to_le_bytes());
    central.extend_from_slice(&name_len.to_le_bytes());
    central.extend_from_slice(&0_u16.to_le_bytes()); // extra len
    central.extend_from_slice(&0_u16.to_le_bytes()); // comment len
    central.extend_from_slice(&0_u16.to_le_bytes()); // disk start
    central.extend_from_slice(&0_u16.to_le_bytes()); // internal attrs
    central.extend_from_slice(&0_u32.to_le_bytes()); // external attrs
    central.extend_from_slice(&0_u32.to_le_bytes()); // local header offset
    central.extend_from_slice(name);

    let central_size = u32::try_from(central.len()).expect("central dir fits in u32");
    local.extend_from_slice(&central);
    local.extend_from_slice(&0x0605_4B50_u32.to_le_bytes());
    local.extend_from_slice(&0_u16.to_le_bytes()); // disk number
    local.extend_from_slice(&0_u16.to_le_bytes()); // central dir disk
    local.extend_from_slice(&1_u16.to_le_bytes()); // entries on this disk
    local.extend_from_slice(&1_u16.to_le_bytes()); // total entries
    local.extend_from_slice(&central_size.to_le_bytes());
    local.extend_from_slice(&central_offset.to_le_bytes());
    local.extend_from_slice(&0_u16.to_le_bytes()); // comment len
    local
}

fn percent_encode_path(path: &str) -> String {
    use std::fmt::Write as _;

    let mut encoded = String::new();
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'.' | b'_' | b'-' => {
                encoded.push(char::from(byte));
            }
            _ => {
                write!(encoded, "%{byte:02X}").expect("write to String cannot fail");
            }
        }
    }
    encoded
}

#[test]
fn streams_archive_entry_by_direct_path() {
    let config_dir = tempfile::tempdir().expect("create config tempdir");
    let cache_dir = tempfile::tempdir().expect("create cache tempdir");
    let archive_dir = tempfile::tempdir().expect("create archive tempdir");
    let archive_path = archive_dir.path().join("library.zip");
    std::fs::write(&archive_path, stored_zip("hello.txt", b"hello archive"))
        .expect("write archive fixture");

    let handle = stream_server::start(stream_server::ServerConfig {
        http_addr: std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
        config_dir: Some(config_dir.path().join("config")),
        cache_dir: Some(cache_dir.path().join("cache")),
        ..stream_server::ServerConfig::default()
    })
    .expect("start embedded server");
    let base = format!("http://{}", handle.http_addr());

    // The exact URL shape the local addon builds for an archive entry.
    let encoded_archive = percent_encode_path(&archive_path.to_string_lossy());
    let response = reqwest::blocking::get(format!(
        "{base}/zip/stream?archive={encoded_archive}&file=hello.txt"
    ))
    .expect("request archive entry");
    assert_eq!(
        response.status(),
        reqwest::StatusCode::OK,
        "direct archive= stream must succeed, got {}",
        response.status()
    );
    assert_eq!(response.text().expect("read body"), "hello archive");

    // Missing entry inside an existing archive is a 404, not a 200/500.
    let missing = reqwest::blocking::get(format!(
        "{base}/zip/stream?archive={encoded_archive}&file=nope.txt"
    ))
    .expect("request missing entry");
    assert_eq!(missing.status(), reqwest::StatusCode::NOT_FOUND);

    // Neither key nor archive is a client error, never a metadata 422.
    let no_params = reqwest::blocking::get(format!("{base}/zip/stream")).expect("request bare");
    assert_eq!(no_params.status(), reqwest::StatusCode::BAD_REQUEST);

    // Nonexistent archive path is a 404.
    let gone = reqwest::blocking::get(format!(
        "{base}/zip/stream?archive=/nonexistent/definitely-missing.zip&file=hello.txt"
    ))
    .expect("request missing archive");
    assert_eq!(gone.status(), reqwest::StatusCode::NOT_FOUND);

    // Policy pin: a direct path with `..` segments that resolves to a
    // real file is served as-is (no canonical root restriction).
    let traversal_path = archive_dir
        .path()
        .join("..")
        .join(
            archive_dir
                .path()
                .file_name()
                .expect("temp dir has a file name"),
        )
        .join("library.zip");
    let traversal = reqwest::blocking::get(format!(
        "{base}/zip/stream?archive={}&file=hello.txt",
        percent_encode_path(&traversal_path.to_string_lossy())
    ))
    .expect("request traversal-segment archive path");
    assert_eq!(
        traversal.status(),
        reqwest::StatusCode::OK,
        "direct path with .. segments to a real file must be served (decided policy)"
    );
    assert_eq!(traversal.text().expect("read body"), "hello archive");

    // Policy pin: a directory (even named like an archive) is not a
    // servable archive path — 404 from the is_file guard, not a 500
    // from trying to parse a directory as zip.
    let dir_archive = archive_dir.path().join("adir.zip");
    std::fs::create_dir(&dir_archive).expect("create archive-named directory");
    let dir_response = reqwest::blocking::get(format!(
        "{base}/zip/stream?archive={}&file=hello.txt",
        percent_encode_path(&dir_archive.to_string_lossy())
    ))
    .expect("request directory archive path");
    assert_eq!(
        dir_response.status(),
        reqwest::StatusCode::NOT_FOUND,
        "directory archive path must be a 404"
    );

    // The is_file guard (not downstream reader errors) produces these
    // 404s: a nonexistent path with an unsupported extension would
    // otherwise reach the reader factory and surface as a 500.
    let gone_unsupported = reqwest::blocking::get(format!(
        "{base}/zip/stream?archive=/nonexistent/definitely-missing.mkv&file=hello.txt"
    ))
    .expect("request missing unsupported archive");
    assert_eq!(
        gone_unsupported.status(),
        reqwest::StatusCode::NOT_FOUND,
        "nonexistent unsupported-extension path must be a 404 from the is_file guard"
    );

    handle.shutdown().expect("shutdown embedded server");
    handle.join().expect("join embedded server");
}

#[cfg(unix)]
fn percent_encode_bytes(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut encoded = String::new();
    for byte in bytes {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'.' | b'_' | b'-' => {
                encoded.push(char::from(*byte));
            }
            _ => {
                write!(encoded, "%{byte:02X}").expect("write to String cannot fail");
            }
        }
    }
    encoded
}

/// A non-UTF-8 archive filename (byte `0xE9`, percent-encoded as `%E9`
/// by the local addon) must stream: the handler decodes `archive=` to
/// raw bytes instead of routing it through a `String`.
#[cfg(unix)]
#[test]
fn streams_archive_entry_with_non_utf8_filename() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf};

    let config_dir = tempfile::tempdir().expect("create config tempdir");
    let cache_dir = tempfile::tempdir().expect("create cache tempdir");
    let archive_dir = tempfile::tempdir().expect("create archive tempdir");

    let mut path_bytes = archive_dir.path().as_os_str().as_encoded_bytes().to_vec();
    path_bytes.push(b'/');
    path_bytes.extend_from_slice(b"Caf\xE9.zip");
    let archive_path = PathBuf::from(OsString::from_vec(path_bytes.clone()));
    std::fs::write(&archive_path, stored_zip("hello.txt", b"hello archive"))
        .expect("write non-UTF-8 archive fixture");

    let handle = stream_server::start(stream_server::ServerConfig {
        http_addr: std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
        config_dir: Some(config_dir.path().join("config")),
        cache_dir: Some(cache_dir.path().join("cache")),
        ..stream_server::ServerConfig::default()
    })
    .expect("start embedded server");
    let base = format!("http://{}", handle.http_addr());

    let encoded_archive = percent_encode_bytes(&path_bytes);
    assert!(
        encoded_archive.contains("%E9"),
        "fixture path must percent-encode the 0xE9 byte: {encoded_archive}"
    );
    let response = reqwest::blocking::get(format!(
        "{base}/zip/stream?archive={encoded_archive}&file=hello.txt"
    ))
    .expect("request archive entry with non-UTF-8 filename");
    assert_eq!(
        response.status(),
        reqwest::StatusCode::OK,
        "non-UTF-8 archive path must resolve to the file on disk, got {}",
        response.status()
    );
    assert_eq!(response.text().expect("read body"), "hello archive");

    handle.shutdown().expect("shutdown embedded server");
    handle.join().expect("join embedded server");
}
