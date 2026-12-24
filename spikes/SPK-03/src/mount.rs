//! Keep all twelve stores live. Report private commit, not address space.
use std::io::{self, Write};
use wasmtime::{Memory, MemoryType, Result, ensure};

use super::{Aot, Backend, LIMIT, Program, Runtime, status};

pub fn measure_mount(policy: &str, index: u32, private_bytes: fn() -> io::Result<usize>) -> Result<()> {
    let mut stores = Vec::with_capacity(12);
    let mut samples = Vec::with_capacity(13);
    let baseline = private_bytes()?;
    let start = Runtime::now_us();
    let program = Program::new(policy)?;
    let setup = Runtime::now_us() - start;
    let delta = || private_bytes().map(|bytes| bytes.saturating_sub(baseline) / 1024);
    samples.push((setup, 0, setup, delta()?, 0, 0));
    let mut linear = 0;
    for _ in 0..12 {
        let before = Runtime::now_us();
        let mut widget = Aot::mount(program.clone(), index)?;
        let loaded = Runtime::now_us();
        ensure!(widget.step("next") == status::RENDERED, "first frame mismatch");
        let rendered = Runtime::now_us();
        linear += widget.metrics.linear / 1024;
        samples.push((
            loaded - before,
            rendered - loaded,
            rendered - start,
            delta()?,
            linear,
            widget.metrics.fuel,
        ));
        stores.push(widget);
    }
    ensure!(stores.iter_mut().all(Backend::ping), "an earlier instance was lost");

    // The guest also declares a maximum. Exercise the store limit independently
    // with an unbounded memory, after the startup and memory measurements.
    let mut store = program.store();
    let memory = Memory::new(&mut store, MemoryType::new(1, None)?)?;
    memory.grow(&mut store, 255)?;
    ensure!(
        memory.data_size(&store) == LIMIT && memory.grow(&mut store, 1).is_err(),
        "page 257 admitted"
    );

    let mut out = io::stdout().lock();
    writeln!(
        out,
        "engine\tscripts\tsetup_us\tfirst_frame_us\ttotal_us\tprivate_KiB\tlinear_KiB\tfuel\tcheck"
    )?;
    for (i, (setup, first, total, private, linear, fuel)) in samples.into_iter().enumerate() {
        writeln!(
            out,
            "{policy}\t{i}\t{setup}\t{first}\t{total}\t{private}\t{linear}\t{fuel}\tok"
        )?;
    }
    Ok(())
}
