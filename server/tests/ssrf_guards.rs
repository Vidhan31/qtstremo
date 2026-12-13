//! Integration tests for the stream-proxy gate and subtitle-proxy guards,
//! against the real embedded server and a counting loopback upstream.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Serves `requests` canned 200 responses on loopback, counting hits.
fn serve_n(requests: usize, body: &'static str) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind upstream");
    let port = listener.local_addr().expect("upstream addr").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let server_hits = Arc::clone(&hits);
    std::thread::spawn(move || {
        for _ in 0..requests {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut request = [0_u8; 4096];
            let _ = stream.read(&mut request);
            server_hits.fetch_add(1, Ordering::SeqCst);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (port, hits)
}

fn percent_encode_all(value: &str) -> String {
    use std::fmt::Write as _;

    let mut encoded = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' | b'~' => {
                encoded.push(char::from(byte));
            }
            _ => {
                write!(encoded, "%{byte:02X}").expect("write to String cannot fail");
            }
        }
    }
    encoded
}

fn start_embedded() -> (
    stream_server::ServerHandle,
    tempfile::TempDir,
    tempfile::TempDir,
) {
    let config_dir = tempfile::tempdir().expect("config tempdir");
    let cache_dir = tempfile::tempdir().expect("cache tempdir");
    let handle = stream_server::start(stream_server::ServerConfig {
        http_addr: std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
        config_dir: Some(config_dir.path().join("config")),
        cache_dir: Some(cache_dir.path().join("cache")),
        ..stream_server::ServerConfig::default()
    })
    .expect("start embedded server");
    (handle, config_dir, cache_dir)
}

#[test]
fn stream_proxy_is_disabled_by_default_and_honors_the_setting() {
    let (handle, _config_dir, _cache_dir) = start_embedded();
    let base = format!("http://{}", handle.http_addr());
    // Two valid proxied requests happen later (after enabling); the
    // disabled/bad-header requests must never reach upstream.
    let (upstream_port, hits) = serve_n(2, "proxied-body");
    let target = format!("http://127.0.0.1:{upstream_port}/file.txt");

    // Default settings have proxyStreamsEnabled=false: refuse, no fetch.
    // Both URL shapes must route (trailing slash and not).
    for shape in [
        format!("{base}/proxy/?d={target}"),
        format!("{base}/proxy?d={target}"),
    ] {
        let disabled = reqwest::blocking::get(&shape).expect("proxy request while disabled");
        assert_eq!(
            disabled.status(),
            reqwest::StatusCode::FORBIDDEN,
            "disabled proxy must refuse before fetching: {shape}"
        );
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "disabled proxy must not contact upstream"
    );

    // Enable the setting the way the client does.
    let client = reqwest::blocking::Client::new();
    let enabled = client
        .post(format!("{base}/settings"))
        .json(&serde_json::json!({"proxyStreamsEnabled": true}))
        .send()
        .expect("post settings");
    assert!(
        enabled.status().is_success(),
        "settings post succeeds: {}",
        enabled.status()
    );

    // Malformed custom header (space in name) is a 400, not a handler panic.
    // Leave the `d=`/`&h=` separators literal and encode each value
    // separately, so the parser really finds both fields and reaches
    // header validation (encoding the separators too would 400 earlier
    // on the unparsable target and pass even with header checks removed).
    let segment = format!(
        "d={}&h={}",
        percent_encode_all(&target),
        percent_encode_all("Bad Name:val")
    );
    let bad_header = reqwest::blocking::get(format!("{base}/proxy/{segment}"))
        .expect("proxy request with bad custom header");
    assert_eq!(
        bad_header.status(),
        reqwest::StatusCode::BAD_REQUEST,
        "invalid custom header must be rejected, not panic the handler"
    );
    let bad_header_body = bad_header.text().expect("read bad-header body");
    assert!(
        bad_header_body.contains("Invalid custom header"),
        "rejection must come from custom-header validation specifically, got: {bad_header_body}"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "bad header never reaches upstream"
    );

    // Enabled proxy forwards normally, and the server is still alive after
    // the rejected requests above.
    let forwarded = reqwest::blocking::get(format!("{base}/proxy/?d={target}"))
        .expect("proxy request while enabled");
    assert_eq!(forwarded.status(), reqwest::StatusCode::OK);
    assert_eq!(forwarded.text().expect("body"), "proxied-body");
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    handle.shutdown().expect("shutdown");
    handle.join().expect("join");
}

#[test]
fn subtitle_proxy_blocks_private_hosts_and_bad_extensions() {
    let (handle, _config_dir, _cache_dir) = start_embedded();
    let base = format!("http://{}", handle.http_addr());
    let (upstream_port, hits) = serve_n(1, "should never be fetched");

    let private = reqwest::blocking::get(format!(
        "{base}/subtitles.vtt?from=http://127.0.0.1:{upstream_port}/local.srt"
    ))
    .expect("subtitle request to loopback");
    assert_eq!(
        private.status(),
        reqwest::StatusCode::FORBIDDEN,
        "loopback subtitle URLs are not public hosts"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    let bad_ext = reqwest::blocking::get(format!(
        "{base}/subtitles.exe?from=http://example.com/subs.srt"
    ))
    .expect("subtitle request with exe extension");
    assert_eq!(
        bad_ext.status(),
        reqwest::StatusCode::UNSUPPORTED_MEDIA_TYPE
    );

    handle.shutdown().expect("shutdown");
    handle.join().expect("join");
}
