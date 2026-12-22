// SPDX-License-Identifier: MPL-2.0
//! Origin of VRAM patterns: Word RAM cell, through the DMA latch and the VDP
//! FIFO, to a tile.
//!
//! A Word RAM DMA returns each word one beat late (`dma_latch` in
//! `crates/top-core/src/mcd/play.rs`), so a beat carries the word read by the
//! beat before it. The value must match the cell too, which rejects 1M
//! layouts, later CPU writes and any other order.
use crate::stamp::{Cells, HdCell};
use alloc::{collections::VecDeque, sync::Arc, vec::Vec};

/// Words of a tile that the CPU may restore after its DMA.
const REPAIRS: u32 = 2;

type Origin = Option<(Arc<HdCell>, u8)>;

struct Queued {
    origin: Origin,
    value: u16,
    dma: bool,
}

struct Tile {
    cell: Arc<HdCell>,
    /// Words now equal to the cell, one bit each.
    words: u16,
    /// Words the CPU wrote.
    repaired: u16,
}

pub(crate) struct Vram {
    /// Main CPU address of Word RAM.
    word_ram: u32,
    latch: Origin,
    fifo: VecDeque<Queued>,
    /// The head entry committed its first byte to VRAM.
    half: bool,
    tiles: Vec<Option<Tile>>,
}

impl Vram {
    pub fn new(word_ram: u32) -> Self {
        let mut tiles = Vec::new();
        tiles.resize_with(2048, || None);
        Self {
            word_ram,
            latch: None,
            fifo: VecDeque::new(),
            half: false,
            tiles,
        }
    }

    pub fn push(&mut self, cells: &Cells, source: Option<u32>, value: u16, count: Option<u8>) {
        if let Some(count) = count {
            // Entries queued before the record started have no origin.
            let before = usize::from(count.clamp(1, 4) - 1);
            while self.fifo.len() > before {
                self.fifo.pop_front();
            }
            while self.fifo.len() < before {
                self.fifo.push_front(Queued {
                    origin: None,
                    value: 0,
                    dma: true,
                });
            }
        } else if self.fifo.len() == 4 {
            self.fifo.pop_front();
        }
        let origin = source
            .and_then(|address| address.checked_sub(self.word_ram))
            .filter(|&offset| offset < 0x40000)
            .and_then(|offset| {
                let word = u8::try_from(offset / 2 % 16).unwrap_or(0);
                let read = cells
                    .get(offset as usize / 32)
                    .map(|cell| (cell.clone(), word));
                core::mem::replace(&mut self.latch, read)
            })
            .filter(|(cell, word)| cell.word(*word) == value);
        self.fifo.push_back(Queued {
            origin,
            value,
            dma: source.is_some(),
        });
    }

    pub fn pop(&mut self, address: Option<u16>, complete: bool) {
        if !complete {
            self.half = address.is_some();
            if let Some(address) = address {
                self.clear(address);
            }
            return;
        }
        let whole = core::mem::replace(&mut self.half, false);
        let entry = self.fifo.pop_front();
        let Some(address) = address else { return };
        match entry {
            // An odd address stores the word byte-swapped.
            Some(entry) if whole && address % 2 == 0 => self.commit(address, entry),
            _ => self.clear(address),
        }
    }

    fn commit(&mut self, address: u16, entry: Queued) {
        let word = u8::try_from(address / 2 % 16).unwrap_or(0);
        let bit = 1 << word;
        let slot = &mut self.tiles[usize::from(address / 32)];
        match entry.origin {
            Some((cell, from)) if from == word => match slot {
                Some(tile) if Arc::ptr_eq(&tile.cell, &cell) => {
                    tile.words |= bit;
                    tile.repaired &= !bit;
                }
                _ => {
                    *slot = Some(Tile {
                        cell,
                        words: bit,
                        repaired: 0,
                    });
                }
            },
            _ => {
                if let Some(tile) = slot
                    && !entry.dma
                    && tile.cell.word(word) == entry.value
                {
                    tile.words |= bit;
                    tile.repaired |= bit;
                    if tile.repaired.count_ones() > REPAIRS {
                        *slot = None;
                    }
                } else {
                    self.clear(address);
                }
            }
        }
    }

    pub fn clear(&mut self, address: u16) {
        let slot = &mut self.tiles[usize::from(address / 32)];
        if let Some(tile) = slot {
            tile.words &= !(1 << (address / 2 % 16));
            if tile.words == 0 {
                *slot = None;
            }
        }
    }

    /// The cell a whole, unchanged tile came from.
    pub fn tile(&self, index: u16) -> Option<&Arc<HdCell>> {
        self.tiles
            .get(usize::from(index))?
            .as_ref()
            .filter(|tile| tile.words == u16::MAX)
            .map(|tile| &tile.cell)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn cell() -> HdCell {
        let mut native = [0; 32];
        for (i, byte) in (0..).zip(native.iter_mut()) {
            *byte = i;
        }
        HdCell {
            native,
            pixels: alloc::vec![0; 256].into_boxed_slice(),
        }
    }

    const BASE: u32 = 0x20_0000;

    fn write(vram: &mut Vram, address: u16) {
        vram.pop(Some(address ^ 1), false);
        vram.pop(Some(address), true);
    }

    /// DMA beats `0..beats` from the first cell to tile 3. Each beat returns the
    /// word read by the beat before it.
    fn transfer(vram: &mut Vram, cells: &Cells, beats: u16) {
        let cell = cells.get(0).unwrap().clone();
        for beat in 0..beats {
            let value = beat
                .checked_sub(1)
                .filter(|&word| word < 16)
                .map_or(0xffff, |word| cell.word(u8::try_from(word).unwrap()));
            vram.push(cells, Some(BASE + u32::from(beat) * 2), value, None);
            // Software starts one word later to undo the delay.
            if beat > 0 {
                write(vram, 96 + (beat - 1) * 2);
            } else {
                vram.pop(None, true);
            }
        }
    }

    #[test]
    fn a_late_word_ram_dma_carries_a_cell_to_a_tile() {
        let mut cells = Cells::new();
        cells.set(0, cell());
        let mut vram = Vram::new(BASE);
        transfer(&mut vram, &cells, 16);
        assert!(vram.tile(3).is_none());
        // The CPU writes the last word with its proper value.
        vram.push(&cells, None, cell().word(15), Some(1));
        write(&mut vram, 96 + 30);
        assert!(vram.tile(3).is_some());
    }

    #[test]
    fn a_cpu_copy_or_a_changed_word_drops_the_tile() {
        let mut cells = Cells::new();
        cells.set(0, cell());
        let mut vram = Vram::new(BASE);
        transfer(&mut vram, &cells, 17);
        assert!(vram.tile(3).is_some());
        vram.push(&cells, None, 0x1234, Some(1));
        write(&mut vram, 96);
        assert!(vram.tile(3).is_none());

        transfer(&mut vram, &cells, 17);
        assert!(vram.tile(3).is_some());
        for word in 0..3_u8 {
            vram.push(&cells, None, cell().word(word), Some(1));
            write(&mut vram, 96 + u16::from(word) * 2);
        }
        assert!(vram.tile(3).is_none());
    }
}
