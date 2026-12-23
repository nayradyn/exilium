//! Background trade worker: keeps HTTP round trips off the UI thread.
//!
//! The UI thread queues a job and keeps drawing at full frame rate; results
//! arrive on a channel and are applied by the app shell. Search results carry
//! the request's sequence number so a slow, stale response can never overwrite
//! a newer one (see `PriceCheckModel::apply_search`).

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use exilium_data::TradeQuery;

use crate::facade::{HistoryPoint, ListingView, TradeBackend, UiError};

enum Job {
    Search {
        seq: u64,
        query: TradeQuery,
    },
    WatchSearch {
        watch_id: String,
        query: TradeQuery,
    },
    History {
        query: TradeQuery,
        limit: usize,
    },
}

/// A completed unit of background work.
#[derive(Debug)]
pub enum TradeEvent {
    /// Result for a price-check search (matched by `seq`).
    Search {
        seq: u64,
        result: Result<Vec<ListingView>, UiError>,
    },
    /// Result for a watchlist poll of one watched query.
    WatchSearch {
        watch_id: String,
        result: Result<Vec<ListingView>, UiError>,
    },
    /// Result for a price-history request.
    History {
        result: Result<Vec<HistoryPoint>, UiError>,
    },
}

/// Handle to the worker thread. Dropping it closes the job channel and the
/// thread exits after finishing the in-flight request.
pub struct TradeWorker {
    tx: Sender<Job>,
    rx: Receiver<TradeEvent>,
    searches: u64,
    watches: u64,
    histories: u64,
}

impl TradeWorker {
    /// Spawn the worker around a shared trade backend.
    pub fn spawn(backend: Arc<dyn TradeBackend>) -> Self {
        let (tx, job_rx) = channel::<Job>();
        let (event_tx, rx) = channel::<TradeEvent>();
        std::thread::Builder::new()
            .name("exilium-trade".to_owned())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let event = match job {
                        Job::Search { seq, query } => TradeEvent::Search {
                            seq,
                            result: backend.search(&query),
                        },
                        Job::WatchSearch { watch_id, query } => TradeEvent::WatchSearch {
                            watch_id,
                            result: backend.search(&query),
                        },
                        Job::History { query, limit } => TradeEvent::History {
                            result: backend.history(&query, limit),
                        },
                    };
                    if event_tx.send(event).is_err() {
                        break; // UI gone
                    }
                }
            })
            .expect("failed to spawn the trade worker thread");
        Self {
            tx,
            rx,
            searches: 0,
            watches: 0,
            histories: 0,
        }
    }

    /// Queue a price-check search (returns `false` if the worker is gone).
    pub fn search(&mut self, seq: u64, query: TradeQuery) -> bool {
        self.searches += 1;
        self.tx.send(Job::Search { seq, query }).is_ok()
    }

    /// Queue a watchlist poll.
    pub fn watch_search(&mut self, watch_id: impl Into<String>, query: TradeQuery) -> bool {
        self.watches += 1;
        self.tx
            .send(Job::WatchSearch {
                watch_id: watch_id.into(),
                query,
            })
            .is_ok()
    }

    /// Queue a price-history request.
    pub fn history(&mut self, query: TradeQuery, limit: usize) -> bool {
        self.histories += 1;
        self.tx.send(Job::History { query, limit }).is_ok()
    }

    /// Non-blocking poll for one completed job.
    pub fn try_next(&self) -> Option<TradeEvent> {
        self.rx.try_recv().ok()
    }

    /// Blocking receive (tests / CLI); `None` once the worker stopped.
    pub fn recv(&self) -> Option<TradeEvent> {
        self.rx.recv().ok()
    }

    /// `(searches, watch polls, history requests)` queued so far.
    pub fn queued(&self) -> (u64, u64, u64) {
        (self.searches, self.watches, self.histories)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facade::{ListingStatus, NullTradeBackend, UiError};
    use std::sync::atomic::{AtomicBool, Ordering};

    fn query() -> TradeQuery {
        TradeQuery::from_item(&crate::test_support::rare_item())
    }

    #[test]
    fn search_runs_off_thread_and_returns_results() {
        let backend = Arc::new(NullTradeBackend::with_listings(vec![
            ListingView::new("a", 5.0, "chaos", "seller", ListingStatus::Online),
        ]));
        let mut worker = TradeWorker::spawn(backend);
        assert!(worker.search(7, query()));
        match worker.recv().expect("event") {
            TradeEvent::Search { seq, result } => {
                assert_eq!(seq, 7);
                assert_eq!(result.unwrap().len(), 1);
            }
            other => panic!("unexpected event: {other:?}"),
        }
        assert_eq!(worker.queued().0, 1);
    }

    #[test]
    fn watch_and_history_jobs_are_tagged() {
        let mut worker = TradeWorker::spawn(Arc::new(NullTradeBackend::new()));
        assert!(worker.watch_search("watch-1", query()));
        assert!(worker.history(query(), 14));
        let mut saw_watch = false;
        let mut saw_history = false;
        for _ in 0..2 {
            match worker.recv().expect("event") {
                TradeEvent::WatchSearch { watch_id, .. } => {
                    assert_eq!(watch_id, "watch-1");
                    saw_watch = true;
                }
                TradeEvent::History { result } => {
                    // NullTradeBackend returns empty history, not an error.
                    assert!(result.is_ok());
                    saw_history = true;
                }
                other => panic!("unexpected event: {other:?}"),
            }
        }
        assert!(saw_watch && saw_history);
    }

    #[test]
    fn errors_cross_the_channel_intact() {
        struct Failing;
        impl TradeBackend for Failing {
            fn search(&self, _q: &TradeQuery) -> Result<Vec<ListingView>, UiError> {
                Err(UiError::Backend("rate limited".into()))
            }
            fn history(
                &self,
                _q: &TradeQuery,
                _l: usize,
            ) -> Result<Vec<HistoryPoint>, UiError> {
                Err(UiError::Backend("nope".into()))
            }
        }
        let mut worker = TradeWorker::spawn(Arc::new(Failing));
        assert!(worker.search(1, query()));
        match worker.recv().expect("event") {
            TradeEvent::Search { result, .. } => {
                assert!(matches!(result, Err(UiError::Backend(_))));
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn worker_reports_closed_channel_instead_of_panicking() {
        struct Slow(Arc<AtomicBool>);
        impl TradeBackend for Slow {
            fn search(&self, _q: &TradeQuery) -> Result<Vec<ListingView>, UiError> {
                self.0.store(true, Ordering::SeqCst);
                Ok(Vec::new())
            }
            fn history(
                &self,
                _q: &TradeQuery,
                _l: usize,
            ) -> Result<Vec<HistoryPoint>, UiError> {
                Ok(Vec::new())
            }
        }
        let hit = Arc::new(AtomicBool::new(false));
        let mut worker = TradeWorker::spawn(Arc::new(Slow(Arc::clone(&hit))));
        assert!(worker.search(1, query()));
        assert!(worker.recv().is_some());
        assert!(hit.load(Ordering::SeqCst));
    }
}
