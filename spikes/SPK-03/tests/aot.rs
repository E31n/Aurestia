#![cfg(all(windows, any(feature = "epoch", feature = "fuel", feature = "both")))]

use std::process::Command;

struct Runtime;

const POLICIES: &[&str] = &[
    #[cfg(feature = "epoch")]
    "epoch",
    #[cfg(feature = "fuel")]
    "fuel",
    #[cfg(feature = "both")]
    "both",
];

impl Runtime {
    fn check(policy: &str, case: &str, outcome: &str, health: &str) {
        let run = Command::new(env!("CARGO_BIN_EXE_spk03-run"))
            .args(["--case", policy, case])
            .output()
            .unwrap();
        assert!(run.status.success(), "{policy} {case}: {run:?}");
        let result = String::from_utf8(run.stdout).unwrap();
        let row = result.lines().nth(1).unwrap();
        let cells = row.split('\t').collect::<Vec<_>>();
        assert_eq!(&cells[..3], &[policy, case, outcome], "{row}");
        assert_eq!(cells[6], health, "{row}");
        assert_eq!(cells[9], "0", "{row}");
        assert!(cells[5].parse::<usize>().unwrap() < 64 * 1024, "{row}");
        assert!(cells[11].parse::<usize>().unwrap() <= 16 * 1024, "{row}");
        if case == "next" {
            assert!(cells[4].parse::<u64>().unwrap() < 2_000, "{row}");
        } else {
            assert!(cells[7].parse::<u64>().unwrap() < 50_000, "{row}");
        }
    }
}

#[test]
fn epoch_and_fuel_stop_wasm_and_replace_trapped_instances() {
    for &policy in POLICIES {
        for case in ["loop", "topLoop", "regex", "jobs"] {
            Runtime::check(policy, case, if policy == "both" { "fuel" } else { policy }, "replaced");
        }
        // The outer wasm stack guard wins before QuickJS can throw.
        for case in ["recurse", "catchStack"] {
            Runtime::check(policy, case, "stack-cap", "replaced");
        }
        Runtime::check(policy, "next", "rendered", "alive");
    }
}

#[test]
fn fuel_leaves_room_for_full_frames_and_allocations() {
    for (case, outcome) in [
        ("under", "returned"),
        ("over", "exception"),
        ("dense", "exception"),
        ("deep", "cut"),
        ("wide", "cut"),
        ("text", "cut"),
    ] {
        for &policy in POLICIES {
            Runtime::check(policy, case, outcome, "alive");
        }
    }
}

#[test]
fn twelve_stores_share_one_program_and_reject_page_257() {
    for &policy in POLICIES {
        let run = Command::new(env!("CARGO_BIN_EXE_spk03-run"))
            .args(["--mount", policy])
            .output()
            .unwrap();
        assert!(run.status.success(), "{policy}: {run:?}");
        let rows = String::from_utf8(run.stdout).unwrap();
        assert_eq!(rows.lines().count(), 14, "{rows}");
        for (index, row) in rows.lines().skip(1).enumerate() {
            let cells = row.split('\t').collect::<Vec<_>>();
            assert_eq!(cells[0], policy, "{row}");
            assert_eq!(cells[1].parse::<usize>().unwrap(), index, "{row}");
            assert!(cells[5].parse::<usize>().unwrap() < 512 * 1024, "{row}");
            let kib = cells[6].parse::<usize>().unwrap();
            assert!((index * 1024..=index * 16 * 1024).contains(&kib), "{row}");
            assert_eq!(cells[8], "ok", "{row}");
        }
    }
}
