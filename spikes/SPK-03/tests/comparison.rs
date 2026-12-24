#![cfg(all(windows, feature = "boa", feature = "quickjs"))]

use std::process::Command;

struct Runtime;

impl Runtime {
    fn measure() -> String {
        let run = Command::new(env!("CARGO_BIN_EXE_spk03-run")).output().unwrap();
        let rows = String::from_utf8(run.stdout).unwrap();
        assert!(
            run.status.success(),
            "{:?} {}",
            rows.lines().last(),
            String::from_utf8_lossy(&run.stderr)
        );
        rows
    }
}

#[test]
fn compare_in_guarded_children() {
    let report = Runtime::measure();
    #[cfg(feature = "both")]
    for engine in ["both", "web"] {
        for probe in include_str!("../cases.tsv").lines() {
            let (case, _) = probe.split_once('\t').unwrap();
            let row = report
                .lines()
                .find(|s| s.starts_with(&format!("{engine}\t{case}\t")))
                .unwrap_or_else(|| panic!("missing {engine} {case}"));
            let cells: Vec<_> = row.split('\t').collect();
            let total = cells[12].parse::<u64>().unwrap();
            assert!((1024..=16 * 1024).contains(&total), "{row}");
            assert_eq!(cells[9], "0", "{row}");
            if engine == "both" {
                let fuel = cells[13].parse::<u64>().unwrap();
                assert!((1..=40_000_000).contains(&fuel), "{row}");
                if matches!(case, "loops200000" | "loops200001" | "split" | "mixed" | "resumed") {
                    assert_eq!(cells[2], "fuel", "{row}");
                    assert_eq!(fuel, 40_000_000, "{row}");
                    assert_eq!(cells[6], "replaced", "{row}");
                }
            }
        }
    }
    for engine in ["boa", "quickjs"] {
        for probe in include_str!("../cases.tsv").lines() {
            let (case, _) = probe.split_once('\t').unwrap();
            let row = report
                .lines()
                .find(|s| s.starts_with(&format!("{engine}\t{case}\t")))
                .unwrap_or_else(|| panic!("missing {engine} {case}\n{report}"));
            let cells: Vec<_> = row.split('\t').collect();
            let (outcome, micros, p95, peak_kib, alive) = (
                cells[2],
                cells[3].parse::<u64>().unwrap(),
                cells[4].parse::<u64>().unwrap(),
                cells[5].parse::<u64>().unwrap(),
                cells[6],
            );
            assert!(peak_kib <= 512 * 1024, "{row}");
            if engine == "quickjs" {
                assert_eq!(alive, "alive", "{row}");
                assert_eq!(cells[9], "0", "{row}");
            }
            match case {
                "eval" | "function" | "constructor" | "async" | "generator" | "asyncgen" | "import" | "ambient"
                | "topEval" => {
                    assert_eq!(outcome, "denied", "{row}");
                    assert_eq!(alive, "alive", "{row}");
                }
                "loop" | "recurse" => {
                    assert!(matches!(outcome, "limit" | "interrupted" | "exception"), "{row}");
                    assert!(micros < 50_000, "{row}");
                    assert!(cells[7].parse::<u64>().unwrap() < 50_000, "{row}");
                    assert_eq!(alive, "alive", "{row}");
                }
                "aggregate" => {
                    assert_eq!(outcome, "exception", "{row}");
                    assert_eq!(alive, "alive", "{row}");
                }
                "badModule" | "staticImport" => assert_eq!(outcome, "module-error", "{row}"),
                "topAwait" => assert_eq!(outcome, "returned", "{row}"),
                "topLoop" | "topJobs" if engine == "quickjs" => assert_eq!(outcome, "interrupted", "{row}"),
                "under" => assert_eq!(outcome, "returned", "{row}"),
                "buffer" => assert_eq!(outcome, "exception", "{row}"),
                "over" if engine == "quickjs" => assert_eq!(outcome, "exception", "{row}"),
                "catchLoop" if engine == "quickjs" => assert_eq!(outcome, "interrupted", "{row}"),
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
                "regex" | "sort" | "proxy" | "jobs" if engine == "quickjs" => {
                    assert_eq!(outcome, "interrupted", "{row}");
                    assert!(micros < 50_000, "{row}");
                    assert_eq!(alive, "alive", "{row}");
                }
                "bomb" | "string" | "dense" | "regex" | "jobs" => {
                    assert!(matches!(outcome, "watchdog" | "limit" | "exception"), "{row}");
                }
                "sort" | "proxy" => assert_eq!(outcome, "limit", "{row}"),
                _ => assert!(!matches!(outcome, "setup" | "invalid"), "{row}"),
            }
        }
    }
    for (mode, case, minimum) in [
        ("count", "string", 16 << 20),
        ("job", "string", 16 << 20),
        ("convert", "aggregate", 512 << 20),
    ] {
        let row = report
            .lines()
            .find(|s| s.starts_with(&format!("{mode}\t{case}\t")))
            .unwrap();
        let cells: Vec<_> = row.split('\t').collect();
        assert!(matches!(cells[2], "abort" | "watchdog"), "{row}");
        assert_eq!(cells[6], "lost", "{row}");
        assert!(cells[10].parse::<u64>().unwrap() >= minimum, "{row}");
    }
}
