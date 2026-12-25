//! AutoEq parametric and fixed-band text in Equalizer APO syntax.

use au_contracts::audio::{EqBand, EqCurve, EqShape};
use au_contracts::error::{CoreError, ErrorCode};

#[derive(Debug, PartialEq)]
pub struct EqImport {
    pub curve: EqCurve,
    /// Number of filters left out because the source had more than ten.
    pub omitted: usize,
}

/// Read a curve without diagnostics. For interactive imports use [parse_autoeq_report].
pub fn parse_autoeq(text: &str) -> Result<EqCurve, CoreError> {
    parse_autoeq_report(text).map(|report| report.curve)
}

/// Prefer enabled filters with larger absolute gain. Ties favour earlier filters.
/// Keep the source order of the selected bands so their positions remain recognisable.
pub fn parse_autoeq_report(text: &str) -> Result<EqImport, CoreError> {
    let mut preamp = None;
    let mut bands = Vec::with_capacity(EqCurve::CENTRES_HZ.len() + 1);
    let mut omitted = 0;
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.split_once('#').map_or(line, |(body, _)| body).trim();
        if line.is_empty() {
            continue;
        }
        let invalid = || {
            CoreError::new(
                ErrorCode::InvalidInput,
                format!("invalid EQ setting on line {}", index + 1),
            )
        };
        let (key, body) = line.split_once(':').ok_or_else(invalid)?;
        let key = key.trim();
        if key.eq_ignore_ascii_case("Preamp") {
            let mut fields = body.split_whitespace();
            let db = number(fields.next(), -15.0, 15.0).ok_or_else(invalid)?;
            if preamp.is_some() || !matches_unit(fields.next(), "dB") || fields.next().is_some() {
                return Err(invalid());
            }
            preamp = Some(db);
            continue;
        }

        let mut header = key.split_whitespace();
        if !matches_unit(header.next(), "Filter")
            || header.next().is_some_and(|id| id.parse::<u32>().is_err())
            || header.next().is_some()
        {
            return Err(invalid());
        }
        bands.push(parse_filter(body).ok_or_else(invalid)?);
        if bands.len() > EqCurve::CENTRES_HZ.len() {
            // Drop one immediately, bounding memory even for a very long file.
            let mut weakest = 0;
            for (i, band) in bands.iter().enumerate().skip(1) {
                if importance(band) <= importance(&bands[weakest]) {
                    weakest = i;
                }
            }
            bands.remove(weakest);
            omitted += 1;
        }
    }
    if preamp.is_none() && bands.is_empty() {
        return Err(CoreError::new(ErrorCode::InvalidInput, "no EQ settings"));
    }

    let mut curve = EqCurve::flat();
    curve.preamp_db = preamp.unwrap_or_default();
    for (i, slot) in curve.bands.iter_mut().enumerate() {
        if let Some(band) = bands.get(i) {
            *slot = *band;
        } else {
            slot.on = false;
        }
    }
    Ok(EqImport { curve, omitted })
}

fn importance(band: &EqBand) -> f32 {
    if band.on { band.gain_db.abs() } else { -1.0 }
}

fn matches_unit(field: Option<&str>, expected: &str) -> bool {
    field.is_some_and(|s| s.eq_ignore_ascii_case(expected))
}

fn number(field: Option<&str>, low: f32, high: f32) -> Option<f32> {
    let n = field?.parse().ok()?;
    (low..=high).contains(&n).then_some(n)
}

fn parse_filter(body: &str) -> Option<EqBand> {
    let mut fields = body.split_whitespace();
    let on = match fields.next()?.to_ascii_uppercase().as_str() {
        "ON" => true,
        "OFF" => false,
        _ => return None,
    };
    let shape = match fields.next()?.to_ascii_uppercase().as_str() {
        "PK" | "PEQ" => EqShape::Peak,
        "LS" | "LSC" => EqShape::LowShelf,
        "HS" | "HSC" => EqShape::HighShelf,
        _ => return None,
    };
    if !matches_unit(fields.next(), "Fc") {
        return None;
    }
    let freq_hz = number(fields.next(), 10.0, 24_000.0)?;
    if !matches_unit(fields.next(), "Hz") || !matches_unit(fields.next(), "Gain") {
        return None;
    }
    let gain_db = number(fields.next(), -15.0, 15.0)?;
    if !matches_unit(fields.next(), "dB") {
        return None;
    }
    let q = match fields.next() {
        Some(key) if key.eq_ignore_ascii_case("Q") => number(fields.next(), 0.1, 20.0)?,
        None if shape != EqShape::Peak => std::f32::consts::FRAC_1_SQRT_2,
        _ => return None,
    };
    fields.next().is_none().then_some(EqBand {
        shape,
        freq_hz,
        gain_db,
        q,
        on,
    })
}
