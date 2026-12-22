// SPDX-License-Identifier: MPL-2.0
//! Append-only record of one field.
use crate::{
    Scale,
    stamp::{CellImage, Rendered},
};
use alloc::{boxed::Box, vec::Vec};
use top_bus::{
    VdpFifoEvent, VdpSpace,
    av::{
        Fetch, Layer,
        md_layers::{MdLayerEvent, MuxDot, StampJob},
    },
};

pub(crate) const FLIP_X: u16 = 0x800;
pub(crate) const FLIP_Y: u16 = 0x1000;

#[derive(Clone, Copy)]
pub(crate) struct PatternFetch {
    pub layer: Layer,
    pub line: u16,
    pub x: i16,
    /// Tile number in 64 KiB VRAM, or `None` for a pattern that is never
    /// replaced.
    pub tile: Option<u16>,
    pub row: u8,
    pub attributes: u16,
    pub masked: bool,
    /// The eight nibbles of the fetched row, leftmost in bits 28–31, before
    /// the horizontal flip.
    pub pixels: u32,
}

pub(crate) enum Record {
    StampStart(Box<CellImage>),
    StampEnd(Box<Rendered>),
    /// `count` is the FIFO occupancy after a CPU write. DMA beats give no count.
    Push {
        source: Option<u32>,
        value: u16,
        count: Option<u8>,
    },
    /// One committed byte of the FIFO head. `vram` is its byte address.
    Pop {
        vram: Option<u16>,
        complete: bool,
    },
    /// A VRAM byte written by an internal DMA.
    Clear(u16),
    Fetch(PatternFetch),
    Palette(Box<[u16; 64]>),
    Dot(MuxDot),
}

pub struct Journal {
    pub(crate) scale: Scale,
    pub(crate) records: Vec<Record>,
}

impl Journal {
    #[must_use]
    pub const fn new(scale: Scale) -> Self {
        Self {
            scale,
            records: Vec::new(),
        }
    }

    /// Position to return to with [`Self::truncate`].
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn truncate(&mut self, len: usize) {
        self.records.truncate(len);
    }

    pub fn stamp(&mut self, job: &StampJob<'_>) {
        self.records.push(if job.finished {
            Record::StampEnd(Box::new(Rendered::new(job, self.scale)))
        } else {
            Record::StampStart(Box::new(CellImage::new(job)))
        });
    }

    pub fn fifo(&mut self, event: VdpFifoEvent) {
        let vram = |space, offset: u32| {
            u16::try_from(offset)
                .ok()
                .filter(|_| space == Some(VdpSpace::Vram))
        };
        match event {
            VdpFifoEvent::Enqueue {
                source,
                value,
                fifo_count,
                ..
            } => self.records.push(Record::Push {
                source,
                value,
                count: source.is_none().then_some(fifo_count),
            }),
            VdpFifoEvent::Pop {
                space,
                offset,
                entry_complete,
                ..
            } => self.records.push(Record::Pop {
                vram: vram(space, offset),
                complete: entry_complete,
            }),
            VdpFifoEvent::InternalCommit { space, offset, .. } => {
                if let Some(address) = vram(space, offset) {
                    self.records.push(Record::Clear(address));
                }
            }
            _ => {}
        }
    }

    pub fn layer(&mut self, event: MdLayerEvent<'_>) {
        self.records.push(match event {
            MdLayerEvent::Fetch(fetch, bytes) => Record::Fetch(pattern_fetch(fetch, bytes)),
            MdLayerEvent::Palette(cram) => {
                let mut palette = [0; 64];
                for (entry, word) in palette.iter_mut().zip(cram.chunks_exact(2)) {
                    *entry = u16::from_be_bytes([word[0], word[1]]) & 0xeee;
                }
                Record::Palette(Box::new(palette))
            }
            MdLayerEvent::Dot(dot) => Record::Dot(dot),
        });
    }
}

fn pattern_fetch(fetch: Fetch, bytes: &[u8]) -> PatternFetch {
    let cell = bytes.len() == 32;
    let row = usize::from(if fetch.attributes & FLIP_Y == 0 {
        fetch.row & 7
    } else {
        7 - (fetch.row & 7)
    });
    let pixels = match bytes.get(row * 4..row * 4 + 4) {
        Some(&[b, a, d, c]) => u32::from_be_bytes([a, b, c, d]),
        _ => 0,
    };
    PatternFetch {
        layer: fetch.layer,
        line: fetch.line,
        x: fetch.x,
        tile: u16::try_from(fetch.pattern / 32)
            .ok()
            .filter(|&tile| cell && tile < 2048 && fetch.pattern % 32 == 0),
        row: fetch.row,
        attributes: fetch.attributes,
        masked: fetch.masked,
        pixels,
    }
}
