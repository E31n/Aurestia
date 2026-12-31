//! Keep a reading with its base characters. A wide reading adds equal space
//! either side of the base without stretching the word's timed fill.

use std::ops::Range;

use au_contracts::lyrics::LyricLine;
use gpui_kit::ShapedLine;

use super::{breaks::Unit, wrap_rows};

pub(super) struct Reading {
    pub shaped: ShapedLine,
    pub base_width: f32,
}

#[derive(Default)]
pub(super) struct Slot {
    pub before: f32,
    pub after: f32,
    pub reading: Option<Reading>,
    end: usize,
}

pub(super) fn slots(
    line: &LyricLine,
    units: &[Unit],
    widths: &[f32],
    shape_reading: impl Fn(&str) -> ShapedLine,
    measure_base: impl Fn(&str) -> f32,
) -> Vec<Slot> {
    let mut slots: Vec<_> = units.iter().map(|_| Slot::default()).collect();
    for ruby in &line.ruby {
        let from = ruby.from as usize;
        let to = ruby.to as usize;
        if from >= to || line.text.get(from..to).is_none() || ruby.reading.trim().is_empty() {
            continue;
        }
        let first = units.partition_point(|unit| unit.to <= from);
        let end = units.partition_point(|unit| unit.from < to);
        if first >= end {
            continue;
        }
        let last = end - 1;
        let tail = &line.text[units[last].from..units[last].to];
        let visible = tail.trim_end();
        let tail_width = if tail.len() == visible.len() {
            widths[last]
        } else {
            measure_base(visible)
        };
        let base_width = widths[first..last].iter().sum::<f32>() + tail_width;
        if base_width <= 0. {
            continue;
        }
        let shaped = shape_reading(&ruby.reading);
        let pad = (shaped.width().as_f32() - base_width).max(0.) / 2.;
        slots[first].before = pad;
        slots[first].end = end;
        slots[first].reading = Some(Reading { shaped, base_width });
        slots[last].after = pad;
    }
    slots
}

pub(super) fn wrap(slots: &[Slot], advances: &[f32], width: f32, limit: usize) -> Vec<Range<usize>> {
    if slots.is_empty() {
        return wrap_rows(advances, width, limit);
    }
    let mut starts = vec![0];
    let mut groups = Vec::new();
    let mut first = 0;
    while first < slots.len() {
        let end = slots[first].end.max(first + 1);
        groups.push(advances[first..end].iter().sum());
        starts.push(end);
        first = end;
    }
    wrap_rows(&groups, width, limit)
        .into_iter()
        .map(|range| starts[range.start]..starts[range.end])
        .collect()
}
