// SPDX-License-Identifier: MPL-2.0
//! Balanced runs the SH-4 in cached blocks, and nobody can tell. The programs
//! here run on the two boards with Holly.

use super::{
    Arcade, BoardId, NonZeroU64, P2_RAM_LO, P4_TCNT0, P4_TSTR, Sh4Asm, assemble_naomi_regions,
    boot_from_ram_trampoline, cabinet, channel_2, free_clocks, run_balanced_beside_exact,
};
use alloc::vec::Vec;
use top_holly::sb::{SB_IML6ERR, SB_ISTERR, error};

const P2_SB: u32 = 0xA05F_6800;
const ADD_4_R8: u16 = 0x7804;
const NOP: u16 = 0x0009;

/// Offsets in main RAM.
const LOG: u32 = 0x0010_0000;
const RESULT: u32 = 0x000F_0000;

/// Longer than each program here takes.
pub(in crate::tests) const END: u64 = 10 * 529_200_000;

/// A program that ran mostly in blocks ran more instructions there.
pub(in crate::tests) const MANY: u64 = 200;

/// Times that [`access_pairs`] runs each of its cases.
const TURNS: u32 = 40;
/// The instructions that make two accesses, with R0 = 0 and GBR = R4.
const PAIRS: [u16; 6] = [
    0xCD0F, // and.b #0x0F, @(r0, gbr)
    0xCF55, // or.b #0x55, @(r0, gbr)
    0xCEAA, // xor.b #0xAA, @(r0, gbr)
    0x441B, // tas.b @r4
    0x045F, // mac.l @r5+, @r4+
    0x445F, // mac.w @r5+, @r4+
];

/// Appends the word at the address `of` to the log that R8 points at.
fn log_word(asm: &mut Sh4Asm, of: u32) {
    asm.mov_l_imm(0, of);
    asm.load32(1, 0);
    asm.store32(8, 1);
    asm.emit(ADD_4_R8);
}

/// Each instruction with two accesses, alone and in a delay slot, on an address
/// where the first access raises an interrupt. The handler and the program log
/// a timer, the place that was interrupted, T and MACL.
pub(in crate::tests) fn access_pairs() -> Vec<u8> {
    const INHIBITED: u32 = 1 << error::SH4_INHIBITED_AREA_ACCESS;
    const DEVICE: u32 = 0xA040_0000;
    /// Privileged, bank 0, every interrupt level accepted.
    const SR: u32 = 0x4000_0000;
    /// The trampoline puts the program at 0x1000 of main RAM.
    const HANDLER: usize = 0x800;
    const VBR: u32 = P2_RAM_LO + 0x1000 + 0x800 - 0x600;

    let mut asm = Sh4Asm::new();
    asm.write32(P2_SB + SB_IML6ERR, INHIBITED);
    asm.write8(P4_TSTR, 1);
    asm.mov_l_imm(0, VBR);
    asm.emit(0x402E); // ldc r0, vbr
    asm.mov_l_imm(8, P2_RAM_LO + LOG);
    asm.mov_l_imm(9, TURNS);
    asm.emit(0xEA00); // mov #0, r10
    asm.mov_l_imm(0, SR);
    asm.emit(0x400E); // ldc r0, sr
    let turn = asm.code.len();
    for pair in PAIRS {
        for in_slot in [false, true] {
            asm.mov_l_imm(4, DEVICE);
            asm.mov_l_imm(5, DEVICE + 8);
            asm.emit(0x441E); // ldc r4, gbr
            asm.emit(0xE000); // mov #0, r0
            if in_slot {
                asm.emit(0xA000); // bra to after the slot
            }
            asm.emit(pair);
            asm.emit(0x0629); // movt r6
            log_word(&mut asm, P4_TCNT0);
            asm.store32(8, 6);
            asm.emit(ADD_4_R8);
            asm.emit(0x011A); // sts macl, r1
            asm.store32(8, 1);
            asm.emit(ADD_4_R8);
        }
    }
    asm.emit(0x4910); // dt r9
    asm.emit(0x8901); // bt over the branch
    let back = asm.code.len() + 2 - turn;
    asm.bra_back(u16::try_from(back).unwrap());
    asm.nop();
    asm.mov_l_imm(0, P2_RAM_LO + RESULT);
    asm.store32(0, 10);
    asm.sleep_loop();
    let mut code = asm.finish();
    assert!(code.len() <= HANDLER, "{}", code.len());
    while code.len() < HANDLER {
        code.extend_from_slice(&NOP.to_le_bytes());
    }

    let mut handler = Sh4Asm::new();
    handler.write32(P2_SB + SB_ISTERR, INHIBITED);
    handler.load32(1, 0); // wait for the write
    handler.emit(0x0142); // stc spc, r1
    handler.store32(8, 1);
    handler.emit(ADD_4_R8);
    log_word(&mut handler, P4_TCNT0);
    handler.emit(0x7A01); // add #1, r10
    handler.emit(0x002B); // rte
    handler.nop();
    code.extend(handler.finish());
    boot_from_ram_trampoline(None, &code)
}

/// Every case of [`access_pairs`] raised its interrupt once.
pub(in crate::tests) fn check_access_pairs(main_ram: &[u8]) {
    let cases = u32::try_from(PAIRS.len() * 2).unwrap();
    assert_eq!(words(main_ram, RESULT, 1), [TURNS * cases]);
}

/// A routine whose code comes from the DMAC and then from the processor, and
/// that runs after every change. The log has what it returned.
pub(in crate::tests) fn changing_code() -> Vec<u8> {
    const SAR1: u32 = 0xFFA0_0010;
    const DAR1: u32 = 0xFFA0_0014;
    const DMATCR1: u32 = 0xFFA0_0018;
    const CHCR1: u32 = 0xFFA0_001C;
    const DMAOR: u32 = 0xFFA0_0040;
    const RAM: u32 = 0x0C00_0000;
    const ROUTINE: u32 = 0x6000;
    const IMAGES: u32 = 0x6100;
    // mov #value, r0; rts
    let first_word = |value: u32| 0x000B_E000 | value;
    let call = |asm: &mut Sh4Asm| {
        asm.emit(0x4A0B); // jsr @r10
        asm.nop();
        asm.store32(8, 0);
        asm.emit(ADD_4_R8);
    };

    let mut asm = Sh4Asm::new();
    for image in 0..2 {
        let at = P2_RAM_LO + IMAGES + image * 32;
        asm.write32(at, first_word(image + 1));
        asm.write32(at + 4, 0x0009_0009);
    }
    asm.write32(DMAOR, 1);
    asm.mov_l_imm(8, P2_RAM_LO + LOG);
    asm.mov_l_imm(10, P2_RAM_LO + ROUTINE);
    asm.flush_pool();
    for copy in 0..COPIES {
        asm.write32(SAR1, RAM + IMAGES + copy % 2 * 32);
        asm.write32(DAR1, RAM + ROUTINE);
        asm.write32(DMATCR1, 2);
        // Longwords from memory to memory, both addresses up, no request line.
        asm.write32(CHCR1, 0x5431);
        asm.mov_l_imm(3, CHCR1);
        asm.load32(0, 3);
        asm.emit(0xC802); // tst #2, r0
        asm.emit(0x89FC); // bt to the load
        call(&mut asm);
        call(&mut asm);
        asm.flush_pool();
    }
    for value in STORED {
        asm.write32(P2_RAM_LO + ROUTINE, first_word(value));
        call(&mut asm);
    }
    asm.sleep_loop();
    asm.finish()
}

const COPIES: u32 = 12;
const STORED: core::ops::Range<u32> = 3..7;

/// The routine of [`changing_code`] always ran as it was last written.
pub(in crate::tests) fn check_changing_code(main_ram: &[u8]) {
    let expected: Vec<u32> = (0..COPIES)
        .flat_map(|copy| [copy % 2 + 1; 2])
        .chain(STORED)
        .collect();
    assert_eq!(words(main_ram, LOG, expected.len()), expected);
}

fn words(main_ram: &[u8], at: u32, count: usize) -> Vec<u32> {
    main_ram[at as usize..]
        .chunks_exact(4)
        .take(count)
        .map(|word| u32::from_le_bytes(word.try_into().unwrap()))
        .collect()
}

/// Returns the main RAM that `program` leaves.
fn run_both(program: &[u8], until: u64) -> Vec<u8> {
    let regions = assemble_naomi_regions(program, None);
    let boot = || Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).unwrap();
    let (system, in_blocks) = run_balanced_beside_exact(&boot, until);
    assert!(in_blocks > MANY, "{in_blocks}");
    cabinet(&system).board().main_ram().bytes().to_vec()
}

#[test]
fn naomi_blocks_keep_picture_sound_and_devices() {
    run_both(&free_clocks::program(), free_clocks::END);
}

#[test]
fn naomi_blocks_keep_every_unit_of_channel_2() {
    let ram = run_both(&channel_2::program(), 30 * 529_200_000);
    let expected = channel_2::expected();
    assert_eq!(words(&ram, channel_2::OUTPUT, expected.len()), expected);
}

#[test]
fn naomi_blocks_leave_two_accesses_to_the_parts() {
    check_access_pairs(&run_both(&access_pairs(), END));
}

#[test]
fn naomi_blocks_follow_code_that_changes() {
    check_changing_code(&run_both(&changing_code(), END));
}
