// SPDX-License-Identifier: MPL-2.0
//! Debugger receipts from the board's live fetch adapter immediately after
//! the LSPC slot. Both schedulers apply coincident CPU/DMA effects later.

use alloc::{vec, vec::Vec};
use top_bus::{
    Observer,
    observe::neo_video::{
        NeoFixCell, NeoPreparation, NeoPublication, NeoSpriteFetch, NeoVideoLine,
    },
};
use top_lspc::{Fetch, Lspc, WIDTH};

use crate::{Exec, Execution};

pub(crate) fn observe<X: Exec, F: Fetch>(
    exec: &mut Execution<'_, X>,
    edge: u64,
    chip: &Lspc,
    fetch: &F,
    cartridge: Option<usize>,
    board_fix: bool,
) {
    if !X::OBSERVED || !X::Obs::PHYSICAL_EVIDENCE {
        return;
    }
    let at = exec.time(edge);
    exec.observe(|obs| {
        if !obs.wants_neo_writers() {
            return;
        }
        let Some(slot) = chip.rendered_slot(edge) else {
            return;
        };
        let controls = chip.controls(edge);
        let publish = slot.publication.map(|y| {
            let surface = chip.surface();
            // Invalidate the whole row on a missing sample. Dropping one
            // column would shift later pixels or leave a stale publication.
            let colors = (0..WIDTH)
                .map(|x| surface.pixel(x, y).map(|p| (p.bank, p.index, p.word)))
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default();
            let columns = if controls.fix_disabled { 0 } else { WIDTH / 8 };
            let cells = (0..columns)
                .map(|column| {
                    let cell = chip.inspect_cell(fetch, column * 8, slot.logical_y);
                    NeoFixCell {
                        word: cell.word,
                        bank: cell.bank,
                        markers: cell.markers,
                        samples: cell.samples.map(|sample| {
                            sample
                                .filter(|s| s.pen != 0)
                                .map(|s| (s.tile_base, s.byte, s.nibble))
                        }),
                    }
                })
                .collect();
            NeoPublication {
                y,
                logical_y: slot.logical_y,
                cartridge,
                board_fix,
                shadow: controls.shadow,
                colors,
                cells,
            }
        });
        let prepare = (!controls.sprites_disabled)
            .then(|| preparation(chip, fetch, slot.prepared_y, cartridge));
        obs.neo_video_line(
            at,
            NeoVideoLine {
                buffer: slot.buffer,
                publish,
                prepare,
                cleared: slot.cleared,
            },
        );
    });
}

fn preparation<F: Fetch>(
    chip: &Lspc,
    fetch: &F,
    logical_y: usize,
    cartridge: Option<usize>,
) -> NeoPreparation {
    let mut winners = vec![None; WIDTH];
    chip.visit_sprites(fetch, logical_y, None, |x, sprite| {
        let Some(sample) = sprite.sample.filter(|s| s.pen != 0) else {
            return;
        };
        winners[x] = Some(NeoSpriteFetch {
            x,
            strip: sprite.index,
            slot: sprite.slot,
            scb1: sprite.scb1,
            programmed: sprite.programmed,
            fetched: sprite.fetched,
            row: sprite.row,
            column: sprite.column,
            tile_base: sample.tile_base,
            planes: sample.planes,
            bit: sample.bit,
            index: sprite.pixel.index,
        });
    });
    let last = winners.iter().flatten().map(|s| s.strip).max().unwrap_or(0);
    let bytes = chip.vram_bytes();
    let controls = (0..=last)
        .map(|i| {
            [0x8000, 0x8200, 0x8400].map(|base| {
                let offset = 2 * (base + i);
                u16::from_be_bytes([bytes[offset], bytes[offset + 1]])
            })
        })
        .collect();
    let mut sprites: Vec<_> = winners.into_iter().flatten().collect();
    sprites.shrink_to_fit();
    NeoPreparation {
        logical_y,
        cartridge,
        bank: chip.bank(),
        controls,
        sprites,
    }
}
