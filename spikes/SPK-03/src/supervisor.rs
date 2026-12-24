use std::{
    env,
    io::{self, BufRead, BufReader, Write},
    os::windows::io::AsRawHandle,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, RecvTimeoutError, TryRecvError},
    time::Duration,
};
use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};

use crate::job::Job;
use spk03::{PROBES, Runtime as Clock, status};

#[path = "outcome.rs"]
mod outcome;
#[path = "worker.rs"]
mod worker;

fn error() -> io::Error {
    io::Error::other("invalid measurement protocol")
}

struct Runtime;

impl Runtime {
    fn run_worker() -> io::Result<()> {
        // The Windows executable reserves just 1 MiB for its main stack.
        // Leave headroom above Wasmtime's stack guard and the optional native
        // counter experiment's larger 2 MiB byte guard.
        if cfg!(any(spk_meter, feature = "epoch", feature = "fuel", feature = "both")) {
            return std::thread::Builder::new()
                .stack_size(4 << 20)
                .spawn(worker::execute)?
                .join()
                .map_err(|_| io::Error::other("worker panic"))?;
        }
        worker::execute()
    }

    fn launch(node_module: Option<&str>) -> io::Result<Child> {
        let mut cmd = if let Some(module) = node_module {
            let mut cmd = Command::new("node");
            cmd.args([
                "--max-old-space-size=96",
                "--wasm-num-compilation-tasks=2",
                concat!(env!("CARGO_MANIFEST_DIR"), "/worker.cjs"),
                module,
            ]);
            cmd
        } else {
            let mut cmd = Command::new(env::current_exe()?);
            cmd.arg("--worker");
            cmd
        };
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }

    fn collect(child: &mut Child) -> io::Result<mpsc::Receiver<String>> {
        let stdout = child.stdout.take().ok_or_else(error)?;
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new().spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok).take(2) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        })?;
        Ok(receiver)
    }

    fn response(
        lines: &mpsc::Receiver<String>,
        start: u64,
        sample: bool,
        node: bool,
    ) -> Result<String, RecvTimeoutError> {
        // On this Windows host recv_timeout(50 ms) can round up by a whole 15.6 ms tick.
        // Reserve 10 ms for scheduling. Node already requests termination at 32 ms,
        // so give that parent a little more time to report the worker's death.
        if sample {
            return lines.recv_timeout(Duration::from_secs(5));
        }
        let cutoff_us = if node { 48_000 } else { 40_000 };
        match lines.recv_timeout(Duration::from_millis(24)) {
            Err(RecvTimeoutError::Timeout) => {}
            result => return result,
        }
        while Clock::now_us() - start < cutoff_us {
            match lines.try_recv() {
                Ok(line) => return Ok(line),
                Err(TryRecvError::Disconnected) => return Err(RecvTimeoutError::Disconnected),
                Err(TryRecvError::Empty) => std::thread::sleep(Duration::from_micros(200)),
            }
        }
        Err(RecvTimeoutError::Timeout)
    }

    fn measure(mode: &str, case: &str, index: usize, module: Option<&str>) -> io::Result<()> {
        let mut child = Self::launch(module)?;
        let job = Job::attach(&child, mode == "job").inspect_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
        })?;
        if mode.starts_with("mount-") {
            // The 13 fixed rows fit in the output pipe. Keep the same guard
            // and outer timeout as the sample's 220-call batch.
            writeln!(child.stdin.take().ok_or_else(error)?, "{mode} {index}")?;
            // SAFETY: the process handle is owned by child until wait_with_output.
            if unsafe { WaitForSingleObject(child.as_raw_handle(), 5000) } != WAIT_OBJECT_0 {
                child.kill()?;
            }
            let result = child.wait_with_output()?;
            if !result.status.success() {
                return Err(io::Error::other(format!(
                    "mount failed: {}",
                    String::from_utf8_lossy(&result.stderr)
                )));
            }
            return io::stdout().write_all(&result.stdout);
        }
        let lines = Self::collect(&mut child)?;
        let mut input = child.stdin.take().ok_or_else(error)?;
        writeln!(input, "{mode} {index}")?;
        if lines.recv_timeout(Duration::from_secs(15)).as_deref() != Ok("ready") {
            let _ = child.kill();
            let detail = child.wait_with_output()?.stderr;
            return Err(io::Error::other(format!(
                "{mode} {case} failed before the timed call, {}",
                String::from_utf8_lossy(&detail)
            )));
        }
        let baseline = Job::baseline(&child)?;
        let start = Clock::now_us();
        writeln!(input, "run")?;
        drop(input);
        let response = Self::response(&lines, start, case == "next", module.is_some());
        let wall = Clock::now_us() - start;
        let (mut result, median, p95, mut health, linear, total, fuel, poll) = match response {
            Ok(_) if case != "next" && wall >= 50_000 => {
                // A delayed supervisor must never accept a stale result.
                if child.try_wait()?.is_none() {
                    child.kill()?;
                }
                ("late", wall as usize, 0, "lost", 0, 0, 0, 0)
            }
            Ok(line) => {
                let fields = line
                    .split_whitespace()
                    .map(str::parse::<usize>)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| error())?;
                let [code, median, p95, alive, linear, total, fuel, poll] = fields.as_slice() else {
                    return Err(error());
                };
                (
                    status::label(u32::try_from(*code).map_err(|_| error())?),
                    *median,
                    *p95,
                    match *alive {
                        1 => "alive",
                        2 => "replaced",
                        _ => "lost",
                    },
                    *linear,
                    *total,
                    *fuel,
                    *poll,
                )
            }
            Err(RecvTimeoutError::Disconnected) => ("abort", wall as usize, 0, "lost", 0, 0, 0, 0),
            Err(RecvTimeoutError::Timeout) => {
                child.kill()?;
                ("watchdog", wall as usize, 0, "lost", 0, 0, 0, 0)
            }
        };
        // SAFETY: the child is still owned here. Bound teardown too, including the engine's GC.
        if unsafe { WaitForSingleObject(child.as_raw_handle(), 1000) } != WAIT_OBJECT_0 {
            child.kill()?;
            result = "teardown";
        }
        let finished = child.wait_with_output()?;
        let exit = finished.status;
        let stderr = String::from_utf8_lossy(&finished.stderr);
        let failed = stderr
            .lines()
            .find_map(|line| {
                line.strip_prefix("memory allocation of ")?
                    .strip_suffix(" bytes failed")?
                    .parse::<u64>()
                    .ok()
            })
            .unwrap_or_default();
        if !exit.success() {
            health = "lost";
            if !matches!(result, "watchdog" | "teardown" | "late") {
                result = "abort";
            }
        }
        let extra = job.peak()?.saturating_sub(baseline).div_ceil(1024);
        writeln!(
            io::stdout().lock(),
            "{mode}\t{case}\t{result}\t{median}\t{p95}\t{extra}\t{health}\t{wall}\t{}\t{}\t{failed}\t{linear}\t{total}\t{fuel}\t{poll}",
            baseline / 1024,
            exit.code().unwrap_or(-1)
        )?;
        if result == "invalid" {
            return Err(io::Error::other(format!("{mode} {case} returned an invalid result")));
        }
        if matches!(mode, "both" | "web") {
            return outcome::Observation {
                mode,
                case,
                result,
                health,
                extra,
                total,
                p95,
                fuel,
                poll,
            }
            .check();
        }
        // The historical matrix uses a separate looser-memory negative control.
        if mode == "quickjs"
            && module.is_none()
            && (health != "alive"
                || (case == "next" && (result != "rendered" || p95 >= 2_000))
                || (matches!(case, "bomb" | "dense" | "string") && extra >= 64 * 1024)
                || (matches!(case, "loop" | "recurse" | "regex" | "sort" | "proxy" | "jobs")
                    && !matches!(
                        result,
                        "exception" | "interrupted" | "depth-cap" | "loop-cap" | "stack-cap"
                    )))
        {
            return Err(io::Error::other(format!(
                "QuickJS failed {case}, see measurement above"
            )));
        }
        Ok(())
    }
}

pub fn run() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--worker"] {
        return Runtime::run_worker();
    }
    let mut modes = Vec::new();
    let mut only = None;
    match args.as_slice() {
        [] => {
            if cfg!(feature = "boa") {
                modes.extend([("boa", None), ("count", None), ("job", None), ("convert", None)]);
            }
            if cfg!(feature = "quickjs") {
                modes.push(("quickjs", None));
            }
            if cfg!(feature = "epoch") {
                modes.push(("epoch", None));
            }
            if cfg!(feature = "fuel") {
                modes.push(("fuel", None));
            }
            #[cfg(feature = "both")]
            {
                modes.push(("both", None));
                modes.push(("web", Some(concat!(env!("OUT_DIR"), "/guest.wasm"))));
            }
        }
        [key] if key == "--guest" && cfg!(feature = "guest") => modes.push(("guest", None)),
        [key, policy] if key == "--mount" && matches!(policy.as_str(), "epoch" | "fuel" | "both") => {
            let index = PROBES.lines().position(|s| s.starts_with("next\t")).ok_or_else(error)?;
            return Runtime::measure(&format!("mount-{policy}"), "next", index, None);
        }
        [key, mode, case] if key == "--case" => {
            if !PROBES
                .lines()
                .any(|s| s.split_once('\t').is_some_and(|(name, _)| name == case))
            {
                return Err(error());
            }
            only = Some(case.as_str());
            let module = (mode == "web" && cfg!(feature = "both")).then_some(concat!(env!("OUT_DIR"), "/guest.wasm"));
            modes.push((mode.as_str(), module));
        }
        [key, mode, file] if key == "--node" && matches!(mode.as_str(), "boa" | "quickjs") => {
            modes.push((mode.as_str(), Some(file.as_str())));
            if mode == "boa" {
                modes.push(("convert", Some(file.as_str())));
            }
        }
        _ => return Err(error()),
    }
    if modes.is_empty() {
        return Err(error());
    }
    writeln!(
        io::stdout().lock(),
        "engine\tcase\tresult\tus\tp95_us\tpeak_KiB\tping\twall_us\tbase_KiB\texit\tfailed_B\tlinear_KiB\ttotal_KiB\tfuel\tlast_poll_us"
    )?;
    for (mode, module) in modes {
        for (index, line) in PROBES.lines().enumerate() {
            let (case, _) = line.split_once('\t').ok_or_else(error)?;
            if only.is_some_and(|wanted| wanted != case) {
                continue;
            }
            match mode {
                "count" | "job" if !matches!(case, "bomb" | "dense" | "string") => continue,
                "convert" if case != "aggregate" => continue,
                _ => Runtime::measure(mode, case, index, module)?,
            }
        }
    }
    Ok(())
}
