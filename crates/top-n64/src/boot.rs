// SPDX-License-Identifier: MPL-2.0
//! Direct boot: the console as the PIF boot ROM leaves it, for a start
//! without that ROM.
//!
//! The boot ROM sets up the processor and a few devices, copies the
//! cartridge's own boot code to signal processor memory, lets the PIF check
//! it and jumps to it. Direct boot starts at that jump. The boot code of the
//! cartridge then runs as on the console: it finds the main memory and loads
//! the program.
//!
//! [`REGISTERS`] and [`DEVICES`] are the table of that state. What is not in
//! it has its reset value, although the boot ROM leaves something else in
//! most of the other processor registers (U-5164). Nothing here is taken from
//! the boot ROM itself.

use top_vr4300::{Cpu, Register};

use crate::board::Board;
use crate::cic::{BOOT_CODE_BYTES, BOOT_CODE_OFFSET};
use crate::clock::Standard;
use crate::pif::Cic;

/// Address of the first instruction of the cartridge's boot code.
pub const ENTRY: u64 = 0xffff_ffff_a400_0040;

/// General registers with a value that does not depend on the cartridge: the
/// number and the value. `reference` \[17] for registers 9, 10, 11 and 31,
/// and `doc-verified` \[18], "IPL1", for the stack pointer.
pub const REGISTERS: [(u8, u64); 5] = [
    (9, 0),
    (10, 0x40),
    (11, ENTRY),
    (29, 0xffff_ffff_a400_1ff0),
    (31, 0xffff_ffff_a400_1550),
];

/// Values that the boot ROM writes to system control registers
/// (`doc-verified` \[18], "IPL1").
pub const CONTROL: [(Register, u64); 2] = [
    (Register::Status, 0x3400_0000),
    (Register::Config, 0x0006_e463),
];

/// Values that the boot ROM writes to device registers, by physical address
/// (`doc-verified` \[18], "IPL1").
pub const DEVICES: [(u32, u32); 7] = [
    // Signal processor: halt, and take the interrupt back.
    (0x0404_0010, 0x0a),
    // Peripheral interface: reset, and take the interrupt back.
    (0x0460_0010, 0x03),
    // Video: the interrupt line out of reach, no picture, interrupt back.
    (0x0440_000c, 0x3ff),
    (0x0440_0024, 0),
    (0x0440_0010, 0),
    // Audio: no buffer.
    (0x0450_0000, 0),
    (0x0450_0004, 0),
];

/// Offset in PIF RAM of the word that tells the boot ROM about the cartridge.
/// Its two lower bytes are the two seeds that the chip sends. All known chips
/// send the same one twice (`doc-verified` \[6]).
const CARTRIDGE_WORD: usize = 0x24;
/// Bit of that word for the version of the PIF, which its firmware always
/// sets (`doc-verified` \[19], `start`).
const PIF_VERSION: u32 = 1 << 18;

/// Why a cartridge does not start without the boot ROM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    /// See [`needs_boot_rom`]. The full boot path starts this cartridge.
    NeedsBootRom,
    /// No known chip lets this boot code run ([`Cic::recognise`]). Which one
    /// the cartridge has, and so its seed, is not known (U-5163).
    UnknownBootCode,
}

/// Whether the boot code of a cartridge reads what the boot ROM left of
/// itself in signal processor memory. The one for the 6105 and 7105 does, in
/// the first 32 bytes of instruction memory (`reference` \[20]). Those bytes
/// are part of the boot ROM, so they are not here (ADR-0059 §6).
#[must_use]
pub const fn needs_boot_rom(cic: Cic) -> bool {
    matches!(cic, Cic::Nus6105)
}

/// Puts a console that was just switched on into the state in which the boot
/// code of the cartridge starts. `cartridge` is its first 4 KiB. Returns the
/// chip that the cartridge has.
///
/// # Errors
///
/// Returns why the cartridge does not start this way. Nothing has changed
/// then.
pub fn direct(
    cpu: &mut Cpu,
    board: &mut Board,
    standard: Standard,
    cartridge: &[u8; BOOT_CODE_OFFSET + BOOT_CODE_BYTES],
) -> Result<Cic, Refusal> {
    let (header, boot_code) = cartridge
        .split_first_chunk::<BOOT_CODE_OFFSET>()
        .ok_or(Refusal::UnknownBootCode)?;
    let boot_code = boot_code
        .first_chunk::<BOOT_CODE_BYTES>()
        .ok_or(Refusal::UnknownBootCode)?;
    let cic = Cic::recognise(boot_code).ok_or(Refusal::UnknownBootCode)?;
    if needs_boot_rom(cic) {
        return Err(Refusal::NeedsBootRom);
    }

    let header = [header[0], header[1], header[2], header[3]];
    enter(cpu, board, standard, cic, header, boot_code);
    Ok(cic)
}

/// The state of [`direct`] for a chip that the caller knows. `header` is the
/// first word of the cartridge. This checks nothing: a cartridge that a player
/// starts goes through [`direct`].
pub fn enter(
    cpu: &mut Cpu,
    board: &mut Board,
    standard: Standard,
    cic: Cic,
    header: [u8; 4],
    boot_code: &[u8; BOOT_CODE_BYTES],
) {
    for (register, value) in CONTROL {
        cpu.cp0.write(register, value);
    }
    for (register, value) in REGISTERS {
        cpu.registers.gpr[usize::from(register)] = value;
    }
    // Registers 19 to 23: the medium (0 cartridge, 1 disk), the television
    // standard, the kind of reset (0 power, 1 button), the seed of the chip
    // and the version of the PIF (`reference` [17]; the numbers of the
    // standards are `reference` [20]).
    let television = match standard {
        Standard::Pal => 0,
        Standard::Ntsc => 1,
        Standard::Mpal => 2,
    };
    let seed = cic.seed();
    let values = [0, television, 0, u64::from(seed), 1];
    cpu.registers.gpr[19..24].copy_from_slice(&values);
    cpu.registers.pc = ENTRY;

    for (address, value) in DEVICES {
        board.write_device(address, value);
    }
    // The bus timing of the cartridge, from the first word of its header
    // (`doc-verified` [18], "IPL2"; the fields are `reference` [20]).
    let [_, high, middle, low] = header;
    for (address, value) in [
        (0x0460_0014, low),
        (0x0460_0018, middle),
        (0x0460_001c, high & 15),
        (0x0460_0020, high >> 4 & 3),
    ] {
        board.write_device(address, u32::from(value));
    }

    board.signal.data[BOOT_CODE_OFFSET..].copy_from_slice(boot_code);
    // The rest of PIF RAM stays zero: the firmware clears most of it at the
    // start (`doc-verified` [19], `boot`). Its last byte is part of U-5164.
    let word = PIF_VERSION | u32::from(seed) << 8 | u32::from(seed);
    board.pif_ram[CARTRIDGE_WORD..CARTRIDGE_WORD + 4].copy_from_slice(&word.to_be_bytes());
}
