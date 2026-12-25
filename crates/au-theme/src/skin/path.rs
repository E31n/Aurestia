//! Check path data before it gets to a renderer. No markup, references or transforms.
//! Consume one full argument group at a time, including implicit repeats and compact arc flags.

pub(super) fn valid(data: &str) -> bool {
    if data.len() > 4096 || !data.is_ascii() {
        return false;
    }
    let mut input = Path(data.trim_ascii_start());
    if !input.0.starts_with(['M', 'm']) {
        return false;
    }
    let mut command = ' ';
    while let Some(first) = input.0.chars().next() {
        let explicit = first.is_ascii_alphabetic();
        if explicit {
            command = first.to_ascii_uppercase();
            input.0 = input.0[1..].trim_ascii_start();
            if command == 'Z' {
                command = ' ';
                continue;
            }
        }
        let count = match command {
            'H' | 'V' => 1,
            'M' | 'L' | 'T' => 2,
            'S' | 'Q' => 4,
            'C' => 6,
            'A' => 7,
            _ => return false,
        };
        for i in 0..count {
            if (i != 0 || !explicit) && input.0.starts_with(',') {
                input.0 = input.0[1..].trim_ascii_start();
            }
            if command == 'A' && matches!(i, 3 | 4) {
                if !input.0.starts_with(['0', '1']) {
                    return false;
                }
                input.0 = &input.0[1..];
            } else {
                let Some(value) = input.number() else {
                    return false;
                };
                if command == 'A' && i < 2 && value < 0.0 {
                    return false;
                }
            }
            input.0 = input.0.trim_ascii_start();
        }
    }
    true
}

struct Path<'a>(&'a str);

impl Path<'_> {
    fn number(&mut self) -> Option<f32> {
        let start = self.0;
        self.sign();
        self.digits();
        if let Some(rest) = self.0.strip_prefix('.') {
            self.0 = rest;
            self.digits();
        }
        if self.0.starts_with(['e', 'E']) {
            self.0 = &self.0[1..];
            self.sign();
            self.digits();
        }
        start[..start.len() - self.0.len()]
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite())
    }

    fn sign(&mut self) {
        if self.0.starts_with(['+', '-']) {
            self.0 = &self.0[1..];
        }
    }

    fn digits(&mut self) {
        self.0 = self.0.trim_start_matches(|ch: char| ch.is_ascii_digit());
    }
}
