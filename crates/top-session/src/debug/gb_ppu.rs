// SPDX-License-Identifier: MPL-2.0
//! Project retained PPU state into the debugger without touching the guest bus.

use top_core::{
    System,
    gb::{Gb, GbDebugExt, GbExt},
};
use top_host_api::{GbPpuColor, GbPpuRegisters, GbPpuSprite, GbPpuView};

#[must_use]
pub(crate) fn snapshot(system: &System<Gb>) -> GbPpuView {
    let ppu = system.gb_ppu();
    let registers = GbPpuRegisters {
        lcdc: ppu.lcdc,
        stat: ppu.read_stat(system.gb_dma().transferring),
        ly: ppu.read_ly(),
        lyc: ppu.lyc,
        scx: ppu.scx,
        scy: ppu.scy,
        wx: ppu.wx,
        wy: ppu.wy,
        bgp: ppu.bgp,
        obp0: ppu.obp0,
        obp1: ppu.obp1,
        line: ppu.line,
        dot: ppu.dot,
        physical_mode: ppu.physical_mode(),
        window_line: ppu.window_line(),
    };
    let color = ppu.model.is_color_family().then_some(GbPpuColor {
        native: ppu.cgb.cgb_native,
        vbk: ppu.cgb.vbk,
        bg_ram: ppu.cgb.bg_cram,
        obj_ram: ppu.cgb.obj_cram,
    });
    let bytes = system.gb_oam();
    let mut oam = core::array::from_fn(|index| {
        let start = 4 * index;
        GbPpuSprite {
            bytes: [
                bytes[start],
                bytes[start + 1],
                bytes[start + 2],
                bytes[start + 3],
            ],
            selected_yx: None,
        }
    });
    // The dot counter points to the next dot. Until dot 4 has run, the
    // normal-line buffer can still hold the previous line's selection.
    if ppu.lcd_enabled() && ppu.line < 144 && ppu.dot > 4 {
        for selected in ppu
            .oam_line
            .entries
            .iter()
            .take(usize::from(ppu.oam_line.count))
        {
            oam[usize::from(selected.oam_index)].selected_yx = Some([selected.y, selected.x]);
        }
    }
    GbPpuView {
        registers,
        vram: system.gb_vram()[..system.gb_vram_len()].into(),
        oam,
        color,
    }
}
