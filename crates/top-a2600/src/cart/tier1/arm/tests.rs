// SPDX-License-Identifier: MPL-2.0
//! Synthetic fixtures for the ARM boards: images built here, custom Thumb code written as
//! opcodes, no retail media.

use alloc::{boxed::Box, vec, vec::Vec};
use top_6502::{AccessKind, Direction, Proposal};
use top_state::file::PowerOn;

use super::{ArmExit, CYCLE_UNITS, Family, IDLE, MAX_DEBT, Mapper, NTSC_TICKS, Scheme, time_value};
use crate::cart::{Bank, Cartridge, Geometry};

const PATH: [u8; 4] = [4, 0, 0, 0];

// Thumb opcodes the fixtures use.
const MOV_R4_LR: u16 = 0x4674;
const BX_R4: u16 = 0x4720;
const BX_R0: u16 = 0x4700;
const BX_LR: u16 = 0x4770;
const MOV_LR_PC: u16 = 0x46fe;
const B_SELF: u16 = 0xe7fe;

fn thumb(code: &[u16]) -> Vec<u8> {
    code.iter().flat_map(|op| op.to_le_bytes()).collect()
}

/// A DPC+ image: bank `b` is filled with `0x10 + b`, the display data counts up in byte
/// units xor $5A, and `custom` is the Thumb code at the custom entry (flash `$0C08`).
fn dpcplus(custom: &[u16]) -> Box<[u8]> {
    let mut image = vec![0; 32 * 1024];
    for bank in 0..6 {
        image[0xc00 + bank * 4096..][..4096].fill(0x10 + u8::try_from(bank).unwrap());
    }
    for (i, byte) in image[0x6c00..0x7c00].iter_mut().enumerate() {
        *byte = i.to_le_bytes()[0] ^ 0x5a;
    }
    let code = thumb(custom);
    image[0xc08..0xc08 + code.len()].copy_from_slice(&code);
    image.into()
}

/// A CDF image of the given version byte: driver tables in its first 2 KiB, bank `b` filled
/// with `0x20 + b`, `custom` at the custom entry (flash `$0808`).
fn cdf(version: u8, custom: &[u16]) -> Box<[u8]> {
    let mut image = vec![0; 32 * 1024];
    for bank in 0..7 {
        image[0x1000 + bank * 4096..][..4096].fill(0x20 + u8::try_from(bank).unwrap());
    }
    image[0x10..0x14].copy_from_slice(&[b'C', b'D', b'F', version]);
    let code = thumb(custom);
    image[0x808..0x808 + code.len()].copy_from_slice(&code);
    image.into()
}

fn power_on(scheme: Scheme, image: Box<[u8]>) -> Mapper {
    Mapper::new(scheme, image, PATH, PowerOn::default(), false).unwrap()
}

fn proposal(address: u16, direction: Direction, kind: AccessKind) -> Proposal {
    Proposal {
        id: 0,
        logical_address: address,
        pin_address: address & 0x1fff,
        direction,
        kind,
        logical_sync: false,
        pin_sync: None,
        hold_eligible: direction == Direction::Read,
    }
}

/// One bus cycle at time `at`, as the board drives it.
fn cycle(cart: &mut Mapper, at: u64, address: u16, direction: Direction, kind: AccessKind) -> u8 {
    cart.clock(at, NTSC_TICKS);
    let p = proposal(address, direction, kind);
    cart.address(p);
    let byte = match direction {
        Direction::Write(byte) => byte,
        Direction::Read if p.pin_address & 0x1000 != 0 => cart.read(p.pin_address, 0xff),
        Direction::Read => 0xff,
    };
    cart.data(p, byte);
    byte
}

fn read(cart: &mut Mapper, address: u16, kind: AccessKind) -> u8 {
    cycle(cart, 0, address, Direction::Read, kind)
}

fn write(cart: &mut Mapper, address: u16, value: u8) {
    cycle(
        cart,
        0,
        address,
        Direction::Write(value),
        AccessKind::DataWrite,
    );
}

#[test]
fn dpcplus_banks_start_at_five_and_follow_the_hotspots() {
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&[]));
    assert_eq!(cart.bank_count(), 6);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Rom(5));
    assert_eq!(cart.peek(0x1100, 0), 0x15);
    // Registers take $1000-$1027; the rest of the window is the bank, even $1028-$107F.
    assert_eq!(read(&mut cart, 0x1040, AccessKind::DataRead), 0x15);
    read(&mut cart, 0x1ff6, AccessKind::DummyRead);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Rom(0));
    assert_eq!(read(&mut cart, 0x1100, AccessKind::DataRead), 0x10);
    read(&mut cart, 0x1ffb, AccessKind::DummyRead);
    assert_eq!(read(&mut cart, 0x1100, AccessKind::DataRead), 0x15);
    // $1FF4 and $1FF5 select nothing on DPC+.
    read(&mut cart, 0x1ff4, AccessKind::DummyRead);
    read(&mut cart, 0x1ff5, AccessKind::DummyRead);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Rom(5));
}

#[test]
fn dpcplus_short_image_sits_at_the_end_of_the_flash() {
    let mut short = vec![0x77; 29 * 1024];
    short[0] = 0x31;
    let cart = power_on(Scheme::DpcPlus, short.into());
    // Bank 0 of the 32 KiB buffer starts at $0C00, which is the image's own start.
    assert_eq!(cart.rom.len(), 32 * 1024);
    assert_eq!(cart.rom[0xc00], 0x31);
    assert!(cart.rom[..0xc00].iter().all(|&b| b == 0));
}

#[test]
fn dpcplus_data_fetchers_window_and_random_numbers() {
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&[]));
    // Counter of fetcher 0 to 3 (LOW, then HI), then two DATA reads.
    write(&mut cart, 0x1050, 3);
    write(&mut cart, 0x1068, 0);
    assert_eq!(read(&mut cart, 0x1008, AccessKind::DataRead), 3 ^ 0x5a);
    assert_eq!(read(&mut cart, 0x1008, AccessKind::DataRead), 4 ^ 0x5a);
    // Window: top 10, bottom 4. Inside [bottom, top] the flag is 0, outside it is $FF.
    write(&mut cart, 0x1040, 10);
    write(&mut cart, 0x1048, 4);
    write(&mut cart, 0x1050, 7);
    assert_eq!(read(&mut cart, 0x1020, AccessKind::DataRead), 0);
    write(&mut cart, 0x1050, 20);
    assert_eq!(read(&mut cart, 0x1020, AccessKind::DataRead), 0xff);
    // DATAW is masked by the flag and still steps the counter.
    assert_eq!(read(&mut cart, 0x1010, AccessKind::DataRead), 0x14 ^ 0x5a);
    write(&mut cart, 0x1050, 7);
    assert_eq!(read(&mut cart, 0x1010, AccessKind::DataRead), 0);
    // The generator steps back exactly: NEXT, then PRIOR returns the previous low byte.
    assert_eq!(cart.latches.arm.dpc.rng, 0x2b43_5044);
    let next = read(&mut cart, 0x1000, AccessKind::DataRead);
    assert_ne!(next, 0x44);
    assert_eq!(read(&mut cart, 0x1001, AccessKind::DataRead), 0x44);
    assert_eq!(cart.latches.arm.dpc.rng, 0x2b43_5044);
}

#[test]
fn dpcplus_fast_fetch_returns_the_register_after_lda_immediate() {
    let mut image = dpcplus(&[]).into_vec();
    // Bank 5 starts at flash $0C00 + 5 x 4 KiB = $5C00.
    image[0x5c00 + 0x100] = 0xa9;
    image[0x5c00 + 0x101] = 0x08;
    let mut cart = power_on(Scheme::DpcPlus, image.into());
    write(&mut cart, 0x1050, 1);
    write(&mut cart, 0x1068, 0);
    // Fast fetch is off until FASTFETCH is written with 0: the operand is plain bank data.
    assert_eq!(read(&mut cart, 0x1100, AccessKind::Opcode), 0xa9);
    assert_eq!(read(&mut cart, 0x1101, AccessKind::Operand), 0x08);
    write(&mut cart, 0x1058, 0);
    assert_eq!(read(&mut cart, 0x1100, AccessKind::Opcode), 0xa9);
    assert_eq!(read(&mut cart, 0x1101, AccessKind::Operand), 1 ^ 0x5a);
    // The flag is consumed by the operand.
    assert_eq!(read(&mut cart, 0x1101, AccessKind::Operand), 0x08);
}

#[test]
fn dpcplus_music_follows_the_exact_oscillator() {
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&[]));
    // The frequency table is at SRAM $1C00; entry 2 is the word 0x0100_0000.
    let table = 0x1c00 + 4 * 2;
    assert!(
        cart.ram
            .as_mut()
            .unwrap()
            .write(table, &0x0100_0000_u32.to_le_bytes())
    );
    // Waveform 0 is display data at 0: byte i is i ^ $5A.
    write(&mut cart, 0x105d, 0);
    write(&mut cart, 0x1075, 2);
    cart.clock(0, NTSC_TICKS);
    let one_second = NTSC_TICKS;
    cart.clock(one_second, NTSC_TICKS);
    cart.address(proposal(0x1005, Direction::Read, AccessKind::DataRead));
    // 20,000 ticks x 0x0100_0000 wraps to 0x0100_0000 x 20,000 mod 2^32, index counter >> 27.
    let counter = 0x0100_0000_u32.wrapping_mul(20_000);
    let amplitude = cart.read(0x1005, 0);
    let expected = (0..3).fold(0_u8, |sum, i| {
        let c = if i == 0 { counter } else { 0 };
        sum.wrapping_add(((c >> 27) as u8) ^ 0x5a)
    });
    assert_eq!(amplitude, expected);
}

/// Custom code that stores `$2A` at SRAM offset 16 and returns.
fn store_and_return() -> Vec<u16> {
    vec![0x202a, 0x2140, 0x0609, 0x7408, BX_LR]
}

#[test]
fn dpcplus_call_runs_the_program_and_stalls_with_nop_then_jump() {
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&store_and_return()));
    // The program stream: the last operand read before the write is at $1234.
    read(&mut cart, 0x1234, AccessKind::Operand);
    let at = NTSC_TICKS;
    cycle(
        &mut cart,
        at,
        0x105a,
        Direction::Write(0xff),
        AccessKind::DataWrite,
    );
    let debug = cart.arm_debug().unwrap();
    assert_eq!(debug.exit, ArmExit::Returned);
    assert_eq!(debug.calls, 1);
    assert!(debug.stalled);
    assert_eq!(cart.ram()[16], 0x2a);

    // The owed time is clocks x ticks per second; one cycle repays CYCLE_UNITS.
    let owed = i128::from(debug.clocks) * i128::from(NTSC_TICKS);
    let pairs = (owed + 2 * i128::from(CYCLE_UNITS) - 1) / (2 * i128::from(CYCLE_UNITS));
    let mut fed = Vec::new();
    let mut address = 0x1300;
    while cart.latches.arm.phase != IDLE {
        fed.push(cycle(
            &mut cart,
            at,
            address,
            Direction::Read,
            AccessKind::Opcode,
        ));
        address += 1;
        assert!(fed.len() < 100_000);
    }
    // One extra pair, then JMP to the instruction after the write.
    let nop_cycles = 2 * usize::try_from(pairs + 1).unwrap();
    assert_eq!(fed.len(), nop_cycles + 3);
    assert!(fed[..nop_cycles].chunks(2).all(|c| c == [0xea, 0x00]));
    assert_eq!(fed[nop_cycles..], [0x4c, 0x35, 0x12]);
    // Overpayment stays as credit for the next call.
    assert!(cart.latches.arm.balance <= 0);
    assert!(cart.latches.valid(
        Scheme::DpcPlus,
        Geometry {
            banks: 6,
            ram_banks: 0
        }
    ));
}

#[test]
fn a_stall_that_runs_out_of_window_loops_on_a_jump_to_itself() {
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&store_and_return()));
    read(&mut cart, 0x1010, AccessKind::Operand);
    cycle(
        &mut cart,
        0,
        0x105a,
        Direction::Write(0xff),
        AccessKind::DataWrite,
    );
    let mut fed = Vec::new();
    while cart.latches.arm.phase != IDLE && fed.len() < 100_000 {
        fed.push(cycle(
            &mut cart,
            0,
            0x1ff8,
            Direction::Read,
            AccessKind::Opcode,
        ));
    }
    // The walk starts at the window's end, so there are no NOPs: only jump triples.
    assert!(!fed.contains(&0xea));
    assert_eq!(fed.len() % 3, 0);
    assert_eq!(&fed[..3], &[0x4c, 0xf8, 0x1f]);
    assert_eq!(&fed[fed.len() - 3..], &[0x4c, 0x11, 0x10]);
}

#[test]
fn hotspots_and_writes_are_ignored_during_a_stall() {
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&store_and_return()));
    cycle(
        &mut cart,
        0,
        0x105a,
        Direction::Write(0xff),
        AccessKind::DataWrite,
    );
    assert!(cart.arm_debug().unwrap().stalled);
    write(&mut cart, 0x1058, 0);
    cycle(&mut cart, 0, 0x1ff6, Direction::Read, AccessKind::Opcode);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Rom(5));
    assert!(!cart.latches.arm.dpc.fast);
    // A second CALLFUNCTION cannot start a second run.
    write(&mut cart, 0x105a, 0xff);
    assert_eq!(cart.arm_debug().unwrap().calls, 1);
}

#[test]
fn a_program_that_never_returns_hits_the_budget_and_the_overrun_detector() {
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&[B_SELF]));
    cycle(
        &mut cart,
        1,
        0x105a,
        Direction::Write(0xff),
        AccessKind::DataWrite,
    );
    let debug = cart.arm_debug().unwrap();
    assert_eq!(debug.exit, ArmExit::Budget);
    assert!(debug.clocks > 500_000);
    assert_eq!(debug.overruns, 1);
}

#[test]
fn an_unmapped_access_is_a_program_fault() {
    // ldr r0, =0x1000_0000 is not available in two opcodes: build it with a shift.
    let code = [0x2010, 0x0600, 0x6801, BX_LR];
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&code));
    cycle(
        &mut cart,
        0,
        0x105a,
        Direction::Write(0xff),
        AccessKind::DataWrite,
    );
    assert_eq!(cart.arm_debug().unwrap().exit, ArmExit::Fault);
}

#[test]
fn the_timer_counts_70_mhz_from_the_call_time() {
    // r4 = lr; r0 = 0xE000_8008; r2 = [r0]; r1 = SRAM base; [r1 + 32] = r2; bx r4.
    let code = [
        MOV_R4_LR, 0x20e0, 0x0600, 0x2180, 0x0209, 0x3108, 0x1840, 0x6802, 0x2140, 0x0609, 0x620a,
        BX_R4,
    ];
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&code));
    cycle(
        &mut cart,
        NTSC_TICKS,
        0x105a,
        Direction::Write(0xff),
        AccessKind::DataWrite,
    );
    assert_eq!(cart.arm_debug().unwrap().exit, ArmExit::Returned);
    let time = time_value(NTSC_TICKS, NTSC_TICKS);
    assert_eq!(time, 70_000_000);
    let word = u32::from_le_bytes(cart.ram()[32..36].try_into().unwrap());
    assert!((time..time + 200).contains(&word), "{word}");
}

/// Custom code that loads the word at `0xE000_0000 + (mid << 8) + low` (`mid` is `0x40` for
/// timer 0 and `0x80` for timer 1), stores it at SRAM offset 32 and returns.
fn load_peripheral(mid: u16, low: u16) -> Vec<u16> {
    vec![
        MOV_R4_LR,
        0x20e0,
        0x0600,
        0x2100 | mid,
        0x0209,
        0x3100 | low,
        0x1840,
        0x6802,
        0x2140,
        0x0609,
        0x620a,
        BX_R4,
    ]
}

/// The word that custom code reads from a timer register in a call made at one second.
fn peripheral_word(mid: u16, low: u16) -> u32 {
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&load_peripheral(mid, low)));
    cycle(
        &mut cart,
        NTSC_TICKS,
        0x105a,
        Direction::Write(0xff),
        AccessKind::DataWrite,
    );
    assert_eq!(cart.arm_debug().unwrap().exit, ArmExit::Returned);
    u32::from_le_bytes(cart.ram()[32..36].try_into().unwrap())
}

#[test]
fn both_timers_count_and_both_control_registers_read_enabled() {
    // lpc2103 note 11: a frozen counter breaks the TV-standard detection of custom code.
    let time = time_value(NTSC_TICKS, NTSC_TICKS);
    for mid in [0x40, 0x80] {
        let word = peripheral_word(mid, 8);
        assert!((time..time + 200).contains(&word), "{mid:#x}: {word}");
        assert_eq!(peripheral_word(mid, 4), 1, "{mid:#x} control register");
    }
}

#[test]
fn a_timer_write_moves_the_base_and_the_count_keeps_running() {
    // r4 = lr; r0 = 0xE000_8008; r1 = 0x100; [r0] = r1; r2 = [r0]; store r2 at SRAM + 32.
    let code = [
        MOV_R4_LR, 0x20e0, 0x0600, 0x2180, 0x0209, 0x3108, 0x1840, 0x2180, 0x0049, 0x6001, 0x6802,
        0x2140, 0x0609, 0x620a, BX_R4,
    ];
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&code));
    cycle(
        &mut cart,
        NTSC_TICKS,
        0x105a,
        Direction::Write(0xff),
        AccessKind::DataWrite,
    );
    assert_eq!(cart.arm_debug().unwrap().exit, ArmExit::Returned);
    // 0x100 written, then a few clocks of the program before the read.
    let word = u32::from_le_bytes(cart.ram()[32..36].try_into().unwrap());
    assert!((0x100..0x100 + 200).contains(&word), "{word:#x}");
}

#[test]
fn an_unmapped_write_is_a_program_fault_like_an_unmapped_read() {
    // U-1462: the cartridge model aborts the program, as for a read.
    let code = [0x2010, 0x0600, 0x6000, BX_LR];
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&code));
    cycle(
        &mut cart,
        0,
        0x105a,
        Direction::Write(0xff),
        AccessKind::DataWrite,
    );
    assert_eq!(cart.arm_debug().unwrap().exit, ArmExit::Fault);
}

#[test]
fn the_order_of_internal_and_sequential_cycles_cannot_change_a_cost() {
    // The core emits the I and S cycles of a register-shifted data operation in a different
    // order from those of a multiply. An internal cycle costs one clock and leaves the memory
    // accelerator alone, so only the count of each kind enters the time of a call.
    use top_arm::{Cycle, Dir, Kind, Size, lpc2103::Timing};
    let fetch = Cycle {
        kind: Kind::S,
        address: 0x104,
        size: Size::Word,
        dir: Dir::Read,
        fetch: true,
        lock: false,
    };
    let internal = Cycle {
        kind: Kind::I,
        ..fetch
    };
    let mut timing = Timing::harmony();
    timing.cost(&Cycle {
        kind: Kind::N,
        address: 0x100,
        ..fetch
    });
    let before = timing;
    assert_eq!(timing.cost(&internal), 1);
    assert_eq!(timing, before);
    let (mut a, mut b) = (before, before);
    let sum_a = a.cost(&internal) + a.cost(&fetch);
    let sum_b = b.cost(&fetch) + b.cost(&internal);
    assert_eq!((sum_a, a), (sum_b, b));
}

#[test]
fn cdf_banks_start_at_six_and_use_the_cdf_hotspots() {
    let mut cart = power_on(Scheme::Cdf, cdf(1, &[]));
    assert_eq!(cart.bank_count(), 7);
    assert_eq!(cart.banks()[0].unwrap().bank, Bank::Rom(6));
    assert_eq!(cart.peek(0x1800, 0), 0x26);
    read(&mut cart, 0x1ff5, AccessKind::DummyRead);
    assert_eq!(read(&mut cart, 0x1800, AccessKind::DataRead), 0x20);
    read(&mut cart, 0x1ffa, AccessKind::DummyRead);
    assert_eq!(read(&mut cart, 0x1800, AccessKind::DataRead), 0x25);
    read(&mut cart, 0x1ff4, AccessKind::DummyRead);
    assert_eq!(read(&mut cart, 0x1800, AccessKind::DataRead), 0x26);
    // CDFJ+ starts in bank 0 and sends $1FFB there.
    let mut plus = power_on(Scheme::CdfJPlus, cdf(0, &[]));
    assert_eq!(plus.banks()[0].unwrap().bank, Bank::Rom(0));
    read(&mut plus, 0x1ff9, AccessKind::DummyRead);
    assert_eq!(plus.peek(0x1800, 0), 0x25);
    read(&mut plus, 0x1ffb, AccessKind::DummyRead);
    assert_eq!(plus.peek(0x1800, 0), 0x20);
}

#[test]
fn the_cdf_version_byte_selects_the_driver_layout() {
    assert_eq!(Family::of(Scheme::Cdf, &cdf(0, &[])), Some(Family::Cdf0));
    assert_eq!(Family::of(Scheme::Cdf, &cdf(1, &[])), Some(Family::Cdf1));
    assert_eq!(Family::of(Scheme::Cdf, &cdf(b'J', &[])), Some(Family::CdfJ));
}

#[test]
fn cdf_fast_fetch_reads_a_stream_and_steps_it() {
    let mut image = cdf(1, &[]).into_vec();
    // Stream 0: index 5, step one whole unit.
    image[0xa0..0xa4].copy_from_slice(&(5_u32 << 20).to_le_bytes());
    image[0x128..0x12c].copy_from_slice(&0x100_u32.to_le_bytes());
    // `LDA #0` in bank 6, and `LDA #$21`, a jump-stream number below the amplitude stream.
    image[0x7000 + 0x100..][..2].copy_from_slice(&[0xa9, 0x00]);
    let mut cart = power_on(Scheme::Cdf, image.into());
    // Load $AB, $CD at data indexes 5 and 6 through the communication stream.
    write(&mut cart, 0x1ff1, 0);
    write(&mut cart, 0x1ff1, 5);
    write(&mut cart, 0x1ff0, 0xab);
    write(&mut cart, 0x1ff0, 0xcd);
    assert_eq!(cart.ram()[0x805], 0xab);
    assert_eq!(cart.ram()[0x806], 0xcd);
    // Fast fetch is off: the operand is the bank byte.
    assert_eq!(read(&mut cart, 0x1100, AccessKind::Opcode), 0xa9);
    assert_eq!(read(&mut cart, 0x1101, AccessKind::Operand), 0x00);
    write(&mut cart, 0x1ff2, 0x00);
    assert_eq!(read(&mut cart, 0x1100, AccessKind::Opcode), 0xa9);
    assert_eq!(read(&mut cart, 0x1101, AccessKind::Operand), 0xab);
    assert_eq!(read(&mut cart, 0x1100, AccessKind::Opcode), 0xa9);
    assert_eq!(read(&mut cart, 0x1101, AccessKind::Operand), 0xcd);
    // The operand must follow the opcode at once: a dummy cycle between breaks the pair.
    assert_eq!(read(&mut cart, 0x1100, AccessKind::Opcode), 0xa9);
    read(&mut cart, 0x1500, AccessKind::DummyRead);
    assert_eq!(read(&mut cart, 0x1101, AccessKind::Operand), 0x00);
}

#[test]
fn cdf_fast_jump_takes_its_operand_from_a_jump_stream() {
    let mut image = cdf(1, &[]).into_vec();
    // Jump stream 0 (stream 33): index 0x40, whole-unit step. Data bytes $34, $12.
    image[0xa0 + 4 * 33..][..4].copy_from_slice(&(0x40_u32 << 20).to_le_bytes());
    // `JMP $0000` in bank 6.
    image[0x7000 + 0x200..][..3].copy_from_slice(&[0x4c, 0x00, 0x00]);
    let mut cart = power_on(Scheme::Cdf, image.into());
    assert!(
        cart.ram
            .as_mut()
            .unwrap()
            .write(0x800 + 0x40, &[0x34, 0x12])
    );
    write(&mut cart, 0x1ff2, 0x00);
    assert_eq!(read(&mut cart, 0x1200, AccessKind::Opcode), 0x4c);
    assert_eq!(read(&mut cart, 0x1201, AccessKind::Operand), 0x34);
    assert_eq!(read(&mut cart, 0x1202, AccessKind::Operand), 0x12);
    assert_eq!(cart.arm_word(0xa0 + 4 * 33) >> 20, 0x42);
}

#[test]
fn cdf_helper_calls_update_the_music_and_return_to_the_caller() {
    // SetNote(voice 1, frequency $20) through the CDF1 helper entry $0752.
    let code = [
        MOV_R4_LR, 0x2201, 0x2320, 0x20ea, 0x00c0, 0x3002, MOV_LR_PC, BX_R0, BX_R4,
    ];
    let mut cart = power_on(Scheme::Cdf, cdf(1, &code));
    write(&mut cart, 0x1ff3, 0xff);
    let debug = cart.arm_debug().unwrap();
    assert_eq!(debug.exit, ArmExit::Returned);
    assert_eq!(cart.latches.arm.music.freq, [0, 0x20, 0]);
    // The helper's cost is charged: Stella's 19 clocks at FC 4 on top of the program.
    assert!(debug.clocks >= 19);
}

#[test]
fn restored_arm_state_is_bounded() {
    let mut cart = power_on(Scheme::DpcPlus, dpcplus(&store_and_return()));
    cycle(
        &mut cart,
        NTSC_TICKS,
        0x105a,
        Direction::Write(0xff),
        AccessKind::DataWrite,
    );
    let geometry = Geometry {
        banks: 6,
        ram_banks: 0,
    };
    let good = cart.latches;
    assert!(good.valid(Scheme::DpcPlus, geometry));
    // The same state is not a valid state of any other board.
    assert!(!good.valid(Scheme::Cdf, geometry));
    assert!(!good.valid(Scheme::F8, geometry));
    for corrupt in [
        |l: &mut crate::cart::Latches| l.arm.balance = MAX_DEBT + 1,
        |l: &mut crate::cart::Latches| l.arm.phase = 9,
        |l: &mut crate::cart::Latches| l.arm.resume = 0x2000,
        |l: &mut crate::cart::Latches| l.arm.dpc.queued = 9,
        |l: &mut crate::cart::Latches| l.arm.dpc.counter[3] = 0x1000,
        |l: &mut crate::cart::Latches| l.arm.music.wave[0] = 0x80,
        |l: &mut crate::cart::Latches| l.rom[0] = 6,
    ] {
        let mut latches = good;
        corrupt(&mut latches);
        assert!(!latches.valid(Scheme::DpcPlus, geometry));
    }
    // Restoring a saved state brings the stall back at the same point.
    let mut other = power_on(Scheme::DpcPlus, dpcplus(&store_and_return()));
    other.restore(&good);
    assert_eq!(other.arm_debug(), cart.arm_debug());
}

#[test]
fn arm_memory_and_disassembly_for_the_debugger() {
    let cart = power_on(Scheme::DpcPlus, dpcplus(&[0x202a, BX_LR]));
    let first = cart.arm_thumb(0xc08).unwrap();
    assert_eq!(alloc::format!("{first}"), "mov r0, #42");
    assert_eq!(
        alloc::format!("{}", cart.arm_thumb(0xc0a).unwrap()),
        "bx lr"
    );
    assert_eq!(cart.arm_memory(0x4000_0000), Some(0));
    assert_eq!(cart.arm_memory(0xc08), Some(0x2a));
    assert!(cart.arm_debug().is_some());
    let plain = Mapper::new(
        Scheme::F8,
        vec![0; 8192].into(),
        PATH,
        PowerOn::default(),
        false,
    )
    .unwrap();
    assert!(plain.arm_debug().is_none());
}
