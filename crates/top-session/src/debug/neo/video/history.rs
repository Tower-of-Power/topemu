// SPDX-License-Identifier: MPL-2.0
//! The retained picture is bounded by the native aperture and two pending
//! buffers. Observer marks share immutable lines. Discovery can replace a
//! line or drain a buffer without changing the saved prefix.

use super::{super::NeoDebugger, Log};
use alloc::{sync::Arc, vec::Vec};
use top_core::observe::neo_video::{NeoPreparation, NeoPublication, NeoVideoLine};
use top_host_api::{
    LspcColor, LspcFixHit, LspcFixSource, LspcHistory, LspcLayer, LspcPublication, LspcSpriteFetch,
    LspcWord, LspcWriter, Time,
};

struct Line {
    at: Time,
    published: NeoPublication,
    prepared: Option<(Time, Arc<NeoPreparation>)>,
    known_empty: bool,
}

#[derive(Clone, Default)]
pub(in crate::debug::neo) struct Picture {
    pending: [Option<(Time, Arc<NeoPreparation>)>; 2],
    cleared: [bool; 2],
    lines: Vec<Option<Arc<Line>>>,
}

impl Picture {
    pub(in crate::debug::neo) fn reset_buffers(&mut self) {
        // Match Lspc::reset: a warm reset discards prepared buffers but
        // leaves the published picture visible until each line is replaced.
        self.pending = [None, None];
        self.cleared = [true; 2];
    }

    pub(in crate::debug::neo) fn render(&mut self, at: Time, slot: NeoVideoLine) {
        let i = slot.buffer;
        if let Some(published) = slot.publish {
            let y = published.y;
            if self.lines.len() <= y {
                self.lines.resize(y + 1, None);
            }
            self.lines[y] = Some(Arc::new(Line {
                at,
                published,
                prepared: self.pending[i].clone(),
                known_empty: self.cleared[i],
            }));
        }
        if slot.cleared || slot.prepare.is_some() {
            self.pending[i] = slot.prepare.map(|line| (at, Arc::new(line)));
            self.cleared[i] = slot.cleared;
        }
    }
}

impl Log {
    fn word(&self, before: Time, bank: Option<u8>, index: u16, word: u16) -> LspcWord {
        let mut result = LspcWord {
            bank,
            index,
            word,
            writers: Vec::new(),
        };
        let mut needed = 3;
        for row in self.rows.iter().rev() {
            // The raster slot precedes both CPU and DMA effects at a tie.
            if row.at.edge >= before.edge || row.bank != bank || row.index != index {
                continue;
            }
            let lanes = needed & row.lanes;
            if lanes == 0 {
                continue;
            }
            // Never search past a conflicting strobe for a coincidental match.
            needed &= !lanes;
            let mask = if lanes == 3 {
                0xffff
            } else if lanes == 2 {
                0xff00
            } else {
                0xff
            };
            if (row.value ^ word) & mask == 0 {
                result.writers.push(LspcWriter {
                    lanes,
                    write: *row,
                    opcode: None,
                });
            }
            if needed == 0 {
                break;
            }
        }
        result
    }

    fn vram_word(&self, at: Time, index: usize, word: u16) -> Option<LspcWord> {
        Some(self.word(at, None, u16::try_from(index).ok()?, word))
    }

    fn sprite_words(
        &self,
        at: Time,
        prep: &NeoPreparation,
        sprite: &LspcSpriteFetch,
    ) -> Option<Vec<LspcWord>> {
        let mut words = Vec::new();
        let base = sprite.strip * 64 + sprite.slot * 2;
        for (i, &word) in sprite.scb1.iter().enumerate() {
            words.push(self.vram_word(at, base + i, word)?);
        }
        // Every intermediate width and sticky bit contributes to X. Only
        // the head supplies X directly, as well as Y and vertical zoom.
        for strip in (1..=sprite.strip).rev() {
            let [shrink, control, x] = *prep.controls.get(strip)?;
            words.push(self.vram_word(at, 0x8000 + strip, shrink)?);
            words.push(self.vram_word(at, 0x8200 + strip, control)?);
            if control & 0x40 == 0 {
                words.push(self.vram_word(at, 0x8400 + strip, x)?);
                break;
            }
        }
        Some(words)
    }
}

impl Line {
    fn pixel(&self, x: usize, log: &Log) -> Option<LspcPublication> {
        let line = &self.published;
        let (bank, index, word) = *line.colors.get(x)?;
        let mut pixel = LspcPublication {
            logical_y: line.logical_y,
            preparation: self.prepared.as_ref().map(|p| p.0),
            prepared_y: self.prepared.as_ref().map(|p| p.1.logical_y),
            published: self.at,
            shadow: line.shadow,
            cartridge: None,
            layer: LspcLayer::Unknown,
            vram: Vec::new(),
            palette: log.word(self.at, Some(u8::from(bank)), index, word),
        };
        let fix = line
            .cells
            .get(x / 8)
            .and_then(|cell| cell.samples[x % 8].map(|sample| (cell, sample)));
        if let Some((cell, physical)) = fix {
            let address = 0x7000 + x / 8 * 32 + line.logical_y / 8;
            pixel.vram.push(log.vram_word(self.at, address, cell.word)?);
            for &(marker, value) in &cell.markers {
                pixel.vram.push(log.vram_word(self.at, marker, value)?);
            }
            let source = if line.board_fix {
                LspcFixSource::Board
            } else if line.cartridge.is_some() {
                pixel.cartridge = line.cartridge;
                LspcFixSource::Cartridge
            } else {
                LspcFixSource::Cd
            };
            pixel.layer = LspcLayer::Fix(
                source,
                LspcFixHit {
                    cell: cell.word,
                    bank: cell.bank,
                    markers: cell.markers.clone(),
                    physical: Some(physical),
                    color: LspcColor { index, word },
                },
            );
            return Some(pixel);
        }
        let sprite = self.prepared.as_ref().and_then(|(at, prep)| {
            prep.sprites
                .iter()
                .find(|sprite| sprite.x == x)
                .map(|sprite| (*at, prep, sprite))
        });
        if let Some((at, prep, sprite)) = sprite {
            if sprite.index == index && prep.bank == bank {
                pixel.cartridge = prep.cartridge;
                pixel.layer = LspcLayer::Sprite(sprite.clone());
                pixel.vram = log.sprite_words(at, prep, sprite)?;
            }
            return Some(pixel);
        }
        if (self.known_empty || self.prepared.is_some()) && index == 4095 {
            pixel.layer = LspcLayer::Backdrop;
        }
        Some(pixel)
    }
}

impl NeoDebugger {
    pub(crate) fn lspc_history(&self, x: usize, y: usize, cut: Time) -> LspcHistory {
        let mut result = LspcHistory {
            tracking: self.writer_tracking(),
            from: None,
            dropped: 0,
            pixel: None,
            cd: None,
        };
        let Some(stage) = &self.exec.obs.video else {
            return result;
        };
        let Some(writers) = &self.writers else {
            return result;
        };
        if !self.history_anchored(cut) {
            return result;
        }
        let log = &writers.video;
        result.from = log.from;
        result.dropped = log.dropped;
        if let Some(mut pixel) = stage
            .picture
            .lines
            .get(y)
            .and_then(Option::as_ref)
            .filter(|line| line.at.edge < cut.edge)
            .and_then(|line| line.pixel(x, log))
        {
            result.cd = self
                .exec
                .obs
                .ngcd
                .as_ref()
                .and_then(|capture| capture.pixel_history(&mut pixel, cut));
            result.pixel = Some(pixel);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::NeoGeoVideoWrite;

    #[test]
    fn sample_excludes_ties_and_resolves_each_lane_before_eviction() {
        let mut log = Log::default();
        log.begin(Time::ng_aes(0));
        let write = |edge, lanes, value| NeoGeoVideoWrite {
            at: Time::ng_aes(edge),
            bank: Some(1),
            index: 42,
            value,
            lanes,
            producer: None,
            instruction_edge: None,
            dma_beat: None,
        };
        let sample = |log: &Log| log.word(Time::ng_aes(3), Some(1), 42, 0xab34);
        assert!(sample(&log).writers.is_empty());
        log.push(&write(1, 3, 0xab12));
        log.push(&write(2, 1, 0x34));
        log.push(&write(3, 3, 0xab34));
        log.push(&write(4, 3, 0xab34));
        let word = sample(&log);
        assert_eq!(word.writers.len(), 2);
        assert_eq!(word.writers[0].write.at.edge, 2);
        assert_eq!(word.writers[0].lanes, 1);
        assert_eq!(word.writers[1].write.at.edge, 1);
        assert_eq!(word.writers[1].lanes, 2);
        for edge in 5..=8194 {
            log.push(&write(edge, 3, 0xab34));
        }
        assert_eq!(log.dropped, 2);
        assert!(sample(&log).writers.is_empty());
    }
}
