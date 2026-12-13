//! Integration test for embedding the streaming server.

#[test]
fn starts_and_stops_embedded_server() {
    let config_dir = tempfile::tempdir().expect("create config tempdir");
    let cache_dir = tempfile::tempdir().expect("create cache tempdir");

    let handle = stream_server::start(stream_server::ServerConfig {
        // Tests must not compete with a running desktop instance (or another
        // test process) for the production port.
        http_addr: std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
        config_dir: Some(config_dir.path().join("config")),
        cache_dir: Some(cache_dir.path().join("cache")),
        ..stream_server::ServerConfig::default()
    })
    .expect("start embedded server");

    let response = reqwest::blocking::get(format!("http://{}/heartbeat", handle.http_addr()))
        .expect("request heartbeat")
        .error_for_status()
        .expect("heartbeat status ok");
    let body: serde_json::Value = response.json().expect("parse heartbeat json");
    assert_eq!(body["success"], true);

    handle.shutdown().expect("shutdown embedded server");
    assert_eq!(
        handle.join().expect("join embedded server"),
        Some(stream_server::ShutdownSource::External)
    );
}

#[test]
fn server_without_ephemeral_fallback_fails_when_requested_port_is_in_use() {
    // The standalone binary must keep failing loudly on a port conflict:
    // clients expect it on its fixed, well-known port.
    let occupied = std::net::TcpListener::bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0)))
        .expect("occupy a port");
    let occupied_addr = occupied.local_addr().expect("occupied listener addr");

    let config_dir = tempfile::tempdir().expect("create config tempdir");
    let cache_dir = tempfile::tempdir().expect("create cache tempdir");

    let error = stream_server::start(stream_server::ServerConfig {
        http_addr: occupied_addr,
        allow_ephemeral_port_fallback: false,
        config_dir: Some(config_dir.path().join("config")),
        cache_dir: Some(cache_dir.path().join("cache")),
        ..stream_server::ServerConfig::default()
    })
    .expect_err("start must fail when the requested port is in use and fallback is disabled");

    let message = format!("{error:#}");
    assert!(
        message.contains(&format!("failed to bind HTTP listener on {occupied_addr}")),
        "error must name the requested address: {message}"
    );
    assert!(
        error
            .chain()
            .find_map(|cause| cause.downcast_ref::<std::io::Error>())
            .is_some_and(|io| io.kind() == std::io::ErrorKind::AddrInUse),
        "error chain must preserve the AddrInUse bind cause: {message}"
    );
}

#[test]
fn embedded_server_falls_back_to_an_ephemeral_port_when_requested_port_is_in_use() {
    // Another app (e.g. the official Stremio desktop, whose server.js
    // holds port 11470) already listening on the requested address must
    // not abort embedded startup: the bound address is propagated to
    // clients, so a free ephemeral port is a safe substitute.
    let occupied = std::net::TcpListener::bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0)))
        .expect("occupy a port");
    let occupied_addr = occupied.local_addr().expect("occupied listener addr");

    let config_dir = tempfile::tempdir().expect("create config tempdir");
    let cache_dir = tempfile::tempdir().expect("create cache tempdir");

    let handle = stream_server::start(stream_server::ServerConfig {
        http_addr: occupied_addr,
        config_dir: Some(config_dir.path().join("config")),
        cache_dir: Some(cache_dir.path().join("cache")),
        ..stream_server::ServerConfig::default()
    })
    .expect("embedded server must start despite the requested port being in use");

    assert_ne!(
        handle.bound_http_addr(),
        occupied_addr,
        "server must not claim the occupied address"
    );
    assert_ne!(
        handle.bound_http_addr().port(),
        0,
        "fallback must bind a real ephemeral port"
    );

    let response = reqwest::blocking::get(format!("http://{}/heartbeat", handle.http_addr()))
        .expect("request heartbeat")
        .error_for_status()
        .expect("heartbeat status ok");
    let body: serde_json::Value = response.json().expect("parse heartbeat json");
    assert_eq!(body["success"], true);

    handle.shutdown().expect("shutdown embedded server");
    assert_eq!(
        handle.join().expect("join embedded server"),
        Some(stream_server::ShutdownSource::External)
    );
}
