//! Reading `iTunSMPB`, the gapless lengths iTunes writes into MP4 files.

use au_contracts::error::CoreError;
use symphonia::core::formats::FormatReader;
use symphonia::core::meta::RawValue;

use super::errors::corrupt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ItunSmpb {
    pub priming: u32,
    pub original: u64,
}

fn is_itunsmpb_key(key: &str) -> bool {
    key == "iTunSMPB" || key.ends_with(":iTunSMPB") || key.ends_with(":itunsmpb")
}

pub(super) fn read_itunsmpb(format: &mut dyn FormatReader) -> Result<Option<ItunSmpb>, CoreError> {
    let mut found: Option<String> = None;
    let mut metadata = format.metadata();
    loop {
        if let Some(revision) = metadata.current() {
            for tag in &revision.media.tags {
                if is_itunsmpb_key(&tag.raw.key) {
                    match &tag.raw.value {
                        RawValue::String(text) => found = Some(text.as_str().to_string()),
                        _ => return Err(corrupt("iTunSMPB is not a text tag")),
                    }
                }
            }
        }
        if metadata.pop().is_none() {
            break;
        }
    }
    found.as_deref().map(parse_itunsmpb).transpose()
}

fn parse_hex(field: &str, name: &str) -> Result<u64, CoreError> {
    if field.is_empty() || !field.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(corrupt(format!("iTunSMPB {name} is not hexadecimal")));
    }
    u64::from_str_radix(field, 16).map_err(|_| corrupt(format!("iTunSMPB {name} is out of range")))
}

pub(super) fn parse_itunsmpb(text: &str) -> Result<ItunSmpb, CoreError> {
    let mut fields = text.split_whitespace();
    let mut next = |name: &str| -> Result<u64, CoreError> {
        let field = fields
            .next()
            .ok_or_else(|| corrupt(format!("iTunSMPB has no {name} field")))?;
        parse_hex(field, name)
    };
    let _reserved = u32::try_from(next("reserved")?).map_err(|_| corrupt("iTunSMPB reserved is out of range"))?;
    let priming = u32::try_from(next("priming")?).map_err(|_| corrupt("iTunSMPB priming is out of range"))?;
    let _padding = u32::try_from(next("padding")?).map_err(|_| corrupt("iTunSMPB padding is out of range"))?;
    let original = next("original")?;
    Ok(ItunSmpb { priming, original })
}
