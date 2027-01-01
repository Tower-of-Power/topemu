// SPDX-License-Identifier: MPL-2.0
//! An M2 board with a `315-5881`: boot programs start streams through the
//! board registers, and a second chip gives the words that they must read. The
//! ROM contents, the source words and the keys are made up.

use super::{
    DONE_FLAG, MILLISECOND, P2_CART, P2_RAM_LO, Sh4Asm, assert_resumes_from_cut, cabinet,
    cart_m2::{DATA_LOW, PROGRAM, emit_latch, m2_set, serial_image},
    emit_done, main_ram_word, run, run_until_done,
};
use crate::{
    Arcade, ArcadeExt, ArcadeMachine, BoardId, REGISTRY,
    drivers::naomi::{self, CARTRIDGES, Cabinet, Saves},
};
use alloc::vec::Vec;
use core::num::NonZeroU64;
use top_arcade::romset::naomi as sets;
use top_arcade_naomi::cart::{
    ADDR_AUTO_ADVANCE_BIT, DMA_ENDPOINT_BIT, ProtectionDevice, REG_PIO_ADDR_HI, REG_PIO_ADDR_LO,
    REG_PIO_DATA,
};
use top_sega_315_5881::{Sega315_5881, State};
use top_state::StateError;

const KEY: u32 = 0x0123_4567;
const PORT: u32 = DMA_ENDPOINT_BIT | 0x1_FFFE;
const WORK_RAM: u32 = DMA_ENDPOINT_BIT | ADDR_AUTO_ADVANCE_BIT | 0x2_0000;
/// Word addresses of the work RAM of the chip and of `IC1`.
const RAM_SOURCE: u32 = 0x0100_0000;
const IC1_SOURCE: u32 = 0x0080_0000 / 2;
const SEQUENCE: u16 = 0x5A5A;
/// Words that the program puts in the work RAM.
const RAM_WORDS: u16 = 48;
/// Words that the program reads from each stream.
const COUNT: u32 = 40;
/// The output of the three streams, in main memory.
const OUTPUT: u32 = 0x0C00_0400;
/// The program is in the middle of the first stream.
const MARK: u32 = 0x0C00_0304;

fn start(code: &[u8], key: Option<u32>) -> top_core::System<Arcade> {
    let (game, regions) = m2_set(code, Some(&serial_image()));
    let cabinet = Cabinet::with_key(game, &regions, 1, Saves::default(), key).unwrap();
    Arcade::start(ArcadeMachine::Naomi(cabinet), NonZeroU64::MIN).unwrap()
}

fn ram_word(n: u16) -> u16 {
    n.wrapping_mul(0x9E37) ^ 0x79B9
}

fn write_register(asm: &mut Sh4Asm, register: u32, value: u16) {
    emit_latch(
        asm,
        REG_PIO_ADDR_HI,
        REG_PIO_ADDR_LO,
        DMA_ENDPOINT_BIT | register,
    );
    asm.write16(P2_CART + u32::from(REG_PIO_DATA), value);
}

fn emit_begin(asm: &mut Sh4Asm, source: u32, sequence: u16) {
    let [b0, b1, b2, b3] = source.to_le_bytes();
    write_register(asm, 0x1_FFF8, u16::from_le_bytes([b0, b1]));
    write_register(asm, 0x1_FFFA, u16::from_le_bytes([b2, b3]));
    write_register(asm, 0x1_FFFC, sequence);
    emit_latch(asm, REG_PIO_ADDR_HI, REG_PIO_ADDR_LO, PORT);
    asm.flush_pool();
}

/// Copies words of the stream to `dest`. The latch stays at the port.
fn emit_copy(asm: &mut Sh4Asm, dest: u32, count: u32) {
    for n in 0..count {
        asm.mov_l_imm(0, P2_CART + u32::from(REG_PIO_DATA));
        asm.load16(3, 0);
        asm.mov_l_imm(5, 0xA000_0000 | (dest + n * 2));
        asm.store16(5, 3);
        if n % 8 == 7 {
            asm.flush_pool();
        }
    }
    asm.flush_pool();
}

/// Fills the work RAM and reads a stream from it, then one from each ROM.
fn program() -> Vec<u8> {
    let mut asm = Sh4Asm::new();
    emit_latch(&mut asm, REG_PIO_ADDR_HI, REG_PIO_ADDR_LO, WORK_RAM);
    for n in 0..RAM_WORDS {
        asm.write16(P2_CART + u32::from(REG_PIO_DATA), ram_word(n));
        if n % 8 == 7 {
            asm.flush_pool();
        }
    }
    emit_begin(&mut asm, RAM_SOURCE, SEQUENCE);
    emit_copy(&mut asm, OUTPUT, COUNT / 2);
    asm.write32(0xA000_0000 | MARK, 1);
    emit_copy(&mut asm, OUTPUT + COUNT, COUNT / 2);
    for (slot, source) in (1..).zip([IC1_SOURCE, 0]) {
        emit_begin(&mut asm, source, SEQUENCE);
        emit_copy(&mut asm, OUTPUT + slot * COUNT * 2, COUNT);
    }
    emit_done(&mut asm);
    asm.finish()
}

/// A word of a ROM, whose first byte is the high half. Empty space is `0xFF`.
fn rom_word(rom: &[u8], word: u32) -> u16 {
    let at = word as usize * 2;
    let byte = |at: usize| rom.get(at).copied().unwrap_or(0xFF);
    u16::from_be_bytes([byte(at), byte(at + 1)])
}

/// What the program reads. The chip keeps its lines from stream to stream.
fn expected(key: u32) -> Vec<u16> {
    let ram = |word: u32| {
        u16::try_from(word - RAM_SOURCE)
            .ok()
            .filter(|&n| n < RAM_WORDS)
            .map_or(0, |n| ram_word(n).swap_bytes())
    };
    let ic1 = |word: u32| rom_word(&DATA_LOW, word - IC1_SOURCE);
    let program = |word: u32| rom_word(&PROGRAM, word);
    let streams: [(u32, &dyn Fn(u32) -> u16); 3] =
        [(RAM_SOURCE, &ram), (IC1_SOURCE, &ic1), (0, &program)];
    let mut chip = Sega315_5881::new(key);
    let mut words = Vec::new();
    for (source, word) in streams {
        chip.begin(source, SEQUENCE);
        let end = words.len() + COUNT as usize;
        while words.len() < end {
            words.extend(chip.clock(word(chip.state().source())));
        }
    }
    words
}

fn output(system: &top_core::System<Arcade>) -> Vec<u16> {
    (0..COUNT * 3)
        .map(|n| {
            let word = main_ram_word(system, OUTPUT + (n & !1) * 2);
            let [b0, b1, b2, b3] = word.to_le_bytes();
            u16::from_le_bytes(if n % 2 == 0 { [b0, b1] } else { [b2, b3] })
        })
        .collect()
}

#[test]
fn naomi_reads_the_streams_of_a_315_5881_from_its_ram_and_from_the_roms() {
    let mut system = start(&program(), Some(KEY));
    let descriptor = cabinet(&system).cartridge().descriptor();
    assert_eq!(descriptor.attached_device, ProtectionDevice::Sega315_5881);
    run_until_done(&mut system);
    assert_eq!(output(&system), expected(KEY));

    // The same board with an empty position, and with another chip.
    let mut empty = start(&program(), None);
    run_until_done(&mut empty);
    assert!(output(&empty).iter().all(|&word| word == 0xFFFF));
    let mut other = start(&program(), Some(KEY ^ 1));
    run_until_done(&mut other);
    assert_eq!(output(&other), expected(KEY ^ 1));
    assert_ne!(output(&other), output(&system));

    let prints = [&system, &empty, &other].map(ArcadeExt::arcade_fingerprint);
    assert_ne!(prints[0], prints[1]);
    assert_ne!(prints[0], prints[2]);
}

/// Runs to a tick in the middle of the first stream and returns its step.
fn run_into_stream(system: &mut top_core::System<Arcade>) -> u64 {
    const STEP: u64 = MILLISECOND / 500;
    let step = (1..=5_000)
        .find(|step| {
            run(system, step * STEP);
            main_ram_word(system, MARK) == 1
        })
        .expect("half of the first stream");
    assert_eq!(main_ram_word(system, DONE_FLAG), 0);
    step * STEP
}

#[test]
fn naomi_savestate_in_the_middle_of_a_315_5881_stream() {
    let code = program();
    let boot = || start(&code, Some(KEY));
    let mut live = boot();
    run_into_stream(&mut live);
    let port = cabinet(&live).cartridge().cipher().unwrap();
    assert_eq!(port.ram().bytes()[..2], ram_word(0).to_le_bytes());
    assert_ne!(*port.chip().state(), State::reset());
    let last = assert_resumes_from_cut(boot, live, 30 * MILLISECOND);
    assert_eq!(main_ram_word(&last, DONE_FLAG), 1);
    assert_eq!(output(&last), expected(KEY));
}

#[test]
fn naomi_board_reset_clears_a_315_5881_and_its_ram() {
    let mut system = start(&program(), Some(KEY));
    let tick = run_into_stream(&mut system);
    system.arcade_reset().unwrap();
    let port = cabinet(&system).cartridge().cipher().unwrap();
    assert!(port.ram().bytes().iter().all(|&byte| byte == 0));
    assert_eq!(*port.chip().state(), State::reset());
    // Lines of the first run would change what the second one reads.
    run(&mut system, tick + 30 * MILLISECOND);
    assert_eq!(main_ram_word(&system, DONE_FLAG), 1);
    assert_eq!(output(&system), expected(KEY));
}

#[test]
fn naomi_rejects_a_315_5881_state_on_a_board_without_the_chip() {
    let mut idle = Sh4Asm::new();
    idle.sleep_loop();
    let mut system = start(&idle.finish(), None);
    run(&mut system, MILLISECOND);
    let cab = cabinet(&system);
    let without = naomi::Config {
        board: *cab.boot_memory().config(),
        cart: cab.cartridge().descriptor(),
        cart_serial: true,
        cart_key: None,
    };
    let with = naomi::Config {
        cart_key: Some(KEY),
        ..without
    };
    let mut state = cab.scalars();
    assert_eq!(state.validate_cut(&without, system.cut()), Ok(()));
    let mut chip = Sega315_5881::new(KEY);
    chip.begin(1, 1);
    state.cart_cipher = *chip.state();
    assert_eq!(state.validate_cut(&with, system.cut()), Ok(()));
    assert_eq!(
        state.validate_cut(&without, system.cut()),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn every_registered_m2_cartridge_says_whether_it_has_a_315_5881() {
    let m2 = REGISTRY
        .games
        .iter()
        .filter(|game| game.driver.board_id == BoardId::Naomi)
        .filter(|game| game.set.regions.iter().any(|r| r.id == sets::CART_M2));
    let mut count = 0;
    for game in m2 {
        let name = game.set.set_name;
        assert!(
            CARTRIDGES.iter().any(|c| c.game.set.set_name == name),
            "{name}"
        );
        count += 1;
    }
    assert_eq!(count, CARTRIDGES.len());
}
