//! Check a draft before either saving it or using it to select songs.

use au_contracts::engine::{Rule, RuleField as F, RuleOp as Op, RuleValue as V, SmartRules};
use au_contracts::error::{CoreError, ErrorCode};

pub use au_store::smart::Filter;

pub fn compile(rules: &SmartRules) -> Result<Filter, CoreError> {
    if !(1..=32).contains(&rules.rules.len()) {
        return Err(CoreError::new(ErrorCode::InvalidInput, "expected 1 to 32 rules"));
    }
    if rules.limit == Some(0) {
        return Err(CoreError::new(ErrorCode::InvalidInput, "limit must be positive"));
    }
    for rule in &rules.rules {
        if !valid(rule) {
            return Err(CoreError::new(
                ErrorCode::InvalidInput,
                format!("invalid rule for {:?}", rule.field),
            ));
        }
    }
    Ok(Filter::new(rules.clone()))
}

fn valid(rule: &Rule) -> bool {
    match (rule.field, rule.op, &rule.value) {
        (
            F::Title | F::Artist | F::Album | F::AlbumArtist | F::Genre,
            Op::Is | Op::Contains | Op::StartsWith,
            V::Text(s),
        )
        | (F::Codec | F::Key, Op::Is, V::Text(s)) => !s.trim().is_empty(),
        (F::Liked | F::Lossless, Op::Is, V::Flag(_)) | (F::Source | F::InPlaylist, Op::Is, V::Id(_)) => true,
        (F::Added | F::LastPlayed, Op::WithinDays, V::Days(n)) => *n > 0,
        (field, Op::Is | Op::GreaterThan | Op::LessThan, V::Number(n)) => number(field, *n),
        (field, Op::Between, V::Range { from, to }) => from <= to && number(field, *from) && number(field, *to),
        _ => false,
    }
}

fn number(field: F, n: f64) -> bool {
    if field == F::Bpm {
        return n.is_finite() && n > 0.;
    }
    n.fract() == 0.
        && match field {
            F::Year => (1.0..=f64::from(u16::MAX)).contains(&n),
            F::Rating => (0.0..=5.).contains(&n),
            F::DurationMs | F::PlayCount | F::SkipCount => (0.0..=f64::from(u32::MAX)).contains(&n),
            _ => false,
        }
}
