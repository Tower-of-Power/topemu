// SPDX-License-Identifier: MPL-2.0
//! Board-independent passive video capture for the `HuC6270`.

use alloc::vec::Vec;
use top_core::{Huc6270 as Vdc, Huc6270Port as Port};
use top_host_api::{DebugRgba, Huc6270Page, Huc6270Request, Huc6270View};

pub(crate) fn capture(
    vdc: &Vdc,
    mut request: Huc6270Request,
    color: impl Fn(bool, u8) -> [u8; 3],
) -> Huc6270View {
    let words = vdc.word_count(Vdc::VRAM_BLOCK);
    let tile_pages = u8::try_from(words.div_ceil(16 * 256)).unwrap_or(u8::MAX);
    request.tile_page = request.tile_page.min(tile_pages.saturating_sub(1));
    request.palette &= 15;
    request.sprite &= 63;
    let bat_size = vdc.debug_bat_size();
    let beam = vdc.beam();
    let rgba = |sprite, bank, pen| {
        let [r, g, b] = color(sprite, (bank << 4) | pen);
        [r, g, b, if pen == 0 { 0 } else { 255 }]
    };
    let mut pixels = Vec::new();
    let [width, height] = match request.page {
        Huc6270Page::Tiles => {
            let start = u16::from(request.tile_page) * 256;
            for y in 0..128u16 {
                for column in 0..16 {
                    let tile = start + (y / 8) * 16 + column;
                    let row = vdc.debug_tile_row(tile, (y % 8).to_le_bytes()[0]);
                    pixels.extend(row.map(|pen| rgba(false, request.palette, pen)));
                }
            }
            [128, 128]
        }
        Huc6270Page::Bat => {
            let [columns, rows] = bat_size;
            for y in 0..rows * 8 {
                let base = usize::from(y / 8) * usize::from(columns);
                for column in 0..usize::from(columns) {
                    let entry = vdc
                        .peek_word(Vdc::VRAM_BLOCK, base + column)
                        .unwrap_or_default();
                    let row = vdc.debug_tile_row(entry, (y % 8).to_le_bytes()[0]);
                    pixels.extend(row.map(|pen| rgba(false, (entry >> 12).to_le_bytes()[0], pen)));
                }
            }
            [columns * 8, rows * 8]
        }
        Huc6270Page::Sprite => {
            let bank = vdc
                .debug_satb(request.sprite)
                .map_or(0, |words| words[3] & 15)
                .to_le_bytes()[0];
            vdc.debug_sprite(request.sprite, |row| {
                pixels.extend(row.iter().map(|&pen| rgba(true, bank, pen)));
            })
            .unwrap_or([0, 0])
        }
    };
    Huc6270View {
        request,
        line: beam.line,
        clock: beam.h,
        selected: vdc.selected_register(),
        status: vdc.peek_port(Port::ControlWord),
        data: vdc.peek_port(Port::DataWord),
        irq: vdc.irq(),
        registers: (0..32).map_while(|i| vdc.peek_register(i)).collect(),
        tile_pages,
        bat_size,
        sprite_words: vdc.debug_satb(request.sprite),
        image: DebugRgba {
            width,
            height,
            pixels,
        },
    }
}
