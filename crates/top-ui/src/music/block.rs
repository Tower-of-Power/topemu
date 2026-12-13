// SPDX-License-Identifier: MPL-2.0
use std::{ops::RangeInclusive, time::Instant};

use top_music::{Note, Row, format};

use super::{Music, edit};

#[derive(Default)]
pub(super) struct Block {
    pub anchor: Option<(usize, usize)>,
    pub drag: Option<(usize, usize)>,
    pub pitch_selection: Option<(usize, RangeInclusive<u8>)>,
    clipboard: Vec<Vec<Row>>,
}

impl Music {
    pub(super) fn block_bounds(&self) -> (RangeInclusive<usize>, RangeInclusive<usize>) {
        let at = self.cursor;
        let (mut row, channel) = self.block.anchor.unwrap_or((at.row, at.channel));
        if let Some((order, _)) = &self.block.pitch_selection {
            row = match order.cmp(&at.order) {
                std::cmp::Ordering::Less => 0,
                std::cmp::Ordering::Equal => row,
                std::cmp::Ordering::Greater => {
                    edit::row_count(&self.song().subsongs[at.subsong], at.order) - 1
                }
            };
        }
        (
            row.min(at.row)..=row.max(at.row),
            channel.min(at.channel)..=channel.max(at.channel),
        )
    }

    pub(super) fn cell_row(&self, row: usize, channel: usize) -> Row {
        let at = self.cursor;
        edit::pattern(&self.song().subsongs[at.subsong], at.order, channel)
            .get(row)
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn apply_rows(
        &mut self,
        rows: impl IntoIterator<Item = (usize, usize, Row)>,
        now: Instant,
    ) -> bool {
        let order = self.cursor.order;
        self.apply_order_rows(
            rows.into_iter()
                .map(|(row, channel, value)| (order, row, channel, value)),
            now,
        )
    }

    pub(super) fn apply_order_rows(
        &mut self,
        rows: impl IntoIterator<Item = (usize, usize, usize, Row)>,
        now: Instant,
    ) -> bool {
        let at = self.cursor;
        let old = &self.song().subsongs[at.subsong];
        let mut next = old.clone();
        let mut changed = false;
        for (order, index, channel, row) in rows {
            if let Err(error) = format::validate_tracker_row(self.song(), at.subsong, channel, &row)
            {
                self.status(format!(
                    "{} row {index:02X}. {error}",
                    self.song()
                        .target
                        .channel_names()
                        .get(channel)
                        .copied()
                        .unwrap_or("Channel")
                ));
                return false;
            }
            let id = next.orders[order][channel];
            let linked = next
                .orders
                .iter()
                .filter(|order| order[channel] == id)
                .nth(1)
                .is_some();
            match edit::apply(
                &mut next,
                order,
                channel,
                index,
                row,
                self.clone_on_edit && linked,
            ) {
                Ok(applied) => changed |= applied,
                Err(error) => {
                    self.status(error);
                    return false;
                }
            }
        }
        if changed {
            let before = std::mem::replace(&mut self.project.song.subsongs[at.subsong], next);
            self.record_arrangement(before, at, now);
        }
        true
    }

    pub(super) fn copy_block(&mut self, cut: bool, now: Instant) {
        let (rows, channels) = self.block_bounds();
        self.block.clipboard = rows
            .clone()
            .map(|r| channels.clone().map(|ch| self.cell_row(r, ch)).collect())
            .collect();
        if cut && self.record {
            self.clear_block(now);
        }
    }

    pub(super) fn copy_text(&self) -> String {
        self.block
            .clipboard
            .iter()
            .map(|line| {
                line.iter()
                    .map(|row| match toml::Value::try_from(row).unwrap() {
                        toml::Value::String(raw) => raw,
                        _ => unreachable!("tracker rows serialize as strings"),
                    })
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(super) fn paste_text(&mut self, text: &str, now: Instant) {
        let channels = self.song().target.channel_names().len();
        if text.is_empty() || text.len() > 256 * channels * 32 {
            return;
        }
        let block: Result<Vec<Vec<Row>>, _> = text
            .lines()
            .take(256)
            .map(|line| {
                line.split('\t')
                    .take(channels)
                    .map(|field| toml::Value::String(field.to_owned()).try_into())
                    .collect()
            })
            .collect();
        match block {
            Ok(block) => {
                self.block.clipboard = block;
                self.paste_block(false, now);
            }
            Err(_) => self.status("Clipboard does not contain tracker rows"),
        }
    }

    pub(super) fn clear_block(&mut self, now: Instant) {
        let (rows, channels) = self.block_bounds();
        self.apply_rows(
            rows.flat_map(|r| channels.clone().map(move |ch| (r, ch, Row::default()))),
            now,
        );
    }

    pub(super) fn paste_block(&mut self, mix: bool, now: Instant) {
        let at = self.cursor;
        let (dest_rows, dest_channels) = self.block_bounds();
        let mut rows = Vec::new();
        let limit = edit::row_count(&self.song().subsongs[at.subsong], at.order);
        for (offset, line) in self.block.clipboard.iter().enumerate() {
            let index = dest_rows.start() + offset;
            if index >= limit {
                break;
            }
            for (offset, source) in line.iter().enumerate() {
                let ch = dest_channels.start() + offset;
                if ch >= self.song().target.channel_names().len() {
                    break;
                }
                let row = if mix {
                    mix_row(self.cell_row(index, ch), source)
                } else {
                    source.clone()
                };
                rows.push((index, ch, row));
            }
        }
        self.apply_rows(rows, now);
    }

    pub(super) fn transpose_block(&mut self, delta: i8, now: Instant) {
        let (rows, channels) = self.block_bounds();
        let mut result = Vec::new();
        for r in rows {
            for ch in channels.clone() {
                let mut row = self.cell_row(r, ch);
                if let Note::Pitch(pitch) = row.note {
                    row.note = Note::Pitch(pitch.saturating_add_signed(delta).min(119));
                    result.push((r, ch, row));
                }
            }
        }
        self.apply_rows(result, now);
    }

    pub(super) fn interpolate_block(&mut self, now: Instant) {
        let (rows, channels) = self.block_bounds();
        let (first, last) = (*rows.start(), *rows.end());
        if last <= first + 1 {
            return;
        }
        let mut result = Vec::new();
        for ch in channels {
            let start = self.cell_row(first, ch);
            let end = self.cell_row(last, ch);
            for r in first + 1..last {
                let mut row = self.cell_row(r, ch);
                let lerp = |a: u8, b: u8| {
                    let step = r - first;
                    let span = last - first;
                    u8::try_from(
                        (usize::from(a) * (span - step) + usize::from(b) * step + span / 2) / span,
                    )
                    .unwrap()
                };
                if let Some((a, b)) = start.volume.zip(end.volume) {
                    row.volume = Some(lerp(a, b));
                }
                for (i, (a, b)) in start.effects.iter().zip(&end.effects).enumerate() {
                    if let Some((mut a, b)) = a.zip(*b)
                        && a.command == b.command
                        && !matches!(a.command, 0x0 | 0x4 | 0xA | 0x10 | 0x20)
                        && row
                            .effects
                            .get(i)
                            .and_then(|effect| *effect)
                            .is_none_or(|fx| fx.command == a.command)
                    {
                        a.value = lerp(a.value, b.value);
                        row = edit::Edit::Effect(i, Some(a)).row(row);
                    }
                }
                result.push((r, ch, row));
            }
        }
        self.apply_rows(result, now);
    }
}

fn mix_row(mut dest: Row, source: &Row) -> Row {
    if dest.note == Note::Empty {
        dest.note = source.note;
    }
    dest.instrument = dest.instrument.or(source.instrument);
    dest.volume = dest.volume.or(source.volume);
    for (i, effect) in source.effects.iter().copied().enumerate() {
        if effect.is_some() && dest.effects.get(i).is_none_or(Option::is_none) {
            dest = edit::Edit::Effect(i, effect).row(dest);
        }
    }
    dest
}
