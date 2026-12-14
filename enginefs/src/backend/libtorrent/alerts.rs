use std::collections::HashMap;
use std::sync::Arc;

use libtorrent_sys::AlertInfo;
use parking_lot::Mutex;
use tokio::sync::broadcast;

const ALERT_CHANNEL_CAPACITY: usize = 512;
type PieceResult = Result<Arc<Vec<u8>>, Arc<str>>;
type PieceKey = (String, i32);

/// Allowlisted log rendering of a native alert message. libtorrent
/// messages can embed tracker passkeys in URL paths, credentials, and
/// full local file paths, none of which may reach shareable logs, so the
/// arbitrary message text is never emitted: only a fixed failure
/// classification derived from keywords, plus the sanitized origin
/// (scheme/host/explicit port, no userinfo/path/query) of the first URL
/// in the message when there is one.
pub(crate) fn alert_message_for_log(message: &str) -> String {
    let lowered = message.to_ascii_lowercase();
    let classification = if lowered.contains("tracker") || lowered.contains("announce") {
        "tracker_failure"
    } else if lowered.contains("hash") {
        "hash_failure"
    } else if lowered.contains("metadata") {
        "metadata_failure"
    } else if lowered.contains("listen") {
        "listen_failure"
    } else if lowered.contains("disk") || lowered.contains("no space") {
        "disk_failure"
    } else if lowered.contains("out of memory") {
        "out_of_memory"
    } else if lowered.contains("piece") {
        "piece_failure"
    } else if lowered.contains("file") {
        "file_failure"
    } else if lowered.contains("peer") || lowered.contains("banned") {
        "peer_failure"
    } else if lowered.contains("performance") {
        "performance_warning"
    } else if lowered.contains("error") || lowered.contains("failed") || lowered.contains("failure")
    {
        "alert_error"
    } else if lowered.contains("warning") || lowered.contains("warn") {
        "alert_warning"
    } else {
        "alert"
    };

    let origin = message.split_whitespace().find_map(|raw| {
        let token = raw.trim_matches(|ch: char| {
            matches!(
                ch,
                '"' | '\'' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | ';' | ':'
            )
        });
        let parsed = url::Url::parse(token).ok()?;
        let scheme = parsed.scheme();
        if scheme.is_empty() || !token.contains("://") {
            return None;
        }
        let origin = parsed.origin().ascii_serialization();
        if origin != "null" {
            return Some(origin);
        }
        let host = parsed.host_str()?;
        let host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        Some(match parsed.port() {
            Some(port) => format!("{scheme}://{host}:{port}"),
            None => format!("{scheme}://{host}"),
        })
    });

    match origin {
        Some(origin) => format!("{classification} ({origin})"),
        None => classification.to_owned(),
    }
}

/// Observability decision for alerts the pump does not otherwise handle.
/// `None` means the pump's dedicated piece/hash/performance branches own
/// the log line. Everything else (metadata, torrent/tracker errors,
/// session errors with no info_hash) would otherwise vanish silently.
pub(crate) fn summarize_alert(alert: &AlertInfo) -> Option<(tracing::Level, &'static str)> {
    if alert.alert_type == libtorrent_sys::get_piece_finished_alert_type()
        || alert.alert_type == libtorrent_sys::get_hash_failed_alert_type()
        || alert.alert_type == libtorrent_sys::get_performance_alert_type()
    {
        return None;
    }
    let what = alert.what.as_str();
    if alert.alert_type == libtorrent_sys::get_metadata_received_alert_type()
        || what == "torrent_finished_alert"
    {
        Some((tracing::Level::INFO, "torrent lifecycle milestone"))
    } else if what.contains("error") || what.contains("failed") {
        Some((
            tracing::Level::WARN,
            "torrent/session alert needs attention",
        ))
    } else {
        Some((tracing::Level::DEBUG, "libtorrent alert"))
    }
}

/// Fan-out for torrent alerts consumed by latency-sensitive playback operations.
///
/// Callers subscribe before submitting an asynchronous libtorrent operation, so
/// an acknowledgement cannot be lost between the native call and the wait.
pub(crate) struct LibtorrentAlertHub {
    senders: Mutex<HashMap<String, broadcast::Sender<AlertInfo>>>,
    piece_senders: Mutex<HashMap<PieceKey, broadcast::Sender<PieceResult>>>,
}

impl LibtorrentAlertHub {
    pub(crate) fn new() -> Self {
        Self {
            senders: Mutex::new(HashMap::new()),
            piece_senders: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn subscribe(&self, info_hash: &str) -> broadcast::Receiver<AlertInfo> {
        let info_hash = info_hash.to_lowercase();
        let mut senders = self.senders.lock();
        senders
            .entry(info_hash)
            .or_insert_with(|| broadcast::channel(ALERT_CHANNEL_CAPACITY).0)
            .subscribe()
    }

    pub(crate) fn dispatch(&self, alert: &mut AlertInfo) {
        if alert.info_hash.is_empty() {
            return;
        }

        let info_hash = alert.info_hash.to_lowercase();
        if alert.alert_type == libtorrent_sys::get_read_piece_alert_type() && alert.piece_index >= 0
        {
            let result = if alert.piece_data.is_empty() {
                Err(Arc::<str>::from(format!(
                    "libtorrent returned no data for piece {}",
                    alert.piece_index
                )))
            } else {
                Ok(Arc::new(std::mem::take(&mut alert.piece_data)))
            };
            if let Some(sender) = self
                .piece_senders
                .lock()
                .remove(&(info_hash.clone(), alert.piece_index))
            {
                let _ = sender.send(result);
            }
        } else if alert.alert_type == libtorrent_sys::get_file_error_alert_type() {
            let error = Arc::<str>::from(alert.message.clone());
            let failed = {
                let mut senders = self.piece_senders.lock();
                let keys = senders
                    .keys()
                    .filter(|(hash, _)| hash == &info_hash)
                    .cloned()
                    .collect::<Vec<_>>();
                keys.into_iter()
                    .filter_map(|key| senders.remove(&key))
                    .collect::<Vec<_>>()
            };
            for sender in failed {
                let _ = sender.send(Err(error.clone()));
            }
        }

        let sender = {
            let mut senders = self.senders.lock();
            senders
                .entry(info_hash)
                .or_insert_with(|| broadcast::channel(ALERT_CHANNEL_CAPACITY).0)
                .clone()
        };
        let _ = sender.send(alert.clone());
    }

    pub(crate) fn remove_torrent(&self, info_hash: &str) {
        let info_hash = info_hash.to_lowercase();
        self.senders.lock().remove(&info_hash);
        self.piece_senders
            .lock()
            .retain(|(hash, _), _| hash != &info_hash);
    }

    pub(crate) async fn read_piece(
        &self,
        mut handle: libtorrent_sys::LibtorrentHandle,
        info_hash: &str,
        piece: i32,
        piece_priority: i32,
        deadline_ms: i32,
        timeout: std::time::Duration,
    ) -> std::io::Result<Arc<Vec<u8>>> {
        let key = (info_hash.to_lowercase(), piece);
        let (mut receiver, submit_native_request) = {
            let mut senders = self.piece_senders.lock();
            if let Some(sender) = senders.get(&key) {
                (sender.subscribe(), false)
            } else {
                let (sender, receiver) = broadcast::channel(1);
                senders.insert(key.clone(), sender);
                (receiver, true)
            }
        };

        if submit_native_request {
            let already_verified = handle.have_piece(piece);
            if already_verified {
                if let Err(error) = handle.read_piece(piece)
                    && let Some(sender) = self.piece_senders.lock().remove(&key)
                {
                    let _ = sender.send(Err(Arc::<str>::from(error.to_string())));
                }
            } else {
                handle.set_piece_priority(piece, piece_priority);
                handle.set_piece_deadline_with_alert(piece, deadline_ms, true);
            }
            tracing::debug!(
                info_hash = %key.0,
                piece,
                already_verified,
                "submitted coalesced libtorrent piece-byte request"
            );
        }

        let result = tokio::time::timeout(timeout, receiver.recv()).await;
        match result {
            Ok(Ok(Ok(data))) => Ok(data),
            Ok(Ok(Err(error))) => Err(std::io::Error::other(error.to_string())),
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => Err(std::io::Error::other(format!(
                "piece broker lagged while reading piece {piece}"
            ))),
            Ok(Err(broadcast::error::RecvError::Closed)) => Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "libtorrent piece broker closed",
            )),
            Err(_) => {
                let mut senders = self.piece_senders.lock();
                if senders
                    .get(&key)
                    .is_some_and(|sender| sender.receiver_count() <= 1)
                {
                    senders.remove(&key);
                }
                Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("timed out reading torrent piece {piece}"),
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_alert(alert_type: i32, what: &str, message: &str) -> AlertInfo {
        AlertInfo {
            alert_type,
            category: 0,
            what: what.to_owned(),
            message: message.to_owned(),
            timestamp: 0,
            info_hash: String::new(),
            piece_index: -1,
            piece_data: Vec::new(),
        }
    }

    #[test]
    fn alert_summaries_cover_session_errors_and_skip_pump_owned_types() {
        // Session-level alerts have no info_hash and used to vanish.
        let listen_failed = sample_alert(0, "listen_failed_alert", "failed to listen");
        assert_eq!(
            summarize_alert(&listen_failed),
            Some((
                tracing::Level::WARN,
                "torrent/session alert needs attention"
            ))
        );
        let metadata = sample_alert(
            libtorrent_sys::get_metadata_received_alert_type(),
            "metadata_received_alert",
            "",
        );
        assert_eq!(
            summarize_alert(&metadata),
            Some((tracing::Level::INFO, "torrent lifecycle milestone"))
        );
        let piece = sample_alert(
            libtorrent_sys::get_piece_finished_alert_type(),
            "piece_finished_alert",
            "",
        );
        assert_eq!(summarize_alert(&piece), None);

        let rendered = alert_message_for_log("http://127.0.0.1/x?token=sekrit refused");
        assert!(!rendered.contains("sekrit"), "{rendered}");
        assert!(!rendered.contains("/x"), "{rendered}");

        // Arbitrary native text (paths, passkeys, userinfo) never reaches
        // the log; only the classification and sanitized origin do.
        let rendered = alert_message_for_log(
            "tracker error: udp://user:pw@tracker.example:1337/announce/sekrit failed",
        );
        assert_eq!(rendered, "tracker_failure (udp://tracker.example:1337)");
        let rendered =
            alert_message_for_log("failed to open /home/alice/Movies/Film.mkv: permission denied");
        assert!(!rendered.contains("alice"), "{rendered}");
        assert!(!rendered.contains("/home"), "{rendered}");
        let rendered = alert_message_for_log("hash check failed for /secret/path piece 3");
        assert_eq!(rendered, "hash_failure");
    }

    #[tokio::test]
    async fn dispatch_routes_alert_to_matching_torrent() {
        let hub = LibtorrentAlertHub::new();
        let mut receiver = hub.subscribe("ABC");
        let mut alert = AlertInfo {
            alert_type: 97,
            category: 0,
            what: String::new(),
            message: String::new(),
            timestamp: 0,
            info_hash: "abc".to_string(),
            piece_index: -1,
            piece_data: Vec::new(),
        };
        hub.dispatch(&mut alert);

        let alert = receiver.recv().await.expect("matching alert");
        assert_eq!(alert.alert_type, 97);
    }

    #[tokio::test]
    async fn read_piece_alert_moves_bytes_into_shared_broker_result() {
        let hub = LibtorrentAlertHub::new();
        let (sender, mut receiver) = broadcast::channel(1);
        hub.piece_senders
            .lock()
            .insert(("abc".to_string(), 7), sender);
        let mut alert = AlertInfo {
            alert_type: libtorrent_sys::get_read_piece_alert_type(),
            category: 0,
            what: String::new(),
            message: String::new(),
            timestamp: 0,
            info_hash: "ABC".to_string(),
            piece_index: 7,
            piece_data: vec![1, 2, 3, 4],
        };

        hub.dispatch(&mut alert);

        let data = receiver
            .recv()
            .await
            .expect("broker result")
            .expect("bytes");
        assert_eq!(data.as_slice(), [1, 2, 3, 4]);
        assert!(alert.piece_data.is_empty());
        assert!(hub.piece_senders.lock().is_empty());
    }
}
