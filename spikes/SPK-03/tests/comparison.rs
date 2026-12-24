#![cfg(windows)]

use std::process::Command;

struct Runtime;

impl Runtime {
    fn measure() -> String {
        let run = Command::new(env!("CARGO_BIN_EXE_spk03")).output().unwrap();
        assert!(run.status.success(), "{:?}", run);
        String::from_utf8(run.stdout).unwrap()
    }
}

#[test]
fn compare_in_guarded_children() {
    let report = Runtime::measure();
    for engine in ["boa", "quickjs"] {
        for probe in include_str!("../cases.tsv").lines() {
            let (case, _) = probe.split_once('\t').unwrap();
            let row = report.lines().find(|s| s.starts_with(&format!("{engine}\t{case}\t")))
                .unwrap_or_else(|| panic!("missing {engine} {case}\n{report}"));
            let cells: Vec<_> = row.split('\t').collect();
            let (outcome, micros, p95, peak_kib, alive) = (
                cells[2], cells[3].parse::<u64>().unwrap(), cells[4].parse::<u64>().unwrap(),
                cells[5].parse::<u64>().unwrap(), cells[6],
            );
            assert!(peak_kib <= 512 * 1024, "{row}");
            match case {
                "eval" | "function" | "constructor" | "async" | "generator" | "import" | "ambient" => {
                    assert_eq!(outcome, "denied", "{row}");
                    assert_eq!(alive, "alive", "{row}");
                }
                "loop" | "recurse" => {
                    assert!(matches!(outcome, "limit" | "interrupted" | "exception"), "{row}");
                    assert!(micros < 50_000, "{row}");
                    assert_eq!(alive, "alive", "{row}");
                }
                "aggregate" => {
                    assert_eq!(outcome, "exception", "{row}");
                    assert_eq!(alive, "alive", "{row}");
                }
                "next" => {
                    assert_eq!(outcome, "rendered", "{row}");
                    assert!(p95 < 2_000, "{row}");
                    assert_eq!(alive, "alive", "{row}");
                }
                "deep" | "wide" | "text" => assert_eq!(outcome, "cut", "{row}"),
                "getter" | "cycle" => assert_eq!(outcome, "rejected", "{row}"),
                "bomb" | "string" | "dense" if engine == "quickjs" => {
                    assert!(peak_kib < 64 * 1024, "{row}");
                    assert!(matches!(outcome, "exception" | "interrupted"), "{row}");
                    assert_eq!(alive, "alive", "{row}");
                }
                "regex" | "sort" | "proxy" if engine == "quickjs" => {
                    assert_eq!(outcome, "interrupted", "{row}");
                    assert!(micros < 50_000, "{row}");
                    assert_eq!(alive, "alive", "{row}");
                }
                _ => assert!(!matches!(outcome, "setup" | "invalid"), "{row}"),
            }
        }
    }
}
