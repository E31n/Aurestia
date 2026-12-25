//! Keep incomplete input out of both the preview query and the save intent.
use au_contracts::engine::{Rule, RuleField as F, RuleOp as Op, RuleValue as V, SmartRules, TrackSort, TrackSortKey};
use au_contracts::model::{MusicalKey, Playlist};

pub(super) const MAX_RULES: usize = 32;

#[derive(Clone, PartialEq)]
pub(super) struct Draft {
    pub name: String,
    pub all: bool,
    pub rows: Vec<Row>,
    pub sort: TrackSort,
    pub limit: Option<String>,
}

#[derive(Clone, PartialEq)]
pub(super) struct Row {
    pub field: F,
    pub op: Op,
    pub negate: bool,
    pub first: String,
    pub second: String,
}

#[derive(Clone, Copy)]
pub(super) enum Template {
    Gems,
    Fresh,
    Stars,
}

pub(super) fn newest() -> TrackSort {
    TrackSort {
        by: TrackSortKey::Added,
        descending: true,
    }
}

impl Draft {
    pub fn new(playlist: Option<&Playlist>) -> Self {
        let saved = playlist.and_then(|p| p.rules.as_ref());
        Self {
            name: playlist.map(|p| p.name.clone()).unwrap_or_default(),
            all: saved.is_none_or(|s| s.match_all),
            rows: saved.map_or_else(|| vec![Row::new(F::Genre)], |s| s.rules.iter().map(Row::from).collect()),
            sort: saved.map_or_else(newest, |s| s.sort),
            limit: saved.and_then(|s| s.limit).map(|n| n.to_string()),
        }
    }

    pub fn apply(&mut self, template: Template) {
        self.all = true;
        self.rows = match template {
            Template::Gems => vec![
                Row {
                    op: Op::GreaterThan,
                    first: "3".into(),
                    ..Row::new(F::Rating)
                },
                Row {
                    negate: true,
                    first: "365".into(),
                    ..Row::new(F::LastPlayed)
                },
            ],
            Template::Fresh => vec![Row {
                first: "30".into(),
                ..Row::new(F::Added)
            }],
            Template::Stars => vec![Row {
                first: "5".into(),
                ..Row::new(F::Rating)
            }],
        };
    }

    pub fn rules(&self) -> Option<SmartRules> {
        if !(1..=MAX_RULES).contains(&self.rows.len()) {
            return None;
        }
        Some(SmartRules {
            match_all: self.all,
            rules: self.rows.iter().map(Row::rule).collect::<Option<_>>()?,
            sort: self.sort,
            limit: match self.limit.as_deref() {
                Some(text) => Some(positive(text)?),
                None => None,
            },
        })
    }
}

fn positive(input: &str) -> Option<u32> {
    input.trim().parse().ok().filter(|n| *n > 0)
}

pub(super) fn operators(field: F) -> &'static [Op] {
    match field {
        F::Title | F::Artist | F::Album | F::AlbumArtist | F::Genre => &[Op::Is, Op::Contains, Op::StartsWith],
        F::Year | F::DurationMs | F::Rating | F::PlayCount | F::SkipCount | F::Bpm => {
            &[Op::Is, Op::GreaterThan, Op::LessThan, Op::Between]
        }
        F::Added | F::LastPlayed => &[Op::WithinDays],
        F::Liked | F::Lossless | F::Key | F::Codec | F::Source | F::InPlaylist => &[Op::Is],
        _ => &[],
    }
}

pub(super) fn keys() -> impl Iterator<Item = String> {
    (0..24).map(|i| {
        MusicalKey {
            pitch_class: i % 12,
            minor: i >= 12,
        }
        .camelot()
    })
}

impl Row {
    pub fn new(field: F) -> Self {
        let op = if matches!(field, F::Added | F::LastPlayed) {
            Op::WithinDays
        } else {
            Op::Is
        };
        let first = match field {
            F::Liked | F::Lossless => "true",
            F::Rating => "5",
            _ => "",
        };
        Self {
            field,
            op,
            negate: false,
            first: first.into(),
            second: String::new(),
        }
    }

    pub fn rule(&self) -> Option<Rule> {
        if !operators(self.field).contains(&self.op) {
            return None;
        }
        let input = self.first.trim();
        let value = match self.field {
            F::Title | F::Artist | F::Album | F::AlbumArtist | F::Genre | F::Key | F::Codec => {
                if input.is_empty() {
                    return None;
                }
                V::Text(self.first.clone())
            }
            F::Liked | F::Lossless => V::Flag(input.parse().ok()?),
            F::Added | F::LastPlayed => V::Days(positive(input)?),
            F::Source | F::InPlaylist => V::Id(input.parse().ok()?),
            _ => {
                let from = self.number(input)?;
                if self.op == Op::Between {
                    let to = self.number(self.second.trim())?;
                    if from > to {
                        return None;
                    }
                    V::Range { from, to }
                } else {
                    V::Number(from)
                }
            }
        };
        Some(Rule {
            field: self.field,
            op: self.op,
            negate: self.negate,
            value,
        })
    }

    fn number(&self, input: &str) -> Option<f64> {
        match self.field {
            F::DurationMs => duration(input).map(f64::from),
            F::Bpm => input.parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.),
            F::Rating => positive(input).filter(|n| *n <= 5).map(f64::from),
            F::Year => positive(input).filter(|n| *n <= u32::from(u16::MAX)).map(f64::from),
            F::PlayCount | F::SkipCount => input.parse::<u32>().ok().map(f64::from),
            _ => None,
        }
    }
}

impl From<&Rule> for Row {
    fn from(rule: &Rule) -> Self {
        let number = |n: f64| {
            if rule.field != F::DurationMs {
                return n.to_string();
            }
            let ms = n as u32;
            let time = format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000);
            time.trim_end_matches('0').trim_end_matches('.').to_owned()
        };
        let mut second = String::new();
        let first = match &rule.value {
            V::Text(s) => s.clone(),
            V::Number(n) => number(*n),
            V::Range { from, to } => {
                second = number(*to);
                number(*from)
            }
            V::Days(n) => n.to_string(),
            V::Flag(on) => on.to_string(),
            V::Id(id) => id.to_string(),
            _ => String::new(),
        };
        Self {
            field: rule.field,
            op: rule.op,
            negate: rule.negate,
            first,
            second,
        }
    }
}

// Retain subsecond endpoints of existing ranges, including durations longer than an hour.
fn duration(input: &str) -> Option<u32> {
    let (minutes, seconds) = input.split_once(':')?;
    let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    if fraction.len() > 3 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seconds = whole.parse::<u32>().ok().filter(|s| *s < 60)?;
    let millis = format!("{fraction:0<3}").parse::<u32>().ok()?;
    minutes
        .parse::<u32>()
        .ok()?
        .checked_mul(60_000)?
        .checked_add(seconds * 1000 + millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_endpoints_and_limit() {
        let mut draft = Draft::new(None);
        let row = Row {
            op: Op::Between,
            first: "63:20.04".into(),
            second: "63:30".into(),
            ..Row::new(F::DurationMs)
        };
        draft.rows = vec![row.clone(); MAX_RULES];
        let rules = draft.rules().expect("32 complete rules");
        assert_eq!(
            rules.rules[0].value,
            V::Range {
                from: 3_800_040.,
                to: 3_810_000.
            }
        );
        draft.rows.push(row);
        assert!(draft.rules().is_none());
        draft.rows.truncate(1);
        for end in ["63:60", "3:20", "0:00.0001", "80000:00", ""] {
            draft.rows[0].second = end.into();
            assert!(draft.rules().is_none(), "{end}");
        }
        draft.apply(Template::Fresh);
        draft.limit = Some("0".into());
        assert!(draft.rules().is_none());
        draft.limit = Some("100".into());
        let fresh = draft.rules().expect("limited recent songs");
        assert_eq!(fresh.limit, Some(100));
        assert_eq!(fresh.rules[0].value, V::Days(30));
    }
}
