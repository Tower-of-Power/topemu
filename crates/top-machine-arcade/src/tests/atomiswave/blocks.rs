// SPDX-License-Identifier: MPL-2.0
//! Balanced runs the SH-4 in cached blocks, and nobody can tell.

use super::{
    Arcade, BoardId, DOT_HALF_PERIOD, NonZeroU64, P2_CORE, P2_RAM, Sh4Asm, assemble_aw_regions,
    boot_from_ram_trampoline, boot_rom_dma_poll, cabinet, channel_2, emit_av_scene_and_sound,
    flash_rewrite, reg,
};
use crate::tests::{naomi::blocks as shared, run_balanced_beside_exact};
use alloc::vec::Vec;

/// Returns the instructions that ran in blocks and the main RAM that `program`
/// leaves.
fn run_both(program: &[u8], until: u64) -> (u64, Vec<u8>) {
    let regions = assemble_aw_regions(program, None, None);
    let boot =
        || Arcade::power_on(BoardId::Atomiswave, &regions, 0, None, NonZeroU64::MIN).unwrap();
    let (system, in_blocks) = run_balanced_beside_exact(&boot, until);
    let ram = cabinet(&system).board().main_ram().bytes().to_vec();
    (in_blocks, ram)
}

/// The main RAM after a program that runs mostly in blocks.
fn main_ram_after(program: &[u8], until: u64) -> Vec<u8> {
    let (in_blocks, ram) = run_both(program, until);
    assert!(in_blocks > shared::MANY, "{in_blocks}");
    ram
}

/// A picture and a sound, while a loop in main RAM logs the raster and counts.
#[test]
fn atomiswave_blocks_keep_picture_and_sound() {
    let mut boot = Sh4Asm::new();
    emit_av_scene_and_sound(&mut boot);
    boot.flush_pool();
    let mut asm = Sh4Asm::new();
    asm.mov_l_imm(1, P2_CORE + reg::SPG_STATUS);
    asm.mov_l_imm(2, P2_RAM + 0x10_0000);
    asm.load32(0, 1);
    asm.store32(2, 0);
    asm.emit(0x7204); // add #4, r2
    asm.emit(0xE410); // mov #16, r4
    asm.emit(0x4410); // dt r4
    asm.emit(0x8BFD); // bf to the dt
    asm.bra_back(8);
    asm.nop();
    let program = boot_from_ram_trampoline(Some(&mut boot), &asm.finish());
    let ram = main_ram_after(&program, 130 * 858 * DOT_HALF_PERIOD);
    let log = &ram[0x10_0000..][..0x1000];
    assert!(
        log.chunks_exact(4).any(|word| word != &log[..4]),
        "the raster moved"
    );
}

#[test]
fn atomiswave_blocks_keep_every_unit_of_channel_2() {
    let ram = main_ram_after(&channel_2::program(), 30 * 529_200_000);
    let found: Vec<_> = ram[channel_2::OUTPUT as usize..]
        .chunks_exact(4)
        .map(|word| u32::from_le_bytes(word.try_into().unwrap()))
        .take(channel_2::expected().len())
        .collect();
    assert_eq!(found, channel_2::expected());
}

#[test]
fn atomiswave_blocks_leave_two_accesses_to_the_parts() {
    shared::check_access_pairs(&main_ram_after(&shared::access_pairs(), shared::END));
}

#[test]
fn atomiswave_blocks_raise_the_exceptions_of_accesses() {
    shared::check_data_faults(&main_ram_after(&shared::data_faults(), shared::END));
}

#[test]
fn atomiswave_blocks_follow_code_that_changes() {
    shared::check_changing_code(&main_ram_after(&shared::changing_code(), shared::END));
}

/// The boot flash is a source of blocks only while it is plain memory and the
/// drive's DMA leaves its bus free.
#[test]
fn atomiswave_blocks_in_the_boot_flash_follow_it() {
    for area in [0x8000_0000, 0xA000_0000] {
        for (program, until) in [
            (boot_rom_dma_poll(area), 20_000_000),
            (flash_rewrite(area), 100_000_000),
        ] {
            let (in_blocks, _) = run_both(&program, until);
            assert!(in_blocks > 0, "{area:08X}");
        }
    }
}
