// SPDX-License-Identifier: MPL-2.0
//! The two ways to start the console: through the PIF boot ROM ([`full`]), or
//! as that ROM leaves the console ([`direct`]), for a start without it.
//!
//! The boot ROM sets up the processor and a few devices, copies the
//! cartridge's own boot code to signal processor memory, lets the PIF check
//! it and jumps to it. Direct boot starts at that jump. The boot code of the
//! cartridge then runs as on the console: it finds the main memory and loads
//! the program.
//!
//! [`REGISTERS`] and [`DEVICES`] are the table of that state. What is not in
//! it has its reset value on a cold start, although the boot ROM leaves
//! something else in most of the other processor registers (U-5164). Nothing
//! here is taken from the boot ROM itself.
//!
//! # Warm start (reset button / NMI)
//!
//! 1. **Reset type register.** The boot ROM passes the reset type in register
//!    21 (`s5`), read from bit 17 of the PIF info word at `0xBFC0_07E4`
//!    (`PIF_RAM[0x25]` bit 1, [`crate::pif::info::RESET`]): `0` after power-on,
//!    `1` after the reset button triggers a non-maskable interrupt
//!    (`consensus` \[17]\[19]\[20]).
//! 2. **Low-memory boot words.** Neither the PIF nor the first two boot stages
//!    write `0x8000_0300..0x8000_035B` (`osTvType`, `osRomType`, `osRomBase`,
//!    `osResetType`, `osCicId`, `osVersion`, `osMemSize`, `osAppNMIBuffer`):
//!    main memory is not even initialized yet on a cold start. Those words are
//!    written by the cartridge's own boot code (IPL3) from registers 19 to 23
//!    (`doc-verified` \[17], `boot/ipl3.c:278,330-339,371-378`).
//! 3. **PIF RAM and lockout chip.** On reset the PIF warns the processor,
//!    sends the reset command to the lockout chip, waits about 500 ms for the
//!    chip to acknowledge and for the player to release the button, disables
//!    ROM lockout (making the boot ROM visible again), pulses NMI, and
//!    restarts its boot loop without zeroing PIF RAM or re-reading the chip's
//!    checksum (`doc-verified` \[6]\[19], `cmodel.c:502-503,555-581`). The
//!    `boot::ACQUIRE_CHECKSUM` swap restores the guest's pre-reset bytes in
//!    `0x25` (lower half), `0x26..0x28` and `0x32..0x38`; the other bytes of
//!    PIF RAM stay untouched, `0x3f` is cleared after `boot::RUN_CHECKSUM`,
//!    the joybus frame is reset at `boot::ROM_LOCKOUT`, and the 5-second
//!    `boot::TERMINATE` window starts again (`doc-verified` \[19],
//!    `cmodel.c:464-551`).
//! 4. **Processor and preserved state.** The NMI records `ErrorEPC` and sets
//!    `ERL`, `BEV` and `SR`; the boot ROM then writes `Status = 0x3400_0000`
//!    (clearing those three bits) and `Config = 0x0006_e463`, sets
//!    [`REGISTERS`] and registers 19 to 23, and jumps to [`ENTRY`]
//!    (`doc-verified` \[18], "IPL1"; `reference` \[20],
//!    `interrupt.c:433-464`, `bootrom_hle.c:63-105,144-150`). `ErrorEPC`,
//!    `Count`, `Compare`, `Cause`, TLB, caches, FPU registers, signal
//!    processor instruction memory, the RDRAM interface and all of RDRAM
//!    (including `osMemSize` and `osAppNMIBuffer`) are left intact by the
//!    first two boot stages (`doc-verified` \[17]\[19],
//!    `boot/ipl3.c:270-278,330-339`, `cmodel.c:522-533`). Note that
//!    `mupen64plus-core` zeroes `Cause` and `Count` in `interrupt.c:443,447`
//!    \[20], whereas `libdragon` clears them in IPL3 itself \[17].
//! 5. **Devices and cartridge boot code.** The first two stages halt the
//!    signal processor and clear its interrupt, reset the peripheral interface
//!    and clear its interrupt, blank the video interface and clear its
//!    interrupt, clear the audio buffer registers, reload domain 1 timing from
//!    the first cartridge header word, and copy the cartridge's boot code
//!    back into signal processor data memory (`doc-verified` \[18], "IPL1" and
//!    "IPL2"). On hardware the first stage spins until the signal processor
//!    is halted and its DMA is idle before proceeding; [`warm_enter`] writes
//!    [`DEVICES`] directly (as `bootrom_hle.c:67-86` does \[20]), which
//!    agrees for programs that halt the signal processor after the warning.
//!    Other register values left by the boot ROM remain U-5164, PIF timing
//!    remains U-5166, and RSP power-up state remains U-5123.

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

/// Bytes of the boot ROM (`doc-verified` \[6], "Internal ROMs and RAM").
pub const BOOT_ROM_BYTES: usize = 1984;

/// Bytes at the start of a cartridge that the console reads before its
/// program: the header and the boot code.
pub const START_BYTES: usize = BOOT_CODE_OFFSET + BOOT_CODE_BYTES;

/// Why a cartridge does not start.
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

/// The chip that a cartridge has, and its boot code.
fn chip(cartridge: &[u8; START_BYTES]) -> Result<(Cic, &[u8; BOOT_CODE_BYTES]), Refusal> {
    cartridge
        .last_chunk::<BOOT_CODE_BYTES>()
        .and_then(|code| Some((Cic::recognise(code)?, code)))
        .ok_or(Refusal::UnknownBootCode)
}

/// Switches the console on with a cartridge whose first 4 KiB are given. The
/// processor of [`Cpu::new`] then starts in the boot ROM, which the machine
/// puts into [`crate::board::ProcessorBus::boot_rom`]. Returns the chip that
/// the cartridge has.
///
/// # Errors
///
/// Returns [`Refusal::UnknownBootCode`] when no known chip belongs to the
/// cartridge. Nothing has changed then.
pub fn full(board: &mut Board, cartridge: &[u8; START_BYTES]) -> Result<Cic, Refusal> {
    let (cic, _) = chip(cartridge)?;
    board.pif.power_on(Some(cic));
    Ok(cic)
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
    cartridge: &[u8; START_BYTES],
) -> Result<Cic, Refusal> {
    let (cic, boot_code) = chip(cartridge)?;
    if needs_boot_rom(cic) {
        return Err(Refusal::NeedsBootRom);
    }

    let header = [cartridge[0], cartridge[1], cartridge[2], cartridge[3]];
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
    setup(cpu, board, standard, cic, header, boot_code, false);
    // PIF RAM is zero again by now (rule 2 of [`crate::pif`]), with the command
    // byte that the last command of the boot ROM cleared.
    board.pif.power_on_checked(cic);
}

/// Completes a warm start (reset button / NMI) without the boot ROM, after
/// [`Cpu::non_maskable_interrupt`] and [`crate::pif::Pif::pass`] or
/// [`crate::pif::Pif::release`] have triggered a restart.
///
/// Reads the reset flag from the PIF info word, finishes the PIF handshake
/// without clearing PIF RAM, reloads the peripheral timings and cartridge boot
/// code, sets the documented registers with register 21 (`s5`) from the reset
/// flag, and leaves `ErrorEPC`, `Count`, `Compare`, `Cause`, TLB, caches, FPU
/// registers, instruction memory and RDRAM intact.
pub fn warm_enter(
    cpu: &mut Cpu,
    board: &mut Board,
    standard: Standard,
    cic: Cic,
    header: [u8; 4],
    boot_code: &[u8; BOOT_CODE_BYTES],
) {
    let reset = board.pif.warm_boot_checked();
    setup(cpu, board, standard, cic, header, boot_code, reset);
}

fn setup(
    cpu: &mut Cpu,
    board: &mut Board,
    standard: Standard,
    cic: Cic,
    header: [u8; 4],
    boot_code: &[u8; BOOT_CODE_BYTES],
    reset: bool,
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
    let values = [0, television, u64::from(reset), u64::from(seed), 1];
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
}
