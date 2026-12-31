// SPDX-License-Identifier: MPL-2.0
//! Atomiswave M1: a project-authored diagnostic cartridge on the real board
//! path, with made-up board logic (`SyntheticLogic`).
//!
//! The cartridge has the Type 1 layout: a program flash at 0 and one to five
//! mask ROMs from `TYPE1_DATA_BASE`. A loader in boot flash reads the header,
//! the directory and two files over G1 DMA, then jumps to the entry address of
//! the header. The sockets hold each word minus what the logic adds.

use super::{
    P2_CART, P2_G1, P2_RAM, Sh4Asm, assemble_aw_regions, boot_from_ram_trampoline, cabinet, run,
};
use crate::{
    Arcade, ArcadeExt, ArcadeMachine, LoadOp, LoadedRegions, REGISTRY, RomEntry, RomFlags,
    RomSetDef, Signature, assemble_regions,
    drivers::atomiswave::{self, AtomiswaveG1, SyntheticLogic},
};
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_arcade::romset::atomiswave as sets;
use top_arcade_atomiswave::cart::{
    BANK_STRIDE, Cartridge, CartridgeBoard, CartridgeHeader, CartridgeImage, CartridgeState,
    G1_TICKS_PER_UNIT, REG_FILE_HI, REG_FILE_LO, REG_FILE_RECORD, REG_PIO_DATA, REG_PROG_HI,
    REG_PROG_LO, REG_RECORD, StreamSource, TYPE1_DATA_BASE, TYPE1_IC10_BASE, TYPE1_SLOT_BYTES,
    TYPE2_BANK_SELECT_WORD, TYPE2_DATA_BASE,
};
use top_core::System;
use top_holly::{
    bus_dma::{
        Channel, GDAPRO_KEY, ProtectionRange, SB_GDAPRO, SB_GDDIR, SB_GDEN, SB_GDLEN, SB_GDLEND,
        SB_GDST, SB_GDSTAR,
    },
    sb::{SB_ISTERR, SB_ISTNRM, error as sb_err, normal as sb_nrm},
};
use top_state::file::Directory;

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

const TYPE1_LOGIC: SyntheticLogic = SyntheticLogic {
    board: CartridgeBoard::Type1,
    refuses: None,
};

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

/// The bytes a socket holds at `addr` so that the logic returns `clear`.
fn stored(addr: u32, clear: &[u8]) -> Vec<u8> {
    (u64::from(addr)..)
        .step_by(2)
        .zip(clear.chunks_exact(2))
        .flat_map(|(at, word)| {
            u16::from_le_bytes([word[0], word[1]])
                .wrapping_sub(SyntheticLogic::offset(at))
                .to_le_bytes()
        })
        .collect()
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
    program_len: u32,
    data_len: u32,
    header: Vec<u8>,
    program_tail: Vec<u8>,
    directory: Vec<u8>,
    program: Vec<u8>,
    last_file: Vec<u8>,
}

impl Diagnostic {
    fn new(program_len: u32, data_len: u32) -> Self {
        let mut header = pattern(HEADER_BYTES, 0x5A);
        header[..0x58].fill(b' ');
        header[..12].copy_from_slice(b"TOPEMU BOARD");
        header[0x10..0x16].copy_from_slice(b"TOPEMU");
        header[0x30..0x40].copy_from_slice(b"DIAGNOSTIC CART ");
        header[0x64..0x68].copy_from_slice(&(P2_RAM + LOADED).to_le_bytes());

        let mut code = Sh4Asm::new();
        code.write32(P2_RAM + MARK, HANDED_OFF);
        code.sleep_loop();
        let mut program = code.finish();
        assert!(program.len() <= PROGRAM_BYTES);
        program.resize(PROGRAM_BYTES, 0x6B);

        let last_origin = data_len - u32::try_from(LAST_BYTES).unwrap() - LAST_OFFSET;
        Self {
            program_len,
            data_len,
            header,
            program_tail: pattern(TAIL_BYTES, 0x91),
            directory: directory(&[PROGRAM_ORIGIN, last_origin, 5 * TYPE1_SLOT_BYTES]),
            program,
            last_file: pattern(LAST_BYTES, 0xC3),
        }
    }

    /// The layout of the `dolphin` recipe: IC18 and IC11 to IC15.
    fn full_size() -> Self {
        Self::new(TYPE1_IC10_BASE, 5 * TYPE1_SLOT_BYTES)
    }

    /// The same contents in sockets that are quick to hash.
    fn small() -> Self {
        Self::new(0x1_0000, 0x4_0000)
    }

    /// The verified regions of the cartridge and of `boot` in the boot flash.
    fn regions(&self, boot: &[u8]) -> LoadedRegions {
        let tail_at = self.program_len - u32::try_from(TAIL_BYTES).unwrap();
        let last_at = self.data_len - u32::try_from(LAST_BYTES).unwrap();
        let data = |offset: u32, clear: &[u8]| stored(TYPE1_DATA_BASE + offset, clear);
        let parts = [
            ("boot", sets::BOOT_FLASH_IC23, 0, boot.to_vec()),
            ("header", sets::CART_PROGRAM, 0, stored(0, &self.header)),
            (
                "program tail",
                sets::CART_PROGRAM,
                tail_at,
                stored(tail_at, &self.program_tail),
            ),
            ("directory", sets::CART_DATA, 64, data(64, &self.directory)),
            (
                "program file",
                sets::CART_DATA,
                PROGRAM_ORIGIN + PROGRAM_OFFSET,
                data(PROGRAM_ORIGIN + PROGRAM_OFFSET, &self.program),
            ),
            (
                "last file",
                sets::CART_DATA,
                last_at,
                data(last_at, &self.last_file),
            ),
        ];
        let entries: Vec<_> = parts
            .iter()
            .map(|(name, region, offset, bytes)| {
                let signature = Signature::of(bytes);
                RomEntry {
                    name: *name,
                    region: *region,
                    offset: *offset as usize,
                    length: bytes.len(),
                    sha1: signature.sha1,
                    crc32: signature.crc32,
                    op: LoadOp::Raw,
                    flags: RomFlags::NONE,
                }
            })
            .collect();
        let regions = vec![
            sets::ic23_region(),
            sets::cart_program_region(self.program_len as usize, 0x00),
            sets::cart_data_region(self.data_len as usize, 0x00),
        ];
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
        assemble_regions(&layout, files.as_slice()).unwrap()
    }

    /// Reads the cartridge into memory and jumps to the entry of its header.
    fn loader(&self) -> Loader {
        let mut loader = Loader::new(ALL_MEMORY);
        loader.program(0);
        loader.pio(PIO);
        loader.pio(PIO + 2);
        loader.program(self.program_len - 2);
        loader.pio(PIO + 4);
        loader.program(0);
        loader.dma(HEADER, HEADER_BYTES);
        loader.program(self.program_len - u32::try_from(TAIL_BYTES).unwrap());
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
        let raw = stored(0, &self.header);
        let raw_tail = stored(self.program_len - 2, &self.program_tail[TAIL_BYTES - 2..]);
        assert_eq!(ram(system, PIO, 2), &raw[..2]);
        assert_eq!(ram(system, PIO + 2, 2), &raw[..2], "PIO moves no latch");
        assert_eq!(ram(system, PIO + 4, 2), &raw_tail[..]);
        assert_ne!(raw[..2], self.header[..2], "PIO skips the board logic");
        assert_eq!(ram(system, HEADER, HEADER_BYTES), &self.header[..]);
        assert_eq!(
            ram(system, PROGRAM_TAIL, TAIL_BYTES),
            &self.program_tail[..]
        );
        assert_eq!(ram(system, DIRECTORY, DIRECTORY_BYTES), &self.directory[..]);
        assert_eq!(ram(system, LOADED, PROGRAM_BYTES), &self.program[..]);
        assert_eq!(ram(system, LAST_FILE, LAST_BYTES), &self.last_file[..]);
        assert_eq!(mark(system), HANDED_OFF);
        assert!(dma_done(system));
        assert_eq!(errors(system), 0);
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

fn power_on(regions: &LoadedRegions, fit: impl FnOnce(&mut AtomiswaveG1)) -> System<Arcade> {
    let game = &atomiswave::DIAGNOSTIC_GAME;
    let mut cabinet = atomiswave::Cabinet::new(game, regions, 0, None).unwrap();
    fit(cabinet.slot_mut());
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
    let regions = cart.regions(&loader.hand_off());
    let mut system = power_on(&regions, |slot| slot.fit_synthetic(TYPE1_LOGIC));
    run_until(&mut system, |s| mark(s) != 0);

    cart.assert_loaded(&system);
    assert_eq!(dma_moved(&system), 0);
    assert_eq!(ram(&system, ABSENT, 32), &[0; 32]);

    let mut image = CartridgeImage::for_type1(0xFF).unwrap();
    let header = ram(&system, HEADER, HEADER_BYTES).to_vec();
    image.place_socket(0, header.into_boxed_slice()).unwrap();
    let header = CartridgeHeader::parse(&image).unwrap();
    assert_eq!(&header.title[..15], b"DIAGNOSTIC CART");
    assert_eq!(header.game_entry, P2_RAM + LOADED);
}

/// A transfer of three units that stops early.
struct Case<'a> {
    name: &'a str,
    select: &'a dyn Fn(&mut Loader),
    /// The logic refuses the word at this cartridge address.
    refuses: Option<u64>,
    to: u32,
    /// What is in memory at the end.
    arrives: &'a [u8],
}

#[test]
fn atomiswave_m1_cartridge_dma_stops_at_truncation_refusal_and_denied_memory() {
    let cart = Diagnostic::small();
    let program_at = u64::from(TYPE1_DATA_BASE + PROGRAM_ORIGIN + PROGRAM_OFFSET);
    let origin_at = u64::from(TYPE1_DATA_BASE + 64 + 8);
    let tail_at = cart.program_len - u32::try_from(TAIL_BYTES).unwrap();
    let select_program_file = |l: &mut Loader| l.file(PROGRAM_RECORD, PROGRAM_OFFSET);
    let cases = [
        Case {
            name: "program flash ends",
            select: &|l| l.program(tail_at),
            refuses: None,
            to: LOADED,
            arrives: &cart.program_tail,
        },
        Case {
            name: "data area ends",
            select: &|l| l.file(LAST_RECORD, LAST_OFFSET),
            refuses: None,
            to: LOADED,
            arrives: &cart.last_file,
        },
        Case {
            name: "the logic refuses a word of the second unit",
            select: &select_program_file,
            refuses: Some(program_at + 34),
            to: LOADED,
            arrives: &cart.program[..32],
        },
        Case {
            name: "the logic refuses the file origin",
            select: &select_program_file,
            refuses: Some(origin_at),
            to: LOADED,
            arrives: &[],
        },
        Case {
            name: "the window leaves the destination out",
            select: &select_program_file,
            refuses: None,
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
        let regions = cart.regions(&loader.stop());
        let mut system = power_on(&regions, |slot| {
            slot.fit_synthetic(SyntheticLogic {
                refuses: case.refuses,
                ..TYPE1_LOGIC
            });
        });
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
fn atomiswave_m1_reset_during_cartridge_dma_starts_the_loader_again() {
    let cart = Diagnostic::small();
    let regions = cart.regions(&cart.loader().hand_off());
    let mut system = power_on(&regions, |slot| slot.fit_synthetic(TYPE1_LOGIC));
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
    let regions = cart.regions(&cart.loader().hand_off());
    let boot = || power_on(&regions, |slot| slot.fit_synthetic(TYPE1_LOGIC));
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
fn atomiswave_m1_type2_banks_move_data_and_leave_the_program_in_place() {
    const ORIGINS: [u32; 2] = [0x200, 0x400];
    const FILE_OFFSET: u32 = 0x40;
    const RECORDS_AT: [u32; 2] = [0x4000, 0x4100];
    const FILES_AT: [u32; 2] = [0x4200, 0x4300];

    let program = pattern(0x1000, 0x11);
    let mut size = 0;
    let mut sockets = vec![(0, stored(0, &program))];
    let mut banks = Vec::new();
    for (bank, origin) in (0u8..).zip(ORIGINS) {
        let base = u32::from(bank) * BANK_STRIDE + TYPE2_DATA_BASE;
        let mut data = pattern(0x1000, 0x40 + bank);
        data[64..128].copy_from_slice(&directory(&[origin]));
        sockets.push((base, stored(base, &data)));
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
    // No socket answers in bank 3.
    loader.bank(3);
    loader.record(1);
    loader.dma(ABSENT, 32);
    let regions = assemble_aw_regions(&loader.stop(), None, None);
    let mut system = power_on(&regions, |slot| {
        *slot = AtomiswaveG1::unprotected(Cartridge::new(image), 0x1000).unwrap();
        slot.fit_synthetic(SyntheticLogic {
            board: CartridgeBoard::Type2,
            refuses: None,
        });
    });
    run_until(&mut system, |s| mark(s) == LOADER_ENDED);

    for (bank, data) in banks.iter().enumerate() {
        let file = (ORIGINS[bank] + FILE_OFFSET) as usize;
        assert_eq!(ram(&system, RECORDS_AT[bank], 64), &data[64..128]);
        assert_eq!(ram(&system, FILES_AT[bank], 32), &data[file..file + 32]);
    }
    assert_eq!(ram(&system, PROGRAM_TAIL + 0x300, 32), &program[..32]);
    assert_eq!(cabinet(&system).cartridge().state().bank, 3);
    assert_eq!(dma_moved(&system), 0);
    assert_eq!(ram(&system, ABSENT, 32), &[0; 32]);
}
