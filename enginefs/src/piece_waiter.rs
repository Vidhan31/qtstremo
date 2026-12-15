//! Piece waiter registry for notification-based streaming
//!
//! Instead of polling `have_piece()`, streams register their waker here.
//! Once piece bytes are cached and readable, we wake all waiters for that piece.

use parking_lot::RwLock;
use std::collections::HashMap;
use std::task::Waker;

type PieceKey = (String, i32);

/// Registry of wakers waiting for specific pieces
#[derive(Debug)]
pub struct PieceWaiterRegistry {
    /// Maps (`info_hash`, `piece_idx`) -> list of waiting wakers
    waiters: RwLock<HashMap<PieceKey, HashMap<usize, Waker>>>,
}

impl PieceWaiterRegistry {
    /// Creates an empty piece waiter registry.
    pub fn new() -> Self {
        Self {
            waiters: RwLock::new(HashMap::new()),
        }
    }

    /// Register a waker to be notified when a piece finishes downloading
    /// Synchronous - safe to call from `poll_read`
    pub fn register(&self, info_hash: &str, piece: i32, stream_id: usize, waker: Waker) {
        let key = (crate::lowercased_info_hash(info_hash).into_owned(), piece);
        self.waiters
            .write()
            .entry(key)
            .or_default()
            .insert(stream_id, waker);
    }

    /// Called once piece data is readable from cache - wake all waiters for this piece
    pub fn notify_piece_finished(&self, info_hash: &str, piece: i32) {
        let key = (crate::lowercased_info_hash(info_hash).into_owned(), piece);
        // Drain under the lock, but wake after the guard is dropped:
        // a re-entrant waker must not deadlock on this registry.
        let waker_list = { self.waiters.write().remove(&key) };
        if let Some(waker_list) = waker_list {
            let count = waker_list.len();
            for (_, waker) in waker_list {
                waker.wake();
            }
            if count > 0 {
                tracing::trace!(
                    "PieceWaiterRegistry: Woke {} waiters for piece {} of {}",
                    count,
                    piece,
                    info_hash
                );
            }
        }
    }

    /// Clear all waiters for a torrent (called when torrent is removed).
    /// Removed wakers are woken so the owning streams re-poll immediately
    /// (and observe the torrent is gone) instead of sleeping until their
    /// next retry tick.
    pub fn clear_torrent(&self, info_hash: &str) {
        let info_hash_lower = crate::lowercased_info_hash(info_hash).into_owned();
        let drained: Vec<Waker> = {
            let mut waiters = self.waiters.write();
            let mut drained = Vec::new();
            waiters.retain(|(hash, _), stream_waiters| {
                if hash == &info_hash_lower {
                    drained.extend(stream_waiters.drain().map(|(_, waker)| waker));
                    false
                } else {
                    true
                }
            });
            drained
        };
        for waker in drained {
            waker.wake();
        }
    }

    /// Remove all waiters registered by a stream.
    pub fn unregister_stream(&self, stream_id: usize) {
        let mut waiters = self.waiters.write();
        waiters.retain(|_, stream_waiters| {
            stream_waiters.remove(&stream_id);
            !stream_waiters.is_empty()
        });
    }

    /// Returns current waiter counts across all tracked pieces.
    pub fn stats(&self) -> PieceWaiterStats {
        let waiters = self.waiters.read();
        let keys = u64::try_from(waiters.len()).unwrap_or(u64::MAX);
        let wakers = waiters
            .values()
            .map(|v| u64::try_from(v.len()).unwrap_or(u64::MAX))
            .sum();
        PieceWaiterStats { keys, wakers }
    }
}

/// Snapshot of active piece waiter counts.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct PieceWaiterStats {
    /// Number of distinct `(info_hash, piece)` keys with active waiters.
    pub keys: u64,
    /// Total number of registered stream wakers.
    pub wakers: u64,
}

impl Default for PieceWaiterRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::PieceWaiterRegistry;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        task::{Wake, Waker},
    };

    struct CountingWake(Arc<AtomicUsize>);

    impl Wake for CountingWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn counting_waker() -> (Waker, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        (
            Waker::from(Arc::new(CountingWake(Arc::clone(&count)))),
            count,
        )
    }

    #[test]
    fn register_replaces_waker_for_same_stream() {
        let registry = PieceWaiterRegistry::new();
        let waker = Waker::noop().clone();

        registry.register("ABC", 7, 1, waker.clone());
        registry.register("abc", 7, 1, waker);

        let stats = registry.stats();
        assert_eq!(stats.keys, 1);
        assert_eq!(stats.wakers, 1);
    }

    #[test]
    fn unregister_stream_removes_stale_waiters() {
        let registry = PieceWaiterRegistry::new();
        let waker = Waker::noop().clone();

        registry.register("abc", 7, 1, waker.clone());
        registry.register("abc", 7, 2, waker.clone());
        registry.register("abc", 8, 1, waker);

        registry.unregister_stream(1);

        let stats = registry.stats();
        assert_eq!(stats.keys, 1);
        assert_eq!(stats.wakers, 1);
    }

    #[test]
    fn notify_count_onell_waiters_once_and_forgets_them() {
        let registry = PieceWaiterRegistry::new();
        let (waker_one, count_one) = counting_waker();
        let (waker_two, count_two) = counting_waker();
        registry.register("abc", 7, 1, waker_one);
        registry.register("abc", 7, 2, waker_two);

        registry.notify_piece_finished("ABC", 7);

        assert_eq!(count_one.load(Ordering::SeqCst), 1);
        assert_eq!(count_two.load(Ordering::SeqCst), 1);
        assert_eq!(registry.stats().keys, 0);

        registry.notify_piece_finished("abc", 7);
        assert_eq!(count_one.load(Ordering::SeqCst), 1);
        assert_eq!(count_two.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn notify_for_another_piece_does_not_wake() {
        let registry = PieceWaiterRegistry::new();
        let (task_waker, wake_count) = counting_waker();
        registry.register("abc", 7, 1, task_waker);

        registry.notify_piece_finished("abc", 8);

        assert_eq!(wake_count.load(Ordering::SeqCst), 0);
        assert_eq!(registry.stats().wakers, 1);
    }

    #[test]
    fn reregistering_a_stream_replaces_its_waker() {
        let registry = PieceWaiterRegistry::new();
        let (first, wakes_first) = counting_waker();
        let (second, wakes_second) = counting_waker();
        registry.register("abc", 7, 1, first);
        registry.register("abc", 7, 1, second);

        registry.notify_piece_finished("abc", 7);

        assert_eq!(wakes_first.load(Ordering::SeqCst), 0);
        assert_eq!(wakes_second.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn clear_torrent_leaves_other_torrents_waiters_intact() {
        let registry = PieceWaiterRegistry::new();
        let (waker_one, count_one) = counting_waker();
        let (waker_two, count_two) = counting_waker();
        registry.register("aaa", 7, 1, waker_one);
        registry.register("bbb", 7, 1, waker_two);

        registry.clear_torrent("AAA");
        assert_eq!(registry.stats().keys, 1);
        assert_eq!(registry.stats().wakers, 1);
        assert_eq!(
            count_one.load(Ordering::SeqCst),
            1,
            "clear wakes the cleared torrent's waiters so streams re-poll now"
        );
        assert_eq!(
            count_two.load(Ordering::SeqCst),
            0,
            "clear must not wake other torrents' waiters"
        );

        registry.notify_piece_finished("aaa", 7);
        assert_eq!(count_one.load(Ordering::SeqCst), 1, "no double wake");
        registry.notify_piece_finished("bbb", 7);
        assert_eq!(count_two.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn stats_count_keys_and_wakers_independently() {
        let registry = PieceWaiterRegistry::new();
        let waker = Waker::noop().clone();
        registry.register("aaa", 7, 1, waker.clone());
        registry.register("aaa", 7, 2, waker.clone());
        registry.register("aaa", 8, 1, waker);

        let stats = registry.stats();
        assert_eq!(stats.keys, 2);
        assert_eq!(stats.wakers, 3);
    }

    #[test]
    fn unregistering_an_unknown_stream_is_a_noop() {
        let registry = PieceWaiterRegistry::new();
        registry.register("abc", 7, 1, Waker::noop().clone());

        registry.unregister_stream(99);

        let stats = registry.stats();
        assert_eq!(stats.keys, 1);
        assert_eq!(stats.wakers, 1);
    }
}
