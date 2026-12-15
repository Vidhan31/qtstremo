use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use url::Url;

const UDP_CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(2);

/// Origin only: private-tracker announce URLs embed passkeys in the path.
/// Tuple origins (http/https) serialize directly; opaque origins (udp)
/// would render as bare `null`, so render scheme/host/explicit port
/// instead. Userinfo, path, query and fragment are always omitted.
fn tracker_host_for_log(url: &Url) -> String {
    match url.origin() {
        url::Origin::Tuple(_, _, _) => url.origin().ascii_serialization(),
        url::Origin::Opaque(_) => {
            let Some(host) = url.host_str() else {
                return "<unknown-host>".to_owned();
            };
            let host = if host.contains(':') && !host.starts_with('[') {
                format!("[{host}]")
            } else {
                host.to_owned()
            };
            match url.port() {
                Some(port) => format!("{}://{host}:{port}", url.scheme()),
                None => format!("{}://{host}", url.scheme()),
            }
        }
    }
}

/// Probes HTTP and UDP torrent trackers by round-trip latency.
#[derive(Debug)]
pub struct TrackerProber;

impl TrackerProber {
    /// Probes `trackers` concurrently and returns them sorted fastest-first.
    pub async fn rank_trackers(trackers: Vec<String>) -> Vec<String> {
        let mut results = Vec::new();

        // One shared client for every HTTP probe (connection pooling,
        // one TLS config) instead of building one per tracker.
        let http_client = reqwest::Client::builder()
            .timeout(HTTP_CONNECT_TIMEOUT)
            .build()
            .ok();
        if http_client.is_none() {
            tracing::debug!("failed to build tracker probe client; HTTP probes skipped");
        }

        let mut handles = Vec::new();
        for tracker in trackers {
            let http_client = http_client.clone();
            handles.push(tokio::spawn(async move {
                let rtt = Self::probe(&tracker, http_client.as_ref()).await;
                (tracker, rtt)
            }));
        }

        let mut reachable: usize = 0;
        let mut panicked: usize = 0;
        for handle in handles {
            match handle.await {
                Ok((tracker, rtt)) => {
                    if let Some(duration) = rtt {
                        reachable += 1;
                        results.push((tracker, duration));
                    } else {
                        // If probe failed, push to end with max duration
                        results.push((tracker, Duration::from_hours(1)));
                    }
                }
                Err(error) => {
                    panicked += 1;
                    tracing::warn!(error = %error, "tracker probe task failed");
                }
            }
        }

        // Sort by RTT
        results.sort_by_key(|k| k.1);
        tracing::debug!(
            reachable,
            total = results.len(),
            panicked,
            "tracker probe ranking complete"
        );

        // Return just the URLs
        results.into_iter().map(|(url, _)| url).collect()
    }

    async fn probe(url_str: &str, http_client: Option<&reqwest::Client>) -> Option<Duration> {
        let url = match Url::parse(url_str) {
            Ok(url) => url,
            Err(error) => {
                tracing::debug!(error = %error, "skipping unparsable tracker URL");
                return None;
            }
        };

        match url.scheme() {
            "http" | "https" => Self::probe_http(&url, http_client).await,
            "udp" => Self::probe_udp(&url).await,
            scheme => {
                tracing::debug!(host = %tracker_host_for_log(&url), scheme, "skipping tracker with unsupported scheme");
                None
            }
        }
    }

    async fn probe_http(url: &Url, client: Option<&reqwest::Client>) -> Option<Duration> {
        let client = client?;

        let start = Instant::now();
        // Just try to fetch the root or scrape - HEAD might be enough to verify connectivity
        // Many trackers return 400 or similar on root, but if we get a response, it's alive.
        let result = client.head(url.clone()).send().await;

        match result {
            Ok(_) => Some(start.elapsed()),
            Err(_) => {
                // Try GET if HEAD fails
                match client.get(url.clone()).send().await {
                    Ok(_) => Some(start.elapsed()),
                    Err(error) => {
                        tracing::debug!(host = %tracker_host_for_log(url), error = %error.without_url(), "HTTP tracker probe failed");
                        None
                    }
                }
            }
        }
    }

    async fn probe_udp(url: &Url) -> Option<Duration> {
        let host = url.host_str()?;
        let port = url.port().unwrap_or(80);
        let addr = format!("{host}:{port}");

        // Resolve address first
        let socket = match UdpSocket::bind("0.0.0.0:0").await {
            Ok(socket) => socket,
            Err(error) => {
                tracing::debug!(host = %tracker_host_for_log(url), error = %error, "UDP tracker probe socket bind failed");
                return None;
            }
        };
        if let Err(error) = socket.connect(&addr).await {
            tracing::debug!(host = %tracker_host_for_log(url), error = %error, "UDP tracker probe connect failed");
            return None;
        }

        // UDP Tracker Protocol - Connect Request
        // Offset  Size    Name            Value
        // 0       64      protocol_id     0x41727101980 // magic constant
        // 8       32      action          0 // connect
        // 12      32      transaction_id

        let protocol_id: u64 = 0x0417_2710_1980;
        let action: u32 = 0;
        let transaction_id: u32 = 12345; // simplified

        let mut buf = [0u8; 16];
        buf[0..8].copy_from_slice(&protocol_id.to_be_bytes());
        buf[8..12].copy_from_slice(&action.to_be_bytes());
        buf[12..16].copy_from_slice(&transaction_id.to_be_bytes());

        let start = Instant::now();
        if let Err(error) = socket.send(&buf).await {
            tracing::debug!(host = %tracker_host_for_log(url), error = %error, "UDP tracker probe send failed");
            return None;
        }

        let mut recv_buf = [0u8; 16];
        let timeout = tokio::time::timeout(UDP_CONNECT_TIMEOUT, socket.recv(&mut recv_buf));

        match timeout.await {
            Ok(Ok(n)) if n >= 8 => {
                // Check action (0) and transaction_id (12345)
                let recv_action =
                    u32::from_be_bytes([recv_buf[0], recv_buf[1], recv_buf[2], recv_buf[3]]);
                let recv_trans_id =
                    u32::from_be_bytes([recv_buf[4], recv_buf[5], recv_buf[6], recv_buf[7]]);

                if recv_action == 0 && recv_trans_id == transaction_id {
                    Some(start.elapsed())
                } else {
                    tracing::debug!(host = %tracker_host_for_log(url), "UDP tracker probe response did not match connect handshake");
                    None
                }
            }
            _ => {
                tracing::debug!(host = %tracker_host_for_log(url), "UDP tracker probe timed out or failed");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::tracker_host_for_log;

    #[test]
    fn tracker_origins_omit_credentials_and_paths() {
        let udp = url::Url::parse("udp://user:pw@tracker.example:1337/announce?passkey=sekrit")
            .expect("valid udp tracker url");
        assert_eq!(tracker_host_for_log(&udp), "udp://tracker.example:1337");

        let http = url::Url::parse("https://user:pw@tracker.example:8443/announce?passkey=sekrit")
            .expect("valid https tracker url");
        assert_eq!(tracker_host_for_log(&http), "https://tracker.example:8443");
    }
}
