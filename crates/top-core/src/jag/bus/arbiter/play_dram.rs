// SPDX-License-Identifier: MPL-2.0
//! Inline Play DRAM transfers that stay in one physical row.

use top_bus::CycleKind;

use super::{Arbiter, Board, CPU, DRAM_MASK, DSP};

#[derive(Clone, Copy)]
struct Geometry {
    beat: u32,
    row_shift: usize,
}

const fn geometries() -> [Geometry; 16] {
    let mut table = [Geometry {
        beat: 1,
        row_shift: 8,
    }; 16];
    let mut i = 0;
    while i < 16 {
        let shift = i >> 2;
        table[i] = Geometry {
            beat: 1 << shift,
            row_shift: 8 + (i & 3) + shift,
        };
        i += 1;
    }
    table
}

static GEOMETRY: [Geometry; 16] = geometries();

impl Arbiter {
    /// Resolve common unmasked accesses without a Request or per-beat decode.
    /// Split or wrapping transfers still use the ordinary dispatcher.
    pub fn play_dram(
        &mut self,
        board: &mut Board,
        owner: u8,
        kind: CycleKind,
        address: u32,
        width: u8,
        value: u64,
    ) -> Option<(u64, u64)> {
        if !board.state.overlay_done {
            return None;
        }
        let high = self.state.memcon1 & 1 != 0;
        let bank = if high {
            match address {
                0..=0x3f_ffff => 0,
                0x40_0000..=0x7f_ffff => 1,
                _ => return None,
            }
        } else {
            match address {
                0xc0_0000..=0xff_ffff => 0,
                0x80_0000..=0xbf_ffff => 1,
                _ => return None,
            }
        };
        let start = (address & DRAM_MASK) as usize;
        let len = usize::from(width);
        let write = kind.is_write();
        if (owner == CPU || write) && (bank != 0 || address & 0x20_0000 != 0) {
            return None;
        }
        if start + len > DRAM_MASK as usize + 1 {
            return None;
        }

        let geometry = GEOMETRY[usize::from((self.state.memcon2 >> (4 * bank)) & 15)];
        let row = address >> geometry.row_shift;
        if (address + u32::from(width) - 1) >> geometry.row_shift != row {
            return None;
        }
        let beat = if owner == DSP {
            geometry.beat.min(2)
        } else {
            geometry.beat
        };
        let count = ((address & (beat - 1)) + u32::from(width)).div_ceil(beat);
        let hit = self.state.rows[bank].replace(row) == Some(row);
        let miss = [9, 9, 7, 5][self.dram_speed()];
        let clocks = 2 * u64::from(count)
            + if hit { 0 } else { miss - 2 }
            + if owner == DSP {
                u64::from(count - 1)
            } else {
                0
            };

        let mut bytes = value.to_be_bytes();
        let data = &mut bytes[8 - len..];
        if write {
            let written = board.dram.write(start, data);
            debug_assert!(written);
            Some((0, clocks))
        } else {
            let mut bytes = [0; 8];
            bytes[8 - len..].copy_from_slice(&board.dram.bytes()[start..start + len]);
            Some((u64::from_be_bytes(bytes), clocks))
        }
    }
}
