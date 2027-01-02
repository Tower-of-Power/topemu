// SPDX-License-Identifier: MPL-2.0
//! The clocks, the board EEPROM and the MIE stay behind while the SH-4 works in
//! main RAM, and nobody can tell.

use super::{
    Arcade, ArcadeExt, BoardId, MIE_PANEL, NonZeroU64, Output, P2_BOOT, P2_CORE, P2_MAPLE,
    P2_RAM_LO, P4_PCTRA, Sh4Asm, assemble_naomi_regions, boot_from_ram_trampoline, cabinet,
    emit_maple_enable, emit_maple_table, emit_sh4_eeprom_bits, emit_upper_vram_ta_scene,
    emit_upper_wave_ram_aica_audio, main_ram_word, mie_request, run, sets,
};
use alloc::{vec, vec::Vec};
use top_arcade_naomi::io::{CORE_PERIOD, DEFAULT_EEPROM_TIMING, DOT_HALF_PERIOD};
use top_holly::{
    core_regs as reg,
    maple::{NO_RESPONSE, SB_MDST},
};

const TABLE: u32 = 0x0C01_4000;
const REPLY: u32 = 0x0C01_4800;
const LOG: u32 = 0x0C10_0000;
/// Where the loop keeps the word that it read from the boot ROM.
const BOOT_WORD: u32 = 0x0C0F_0000;
/// Two fields of the scene, and the programs before it.
pub(super) const END: u64 = 130 * 858 * DOT_HALF_PERIOD;

/// A picture, a sound, a word for the board EEPROM and a request to the MIE
/// that nothing waits for. Then a loop logs the raster and a timer, with work
/// between the accesses that reaches no device: main RAM, a count, and a read
/// of the boot ROM.
pub(super) fn program() -> Vec<u8> {
    let mut boot = Sh4Asm::new();
    boot.write32(P4_PCTRA, (1 << 4) | (1 << 6) | (1 << 10));
    emit_sh4_eeprom_bits(&mut boot, 0b1_0011_0000, 9, true);
    emit_sh4_eeprom_bits(&mut boot, (0b101 << 22) | (5 << 16) | 0xBEEF, 25, true);
    boot.flush_pool();
    emit_upper_vram_ta_scene(&mut boot);
    boot.flush_pool();
    emit_upper_wave_ram_aica_audio(&mut boot);
    boot.flush_pool();
    emit_maple_enable(&mut boot);
    emit_maple_table(&mut boot, TABLE, &[(0, REPLY, mie_request(MIE_PANEL, &[]))]);
    boot.write32(P2_MAPLE + SB_MDST, 1);
    boot.flush_pool();

    let mut asm = Sh4Asm::new();
    asm.write8(0xFFD8_0004, 1);
    asm.mov_l_imm(1, P2_CORE + reg::SPG_STATUS);
    asm.mov_l_imm(2, P2_RAM_LO + (LOG & 0x01FF_FFFF));
    asm.mov_l_imm(3, 0xFFD8_000C);
    asm.mov_l_imm(5, P2_BOOT);
    asm.mov_l_imm(6, P2_RAM_LO + (BOOT_WORD & 0x01FF_FFFF));
    asm.load32(0, 1);
    asm.store32(2, 0);
    asm.emit(0x7204); // add #4, r2
    asm.load32(0, 3);
    asm.store32(2, 0);
    asm.emit(0x7204); // add #4, r2
    asm.load32(0, 5);
    asm.store32(6, 0);
    asm.emit(0xE410); // mov #16, r4
    asm.emit(0x4410); // dt r4
    asm.emit(0x8BFD); // bf to the dt
    asm.bra_back(13);
    asm.nop();
    boot_from_ram_trampoline(Some(&mut boot), &asm.finish())
}

/// A cut settles every clock, and the part after it does so again. A run with
/// many cuts must therefore give the same machine as one that leaves the clocks
/// behind between two events. In some windows the cuts come at every core
/// clock, so that every part there settles.
#[test]
fn naomi_clocks_left_behind_change_nothing() {
    let regions = assemble_naomi_regions(&program(), None);
    let every = |cut: u64| {
        let fine = (cut / CORE_PERIOD) % 223_000 < 1_000;
        if fine { CORE_PERIOD } else { 997 * CORE_PERIOD }
    };
    let finish = |slice: &dyn Fn(u64) -> u64| {
        let mut system =
            Arcade::power_on(BoardId::Naomi, &regions, 1, None, NonZeroU64::MIN).unwrap();
        let mut output = Output::default();
        let mut cut = 0;
        while cut < END {
            cut = END.min(cut + slice(cut));
            let part = run(&mut system, cut);
            output.frames.extend(part.frames);
            output.samples.extend(part.samples);
        }
        let mut scratch = system.state_scratch();
        let (size, _) = system.arcade_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0u8; size];
        let len = system
            .arcade_save_file(&mut file, &mut scratch, &[])
            .unwrap();
        file.truncate(len);
        (output, file, system)
    };
    let (whole_output, whole_file, whole) = finish(&|_| END);
    let (output, file, _) = finish(&every);
    assert_eq!(output, whole_output);
    let differ = file.iter().zip(&whole_file).position(|(a, b)| a != b);
    assert_eq!((differ, file.len()), (None, whole_file.len()));

    // Each device did something in the run.
    assert!(!whole_output.frames.is_empty());
    assert!(whole_output.samples.iter().any(|&(_, s)| s != [0, 0]));
    let reply = main_ram_word(&whole, REPLY);
    assert!(reply != 0 && reply != NO_RESPONSE, "the MIE answered");
    const { assert!(DEFAULT_EEPROM_TIMING.write < END / 4 * 3) };
    assert_eq!(&cabinet(&whole).eeprom_main()[10..12], &[0xBE, 0xEF]);
    let raster = |n: u32| main_ram_word(&whole, LOG + n * 8);
    assert!((1..512).any(|n| raster(n) != raster(0)), "the raster moved");
    let timer = |n: u32| main_ram_word(&whole, LOG + n * 8 + 4);
    assert!(timer(0) > timer(511) && timer(511) > 0, "the timer moved");
    let boot = regions.get(sets::BOOT_EPROM).expect("a boot ROM");
    assert_eq!(
        main_ram_word(&whole, BOOT_WORD).to_le_bytes(),
        boot[..4],
        "the loop read the boot ROM"
    );
}
