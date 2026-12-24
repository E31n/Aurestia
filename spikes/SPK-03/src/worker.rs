use std::io::{self, BufRead, Write};

use super::error;
use crate::{job::Job, quota};
use spk03::{PROBES, Runtime as Clock, spk_close, spk_open, spk_ping, spk_step, status};

pub(super) fn execute() -> io::Result<()> {
    Job::suppress_dialogs();
    let mut lines = io::stdin().lock().lines();
    let command = lines.next().ok_or_else(error)??;
    Job::require_guard()?;
    let (mode, index) = command.split_once(' ').ok_or_else(error)?;
    let index = index.parse::<u32>().map_err(|_| error())?;
    #[cfg(any(feature = "epoch", feature = "fuel", feature = "both"))]
    if let Some(policy) = mode.strip_prefix("mount-") {
        return spk03::aot::measure_mount(policy, index, Job::current).map_err(|e| io::Error::other(format!("{e:?}")));
    }
    let engine = match mode {
        "boa" | "count" | "job" | "convert" => 0,
        "quickjs" | "raw" | "quota" => 1,
        "guest" => 2,
        "epoch" => 3,
        "fuel" => 4,
        "both" => 5,
        _ => return Err(error()),
    };
    if !spk_open(engine, index, matches!(mode, "convert" | "raw") as u32) {
        return Err(io::Error::other("engine initialization failed"));
    }
    let sample = PROBES
        .lines()
        .nth(index as usize)
        .is_some_and(|s| s.starts_with("next\t"));
    let mut out = io::stdout().lock();
    writeln!(out, "ready")?;
    out.flush()?;
    if lines.next().ok_or_else(error)?? != "run" {
        return Err(error());
    }
    if mode == "count" {
        quota::arm();
    }
    let mut elapsed = [0; 200];
    let mut status = status::INVALID;
    let repeat = if sample { 220 } else { 1 };
    for i in 0..repeat {
        let start = Clock::now_us();
        status = if mode == "quota" {
            if quota::verify_boundary() {
                status::RETURNED
            } else {
                status::INVALID
            }
        } else {
            spk_step()
        };
        elapsed[i % 200] = Clock::now_us() - start;
        if sample && status != status::RENDERED {
            let failed = elapsed[i % 200];
            elapsed.fill(failed);
            break;
        }
    }
    quota::disarm();
    if !sample {
        let single = elapsed[0];
        elapsed.fill(single);
    }
    elapsed.sort_unstable();
    let metrics = spk03::metrics();
    let alive = if !spk_ping() {
        0
    } else if metrics.trapped {
        2
    } else {
        1
    };
    writeln!(
        out,
        "{status} {} {} {alive} {} {} {} 0",
        elapsed[99],
        elapsed[189],
        metrics.growth / 1024,
        metrics.linear / 1024,
        metrics.fuel
    )?;
    out.flush()?;
    spk_close();
    Ok(())
}
