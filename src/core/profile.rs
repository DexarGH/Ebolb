//! Lightweight per-tick function profiler.
//!
//! The runtime measures the expensive stages of one tick with [`scope`] (or
//! [`record`]) and calls [`end_tick`] once. [`top`] returns the slowest stages
//! as an exponential moving average, so the debug HUD shows what is hot right
//! now instead of a single noisy sample.
//!
//! Everything is thread-local and allocation-free while no sample is present:
//! a tick has a small fixed set of scopes, so a linear search is cheaper than a
//! hash map and the profiler can stay enabled all the time.

use std::cell::RefCell;
use std::time::{Duration, Instant};

/// Weight of the newest tick in the moving average.
const SMOOTHING: f64 = 0.2;
/// Floor below which a scope is treated as idle and dropped from the list.
const MIN_NANOS: f64 = 500.0;

/// One row of the debug HUD's "top modules" list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileRow {
    pub module: String,
    pub function: String,
    pub millis: f32,
}

#[derive(Clone, Copy)]
struct Sample {
    module: &'static str,
    function: &'static str,
    nanos: f64,
}

thread_local! {
    static CURRENT: RefCell<Vec<Sample>> = const { RefCell::new(Vec::new()) };
    static AVERAGE: RefCell<Vec<Sample>> = const { RefCell::new(Vec::new()) };
}

/// Measures the lifetime of a scope and records it on drop.
pub struct Scope {
    module: &'static str,
    function: &'static str,
    start: Instant,
}

impl Scope {
    pub fn new(module: &'static str, function: &'static str) -> Self {
        Self {
            module,
            function,
            start: Instant::now(),
        }
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        record(self.module, self.function, self.start.elapsed());
    }
}

/// Starts timing `module::function` until the returned guard is dropped.
pub fn scope(module: &'static str, function: &'static str) -> Scope {
    Scope::new(module, function)
}

/// Adds `elapsed` to the current tick's total for `module::function`.
pub fn record(module: &'static str, function: &'static str, elapsed: Duration) {
    let nanos = elapsed.as_nanos() as f64;
    if nanos <= 0.0 {
        return;
    }
    CURRENT.with(|current| {
        let mut current = current.borrow_mut();
        if let Some(sample) = current
            .iter_mut()
            .find(|sample| sample.module == module && sample.function == function)
        {
            sample.nanos += nanos;
        } else {
            current.push(Sample {
                module,
                function,
                nanos,
            });
        }
    });
}

/// Folds the completed tick into the moving average and starts a new one.
pub fn end_tick() {
    let current = CURRENT.with(|current| std::mem::take(&mut *current.borrow_mut()));
    AVERAGE.with(|average| {
        let mut average = average.borrow_mut();
        for sample in average.iter_mut() {
            sample.nanos *= 1.0 - SMOOTHING;
        }
        for sample in current {
            if let Some(entry) = average
                .iter_mut()
                .find(|entry| entry.module == sample.module && entry.function == sample.function)
            {
                entry.nanos += SMOOTHING * sample.nanos;
            } else {
                average.push(Sample {
                    module: sample.module,
                    function: sample.function,
                    nanos: SMOOTHING * sample.nanos,
                });
            }
        }
        average.retain(|sample| sample.nanos >= MIN_NANOS);
    });
}

/// The slowest `count` stages of the averaged tick, in descending order.
pub fn top(count: usize) -> Vec<ProfileRow> {
    let mut rows: Vec<ProfileRow> = AVERAGE.with(|average| {
        average
            .borrow()
            .iter()
            .map(|sample| ProfileRow {
                module: sample.module.to_owned(),
                function: sample.function.to_owned(),
                millis: (sample.nanos / 1_000_000.0) as f32,
            })
            .collect()
    });
    rows.sort_by(|a, b| {
        b.millis
            .partial_cmp(&a.millis)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rows.truncate(count);
    rows
}

/// Clears both the current tick and the moving average.
pub fn reset() {
    CURRENT.with(|current| current.borrow_mut().clear());
    AVERAGE.with(|average| average.borrow_mut().clear());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_and_sorts_the_slowest_scopes() {
        reset();
        record("slow", "update", Duration::from_millis(4));
        record("fast", "update", Duration::from_millis(1));
        end_tick();

        let rows = top(1);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].module, "slow");
        assert_eq!(rows[0].function, "update");
        assert!(rows[0].millis > 0.0);

        record("fast", "update", Duration::from_millis(20));
        for _ in 0..20 {
            end_tick();
        }
        let rows = top(2);
        assert_eq!(rows[0].module, "fast");
        assert!(rows[0].millis > rows[1].millis);
    }

    #[test]
    fn scope_records_on_drop() {
        reset();
        {
            let _scope = scope("module", "function");
            std::thread::sleep(Duration::from_millis(1));
        }
        end_tick();
        let rows = top(1);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].millis > 0.0);
    }
}
