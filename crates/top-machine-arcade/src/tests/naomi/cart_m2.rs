// SPDX-License-Identifier: MPL-2.0
//! An M2 cartridge board on the G1 bus: project-authored ROMs in the sockets of
//! a `171-7919A`, a made-up `X76F100` image, and boot programs that reach both
//! only through the board registers.

use super::{
    DONE_FLAG, MILLISECOND, P2_BOOT, P2_CART, P2_G1, P2_RAM_LO, Sh4Asm, assemble_naomi_regions,
    assert_resumes_from_cut, boot_from_ram_trampoline, cabinet, declared_game, emit_done,
    main_ram_word, run, run_until_done,
};
use crate::{
    Arcade, ArcadeExt, GameDef, KeptMemory, LoadOp, LoadedRegions, REGISTRY, RomEntry, RomFlags,
    RomSetDef, Signature, assemble_regions,
    drivers::naomi::{self, CART_SERIAL_BYTES, CART_SERIAL_OPTION, Saves},
};
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_arcade::romset::naomi as sets;
use top_arcade_naomi::cart::{
    ADDR_AUTO_ADVANCE_BIT, CART_ID_CLK_BIT, CART_ID_CS_BIT, CART_ID_DATA_BIT, CART_ID_RST_BIT,
    DMA_ENDPOINT_BIT, M2_MAP_MODE_BIT, MediaProfile, REG_CART_ID_IN, REG_CART_ID_OUT,
    REG_DMA_ADDR_HI, REG_DMA_ADDR_LO, REG_DMA_COUNT, REG_MAILBOX_FIRST, REG_MAILBOX_LAST,
    REG_PIO_ADDR_HI, REG_PIO_ADDR_LO, REG_PIO_DATA,
};
use top_holly::bus_dma::{
    GDAPRO_KEY, ProtectionRange, SB_GDAPRO, SB_GDDIR, SB_GDEN, SB_GDLEN, SB_GDST, SB_GDSTAR,
};
use top_holly_board::BoardEndpoints;
use top_state::StateError;

const MIB: usize = 1 << 20;
pub(super) static PROGRAM: [u8; 32] = ramp(0x10);
/// First bytes of `IC1`, and of its upper half.
pub(super) static DATA_LOW: [u8; 32] = ramp(0x50);
static DATA_HIGH: [u8; 32] = ramp(0x90);

const RESPONSE: [u8; 4] = [0x96, 0x01, 0x5C, 0xE3];
const WRITE_PASSWORD: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
const READ_PASSWORD: [u8; 8] = [0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6, 0x07, 0x18];
const SECTOR: [u8; 8] = [0xDE, 0xAD, 0x00, 0xFF, 0x5A, 0xA5, 0x01, 0x80];
const WRITE_SECTOR_3: u8 = 0x86;
const READ_SECTOR_3: u8 = 0x87;
const POLL: u8 = 0x55;
/// Offset of sector 3 in the image.
const SECTOR_3: usize = 20 + 3 * 8;
/// Nonvolatile cycle of the part.
const CYCLE: u64 = 5 * MILLISECOND;

const fn ramp(first: u8) -> [u8; 32] {
    let mut bytes = [first; 32];
    let mut i = 1;
    while i < bytes.len() {
        bytes[i] = bytes[i - 1] + 1;
        i += 1;
    }
    bytes
}

pub(super) fn serial_image() -> [u8; sets::cartridges::SERIAL_IMAGE_BYTES] {
    let mut image = [0; sets::cartridges::SERIAL_IMAGE_BYTES];
    image[..4].copy_from_slice(&RESPONSE);
    image[4..12].copy_from_slice(&WRITE_PASSWORD);
    image[12..20].copy_from_slice(&READ_PASSWORD);
    image
}

/// A set with an M2 board of one mask ROM, and its regions.
pub(super) fn m2_set(boot: &[u8], serial: Option<&[u8]>) -> (&'static GameDef, LoadedRegions) {
    let mut regions = vec![
        sets::boot_eprom_region(),
        sets::mie_program_region(sets::MIE_PROGRAM_BYTES),
        sets::cart_m2_region(1),
    ];
    let mut parts: Vec<(&str, _, usize, &[u8])> = vec![
        ("boot", sets::BOOT_EPROM, 0, boot),
        ("mie", sets::MIE_PROGRAM, 0, sets::DIAGNOSTIC_MIE_BYTES),
        ("program", sets::CART_M2, 0, &PROGRAM[..]),
        ("data low", sets::CART_M2, 4 * MIB, &DATA_LOW[..]),
        ("data high", sets::CART_M2, 8 * MIB, &DATA_HIGH[..]),
    ];
    if let Some(image) = serial {
        regions.push(sets::cart_serial_region());
        parts.push(("serial", sets::CART_SERIAL, 0, image));
    }
    let entries: Vec<_> = parts
        .iter()
        .map(|&(name, region, offset, bytes)| {
            let sig = Signature::of(bytes);
            RomEntry {
                name,
                region,
                offset,
                length: bytes.len(),
                sha1: sig.sha1,
                crc32: sig.crc32,
                op: LoadOp::Raw,
                flags: RomFlags::NONE,
            }
        })
        .collect();
    let game = declared_game(RomSetDef {
        regions: Box::leak(regions.into_boxed_slice()),
        entries: Box::leak(entries.into_boxed_slice()),
        ..RomSetDef::empty("naomi_diag_m2")
    });
    let files: Vec<_> = parts
        .iter()
        .map(|&(name, _, _, bytes)| (name, bytes))
        .collect();
    let layout = REGISTRY.resolve(game.set).unwrap();
    let regions = assemble_regions(&layout, files.as_slice()).unwrap();
    (game, regions)
}

fn start(
    set: &(&'static GameDef, LoadedRegions),
    cart_serial: Option<&[u8]>,
) -> Result<top_core::System<Arcade>, StateError> {
    let saves = Saves {
        cart_serial,
        ..Saves::default()
    };
    Arcade::from_naomi(set.0, &set.1, 1, saves, NonZeroU64::MIN)
}

pub(super) fn emit_latch(asm: &mut Sh4Asm, high: u16, low: u16, value: u32) {
    let [b0, b1, b2, b3] = value.to_le_bytes();
    asm.write16(P2_CART + u32::from(high), u16::from_le_bytes([b2, b3]));
    asm.write16(P2_CART + u32::from(low), u16::from_le_bytes([b0, b1]));
}

pub(super) fn emit_pio_word(asm: &mut Sh4Asm, latch: u32, dest: u32) {
    emit_latch(asm, REG_PIO_ADDR_HI, REG_PIO_ADDR_LO, latch);
    emit_port_read(asm, REG_PIO_DATA, dest);
}

pub(super) fn emit_port_read(asm: &mut Sh4Asm, port: u16, dest: u32) {
    asm.mov_l_imm(0, P2_CART + u32::from(port));
    asm.load16(3, 0);
    asm.mov_l_imm(5, dest);
    asm.store16(5, 3);
    asm.flush_pool();
}

/// Copies 32 bytes to `dest` and waits for the end.
pub(super) fn emit_dma(asm: &mut Sh4Asm, latch: u32, dest: u32) {
    emit_latch(asm, REG_DMA_ADDR_HI, REG_DMA_ADDR_LO, latch);
    asm.write32(P2_G1 + SB_GDSTAR, dest);
    asm.write32(P2_G1 + SB_GDLEN, 32);
    asm.write32(P2_G1 + SB_GDDIR, 1);
    asm.write32(P2_G1 + SB_GDEN, 1);
    asm.write32(P2_G1 + SB_GDST, 1);
    asm.load32(1, 0);
    asm.emit(0x2118); // TST r1, r1
    asm.emit(0x8BFC); // BF to the load
    asm.nop();
    asm.flush_pool();
}

#[test]
fn naomi_m2_board_answers_pio_and_dma_in_both_bank_sizes() {
    const LINEAR: u32 = ADDR_AUTO_ADVANCE_BIT | M2_MAP_MODE_BIT;
    const WINDOWS: u32 = ADDR_AUTO_ADVANCE_BIT;
    let word = |bytes: &[u8; 32]| u32::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    let reads = [
        (LINEAR, word(&PROGRAM)),
        (WINDOWS, word(&PROGRAM)),
        // Between the program socket and the mask ROMs nothing answers.
        (LINEAR | 0x0040_0000, 0xFFFF),
        (LINEAR | 0x0080_0000, word(&DATA_LOW)),
        (LINEAR | 0x00C0_0000, word(&DATA_HIGH)),
        // Each 4 MiB window has the first half of its bank.
        (WINDOWS | 0x0040_0000, word(&DATA_LOW)),
        (WINDOWS | 0x0080_0000, 0xFFFF),
        // No protection device, and no second board.
        (LINEAR | DMA_ENDPOINT_BIT, 0xFFFF),
        (LINEAR | 0x1000_0000, 0xFFFF),
    ];
    let mut asm = Sh4Asm::new();
    for (slot, (latch, _)) in (0..).zip(reads) {
        emit_pio_word(&mut asm, latch, P2_RAM_LO + 0x8000 + slot * 4);
    }
    asm.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x5F),
    );
    // The PIO latch selects the bank size of a DMA too.
    emit_latch(&mut asm, REG_PIO_ADDR_HI, REG_PIO_ADDR_LO, LINEAR);
    emit_dma(&mut asm, WINDOWS | 0x00C0_0000, 0x0C00_9000);
    emit_latch(&mut asm, REG_PIO_ADDR_HI, REG_PIO_ADDR_LO, WINDOWS);
    emit_dma(&mut asm, LINEAR | 0x0040_0000, 0x0C00_9100);
    emit_done(&mut asm);

    let boot = boot_from_ram_trampoline(None, &asm.finish());
    let set = m2_set(&boot, Some(&serial_image()));
    let mut system = start(&set, None).unwrap();
    run_until_done(&mut system);

    for (slot, (latch, expected)) in (0..).zip(reads) {
        let read = main_ram_word(&system, 0x0C00_8000 + slot * 4) & 0xFFFF;
        assert_eq!(read, expected, "PIO latch {latch:08x}");
    }
    let ram = cabinet(&system).board().main_ram().bytes();
    assert_eq!(ram[0x9000..0x9020], DATA_HIGH);
    assert_eq!(ram[0x9100..0x9120], DATA_LOW);
}

#[test]
fn naomi_cartridge_ports_without_a_part_read_all_ones() {
    // A communication board, the DIMM mailbox and a multiboard link.
    let open = [0x18, REG_MAILBOX_FIRST, 0x40, REG_MAILBOX_LAST, 0x5C, 0x74];
    let mut asm = Sh4Asm::new();
    for (slot, port) in (0..).zip(open) {
        emit_port_read(&mut asm, port, P2_RAM_LO + 0x8000 + slot * 4);
    }
    emit_port_read(&mut asm, REG_DMA_COUNT, P2_RAM_LO + 0x8100);
    emit_done(&mut asm);

    let boot = boot_from_ram_trampoline(None, &asm.finish());
    let board = m2_set(&boot, Some(&serial_image()));
    let empty = (&naomi::NO_CARTRIDGE, assemble_naomi_regions(&boot, None));
    for set in [board, empty] {
        let mut system = start(&set, None).unwrap();
        run_until_done(&mut system);
        for (slot, port) in (0..).zip(open) {
            let read = main_ram_word(&system, 0x0C00_8000 + slot * 4) & 0xFFFF;
            assert_eq!(read, 0xFFFF, "{} port {port:02x}", set.0.set.set_name);
            let peek = cabinet(&system).endpoints().peek_g1_reg(port.into(), 2);
            assert_eq!(peek, 0xFFFF, "{} port {port:02x}", set.0.set.set_name);
        }
        let count = main_ram_word(&system, 0x0C00_8100) & 0xFFFF;
        assert_eq!(count, 0, "a latch is not an open port");
    }
}

/// A boot program that moves the pins of the serial memory. It runs from the
/// boot EPROM and uses `r0`, `r1`, `r3`, `r5`, `r7` and `r8`.
struct SerialHost(Sh4Asm);

impl SerialHost {
    /// The part is selected from reset. This releases SDA.
    fn new() -> Self {
        let mut host = Self(Sh4Asm::new());
        host.set(CART_ID_DATA_BIT);
        host
    }

    fn set(&mut self, pins: u16) {
        self.0.write16(P2_CART + u32::from(REG_CART_ID_OUT), pins);
    }

    /// Reads the ID port into `r3`, which is negative when SDA is high.
    fn sample(&mut self) {
        self.0.mov_l_imm(0, P2_CART + u32::from(REG_CART_ID_IN));
        self.0.load16(3, 0);
    }

    fn clock(&mut self, level: bool) {
        let data = if level { CART_ID_DATA_BIT } else { 0 };
        self.set(data);
        self.set(data | CART_ID_CLK_BIT);
        self.set(data);
    }

    /// Moves one bit from the part into `r8` with a rotate through carry.
    fn receive_bit(&mut self, rotate: u16) {
        self.set(CART_ID_DATA_BIT);
        self.set(CART_ID_DATA_BIT | CART_ID_CLK_BIT);
        self.sample();
        self.0.emit(0x4300); // SHLL r3
        self.0.emit(rotate);
        self.set(CART_ID_DATA_BIT);
    }

    fn start(&mut self) {
        self.set(CART_ID_DATA_BIT);
        self.set(CART_ID_DATA_BIT | CART_ID_CLK_BIT);
        self.set(CART_ID_CLK_BIT);
        self.set(0);
    }

    fn stop(&mut self) {
        self.set(0);
        self.set(CART_ID_CLK_BIT);
        self.set(CART_ID_CLK_BIT | CART_ID_DATA_BIT);
        self.set(CART_ID_DATA_BIT);
        self.0.flush_pool();
    }

    fn send_bits(&mut self, byte: u8) {
        for bit in (0..8).rev() {
            self.clock(byte & (1 << bit) != 0);
        }
    }

    fn send(&mut self, byte: u8) {
        self.send_bits(byte);
        self.clock(true);
        self.0.flush_pool();
    }

    /// Sends a command with its password and polls until the part accepts it.
    fn login(&mut self, command: u8, password: [u8; 8]) {
        self.start();
        self.send(command);
        for byte in password {
            self.send(byte);
        }
        let again = P2_BOOT + u32::try_from(self.0.code.len() * 2).unwrap();
        self.start();
        self.send_bits(POLL);
        self.set(CART_ID_DATA_BIT);
        self.set(CART_ID_DATA_BIT | CART_ID_CLK_BIT);
        self.sample();
        self.set(CART_ID_DATA_BIT);
        self.0.mov_l_imm(7, again);
        self.0.emit(0x4311); // CMP/PZ r3: an acknowledge pulls the line low
        self.0.emit(0x8901); // BT over the jump
        self.0.jmp(7);
        self.0.nop();
        self.0.flush_pool();
    }

    /// Stores the next four bytes at `dest`, the first one in the high byte.
    fn receive_word(&mut self, dest: u32) {
        for _ in 0..4 {
            for _ in 0..8 {
                self.receive_bit(0x4824); // ROTCL r8
            }
            self.clock(false);
            self.0.flush_pool();
        }
        self.store(dest);
    }

    fn store(&mut self, dest: u32) {
        self.0.mov_l_imm(5, dest);
        self.0.store32(5, 8);
    }

    fn finish(mut self) -> Vec<u8> {
        emit_done(&mut self.0);
        self.0.finish()
    }
}

/// Reads the response to reset, with a mark in RAM after half of it. The part
/// would repeat the response and take no start, so CS goes high at the end.
fn emit_response(host: &mut SerialHost, mark: u32, dest: u32) {
    host.set(CART_ID_DATA_BIT | CART_ID_RST_BIT);
    host.set(CART_ID_DATA_BIT);
    for bit in 1..=32 {
        host.receive_bit(0x4825); // ROTCR r8: the first bit ends in bit 0
        if bit == 16 {
            host.0.write32(mark, 1);
        }
        if bit % 8 == 0 {
            host.0.flush_pool();
        }
    }
    host.set(CART_ID_CS_BIT | CART_ID_DATA_BIT);
    host.set(CART_ID_DATA_BIT);
    host.store(dest);
}

fn emit_write_sector(host: &mut SerialHost) {
    host.login(WRITE_SECTOR_3, WRITE_PASSWORD);
    for byte in SECTOR {
        host.send(byte);
    }
    host.stop();
}

#[test]
fn naomi_cartridge_serial_memory_answers_on_the_id_port_and_keeps_a_write() {
    let mut writer = SerialHost::new();
    emit_response(&mut writer, P2_RAM_LO + 0x304, P2_RAM_LO + 0x300);
    emit_write_sector(&mut writer);
    let set = m2_set(&writer.finish(), Some(&serial_image()));
    let mut system = start(&set, None).unwrap();
    assert_eq!(
        cabinet(&system).cartridge().descriptor().profile,
        MediaProfile::M2
    );
    let first = cabinet(&system).cart_serial().unwrap();
    assert_eq!(first[..132], serial_image());
    assert_eq!(first[132], 0);

    let done = run_until_done(&mut system);
    assert_eq!(
        main_ram_word(&system, 0x0C00_0300),
        u32::from_le_bytes(RESPONSE)
    );
    run(&mut system, done + CYCLE);
    let saved = cabinet(&system).cart_serial().unwrap().to_vec();
    let mut expected = serial_image().to_vec();
    expected[SECTOR_3..SECTOR_3 + 8].copy_from_slice(&SECTOR);
    expected.push(0);
    assert_eq!(saved, expected);
    // Between transfers the part releases the line.
    assert_eq!(
        cabinet(&system)
            .endpoints()
            .peek_g1_reg(u32::from(REG_CART_ID_IN), 2),
        0x8000
    );

    // Another cabinet with the save reads the sector with the read password.
    let mut reader = SerialHost::new();
    reader.login(READ_SECTOR_3, READ_PASSWORD);
    reader.receive_word(P2_RAM_LO + 0x300);
    reader.receive_word(P2_RAM_LO + 0x304);
    let set = m2_set(&reader.finish(), Some(&serial_image()));
    let mut system = start(&set, Some(&saved)).unwrap();
    assert_eq!(cabinet(&system).cart_serial(), Some(&saved[..]));
    run_until_done(&mut system);
    let words = [0x0C00_0300, 0x0C00_0304].map(|at| main_ram_word(&system, at));
    assert_eq!(words, [0xDEAD_00FF, 0x5AA5_0180]);
    assert_eq!(cabinet(&system).cart_serial(), Some(&saved[..]));

    // The caller of every arcade board passes the same image.
    let kept = KeptMemory {
        cart_serial: Some(&saved),
        ..KeptMemory::default()
    };
    let system = Arcade::from_game_with_saves(set.0, &set.1, &[1], kept, NonZeroU64::MIN).unwrap();
    assert_eq!(system.machine().cart_serial(), Some(&saved[..]));
}

#[test]
fn naomi_refuses_an_m2_board_without_its_serial_memory_image() {
    let code = [0x09, 0x00];
    let missing = m2_set(&code, None);
    let refused = Some(StateError::IncompatibleOption(CART_SERIAL_OPTION));
    assert_eq!(start(&missing, None).err(), refused);
    // A save does not replace a file of the set.
    let save = [0; CART_SERIAL_BYTES];
    assert_eq!(start(&missing, Some(&save)).err(), refused);
    assert!(CART_SERIAL_OPTION.contains("x76f100_eeprom.bin"));

    let whole = m2_set(&code, Some(&serial_image()));
    assert!(start(&whole, Some(&save)).is_ok());
    let invalid = Some(StateError::InvalidScalar);
    assert_eq!(start(&whole, Some(&save[1..])).err(), invalid);
    // The cabinet has no such part without the board.
    let empty = (&naomi::NO_CARTRIDGE, assemble_naomi_regions(&code, None));
    assert!(start(&empty, None).is_ok());
    assert_eq!(start(&empty, Some(&save)).err(), invalid);
}

/// One cut is in the middle of the response to reset, the other one in the
/// nonvolatile cycle after a password.
#[test]
fn naomi_savestate_in_the_middle_of_a_cartridge_serial_transfer() {
    const STEP: u64 = MILLISECOND / 500;
    const MARK: u32 = 0x0C00_0304;
    type Reached = dyn Fn(&top_core::System<Arcade>) -> bool;

    let mut host = SerialHost::new();
    emit_response(&mut host, 0xA000_0000 | MARK, P2_RAM_LO + 0x300);
    emit_write_sector(&mut host);
    let set = m2_set(&host.finish(), Some(&serial_image()));
    let boot = || start(&set, None).unwrap();

    let in_response = |system: &top_core::System<Arcade>| {
        main_ram_word(system, MARK) == 1 && main_ram_word(system, 0x0C00_0300) == 0
    };
    let in_cycle = |system: &top_core::System<Arcade>| {
        let state = cabinet(system).scalars().cart_serial;
        state.busy_until().is_some()
    };
    let cuts: [&Reached; 2] = [&in_response, &in_cycle];
    for reached in cuts {
        let mut live = boot();
        (1..=5_000)
            .find(|step| {
                run(&mut live, step * STEP);
                reached(&live)
            })
            .expect("a cut in the transfer");
        let last = assert_resumes_from_cut(boot, live, 30 * MILLISECOND);
        assert_eq!(main_ram_word(&last, DONE_FLAG), 1);
        assert_eq!(
            main_ram_word(&last, 0x0C00_0300),
            u32::from_le_bytes(RESPONSE)
        );
        let bytes = cabinet(&last).cart_serial().unwrap();
        assert_eq!(bytes[SECTOR_3..SECTOR_3 + 8], SECTOR);
    }
}

/// The program pulses RST once after a reset. In the middle of a transfer the
/// part would take that pulse as the end of the transfer and not answer.
#[test]
fn naomi_board_reset_drops_a_cartridge_serial_transfer() {
    const STEP: u64 = MILLISECOND / 500;
    const MARK: u32 = 0x0C00_0304;
    let mut host = SerialHost::new();
    emit_response(&mut host, 0xA000_0000 | MARK, P2_RAM_LO + 0x300);
    let set = m2_set(&host.finish(), Some(&serial_image()));
    let mut system = start(&set, None).unwrap();
    let step = (1..=5_000)
        .find(|step| {
            run(&mut system, step * STEP);
            main_ram_word(&system, MARK) == 1
        })
        .expect("half of the response");
    assert_eq!(main_ram_word(&system, DONE_FLAG), 0);

    system.arcade_reset().unwrap();
    run(&mut system, step * STEP + 30 * MILLISECOND);
    assert_eq!(main_ram_word(&system, DONE_FLAG), 1);
    assert_eq!(
        main_ram_word(&system, 0x0C00_0300),
        u32::from_le_bytes(RESPONSE)
    );
}

#[test]
fn naomi_rejects_a_state_whose_serial_memory_does_not_match_the_cartridge() {
    let mut idle = Sh4Asm::new();
    idle.sleep_loop();
    let idle = idle.finish();
    let set = m2_set(&idle, Some(&serial_image()));
    let mut system = start(&set, None).unwrap();
    run(&mut system, MILLISECOND);
    let cab = cabinet(&system);
    let config = naomi::Config {
        board: *cab.boot_memory().config(),
        cart: cab.cartridge().descriptor(),
        cart_serial: true,
        cart_key: None,
    };
    let good = cab.scalars();
    assert_eq!(good.validate_cut(&config, system.cut()), Ok(()));
    // The pins of the part are the ID latch.
    let mut moved = good;
    moved.cart.cart_id_out ^= CART_ID_DATA_BIT;
    // A cabinet without the board has no state for the part.
    let regions = assemble_naomi_regions(&idle, None);
    let mut plain = start(&(&naomi::NO_CARTRIDGE, regions), None).unwrap();
    run(&mut plain, MILLISECOND);
    let mut fitted = cabinet(&plain).scalars();
    let plain_config = naomi::Config {
        cart: cabinet(&plain).cartridge().descriptor(),
        cart_serial: false,
        ..config
    };
    assert_eq!(fitted.validate_cut(&plain_config, plain.cut()), Ok(()));
    fitted.cart_serial = good.cart_serial;
    for (state, config) in [(&moved, &config), (&fitted, &plain_config)] {
        assert_eq!(
            state.validate_cut(config, system.cut()),
            Err(StateError::InvalidScalar)
        );
    }
}
