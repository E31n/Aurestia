//! Shared by the page and search workloads. Only release timings gate the tests.
//!
//! After loading the build environment, run both workloads serially on an idle machine.
//! ```text
//! cargo test -p au-store --locked --release --test library --test search -- budget --nocapture --test-threads=1
//! ```
//! For a full-size debug run, omit `--release` and set `AU_STORE_PERF_50K=1`.

use std::fmt::Debug;

use web_time::Duration;

pub fn generated_count() -> usize {
    // Allow a full-size correctness run with an existing debug build.
    if cfg!(debug_assertions) && std::env::var("AU_STORE_PERF_50K").as_deref() != Ok("1") {
        5_000
    } else {
        50_000
    }
}

pub fn report<T: Debug>(label: &str, samples: &mut [(Duration, T)]) -> Duration {
    samples.sort_unstable_by_key(|&(elapsed, _)| elapsed);
    let n = samples.len();
    // Keep the existing search cutoff (sample 191 of 200).
    let p95 = samples[n * 95 / 100].0;
    let (worst, at) = &samples[n - 1];
    eprintln!(
        "{label} n={n} p50={:?} p95={p95:?} max={worst:?} at={at:?}",
        samples[n / 2].0
    );
    p95
}
