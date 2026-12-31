// SPDX-License-Identifier: MPL-2.0
//! Atomiswave cartridges: a project-authored cartridge on the real board path,
//! behind the board logic of a made-up key.
//!
//! The cartridge has the Type 1 layout: a program flash at 0 and one to five
//! mask ROMs from `TYPE1_DATA_BASE`. A loader in boot flash reads the header,
//! the directory and two files over G1 DMA, then jumps to the entry address of
//! the header. [`Sealer`] runs the logic backwards to make the ROM bytes.

use super::{
    P2_CART, P2_G1, P2_RAM, Sh4Asm, assemble_aw_regions, boot_from_ram_trampoline, cabinet, run,
};
use crate::{
    Arcade, ArcadeExt, ArcadeMachine, GameDef, LoadOp, LoadedRegions, REGISTRY, RomEntry, RomFlags,
    RomSetDef, Signature, assemble_regions,
    drivers::atomiswave::{self, AtomiswaveG1, Cabinet, CartridgeKind, CartridgeSet, Saves},
};
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_arcade::romset::atomiswave as sets;
use top_arcade_atomiswave::{
    cart::{
        BANK_STRIDE, Cartridge, CartridgeBoard, CartridgeHeader, CartridgeImage, CartridgeState,
        G1_TICKS_PER_UNIT, REG_FILE_HI, REG_FILE_LO, REG_FILE_RECORD, REG_PIO_DATA, REG_PROG_HI,
        REG_PROG_LO, REG_RECORD, StreamSource, TYPE1_DATA_BASE, TYPE1_IC10_BASE, TYPE1_SLOT_BYTES,
        TYPE2_BANK_SELECT_WORD, TYPE2_DATA_BASE,
    },
    protection::{BoardLogic, ProtectionError},
};
use top_core::System;
use top_holly::{
    bus_dma::{
        Channel, GDAPRO_KEY, ProtectionRange, SB_GDAPRO, SB_GDDIR, SB_GDEN, SB_GDLEN, SB_GDLEND,
        SB_GDST, SB_GDSTAR,
    },
    sb::{SB_ISTERR, SB_ISTNRM, error as sb_err, normal as sb_nrm},
};
use top_state::{StateError, file::Directory};

/// Byte offsets in main memory where the loader puts what it reads.
const PIO: u32 = 0x0200;
const HEADER: u32 = 0x4000;
const PROGRAM_TAIL: u32 = 0x4100;
const DIRECTORY: u32 = 0x4200;
const LAST_FILE: u32 = 0x4400;
const ABSENT: u32 = 0x4800;
const MARK: u32 = 0x5000;
const LOADED: u32 = 0x6000;
/// Past the first megabyte, which a narrow DMA window leaves out.
const DENIED: u32 = 0x20_0000;

/// What the loaded program, or the end of a loader, writes at [`MARK`].
const HANDED_OFF: u32 = 0xCAFE_BABE;
const LOADER_ENDED: u32 = 0x0DDB_A115;

/// Pages of `SB_GDAPRO` that allow all of main memory, and its first megabyte.
const ALL_MEMORY: u8 = 0x4F;
const FIRST_MEGABYTE: u8 = 0x40;

/// File 1 holds the program. It starts 100h bytes into the file.
const PROGRAM_RECORD: u16 = 1;
const PROGRAM_ORIGIN: u32 = 0x400;
const PROGRAM_OFFSET: u32 = 0x100;
const PROGRAM_BYTES: usize = 128;
/// File 2 ends with the last 64 bytes of the data area. The offset needs both
/// halves of the word displacement.
const LAST_RECORD: u16 = 2;
const LAST_OFFSET: u32 = 0x2_01C0;
const LAST_BYTES: usize = 64;
/// File 3 lies in the first socket that a five-ROM board leaves empty.
const ABSENT_RECORD: u16 = 3;
const DIRECTORY_BYTES: usize = 192;
const TAIL_BYTES: usize = 32;
const HEADER_BYTES: usize = 0x100;

/// Not the key of a real cartridge.
const KEY: u8 = 0x5B;

fn halves(value: u32) -> [u16; 2] {
    let [a, b, c, d] = value.to_le_bytes();
    [u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])]
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..=u8::MAX)
        .cycle()
        .take(len)
        .map(|b| b.wrapping_mul(7).wrapping_add(seed))
        .collect()
}

/// The board logic run backwards.
struct Sealer {
    logic: BoardLogic,
    /// Stored word that gives each output word at address 0.
    inverse: Vec<u16>,
}

impl Sealer {
    fn new() -> Self {
        let logic = BoardLogic::keyed(KEY).unwrap();
        let mut inverse = vec![0; 0x1_0000];
        for stored in 0..=u16::MAX {
            inverse[usize::from(logic.dma_word(0, stored))] = stored;
        }
        Self { logic, inverse }
    }

    /// The bytes a ROM holds at `addr` so that the logic returns `clear`. The
    /// address part of the logic is itself a stored word, and comes out by XOR.
    fn seal(&self, addr: u32, clear: &[u8]) -> Vec<u8> {
        (u64::from(addr)..)
            .step_by(2)
            .zip(clear.chunks_exact(2))
            .flat_map(|(at, word)| {
                let address = self.inverse[usize::from(self.logic.dma_word(at, 0))];
                let word = self.inverse[usize::from(u16::from_le_bytes([word[0], word[1]]))];
                (address ^ word).to_le_bytes()
            })
            .collect()
    }
}

/// A program ROM with a header that names `data_base`, and a program that fills
/// the rest and adds up to [`KEY`].
fn program_rom(len: u32, data_base: u32) -> Vec<u8> {
    let bytes = usize::try_from(len).unwrap();
    let mut rom = pattern(bytes, 0x5A);
    rom[..0x58].fill(b' ');
    rom[..12].copy_from_slice(b"TOPEMU BOARD");
    rom[0x10..0x16].copy_from_slice(b"TOPEMU");
    rom[0x30..0x40].copy_from_slice(b"DIAGNOSTIC CART ");
    let start = u32::try_from(HEADER_BYTES).unwrap();
    for (at, value) in [
        (0x58, data_base),
        (0x60, start),
        (0x64, P2_RAM + LOADED),
        (0x68, len - start),
    ] {
        rom[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    rom[bytes - TAIL_BYTES..].copy_from_slice(&pattern(TAIL_BYTES, 0x91));
    let sum = rom[HEADER_BYTES + 1..]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(byte.rotate_left(4)));
    rom[HEADER_BYTES] = KEY.wrapping_sub(sum).rotate_left(4);
    rom
}

/// Directory records 1 onwards, each with the origin of its file at +8.
fn directory(origins: &[u32]) -> Vec<u8> {
    let mut out = pattern(origins.len() * 64, 0x35);
    for (record, origin) in out.chunks_exact_mut(64).zip(origins) {
        record[8..12].copy_from_slice(&origin.to_le_bytes());
    }
    out
}

/// The diagnostic cartridge as a program reads it, after the board logic.
struct Diagnostic {
    sealer: Sealer,
    key: u8,
    data_base: u32,
    data_len: u32,
    /// The header, the program and its last [`TAIL_BYTES`].
    rom: Vec<u8>,
    directory: Vec<u8>,
    program: Vec<u8>,
    last_file: Vec<u8>,
}

impl Diagnostic {
    fn new(program_len: u32, data_base: u32, data_len: u32) -> Self {
        let mut code = Sh4Asm::new();
        code.write32(P2_RAM + MARK, HANDED_OFF);
        code.sleep_loop();
        let mut program = code.finish();
        assert!(program.len() <= PROGRAM_BYTES);
        program.resize(PROGRAM_BYTES, 0x6B);

        let last_origin = data_len - u32::try_from(LAST_BYTES).unwrap() - LAST_OFFSET;
        Self {
            sealer: Sealer::new(),
            key: KEY,
            data_base,
            data_len,
            rom: program_rom(program_len, data_base),
            directory: directory(&[PROGRAM_ORIGIN, last_origin, 5 * TYPE1_SLOT_BYTES]),
            program,
            last_file: pattern(LAST_BYTES, 0xC3),
        }
    }

    /// The data area of the `dolphin` recipe, IC11 to IC15, and a program long
    /// enough to need both halves of its address.
    fn full_size() -> Self {
        Self::new(0x4_0000, TYPE1_DATA_BASE, 5 * TYPE1_SLOT_BYTES)
    }

    /// The same contents in ROMs that are quick to hash. The data base is one
    /// that only the header tells.
    fn small() -> Self {
        Self::new(0x1_0000, 0x10_0000, 0x4_0000)
    }

    fn program_len(&self) -> u32 {
        u32::try_from(self.rom.len()).unwrap()
    }

    fn header(&self) -> &[u8] {
        &self.rom[..HEADER_BYTES]
    }

    fn tail(&self) -> &[u8] {
        &self.rom[self.rom.len() - TAIL_BYTES..]
    }

    /// The cartridge as a set, with `boot` in the boot flash.
    fn fitted(&self, boot: &[u8]) -> Fitted {
        let last_at = self.data_len - u32::try_from(LAST_BYTES).unwrap();
        let data = |name, offset: u32, clear: &[u8]| {
            let at = self.data_base + offset;
            (name, sets::CARTRIDGE, at, self.sealer.seal(at, clear))
        };
        let parts = [
            ("boot", sets::BOOT_FLASH_IC23, 0, boot.to_vec()),
            (
                "program",
                sets::CARTRIDGE,
                0,
                self.sealer.seal(0, &self.rom),
            ),
            data("directory", 64, &self.directory),
            data(
                "program file",
                PROGRAM_ORIGIN + PROGRAM_OFFSET,
                &self.program,
            ),
            data("last file", last_at, &self.last_file),
        ];
        let entries: Vec<_> = parts
            .iter()
            .map(|&(name, region, offset, ref bytes)| {
                let signature = Signature::of(bytes);
                RomEntry {
                    name,
                    region,
                    offset: offset as usize,
                    length: bytes.len(),
                    sha1: signature.sha1,
                    crc32: signature.crc32,
                    op: LoadOp::Raw,
                    flags: RomFlags::NONE,
                }
            })
            .collect();
        let size = (self.data_base + self.data_len) as usize;
        let regions = vec![sets::ic23_region(), sets::cartridge_region(size, 0x00)];
        let set = Box::leak(Box::new(RomSetDef {
            regions: Box::leak(regions.into_boxed_slice()),
            entries: Box::leak(entries.into_boxed_slice()),
            ..RomSetDef::empty("aw_diag_cart")
        }));
        let files: Vec<(&str, &[u8])> = parts
            .iter()
            .map(|(name, _, _, bytes)| (*name, bytes.as_slice()))
            .collect();
        let layout = REGISTRY.resolve(set).unwrap();
        Fitted {
            regions: assemble_regions(&layout, files.as_slice()).unwrap(),
            set: Box::leak(Box::new(CartridgeSet {
                board: CartridgeKind::Type1,
                key: self.key,
                game: GameDef {
                    title: "Diagnostic cartridge",
                    driver: &atomiswave::DRIVER,
                    set,
                },
            })),
        }
    }

    /// Reads the cartridge into memory and jumps to the entry of its header.
    fn loader(&self) -> Loader {
        let mut loader = Loader::new(ALL_MEMORY);
        loader.program(0);
        loader.pio(PIO);
        loader.pio(PIO + 2);
        loader.program(self.program_len() - 2);
        loader.pio(PIO + 4);
        loader.program(0);
        loader.dma(HEADER, HEADER_BYTES);
        loader.program(self.program_len() - u32::try_from(TAIL_BYTES).unwrap());
        loader.dma(PROGRAM_TAIL, TAIL_BYTES);
        loader.record(1);
        loader.dma(DIRECTORY, DIRECTORY_BYTES);
        loader.file(PROGRAM_RECORD, PROGRAM_OFFSET);
        loader.dma(LOADED, PROGRAM_BYTES);
        loader.file(LAST_RECORD, LAST_OFFSET);
        loader.dma(LAST_FILE, LAST_BYTES);
        loader
    }

    /// Everything the loader reads is in memory, and the loaded program ran.
    fn assert_loaded(&self, system: &System<Arcade>) {
        let raw = self.sealer.seal(0, &self.rom[..2]);
        let raw_tail = self
            .sealer
            .seal(self.program_len() - 2, &self.tail()[TAIL_BYTES - 2..]);
        assert_eq!(ram(system, PIO, 2), &raw[..]);
        assert_eq!(ram(system, PIO + 2, 2), &raw[..], "PIO moves no latch");
        assert_eq!(ram(system, PIO + 4, 2), &raw_tail[..]);
        assert_ne!(raw[..], self.rom[..2], "PIO skips the board logic");
        assert_eq!(ram(system, HEADER, HEADER_BYTES), self.header());
        assert_eq!(ram(system, PROGRAM_TAIL, TAIL_BYTES), self.tail());
        assert_eq!(ram(system, DIRECTORY, DIRECTORY_BYTES), &self.directory[..]);
        assert_eq!(ram(system, LOADED, PROGRAM_BYTES), &self.program[..]);
        assert_eq!(ram(system, LAST_FILE, LAST_BYTES), &self.last_file[..]);
        assert_eq!(mark(system), HANDED_OFF);
        assert!(dma_done(system));
        assert_eq!(errors(system), 0);
    }
}

/// A cartridge set and its verified regions.
struct Fitted {
    regions: LoadedRegions,
    set: &'static CartridgeSet,
}

impl Fitted {
    fn cabinet(&self) -> Result<Box<Cabinet>, StateError> {
        Cabinet::with_cartridge(
            &self.set.game,
            &self.regions,
            0,
            Saves::default(),
            Some(self.set),
        )
    }

    fn power_on(&self) -> System<Arcade> {
        start(self.cabinet().unwrap())
    }
}

/// A cartridge loader in SH-4 code. It runs from main memory, because the boot
/// flash is closed while the slot moves data.
struct Loader(Sh4Asm);

impl Loader {
    fn new(last_page: u8) -> Self {
        let mut asm = Sh4Asm::new();
        asm.write32(
            P2_G1 + SB_GDAPRO,
            ProtectionRange::encode(GDAPRO_KEY, 0x40, last_page),
        );
        Self(asm)
    }

    fn port(&mut self, register: u16, value: u16) {
        self.0.write16(P2_CART + u32::from(register), value);
    }

    fn program(&mut self, byte_address: u32) {
        let [low, high] = halves(byte_address / 2);
        self.port(REG_PROG_LO, low);
        self.port(REG_PROG_HI, high);
    }

    fn record(&mut self, record: u16) {
        self.port(REG_RECORD, record);
    }

    fn file(&mut self, record: u16, byte_offset: u32) {
        let [low, high] = halves(byte_offset / 2);
        self.port(REG_FILE_RECORD, record);
        self.port(REG_FILE_HI, high);
        self.port(REG_FILE_LO, low);
    }

    fn bank(&mut self, bank: u16) {
        self.program(TYPE2_BANK_SELECT_WORD * 2);
        self.port(REG_PIO_DATA, bank);
    }

    /// Copies the word at the program address to `to` with the CPU.
    fn pio(&mut self, to: u32) {
        self.0.mov_l_imm(0, P2_CART + u32::from(REG_PIO_DATA));
        self.0.load16(3, 0);
        self.0.mov_l_imm(5, P2_RAM + to);
        self.0.store16(5, 3);
    }

    /// Copies the byte count of the last DMA to `to`.
    fn count(&mut self, to: u32) {
        self.0.mov_l_imm(0, P2_G1 + SB_GDLEND);
        self.0.load32(3, 0);
        self.0.mov_l_imm(5, P2_RAM + to);
        self.0.store32(5, 3);
    }

    /// Moves `bytes` of the selected stream to `to` and waits for the channel
    /// to stop, with or without an error.
    fn dma(&mut self, to: u32, bytes: usize) {
        let asm = &mut self.0;
        asm.write32(P2_G1 + SB_GDSTAR, 0x0C00_0000 + to);
        asm.write32(P2_G1 + SB_GDLEN, u32::try_from(bytes).unwrap());
        asm.write32(P2_G1 + SB_GDDIR, 1);
        asm.write32(P2_G1 + SB_GDEN, 1);
        asm.write32(P2_G1 + SB_GDST, 1);
        asm.load32(1, 0);
        asm.emit(0x2118); // TST R1,R1
        asm.emit(0x8BFC); // BF to the load
        asm.nop();
        asm.flush_pool();
    }

    /// Jumps to the game entry of the header in memory.
    fn hand_off(mut self) -> Vec<u8> {
        self.0.mov_l_imm(0, P2_RAM + HEADER + 0x64);
        self.0.load32(6, 0);
        self.0.jmp(6);
        self.0.nop();
        boot_from_ram_trampoline(None, &self.0.finish())
    }

    fn stop(mut self) -> Vec<u8> {
        self.0.write32(P2_RAM + MARK, LOADER_ENDED);
        self.0.sleep_loop();
        boot_from_ram_trampoline(None, &self.0.finish())
    }
}

fn start(cabinet: Box<Cabinet>) -> System<Arcade> {
    Arcade::start(ArcadeMachine::Atomiswave(cabinet), NonZeroU64::MIN).unwrap()
}

fn ram(system: &System<Arcade>, at: u32, len: usize) -> &[u8] {
    &cabinet(system).board().main_ram().bytes()[at as usize..][..len]
}

fn mark(system: &System<Arcade>) -> u32 {
    u32::from_le_bytes(ram(system, MARK, 4).try_into().unwrap())
}

fn dma_done(system: &System<Arcade>) -> bool {
    let status = cabinet(system).board().irq().read(SB_ISTNRM).unwrap();
    status & (1 << sb_nrm::G1_DMA_DONE) != 0
}

fn errors(system: &System<Arcade>) -> u32 {
    cabinet(system).board().irq().read(SB_ISTERR).unwrap()
}

fn dma_busy(system: &System<Arcade>) -> bool {
    cabinet(system).board().bus_dma().busy(Channel::Drive)
}

/// Bytes that the last DMA has moved.
fn dma_moved(system: &System<Arcade>) -> usize {
    let moved = cabinet(system).board().bus_dma().read(SB_GDLEND).unwrap();
    usize::try_from(moved).unwrap()
}

/// Runs, one DMA unit at a time, to the first cut where `reached` holds.
fn run_until(system: &mut System<Arcade>, reached: impl Fn(&System<Arcade>) -> bool) {
    for _ in 0..2_000 {
        if reached(system) {
            return;
        }
        let next = system.cut().edge + G1_TICKS_PER_UNIT;
        run(system, next);
    }
    panic!("the cartridge program does not get there");
}

/// Part of the program file is in memory and the rest is still to come.
fn inside_program_file(system: &System<Arcade>) -> bool {
    let source = cabinet(system).cartridge().state().source;
    source == StreamSource::File
        && mark(system) == 0
        && dma_busy(system)
        && (1..PROGRAM_BYTES).contains(&dma_moved(system))
}

#[test]
fn atomiswave_m1_type1_cartridge_loads_and_hands_off_through_board_logic() {
    let cart = Diagnostic::full_size();
    let mut loader = cart.loader();
    // IC10 and IC16 are not fitted. Nothing answers, and no byte moves.
    loader.program(TYPE1_IC10_BASE);
    loader.dma(ABSENT, 32);
    loader.file(ABSENT_RECORD, 0);
    loader.dma(ABSENT, 32);
    let mut system = cart.fitted(&loader.hand_off()).power_on();
    run_until(&mut system, |s| mark(s) != 0);

    cart.assert_loaded(&system);
    assert_eq!(dma_moved(&system), 0);
    assert_eq!(ram(&system, ABSENT, 32), &[0; 32]);

    let mut image = CartridgeImage::for_type1(0xFF).unwrap();
    let header = ram(&system, HEADER, HEADER_BYTES).to_vec();
    image.place_socket(0, header.into_boxed_slice()).unwrap();
    let header = CartridgeHeader::parse(&image, &BoardLogic::Plain).unwrap();
    assert_eq!(&header.title[..15], b"DIAGNOSTIC CART");
    assert_eq!(header.game_entry, P2_RAM + LOADED);
    assert_eq!(header.data_base, TYPE1_DATA_BASE);
}

/// A transfer of three units that stops early.
struct Case<'a> {
    name: &'a str,
    select: &'a dyn Fn(&mut Loader),
    to: u32,
    /// What is in memory at the end.
    arrives: &'a [u8],
}

#[test]
fn atomiswave_m1_cartridge_dma_stops_at_truncation_and_denied_memory() {
    let cart = Diagnostic::small();
    let tail_at = cart.program_len() - u32::try_from(TAIL_BYTES).unwrap();
    let cases = [
        Case {
            name: "program flash ends",
            select: &|l| l.program(tail_at),
            to: LOADED,
            arrives: cart.tail(),
        },
        Case {
            name: "data area ends",
            select: &|l| l.file(LAST_RECORD, LAST_OFFSET),
            to: LOADED,
            arrives: &cart.last_file,
        },
        Case {
            name: "the window leaves the destination out",
            select: &|l| l.file(PROGRAM_RECORD, PROGRAM_OFFSET),
            to: DENIED,
            arrives: &[],
        },
    ];
    for case in cases {
        let Case {
            name, to, arrives, ..
        } = case;
        let denied = to == DENIED;
        let mut loader = Loader::new(if denied { FIRST_MEGABYTE } else { ALL_MEMORY });
        (case.select)(&mut loader);
        loader.dma(to, 96);
        let mut system = cart.fitted(&loader.stop()).power_on();
        run_until(&mut system, |s| mark(s) == LOADER_ENDED);

        assert!(!dma_busy(&system), "{name}");
        assert!(!dma_done(&system), "{name}");
        assert_eq!(dma_moved(&system), arrives.len(), "{name}");
        let (moved, rest) = ram(&system, to, 96).split_at(arrives.len());
        assert_eq!(moved, arrives, "{name}");
        assert!(rest.iter().all(|&b| b == 0), "{name}");
        let illegal = errors(&system) & (1 << sb_err::G1_ILLEGAL_ADDRESS) != 0;
        assert_eq!(illegal, denied, "{name}");
    }
}

#[test]
fn atomiswave_cartridge_dma_length_counts_whole_units() {
    let cart = Diagnostic::small();
    let mut loader = Loader::new(ALL_MEMORY);
    loader.file(PROGRAM_RECORD, PROGRAM_OFFSET);
    // The last 20 bytes take a whole unit, and the cartridge fills it.
    loader.dma(LOADED, 64 + 20);
    loader.count(PIO);
    // The stream goes on from the last whole unit.
    loader.dma(LAST_FILE, 32);
    let mut system = cart.fitted(&loader.stop()).power_on();
    run_until(&mut system, |s| mark(s) == LOADER_ENDED);
    assert_eq!(ram(&system, PIO, 4), 96u32.to_le_bytes());
    assert!(dma_done(&system));
    let (moved, rest) = ram(&system, LOADED, 128).split_at(96);
    assert_eq!(moved, &cart.program[..96]);
    assert!(rest.iter().all(|&b| b == 0));
    assert_eq!(dma_moved(&system), 32);
    assert_eq!(ram(&system, LAST_FILE, 32), &cart.program[96..128]);
    assert_eq!(errors(&system), 0);
}

#[test]
fn atomiswave_cartridge_that_does_not_match_its_key_is_refused_at_load() {
    let refusal = |cart: &Diagnostic| cart.fitted(&[0x09, 0x00]).cabinet().map(drop).err();
    let reason = |error: ProtectionError| Some(StateError::IncompatibleOption(error.reason()));

    let mut cart = Diagnostic::small();
    assert_eq!(refusal(&cart), None);
    // One changed byte in the middle of the program.
    cart.rom[0x8000] ^= 0x01;
    let changed = ProtectionError::Checksum { key: KEY, sum: 0 };
    assert_eq!(refusal(&cart), reason(changed));
    cart.rom[0x8000] ^= 0x01;
    // A key that belongs to another cartridge, and one that nobody documented.
    cart.key = 0xA8;
    assert_eq!(
        refusal(&cart),
        reason(ProtectionError::DataBase { base: 0 })
    );
    cart.key = 0x51;
    assert_eq!(
        refusal(&cart),
        reason(ProtectionError::UnknownConstant { key: 0x51 })
    );
}

#[test]
fn atomiswave_m1_reset_during_cartridge_dma_starts_the_loader_again() {
    let cart = Diagnostic::small();
    let mut system = cart.fitted(&cart.loader().hand_off()).power_on();
    run_until(&mut system, inside_program_file);
    let moved = dma_moved(&system);

    system.arcade_reset().unwrap();
    assert!(!dma_busy(&system));
    assert_eq!(
        *cabinet(&system).cartridge().state(),
        CartridgeState::reset_state()
    );
    let later = system.cut().edge + G1_TICKS_PER_UNIT * 2;
    run(&mut system, later);
    let rest = ram(&system, LOADED, PROGRAM_BYTES).split_at(moved).1;
    assert!(rest.iter().all(|&b| b == 0), "the old DMA goes on");

    run_until(&mut system, |s| mark(s) != 0);
    cart.assert_loaded(&system);
}

#[test]
fn atomiswave_m1_savestate_inside_a_cartridge_dma_continues_bit_identically() {
    let cart = Diagnostic::small();
    let fitted = cart.fitted(&cart.loader().hand_off());
    let boot = || fitted.power_on();
    let save = |system: &System<Arcade>| {
        let mut scratch = system.state_scratch();
        let (size, _) = system.arcade_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0u8; size];
        let len = system
            .arcade_save_file(&mut file, &mut scratch, &[])
            .unwrap();
        file.truncate(len);
        file
    };

    let mut whole = boot();
    run_until(&mut whole, inside_program_file);
    let cut = whole.cut().edge;
    run_until(&mut whole, |s| mark(s) != 0);
    let end = whole.cut().edge;
    cart.assert_loaded(&whole);
    let finished = save(&whole);

    let mut live = boot();
    run(&mut live, cut);
    assert!(inside_program_file(&live));
    let mut scratch = live.state_scratch();
    let mut rewind = vec![0u8; live.arcade_positional_len()];
    live.arcade_encode(&mut rewind, &mut scratch).unwrap();
    let file = save(&live);
    let output = run(&mut live, end);
    assert!(save(&live) == finished, "the split run differs");

    live.arcade_decode(&rewind, &mut scratch).unwrap();
    assert!(inside_program_file(&live));
    assert_eq!(run(&mut live, end), output);
    assert!(save(&live) == finished, "the rewound run differs");

    let mut restored = boot();
    let (_, count) = restored.arcade_file_requirements(&mut scratch).unwrap();
    restored
        .arcade_load_file(&file, &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert!(inside_program_file(&restored));
    assert_eq!(run(&mut restored, end), output);
    assert!(save(&restored) == finished, "the loaded run differs");
    cart.assert_loaded(&restored);
}

#[test]
fn atomiswave_type2_selectors_place_the_stream_and_bank_writes_leave_it() {
    const ORIGINS: [u32; 2] = [0x200, 0x400];
    const FILE_OFFSET: u32 = 0x40;
    const RECORDS_AT: [u32; 2] = [0x4000, 0x4100];
    const FILES_AT: [u32; 2] = [0x4200, 0x4300];
    const HELD_RECORD: u32 = 0x4500;
    const RECORD_LAST: u32 = 0x4600;

    let sealer = Sealer::new();
    let program = program_rom(0x1000, TYPE2_DATA_BASE);
    let mut size = 0;
    let mut sockets = vec![(0, sealer.seal(0, &program))];
    let mut banks = Vec::new();
    for (bank, origin) in (0u8..).zip(ORIGINS) {
        let base = u32::from(bank) * BANK_STRIDE + TYPE2_DATA_BASE;
        let mut data = pattern(0x1000, 0x40 + bank);
        data[64..128].copy_from_slice(&directory(&[origin]));
        sockets.push((base, sealer.seal(base, &data)));
        size = base as usize + data.len();
        banks.push(data);
    }
    let mut image =
        CartridgeImage::new(CartridgeBoard::Type2, size, TYPE2_DATA_BASE, 0xFF).unwrap();
    for (base, bytes) in sockets {
        image.place_socket(base, bytes.into_boxed_slice()).unwrap();
    }

    let mut loader = Loader::new(ALL_MEMORY);
    for (bank, (records, file)) in (0u16..).zip(RECORDS_AT.into_iter().zip(FILES_AT)) {
        loader.bank(bank);
        loader.record(1);
        loader.dma(records, 64);
        loader.file(1, FILE_OFFSET);
        loader.dma(file, 32);
    }
    loader.program(0);
    loader.dma(PROGRAM_TAIL + 0x300, 32);
    // A stream selected in bank 1 keeps its place when the bank changes. The
    // bank select word is latched first, so that no selector follows the record.
    loader.program(TYPE2_BANK_SELECT_WORD * 2);
    loader.record(1);
    loader.port(REG_PIO_DATA, 0);
    loader.dma(HELD_RECORD, 32);
    // The record register is the last write, and it alone moves the stream.
    loader.port(REG_FILE_RECORD, 0);
    loader.port(REG_FILE_LO, 0);
    loader.port(REG_FILE_RECORD, 1);
    loader.dma(RECORD_LAST, 32);
    // No socket answers in bank 3.
    loader.bank(3);
    loader.record(1);
    loader.dma(ABSENT, 32);
    let regions = assemble_aw_regions(&loader.stop(), None, None);
    let mut board =
        Cabinet::new(&atomiswave::DIAGNOSTIC_GAME, &regions, 0, Saves::default()).unwrap();
    *board.slot_mut() = AtomiswaveG1::new(Cartridge::keyed(image, KEY).unwrap());
    let mut system = start(board);
    run_until(&mut system, |s| mark(s) == LOADER_ENDED);

    for (bank, data) in banks.iter().enumerate() {
        let file = (ORIGINS[bank] + FILE_OFFSET) as usize;
        assert_eq!(ram(&system, RECORDS_AT[bank], 64), &data[64..128]);
        assert_eq!(ram(&system, FILES_AT[bank], 32), &data[file..file + 32]);
    }
    assert_eq!(ram(&system, PROGRAM_TAIL + 0x300, 32), &program[..32]);
    assert_eq!(ram(&system, HELD_RECORD, 32), &banks[1][64..96]);
    let start = ORIGINS[0] as usize;
    assert_eq!(ram(&system, RECORD_LAST, 32), &banks[0][start..start + 32]);
    assert_eq!(cabinet(&system).cartridge().state().bank, 3);
    assert_eq!(dma_moved(&system), 0);
    assert_eq!(ram(&system, ABSENT, 32), &[0; 32]);
}
