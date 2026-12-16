use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc::{self, Receiver, TryRecvError}};

/// One bounded preparation lane. Cancelling a request invalidates publication but does not
/// free the lane until its worker returns; repeated close/open cannot multiply workers.
pub struct ReviewJobs<K, T> {
    active: Option<Active<K, T>>,
}

struct Active<K, T> {
    key: K,
    cancelled: Arc<AtomicBool>,
    result: Receiver<Option<Result<T, String>>>,
}

impl<K, T> Default for ReviewJobs<K, T> {
    fn default() -> Self { Self { active: None } }
}

pub enum Completion<K, T> {
    Finished(K, Result<T, String>),
    Cancelled,
}

impl<K, T: Send + 'static> ReviewJobs<K, T> {
    pub fn busy(&self) -> bool { self.active.is_some() }

    pub fn start(&mut self, key: K, prepare: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<bool, String> {
        if self.busy() { return Ok(false); }
        let (tx, result) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = cancelled.clone();
        std::thread::Builder::new().name("review-prepare".into()).spawn(move || {
            let output = if worker_cancelled.load(Ordering::Acquire) { None } else {
                let output = prepare();
                if worker_cancelled.load(Ordering::Acquire) { None } else { Some(output) }
            };
            let _ = tx.send(output);
        }).map_err(|e| format!("Cannot start diff preparation: {e}"))?;
        self.active = Some(Active { key, cancelled, result });
        Ok(true)
    }

    pub fn cancel_if(&mut self, predicate: impl FnOnce(&K) -> bool) {
        if let Some(active) = &self.active && predicate(&active.key) {
            active.cancelled.store(true, Ordering::Release);
        }
    }

    pub fn poll(&mut self) -> Option<Completion<K, T>> {
        let active = self.active.as_ref()?;
        let result = match active.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Some(Err("Diff preparation worker stopped".into())),
        };
        let active = self.active.take().expect("polled active job");
        if active.cancelled.load(Ordering::Acquire) { return Some(Completion::Cancelled); }
        Some(match result {
            Some(result) => Completion::Finished(active.key, result),
            None => Completion::Cancelled,
        })
    }
}

impl<K, T> Drop for ReviewJobs<K, T> {
    fn drop(&mut self) {
        if let Some(active) = &self.active { active.cancelled.store(true, Ordering::Release); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn complete<K, T: Send + 'static>(jobs: &mut ReviewJobs<K, T>) -> Completion<K, T> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(result) = jobs.poll() { return result; }
            assert!(Instant::now() < deadline, "worker timeout");
            std::thread::yield_now();
        }
    }

    #[test]
    fn cancellation_holds_lane_and_disallows_stale_publication() {
        let mut jobs = ReviewJobs::default();
        let (entered, entered_rx) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        assert!(jobs.start(7, move || { entered.send(()).unwrap(); release_rx.recv().unwrap(); Ok(41) }).unwrap());
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        jobs.cancel_if(|key| *key == 7);
        for _ in 0..100 { assert!(!jobs.start(7, || panic!("duplicate worker")).unwrap()); assert!(jobs.poll().is_none()); }
        release.send(()).unwrap();
        assert!(matches!(complete(&mut jobs), Completion::Cancelled));
        assert!(jobs.start(7, || Ok(42)).unwrap());
        assert!(matches!(complete(&mut jobs), Completion::Finished(7, Ok(42))));
        assert!(!jobs.busy());
    }

    #[test]
    fn completion_errors_and_panics_release_lane() {
        let mut jobs = ReviewJobs::<u32, u32>::default();
        assert!(jobs.start(1, || Err("invalid snapshot".into())).unwrap());
        assert!(matches!(complete(&mut jobs), Completion::Finished(1, Err(e)) if e == "invalid snapshot"));
        assert!(jobs.start(2, || panic!("fixture")).unwrap());
        assert!(matches!(complete(&mut jobs), Completion::Finished(2, Err(_))));
        assert!(jobs.start(3, || Ok(5)).unwrap());
        jobs.cancel_if(|key| *key == 99);
        assert!(matches!(complete(&mut jobs), Completion::Finished(3, Ok(5))));
    }

    #[test]
    fn finished_but_unpolled_result_can_be_invalidated() {
        let mut jobs = ReviewJobs::default();
        let (ready, ready_rx) = mpsc::channel();
        jobs.start(1, move || { ready.send(()).unwrap(); Ok(10) }).unwrap();
        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        jobs.cancel_if(|_| true);
        assert!(matches!(complete(&mut jobs), Completion::Cancelled));
    }
}
