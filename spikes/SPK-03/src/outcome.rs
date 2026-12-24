//! One oracle for the ordinary verification command and its integration test.
use std::io;

const EXPECTED: &str = include_str!("../expected.tsv");

pub struct Observation<'a> {
    pub mode: &'a str,
    pub case: &'a str,
    pub result: &'a str,
    pub health: &'a str,
    pub extra: usize,
    pub total: usize,
    pub p95: usize,
    pub fuel: usize,
    pub poll: usize,
}

fn expected(case: &str, web: bool, poll: usize) -> io::Result<&'static str> {
    for line in EXPECTED.lines().skip(1) {
        let mut columns = line.split('\t');
        if columns.next() != Some(case) {
            continue;
        }
        if let Some(value) = columns.nth(usize::from(web)) {
            return match (value, poll) {
                // These five finite loops race the real clock on the web.
                // Check against the independently recorded *last* clock poll,
                // since the engine can finish between polls.
                ("deadline", 0) => Err(io::Error::other("finite loop never polled the clock")),
                ("deadline", 1..8_000) => Ok("returned"),
                ("deadline", _) => Ok("interrupted"),
                _ => Ok(value),
            };
        }
    }
    Err(io::Error::other(format!("no expectation for {case}")))
}

impl Observation<'_> {
    pub fn check(&self) -> io::Result<()> {
        let web = self.mode == "web";
        let result = expected(self.case, web, self.poll)?;
        let health = if matches!(result, "fuel" | "stack-cap") {
            "replaced"
        } else {
            "alive"
        };
        let fuel_ok = if web {
            self.fuel == 0
        } else if result == "fuel" {
            self.fuel == 40_000_000
        } else {
            (1..40_000_000).contains(&self.fuel)
        };
        if self.result != result
            || self.health != health
            || !fuel_ok
            || !(1024..=16 * 1024).contains(&self.total)
            || (self.case == "next" && self.p95 >= 2_000)
            || (matches!(self.case, "bomb" | "string" | "dense") && self.extra >= 64 * 1024)
            || (web && result == "interrupted" && self.poll < 8_000)
        {
            return Err(io::Error::other(format!(
                "{} {} expected {result}/{health} within limits, see measurement",
                self.mode, self.case
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_probe_has_one_outcome_for_each_selected_host() {
        let names = |s: &'static str| s.split_once('\t').unwrap().0;
        assert!(spk03::PROBES.lines().map(names).eq(EXPECTED.lines().skip(1).map(names)));
        assert!(expected("loops200001", true, 0).is_err());
        assert_eq!(expected("loops200001", true, 7_999).unwrap(), "returned");
        assert_eq!(expected("loops200001", true, 8_000).unwrap(), "interrupted");
        assert_eq!(expected("loops200001", false, 0).unwrap(), "fuel");
    }

    #[test]
    fn reject_an_ordinary_return_or_a_reused_store_after_exhaustion() {
        let mut row = Observation {
            mode: "both",
            case: "resumed",
            result: "returned",
            health: "alive",
            extra: 0,
            total: 1472,
            p95: 300,
            fuel: 40_000_000,
            poll: 0,
        };
        assert!(row.check().is_err());
        row.result = "fuel";
        assert!(row.check().is_err());
        row.health = "replaced";
        assert!(row.check().is_ok());
        row.fuel -= 1;
        assert!(row.check().is_err());
    }
}
