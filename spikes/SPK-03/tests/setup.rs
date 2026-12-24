#![cfg(all(windows, feature = "quickjs"))]

use std::process::Command;

struct Runtime;

impl Runtime {
    fn check(mode: &str, case: &str, expected: &str) {
        let output = Command::new(env!("CARGO_BIN_EXE_spk03-run"))
            .args(["--case", mode, case])
            .output()
            .unwrap();
        assert!(output.status.success(), "{mode} {case}: {output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        let row = text.lines().nth(1).unwrap();
        let fields = row.split('\t').collect::<Vec<_>>();
        assert_eq!(&fields[..3], &[mode, case, expected], "{row}");
        assert_eq!(fields[6], "alive", "{row}");
        assert_eq!(fields[9], "0", "{row}");
        assert!(fields[7].parse::<u64>().unwrap() < 50_000, "{row}");
    }
}

#[test]
fn load_and_drain_real_modules_inside_the_call() {
    for (case, result) in [
        ("topLoop", "interrupted"),
        ("topAwait", "returned"),
        ("topJobs", "interrupted"),
        ("badModule", "module-error"),
        ("staticImport", "module-error"),
    ] {
        Runtime::check("quickjs", case, result);
    }
}

#[test]
fn setup_closes_each_compiler_path_before_loading() {
    for case in [
        "eval",
        "function",
        "constructor",
        "async",
        "generator",
        "asyncgen",
        "ambient",
        "topEval",
    ] {
        Runtime::check("raw", case, "exposed");
        Runtime::check("quickjs", case, "denied");
    }
}

#[test]
fn allocator_admits_the_last_byte_once() {
    Runtime::check("quota", "under", "returned");
}
