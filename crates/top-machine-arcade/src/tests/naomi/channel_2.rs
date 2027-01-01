// SPDX-License-Identifier: MPL-2.0
//! Channel 2 DMA transfers in a row, on the two boards with Holly. The program
//! enables the SH-4's channel before it starts Holly, as the NAOMI firmware
//! does, so a request that is left over would take the first unit away.

use super::{
    P2_RAM_LO, P2_VRAM64, Sh4Asm, assemble_naomi_regions, emit_done, main_ram_word, run_until_done,
};
use crate::{Arcade, BoardId};
use alloc::vec::Vec;
use core::num::NonZeroU64;
use top_holly::sb::{SB_C2DLEN, SB_C2DST, SB_C2DSTAT};

const P2_SB: u32 = 0xA05F_6800;
const SAR2: u32 = 0xFFA0_0020;
const DMATCR2: u32 = 0xFFA0_0028;
const CHCR2: u32 = 0xFFA0_002C;
const DMAOR: u32 = 0xFFA0_0040;
/// Direct texture area of the tile accelerator, 64-bit layout.
const TEXTURE: u32 = 0x1100_0000;

const TRANSFERS: u32 = 3;
/// Units of 32 bytes in each transfer.
const UNITS: u32 = 2;
const WORDS: u32 = TRANSFERS * UNITS * 8;
/// Offsets in main memory.
const SOURCE: u32 = 0x8000;
pub(in crate::tests) const OUTPUT: u32 = 0x9000;

fn word(n: u32) -> u32 {
    0xC2D0_0000 | (n + 1)
}

/// What the program leaves at [`OUTPUT`].
pub(in crate::tests) fn expected() -> Vec<u32> {
    (0..WORDS).map(word).collect()
}

/// Sends blocks from main memory to texture memory and copies them back.
pub(in crate::tests) fn program() -> Vec<u8> {
    let mut asm = Sh4Asm::new();
    for n in 0..WORDS {
        asm.write32(P2_RAM_LO + SOURCE + n * 4, word(n));
        if n % 8 == 7 {
            asm.flush_pool();
        }
    }
    asm.write32(DMAOR, 0x8201);
    for n in 0..TRANSFERS {
        let at = n * UNITS * 32;
        // The end flag of the last transfer goes after a read.
        asm.mov_l_imm(0, CHCR2);
        asm.load32(1, 0);
        asm.write32(SAR2, 0x0C00_0000 + SOURCE + at);
        asm.write32(DMATCR2, UNITS);
        asm.write32(CHCR2, 0x12C1);
        asm.write32(P2_SB + SB_C2DSTAT, TEXTURE + at);
        asm.write32(P2_SB + SB_C2DLEN, UNITS * 32);
        asm.write32(P2_SB + SB_C2DST, 1);
        asm.mov_l_imm(3, P2_SB + SB_C2DST);
        asm.load32(1, 3);
        asm.emit(0x2118); // TST R1,R1
        asm.emit(0x8BFC); // BF to the load
        asm.flush_pool();
    }
    for n in 0..WORDS {
        asm.mov_l_imm(0, P2_VRAM64 + n * 4);
        asm.load32(1, 0);
        asm.mov_l_imm(0, P2_RAM_LO + OUTPUT + n * 4);
        asm.store32(0, 1);
        if n % 8 == 7 {
            asm.flush_pool();
        }
    }
    emit_done(&mut asm);
    asm.finish()
}

#[test]
fn naomi_channel_2_transfers_in_a_row_keep_every_unit() {
    let regions = assemble_naomi_regions(&program(), None);
    let mut system = Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).unwrap();
    run_until_done(&mut system);
    let found: Vec<_> = (0..WORDS)
        .map(|n| main_ram_word(&system, 0x0C00_0000 + OUTPUT + n * 4))
        .collect();
    assert_eq!(found, expected());
}
