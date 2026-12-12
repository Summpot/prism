//! Epoch ownership for traffic and link counters. A slot changes epoch by
//! publishing fresh counters, so a concurrent record can never be zeroed out.
use arc_swap::ArcSwap;
use std::sync::Arc;

struct Bucket<T> {
    epoch: u64,
    counters: T,
}

// Take one read guard for a normal window. Bound the copy on rotation for
// larger custom windows, which can have an arbitrary number of buckets.
const PAGE_SIZE: usize = super::WINDOW_BUCKETS;
type Page<T> = Vec<Option<Arc<Bucket<T>>>>;

pub(super) struct Buckets<T> {
    pub(super) bucket_ms: u64,
    pub(super) count: usize,
    pages: Vec<ArcSwap<Page<T>>>,
}

impl<T: Default> Buckets<T> {
    pub(super) fn new(bucket_ms: u64, count: usize) -> Self {
        let count = count.max(1);
        let pages = (0..count)
            .step_by(PAGE_SIZE)
            .map(|start| ArcSwap::from_pointee(vec![None; PAGE_SIZE.min(count - start)]))
            .collect();
        Self {
            bucket_ms: bucket_ms.max(1),
            count,
            pages,
        }
    }

    pub(super) fn record(&self, now_ms: u64, write: impl FnOnce(&T)) {
        let epoch = now_ms / self.bucket_ms;
        let slot = (epoch % self.count as u64) as usize;
        let page = &self.pages[slot / PAGE_SIZE];
        let index = slot % PAGE_SIZE;
        let mut current = page.load();
        loop {
            if let Some(bucket) = &current[index]
                && bucket.epoch == epoch
            {
                return write(&bucket.counters);
            }
            // Only the slot that rotated gets new counters. Keep the other
            // Arcs so their recorders and readers still see the same data.
            let bucket = Arc::new(Bucket {
                epoch,
                counters: T::default(),
            });
            let mut next = (**current).clone();
            next[index] = Some(bucket.clone());
            let previous = page.compare_and_swap(&current, Arc::new(next));
            if Arc::ptr_eq(&current, &previous) {
                return write(&bucket.counters);
            }
            current = previous;
        }
    }

    pub(super) fn visit(&self, now_ms: u64, mut read: impl FnMut(&T)) {
        let current = now_ms / self.bucket_ms;
        for page in &self.pages {
            for bucket in page.load().iter().flatten() {
                if bucket.epoch <= current && current - bucket.epoch < self.count as u64 {
                    read(&bucket.counters);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Buckets;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    #[test]
    fn in_flight_record_stays_with_its_epoch_across_rotation() {
        let buckets = Buckets::<AtomicU64>::new(10, 2);
        buckets.record(0, |bucket| bucket.store(5, Relaxed));
        buckets.record(1, |late| {
            buckets.record(10, |other| other.store(7, Relaxed));
            buckets.record(20, |next| next.store(11, Relaxed));
            late.fetch_add(100, Relaxed);
        });
        let total = |now| {
            let mut sum = 0;
            buckets.visit(now, |value| sum += value.load(Relaxed));
            sum
        };
        assert_eq!(total(10), 7);
        assert_eq!(total(20), 18);
        assert_eq!(total(30), 11);
        assert_eq!(total(40), 0);
    }

    #[test]
    fn minimum_geometry_supports_the_entire_timestamp_range() {
        let buckets = Buckets::<AtomicU64>::new(0, 0);
        assert_eq!((buckets.bucket_ms, buckets.count), (1, 1));
        for time in [0, u64::MAX, 0] {
            buckets.record(time, |slot| assert_eq!(slot.fetch_add(1, Relaxed), 0));
            let mut values = Vec::new();
            buckets.visit(time, |slot| values.push(slot.load(Relaxed)));
            assert_eq!(values, vec![1]);
        }
    }
}
