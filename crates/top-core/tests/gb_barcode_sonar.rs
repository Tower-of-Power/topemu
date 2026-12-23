// SPDX-License-Identifier: MPL-2.0
//! Clean-room synthetic integration tests for Barcode Boy and Pocket Sonar (#821).
//! Contains zero ROM, BIOS, or Nintendo-logo bytes.

use core::num::NonZeroU64;

use top_cart::gb::{
    BoardOverride, Classification, Image, MapperKind, Options, POCKET_SONAR_ROM_BYTES,
    POCKET_SONAR_SHA1, PreferredModel, Provenance, classify, lookup, resolve,
};
use top_core::{
    Play, RunOutcome, SubmitError, System,
    gb::{
        BARCODE_BIT_PERIOD_TICKS, BARCODE_EVENT_SLOTS, BARCODE_FRAME_BYTES, BARCODE_STATE_LEN,
        BarcodeBoy, BarcodePhase, CartInspect, Gb, GbCartConfig, GbConfig, GbExt, GbInput,
        GbStateExt, SONAR_EVENT_SLOTS, SONAR_MAX_PROFILE_BYTES, gs1_check_digit,
        valid_gs1_check_digit,
    },
};
use top_state::StateError;
use top_time::Time;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const BARCODE_SAMPLE: &[u8; 13] = b"4907892052024";
const BARCODE_NON_GS1: &[u8; 13] = b"0001234567890";

fn header_checksum(rom: &[u8]) -> u8 {
    rom[0x0134..0x014d]
        .iter()
        .fold(0u8, |sum, &b| sum.wrapping_sub(b).wrapping_sub(1))
}

fn make_rom(program: &[u8], cgb_flag: u8) -> Box<[u8]> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x0143] = cgb_flag;
    rom[0x0147] = 0x00;
    rom[0x0150..0x0150 + program.len()].copy_from_slice(program);
    rom[0x014d] = header_checksum(&rom);
    rom.into_boxed_slice()
}

fn make_sonar_rom(program: &[u8], banks: u16) -> (Box<[u8]>, GbCartConfig) {
    let total = usize::from(banks) * 0x4000;
    let mut rom = vec![0u8; total];
    rom[0x0000] = 0xaa; // Fixed bank 0 marker
    for bank in 1..banks {
        let base = usize::from(bank) * 0x4000;
        rom[base] = u8::try_from(bank).unwrap();
    }
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x0147] = 0x01; // Header advertises plain MBC1 just like real hardware
    rom[0x0148] = if banks == 32 { 0x04 } else { 0x00 };
    rom[0x0150..0x0150 + program.len()].copy_from_slice(program);
    let checksum = header_checksum(&rom);
    rom[0x014d] = checksum;
    let config = GbCartConfig {
        mapper: MapperKind::PocketSonar,
        rom_banks: banks,
        ram_bytes: 0,
        battery: false,
        cgb_flag: 0x00,
        header_checksum: checksum,
        menu_at_start: false,
    };
    (rom.into_boxed_slice(), config)
}

fn boot_dmg_barcode(program: &[u8]) -> System<Gb> {
    let mut sys = System::gb_power_on(
        GbConfig::dmg_handover(),
        make_rom(program, 0x00),
        None,
        INSTANCE,
    )
    .unwrap();
    sys.gb_attach_barcode_boy().unwrap();
    sys
}

fn boot_cgb_barcode(program: &[u8]) -> System<Gb> {
    let mut sys = System::gb_power_on(
        GbConfig::cgb_handover(),
        make_rom(program, 0x80),
        None,
        INSTANCE,
    )
    .unwrap();
    sys.gb_attach_barcode_boy().unwrap();
    sys
}

fn boot_sonar(program: &[u8], banks: u16) -> System<Gb> {
    let (rom, cfg) = make_sonar_rom(program, banks);
    System::gb_power_on_with_cart_config(GbConfig::dmg_handover(), cfg, rom, None, INSTANCE)
        .unwrap()
}

fn run_to(sys: &mut System<Gb>, edge: u64) {
    let target = Time::gb(edge);
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_until(&mut Play, target, &mut slot),
        RunOutcome::Reached(target)
    );
}

fn state_hash(sys: &mut System<Gb>) -> u64 {
    let (mut scratch, mut cache) = sys.hash_tools();
    sys.state_hash(&mut scratch, &mut cache).unwrap()
}

fn emit_ld_hl(prog: &mut Vec<u8>, addr: u16) {
    let [lo, hi] = addr.to_le_bytes();
    prog.extend([0x21, lo, hi]);
}

fn emit_write_mem(prog: &mut Vec<u8>, addr: u16, value: u8) {
    let [lo, hi] = addr.to_le_bytes();
    prog.extend([0x3e, value, 0xea, lo, hi]);
}

fn emit_read_to_hl(prog: &mut Vec<u8>, addr: u16) {
    let [lo, hi] = addr.to_le_bytes();
    prog.extend([0xfa, lo, hi, 0x22]); // LD A,(a16); LD (HL+),A
}

/// Emit one console-clocked serial exchange (`SB = tx`, `SC = $81`), wait for
/// `IF.3`, and store the received `SB` into `(HL+)`.
fn emit_internal_exchange(prog: &mut Vec<u8>, tx: u8) {
    prog.extend([0xaf, 0xe0, 0x0f]); // XOR A; LDH ($0F), A
    prog.extend([0x3e, tx, 0xe0, 0x01]); // LD A, tx; LDH ($01), A
    prog.extend([0x3e, 0x81, 0xe0, 0x02]); // LD A, $81; LDH ($02), A
    prog.extend([0xf0, 0x0f, 0xcb, 0x5f, 0x28, 0xfa]); // wait IF.3
    prog.extend([0xf0, 0x01, 0x22]); // LDH A, ($01); LD (HL+), A
}

/// Emit a loop receiving `count` reader-clocked external bytes (`SC = $80`) into `(HL+)`.
fn emit_external_rx_loop(prog: &mut Vec<u8>, count: u8) {
    prog.extend([0x06, count]); // LD B, count
    prog.extend([0xaf, 0xe0, 0x0f]); // XOR A; LDH ($0F), A
    prog.extend([0x3e, 0x80, 0xe0, 0x02]); // LD A, $80; LDH ($02), A
    prog.extend([0xf0, 0x0f, 0xcb, 0x5f, 0x28, 0xfa]); // wait IF.3
    prog.extend([0xf0, 0x01, 0x22]); // LDH A, ($01); LD (HL+), A
    prog.extend([0x05, 0x20, 0xed]); // DEC B; JR NZ, -19
}

fn expected_30_byte_record(digits: &[u8; 13]) -> [u8; BARCODE_FRAME_BYTES] {
    let mut record = [0u8; BARCODE_FRAME_BYTES];
    record[0] = 0x02;
    record[1..14].copy_from_slice(digits);
    record[14] = 0x03;
    record[15] = 0x02;
    record[16..29].copy_from_slice(digits);
    record[29] = 0x03;
    record
}

// ===========================================================================
// Barcode Boy integration tests
// ===========================================================================

#[test]
fn barcode_discovery_invalid_restart_and_post_send_idle() {
    assert_eq!(gs1_check_digit(b"490789205202"), Some(b'4'));
    assert!(valid_gs1_check_digit(BARCODE_SAMPLE));
    assert!(!valid_gs1_check_digit(BARCODE_NON_GS1));

    let mut prog = Vec::new();
    emit_ld_hl(&mut prog, 0xc000);
    // 1. Fail position 3 ($AA, $55, $99): positions 1..2 accept any byte, position 3
    //    still replies $10 while failing validation and restarting at position 1.
    for tx in [0xaa, 0x55, 0x99] {
        emit_internal_exchange(&mut prog, tx);
    }
    // 2. Fail position 4 ($10, $07, $10, $99): position 4 replies $07 then restarts at 1.
    for tx in [0x10, 0x07, 0x10, 0x99] {
        emit_internal_exchange(&mut prog, tx);
    }
    // 3. Valid discovery ($10, $07, $10, $07) + extra polling byte ($55) in Ready.
    for tx in [0x10, 0x07, 0x10, 0x07, 0x55] {
        emit_internal_exchange(&mut prog, tx);
    }
    // 4. Receive 30-byte dual STX/ETX record into $C010..$C02D.
    emit_ld_hl(&mut prog, 0xc010);
    emit_external_rx_loop(&mut prog, 30);
    // 5. Post-send idle: non-$10/$07 bytes ($00, $42, $FF) read $FF and remain idle.
    //    Then $07 acts as exchange 1 of a new discovery, followed by $10, $10, $07.
    emit_ld_hl(&mut prog, 0xc040);
    for tx in [0x00, 0x42, 0xff, 0x07, 0x10, 0x10, 0x07] {
        emit_internal_exchange(&mut prog, tx);
    }
    // Mark completion at $C0FF and spin.
    emit_write_mem(&mut prog, 0xc0ff, 0xa5);
    prog.extend([0x18, 0xfe]);

    let mut sys = boot_dmg_barcode(&prog);
    // Queue a swipe with non-GS1 check digit to verify verbatim 13-digit preservation.
    // 12 internal exchanges take ~12 * 16,384 + overhead ~= 210,000 ticks; swipe at 260,000.
    sys.gb_submit_barcode_swipe(Time::gb(260_000), 0, BARCODE_NON_GS1)
        .unwrap();
    run_to(&mut sys, 1_400_000);

    assert_eq!(sys.gb_peek(0xc0ff), 0xa5);
    let disc: Vec<u8> = (0xc000..0xc00c).map(|a| sys.gb_peek(a)).collect();
    assert_eq!(
        disc,
        vec![
            0xff, 0xff, 0x10, // failed pos 3
            0xff, 0xff, 0x10, 0x07, // failed pos 4
            0xff, 0xff, 0x10, 0x07, // valid discovery
            0xff, // post-discovery poll in Ready
        ]
    );
    let record: Vec<u8> = (0xc010..0xc010 + 30).map(|a| sys.gb_peek(a)).collect();
    assert_eq!(record, expected_30_byte_record(BARCODE_NON_GS1));

    let post_idle: Vec<u8> = (0xc040..0xc047).map(|a| sys.gb_peek(a)).collect();
    assert_eq!(post_idle, vec![0xff, 0xff, 0xff, 0xff, 0xff, 0x10, 0x07]);
    assert_eq!(sys.gb_barcode_boy().phase(), BarcodePhase::Ready);
}

#[test]
fn barcode_cadence_independent_of_div_cgb_speed_halt_and_exclusive_cut() {
    // Test 1: CGB double-speed mode + continuous DIV resets during external receive.
    let mut cgb_prog = Vec::new();
    // Switch CGB into double speed: KEY1 = $01; STOP 0.
    cgb_prog.extend([0x3e, 0x01, 0xe0, 0x4d, 0x10, 0x00]);
    emit_ld_hl(&mut cgb_prog, 0xc000);
    for tx in [0x10, 0x07, 0x10, 0x07] {
        emit_internal_exchange(&mut cgb_prog, tx);
    }
    // Arm external mode once and spin while resetting DIV ($FF04) every loop.
    cgb_prog.extend([0xaf, 0xe0, 0x0f]); // clear IF
    cgb_prog.extend([0x3e, 0x80, 0xe0, 0x02]); // arm external SC=$80
    // Spin resetting DIV until IF.3 sets:
    //   XOR A; LDH ($04),A; LDH A,($0F); BIT 3,A; JR Z,-9 (0xF7)
    cgb_prog.extend([0xaf, 0xe0, 0x04, 0xf0, 0x0f, 0xcb, 0x5f, 0x28, 0xf7]);
    cgb_prog.extend([0xf0, 0x01, 0xea, 0x10, 0xc0]); // LD ($C010), SB
    cgb_prog.extend([0x18, 0xfe]);

    let mut cgb = boot_cgb_barcode(&cgb_prog);
    // CGB KEY1 speed switch uses the 131,080 T-cycle pause (~262k GB ticks)
    // plus ~33k ticks of discovery, so submit the swipe after handover at 400,000.
    let swipe_at = 400_000;
    cgb.gb_submit_barcode_swipe(Time::gb(swipe_at), 0, BARCODE_SAMPLE)
        .unwrap();
    run_to(&mut cgb, swipe_at);
    assert!(cgb.gb_board().double_speed);
    assert_eq!(cgb.gb_barcode_boy().phase(), BarcodePhase::Ready);
    assert!(cgb.gb_serial().external_armed());

    // Execute tick `swipe_at` so the swipe consumes and launches byte 0 (`STX = $02`).
    run_to(&mut cgb, swipe_at + 1);
    assert_eq!(cgb.gb_barcode_boy().phase(), BarcodePhase::Sending);
    let first_edge = swipe_at + BARCODE_BIT_PERIOD_TICKS;
    let eighth_edge = swipe_at + 8 * BARCODE_BIT_PERIOD_TICKS;
    assert_eq!(cgb.gb_barcode_boy().next_edge_at(), Some(first_edge));

    // Exclusive cutoff at exact first_edge leaves the bit pending.
    run_to(&mut cgb, first_edge);
    assert_eq!(cgb.gb_barcode_boy().state().frame_bit, 0);
    assert_eq!(cgb.gb_serial().bits_shifted, 0);
    run_to(&mut cgb, first_edge + 1);
    assert_eq!(cgb.gb_barcode_boy().state().frame_bit, 1);
    assert_eq!(cgb.gb_serial().bits_shifted, 1);

    // Exclusive cutoff at exact 8th edge leaves completion pending; +1 completes byte 0
    // at exact launch + 16,384 GB ticks even under CGB double speed + DIV resets!
    run_to(&mut cgb, eighth_edge);
    assert_eq!(cgb.gb_board().if_reg & 0x08, 0);
    assert!(cgb.gb_serial().external_armed());
    run_to(&mut cgb, eighth_edge + 1);
    assert_ne!(cgb.gb_board().if_reg & 0x08, 0);
    assert!(!cgb.gb_serial().external_armed());
    assert_eq!(cgb.gb_serial().sb, 0x02);
    assert_eq!(cgb.gb_barcode_boy().state().frame_index, 1);
    assert!(!cgb.gb_barcode_boy().state().byte_in_flight);

    // Test 2: Deadline runs even when CPU is in HALT (no CPU instruction due at edge).
    let mut halt_prog = Vec::new();
    emit_ld_hl(&mut halt_prog, 0xc000);
    for tx in [0x10, 0x07, 0x10, 0x07] {
        emit_internal_exchange(&mut halt_prog, tx);
    }
    halt_prog.extend([0xf3, 0x3e, 0x08, 0xe0, 0xff]); // DI; LD A,$08; LDH ($FF),A (IE.3)
    halt_prog.extend([0xaf, 0xe0, 0x0f]); // clear IF
    halt_prog.extend([0x3e, 0x80, 0xe0, 0x02]); // SC = $80 (external armed)
    halt_prog.push(0x76); // HALT (wakes when IF.3 sets)
    halt_prog.extend([0xf0, 0x01, 0xea, 0x20, 0xc0, 0x18, 0xfe]); // store SB at $C020, spin

    let mut halted = boot_dmg_barcode(&halt_prog);
    let halt_swipe = 120_000;
    halted
        .gb_submit_barcode_swipe(Time::gb(halt_swipe), 0, BARCODE_SAMPLE)
        .unwrap();
    run_to(&mut halted, halt_swipe);
    assert!(halted.gb_dormant().is_some());
    run_to(&mut halted, halt_swipe + 8 * BARCODE_BIT_PERIOD_TICKS + 1);
    assert_ne!(halted.gb_board().if_reg & 0x08, 0);
    assert_eq!(halted.gb_serial().sb, 0x02);
    run_to(&mut halted, halt_swipe + 8 * BARCODE_BIT_PERIOD_TICKS + 512);
    assert_eq!(halted.gb_peek(0xc020), 0x02);
}

#[test]
fn barcode_rearm_gating_and_mid_byte_disarm() {
    // Part A: Rearm gating — byte 1 does NOT launch until guest writes SC=$80 again.
    let mut rearm_prog = Vec::new();
    emit_ld_hl(&mut rearm_prog, 0xc000);
    for tx in [0x10, 0x07, 0x10, 0x07] {
        emit_internal_exchange(&mut rearm_prog, tx);
    }
    // Receive byte 0:
    emit_external_rx_loop(&mut rearm_prog, 1);
    // Long delay (~40,000 ticks) BEFORE rearming byte 1:
    // LD BC, $0200; dec_loop: DEC BC; LD A,B; OR C; JR NZ,-5
    rearm_prog.extend([0x01, 0x00, 0x02, 0x0b, 0x78, 0xb1, 0x20, 0xfb]);
    // Rearm and receive byte 1:
    emit_external_rx_loop(&mut rearm_prog, 1);
    emit_write_mem(&mut rearm_prog, 0xc0ff, 0x55);
    rearm_prog.extend([0x18, 0xfe]);

    let mut rearm = boot_dmg_barcode(&rearm_prog);
    rearm
        .gb_submit_barcode_swipe(Time::gb(100_000), 0, BARCODE_SAMPLE)
        .unwrap();
    // Run to just after byte 0 completes + 20,000 ticks (still inside guest's delay before rearm).
    run_to(&mut rearm, 100_000 + 8 * BARCODE_BIT_PERIOD_TICKS + 20_000);
    assert_eq!(rearm.gb_peek(0xc004), 0x02);
    assert_eq!(rearm.gb_barcode_boy().state().frame_index, 1);
    assert!(!rearm.gb_barcode_boy().state().byte_in_flight);
    assert_eq!(rearm.gb_barcode_boy().next_edge_at(), None);
    // Run further so delay finishes and byte 1 rearms and completes.
    run_to(&mut rearm, 250_000);
    assert_eq!(rearm.gb_peek(0xc0ff), 0x55);
    assert_eq!(rearm.gb_peek(0xc005), BARCODE_SAMPLE[0]);

    // Part B: Mid-byte disarm — guest disarms SC=0 mid-byte; reader still finishes
    // its 8 scheduled edges and advances to byte 1, then delivers byte 1 on rearm.
    let mut disarm_prog = Vec::new();
    emit_ld_hl(&mut disarm_prog, 0xc000);
    for tx in [0x10, 0x07, 0x10, 0x07] {
        emit_internal_exchange(&mut disarm_prog, tx);
    }
    // Wait until swipe is active (delay ~30,000 ticks so swipe at 100,000 is already due).
    disarm_prog.extend([0x01, 0x80, 0x01, 0x0b, 0x78, 0xb1, 0x20, 0xfb]);
    // Clear SB=$FF, clear IF, arm external $80 (launches byte 0 = $02!).
    disarm_prog.extend([
        0x3e, 0xff, 0xe0, 0x01, 0xaf, 0xe0, 0x0f, 0x3e, 0x80, 0xe0, 0x02,
    ]);
    // Wait ~6,500 ticks (~3 bits of byte 0): LD B,$64; DEC B; JR NZ,-3 (100 * 64 = 6,400 ticks).
    disarm_prog.extend([0x06, 0x64, 0x05, 0x20, 0xfd]);
    // Sample partial SB into $C010 and disarm SC=$00!
    disarm_prog.extend([0xf0, 0x01, 0xea, 0x10, 0xc0, 0xaf, 0xe0, 0x02]);
    // Wait ~20,000 ticks so reader completes remaining 5 edges of byte 0 while disarmed.
    disarm_prog.extend([0x01, 0x00, 0x01, 0x0b, 0x78, 0xb1, 0x20, 0xfb]);
    // Verify IF.3 did NOT fire during disarmed byte 0 -> save IF to $C011.
    disarm_prog.extend([0xf0, 0x0f, 0xea, 0x11, 0xc0]);
    // Now rearm external $80 and receive byte 1 (BARCODE_SAMPLE[0] == b'4') into $C012.
    emit_ld_hl(&mut disarm_prog, 0xc012);
    emit_external_rx_loop(&mut disarm_prog, 1);
    emit_write_mem(&mut disarm_prog, 0xc0ff, 0x77);
    disarm_prog.extend([0x18, 0xfe]);

    let mut disarm = boot_dmg_barcode(&disarm_prog);
    disarm
        .gb_submit_barcode_swipe(Time::gb(90_000), 0, BARCODE_SAMPLE)
        .unwrap();
    run_to(&mut disarm, 300_000);
    assert_eq!(disarm.gb_peek(0xc0ff), 0x77);
    // Partial SB shifted in 3 leading zero bits of $02 ($FF << 3 = $F8).
    assert_eq!(disarm.gb_peek(0xc010), 0xf8);
    // IF.3 stayed clear while disarmed.
    assert_eq!(disarm.gb_peek(0xc011) & 0x08, 0);
    // Next byte received after rearm is byte 1 (first ASCII digit '4').
    assert_eq!(disarm.gb_peek(0xc012), BARCODE_SAMPLE[0]);
}

#[test]
fn barcode_swipe_queue_rejection_tie_break_mid_send_and_reset() {
    let mut prog = Vec::new();
    emit_ld_hl(&mut prog, 0xc000);
    for tx in [0x10, 0x07, 0x10, 0x07] {
        emit_internal_exchange(&mut prog, tx);
    }
    emit_ld_hl(&mut prog, 0xc010);
    emit_external_rx_loop(&mut prog, 30);
    emit_write_mem(&mut prog, 0xc0ff, 0x99);
    prog.extend([0x18, 0xfe]);

    // 1. Atomic rejection checks.
    let mut detached = System::gb_power_on(
        GbConfig::dmg_handover(),
        make_rom(&prog, 0x00),
        None,
        INSTANCE,
    )
    .unwrap();
    assert_eq!(
        detached.gb_submit_barcode_swipe(Time::gb(100), 0, BARCODE_SAMPLE),
        Err(SubmitError::Invalid)
    );
    detached.gb_attach_barcode_boy().unwrap();
    assert_eq!(
        detached.gb_submit_barcode_swipe(Time::gb(100), 1, BARCODE_SAMPLE),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        detached.gb_submit_barcode_swipe(Time::snes_master(100), 0, BARCODE_SAMPLE),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        detached.gb_submit_barcode_swipe(Time::gb(u64::MAX), 0, BARCODE_SAMPLE),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        detached.gb_submit_barcode_swipe(Time::gb(100), 0, b"123456789012"),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        detached.gb_submit_barcode_swipe(Time::gb(100), 0, b"12345678901234"),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        detached.gb_submit_barcode_swipe(Time::gb(100), 0, b"490789205202X"),
        Err(SubmitError::Invalid)
    );
    run_to(&mut detached, 500);
    assert_eq!(
        detached.gb_submit_barcode_swipe(Time::gb(499), 0, BARCODE_SAMPLE),
        Err(SubmitError::Past)
    );
    assert_eq!(detached.gb_barcode_boy().pending_swipes(), 0);
    // Fill queue to capacity, then verify 17th is atomically rejected with Full.
    for i in 0..BARCODE_EVENT_SLOTS {
        detached
            .gb_submit_barcode_swipe(
                Time::gb(10_000 + u64::try_from(i).unwrap()),
                0,
                BARCODE_SAMPLE,
            )
            .unwrap();
    }
    let before_full = detached.gb_barcode_boy_state();
    assert_eq!(
        detached.gb_submit_barcode_swipe(Time::gb(50_000), 0, BARCODE_NON_GS1),
        Err(SubmitError::Full)
    );
    assert_eq!(detached.gb_barcode_boy_state(), before_full);

    // 2. Timestamp ordering, same-tick tie-break (acceptance order), and mid-send protection.
    let mut sys = boot_dmg_barcode(&prog);
    let swipe_a = b"1111111111111";
    let swipe_b = b"2222222222222";
    let swipe_c = b"3333333333333";
    // Submit mid-send swipe_c first at a later tick, then two ties at 120,000 (swipe_a then swipe_b).
    sys.gb_submit_barcode_swipe(Time::gb(200_000), 0, swipe_c)
        .unwrap();
    sys.gb_submit_barcode_swipe(Time::gb(120_000), 0, swipe_a)
        .unwrap();
    sys.gb_submit_barcode_swipe(Time::gb(120_000), 0, swipe_b)
        .unwrap();
    run_to(&mut sys, 900_000);
    assert_eq!(sys.gb_peek(0xc0ff), 0x99);
    let received: Vec<u8> = (0xc010..0xc010 + 30).map(|a| sys.gb_peek(a)).collect();
    assert_eq!(received, expected_30_byte_record(swipe_a));

    // 3. Console reset aborts active send and clears protocol progress while preserving
    //    future accepted events in their original order.
    let mut reset_sys = boot_dmg_barcode(&prog);
    reset_sys
        .gb_submit_barcode_swipe(Time::gb(120_000), 0, swipe_a)
        .unwrap();
    reset_sys
        .gb_submit_barcode_swipe(Time::gb(400_000), 0, swipe_b)
        .unwrap();
    // Let swipe_a begin sending, then inject console Reset at 180,000 (mid-send).
    reset_sys
        .gb_submit_input(Time::gb(180_000), GbInput::Reset)
        .unwrap();
    run_to(&mut reset_sys, 180_001);
    assert_eq!(reset_sys.gb_barcode_boy().phase(), BarcodePhase::Discovery);
    assert_eq!(reset_sys.gb_barcode_boy().pending_swipes(), 1);
    assert_eq!(reset_sys.gb_barcode_boy().next_edge_at(), None);
    // After reset, guest re-runs discovery from $0100 before tick 400,000, then receives swipe_b!
    run_to(&mut reset_sys, 1_200_000);
    assert_eq!(reset_sys.gb_peek(0xc0ff), 0x99);
    let after_reset: Vec<u8> = (0xc010..0xc010 + 30)
        .map(|a| reset_sys.gb_peek(a))
        .collect();
    assert_eq!(after_reset, expected_30_byte_record(swipe_b));
}

#[test]
fn barcode_mid_byte_savestate_round_trip_and_split_invariance() {
    let mut prog = Vec::new();
    emit_ld_hl(&mut prog, 0xc000);
    for tx in [0x10, 0x07, 0x10, 0x07] {
        emit_internal_exchange(&mut prog, tx);
    }
    emit_ld_hl(&mut prog, 0xc010);
    emit_external_rx_loop(&mut prog, 30);
    emit_write_mem(&mut prog, 0xc0ff, 0x42);
    prog.extend([0x18, 0xfe]);

    let end_tick = 900_000;
    let mut whole = boot_dmg_barcode(&prog);
    whole
        .gb_submit_barcode_swipe(Time::gb(120_000), 0, BARCODE_SAMPLE)
        .unwrap();
    run_to(&mut whole, end_tick);
    assert_eq!(whole.gb_peek(0xc0ff), 0x42);
    let whole_hash = state_hash(&mut whole);
    let whole_barcode = whole.gb_barcode_boy_state();
    let whole_record: Vec<u8> = (0xc010..0xc010 + 30).map(|a| whole.gb_peek(a)).collect();
    assert_eq!(whole_record, expected_30_byte_record(BARCODE_SAMPLE));

    // Split invariance + mid-byte savestate round-trip.
    let mut split = boot_dmg_barcode(&prog);
    split
        .gb_submit_barcode_swipe(Time::gb(120_000), 0, BARCODE_SAMPLE)
        .unwrap();
    // Advance into the middle of byte ~7, bit ~3.
    let mid_cut = 120_000 + 7 * 17_000 + 3 * BARCODE_BIT_PERIOD_TICKS + 512;
    run_to(&mut split, 33_333);
    run_to(&mut split, 120_000);
    run_to(&mut split, mid_cut);
    assert_eq!(split.gb_barcode_boy().phase(), BarcodePhase::Sending);
    assert!(split.gb_barcode_boy().state().byte_in_flight);
    assert!(split.gb_barcode_boy().state().frame_bit > 0);

    // Save both System<Gb> (Positional + File) and GBBC Barcode Boy state.
    let mut pos_buf = vec![0u8; split.gb_positional_len()];
    let mut scratch = split.state_scratch();
    split.gb_encode(&mut pos_buf, &mut scratch).unwrap();
    let mut file_tools = split.gb_file_tools().unwrap();
    let mut file_buf = vec![0u8; file_tools.size_bound()];
    let file_len = split.gb_save_file(&mut file_buf, &mut file_tools).unwrap();
    let mut gbbc_buf = [0u8; BARCODE_STATE_LEN];
    assert_eq!(
        split.gb_encode_barcode_boy(&mut gbbc_buf).unwrap(),
        BARCODE_STATE_LEN
    );

    // Run split to completion across extra cuts and verify split invariance.
    run_to(&mut split, mid_cut + BARCODE_BIT_PERIOD_TICKS);
    run_to(&mut split, end_tick);
    assert_eq!(state_hash(&mut split), whole_hash);
    assert_eq!(split.gb_barcode_boy_state(), whole_barcode);

    // Reject corrupt GBBC record atomically without mutating live state.
    let mut bad_gbbc = gbbc_buf;
    bad_gbbc[0] = b'X';
    assert_eq!(
        split.gb_decode_barcode_boy(&bad_gbbc),
        Err(StateError::Envelope)
    );
    assert_eq!(split.gb_barcode_boy_state(), whole_barcode);
    assert!(BarcodeBoy::decode_bytes(&gbbc_buf[..10]).is_err());

    // Restore Positional + GBBC and verify identical suffix and final state.
    split.gb_decode(&pos_buf, &mut scratch).unwrap();
    split.gb_decode_barcode_boy(&gbbc_buf).unwrap();
    run_to(&mut split, end_tick);
    assert_eq!(state_hash(&mut split), whole_hash);
    assert_eq!(split.gb_barcode_boy_state(), whole_barcode);

    // Restore File + GBBC and verify identical suffix and final state.
    split
        .gb_load_file(&file_buf[..file_len], &mut file_tools)
        .unwrap();
    split.gb_decode_barcode_boy(&gbbc_buf).unwrap();
    run_to(&mut split, end_tick);
    assert_eq!(state_hash(&mut split), whole_hash);
    assert_eq!(split.gb_barcode_boy_state(), whole_barcode);
}

// ===========================================================================
// Pocket Sonar integration tests
// ===========================================================================

#[test]
fn sonar_sha1_classification_and_resolver_precedence() {
    let fact = lookup(POCKET_SONAR_SHA1).expect("Pocket Sonar SHA-1 fact row");
    assert_eq!(fact.rom_bytes, POCKET_SONAR_ROM_BYTES);
    assert_eq!(fact.mapper, Some(MapperKind::PocketSonar));
    assert_eq!(fact.ram_bytes, 0);
    assert!(!fact.battery);
    assert_eq!(fact.preferred_model, PreferredModel::Dmg);
    assert_eq!(
        classify(POCKET_SONAR_SHA1),
        Classification::Tier2(MapperKind::PocketSonar)
    );

    let (rom, _) = make_sonar_rom(&[0x18, 0xfe], 32);
    // Without override (different SHA-1), header $0147=$01 falls back to MBC1.
    let header_res = resolve(
        Image::Full(&rom),
        Options {
            assume_gb: true,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(header_res.profile.mapper, MapperKind::Mbc1);
    assert_eq!(header_res.profile.provenance, Provenance::Header);

    // Explicit override beats header/GBX and sets Pocket Sonar with DMG preference.
    let override_res = resolve(
        Image::Full(&rom),
        Options {
            board_override: Some(BoardOverride {
                mapper: MapperKind::PocketSonar,
                ram_bytes: 0,
                battery: false,
            }),
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(override_res.profile.mapper, MapperKind::PocketSonar);
    assert_eq!(override_res.profile.ram_bytes, 0);
    assert!(!override_res.profile.battery);
    assert_eq!(override_res.profile.preferred_model, PreferredModel::Dmg);
    assert_eq!(
        override_res.profile.provenance,
        Provenance::ExplicitOverride
    );
}

#[test]
fn sonar_five_bit_rom_banking_and_unobserved_writes() {
    let mut prog = Vec::new();
    emit_ld_hl(&mut prog, 0xc000);
    // Read fixed bank 0 ($0000) and default bank 1 ($4000).
    emit_read_to_hl(&mut prog, 0x0000);
    emit_read_to_hl(&mut prog, 0x4000);
    // Write $0000..$1FFF (ignored), then bank 0 ($2000 = $00 -> bank 1).
    emit_write_mem(&mut prog, 0x0000, 0x0a);
    emit_write_mem(&mut prog, 0x2000, 0x00);
    emit_read_to_hl(&mut prog, 0x4000);
    // Upper bits alias: $2000 = $E0 (low 5 bits == 0 -> bank 1), $2000 = $E5 -> bank 5, $3FFF = $1F -> bank 31.
    emit_write_mem(&mut prog, 0x2000, 0xe0);
    emit_read_to_hl(&mut prog, 0x4000);
    emit_write_mem(&mut prog, 0x2000, 0xe5);
    emit_read_to_hl(&mut prog, 0x4000);
    emit_write_mem(&mut prog, 0x3fff, 0x1f);
    emit_read_to_hl(&mut prog, 0x4000);
    // Mode and ping writes must leave both ROM windows unchanged.
    emit_write_mem(&mut prog, 0x6000, 0x01);
    emit_write_mem(&mut prog, 0x4000, 0x01);
    emit_write_mem(&mut prog, 0x4000, 0x00);
    emit_read_to_hl(&mut prog, 0x0000);
    emit_read_to_hl(&mut prog, 0x4000);
    // Writes to sample aperture ($A000..$BFFF) are ignored.
    emit_write_mem(&mut prog, 0xa000, 0xfe);
    emit_read_to_hl(&mut prog, 0xa000);
    emit_write_mem(&mut prog, 0xc0ff, 0xab);
    prog.extend([0x18, 0xfe]);

    let mut sys = boot_sonar(&prog, 32);
    let features = sys.gb_cart().cartridge_features();
    assert!(features.sonar);
    assert!(!features.battery);
    assert_eq!(features.sram_bytes, 0);

    run_to(&mut sys, 20_000);
    assert_eq!(sys.gb_peek(0xc0ff), 0xab);
    let reads: Vec<u8> = (0xc000..0xc009).map(|a| sys.gb_peek(a)).collect();
    assert_eq!(reads, vec![0xaa, 1, 1, 1, 5, 31, 0xaa, 31, 0x00]);
    assert_eq!(sys.gb_cart().active_rom_banks(), [0, 31]);
    assert_eq!(sys.gb_cart().sonar_inspect().unwrap().rom_bank, 31);
}

#[test]
fn sonar_mode_ping_falling_rule_stream_hold_last_and_peek() {
    let mut prog = Vec::new();
    emit_ld_hl(&mut prog, 0xc000);
    // 0. Cold start read yields $00.
    emit_read_to_hl(&mut prog, 0xa000);
    // 1. Ping while mode disabled ($6000=0) does nothing.
    emit_write_mem(&mut prog, 0x4000, 0x01);
    emit_write_mem(&mut prog, 0x4000, 0x00);
    emit_read_to_hl(&mut prog, 0xa000);
    // 2. Enable mode with $03 (bit 0 = 1), raise output with $03 (bit 0 = 1),
    //    drop bit 0 with $02 (NOT full byte $00!) -> must NOT trigger ping.
    //    Then repeated $00 while already low -> must NOT trigger ping.
    emit_write_mem(&mut prog, 0x6000, 0x03);
    emit_write_mem(&mut prog, 0x4000, 0x03);
    emit_write_mem(&mut prog, 0x4000, 0x02);
    emit_write_mem(&mut prog, 0x4000, 0x00);
    emit_read_to_hl(&mut prog, 0xa000);
    // 3. Valid ping ($01 then $00 while mode enabled) snapshots profile [0x87, 0x01, 0xC0, 0x00].
    emit_write_mem(&mut prog, 0x4000, 0x01);
    emit_write_mem(&mut prog, 0x4000, 0x00);
    // Read first sample via $A000, pause so the test can verify mid-stream peek, then read mirror $B123.
    emit_read_to_hl(&mut prog, 0xa000);
    prog.extend([0x06, 0x40, 0x05, 0x20, 0xfd]);
    emit_read_to_hl(&mut prog, 0xb123);
    // Clear mode ($6000 = $02 -> bit 0 = 0): real reads MUST still advance active sequence!
    emit_write_mem(&mut prog, 0x6000, 0x02);
    emit_read_to_hl(&mut prog, 0xa001);
    emit_read_to_hl(&mut prog, 0xbfff);
    // Exhausted sequence holds last byte ($45).
    emit_read_to_hl(&mut prog, 0xa000);
    emit_write_mem(&mut prog, 0xc0ff, 0xcd);
    prog.extend([0x18, 0xfe]);

    let mut sys = boot_sonar(&prog, 2);
    sys.gb_submit_sonar_profile(Time::gb(0), 0, &[0x87, 0x01, 0xc0, 0x45])
        .unwrap();
    // Step into the pause after read 0 to verify peek shows sample 1 without advancing cursor.
    run_to(&mut sys, 2_500);
    let mid = sys.gb_cart().sonar_inspect().unwrap();
    assert_eq!(mid.active_cursor, 1);
    assert_eq!(sys.gb_peek(0xa000), 0x01);
    assert_eq!(sys.gb_peek(0xbfff), 0x01);
    assert_eq!(sys.gb_cart().sonar_inspect().unwrap().active_cursor, 1);

    run_to(&mut sys, 20_000);
    assert_eq!(sys.gb_peek(0xc0ff), 0xcd);
    let reads: Vec<u8> = (0xc000..0xc008).map(|a| sys.gb_peek(a)).collect();
    assert_eq!(reads, vec![0x00, 0x00, 0x00, 0x87, 0x01, 0xc0, 0x45, 0x45]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The synthetic program and its checks share one ordered sonar timeline"
)]
fn sonar_profile_queue_tie_break_snapshot_immutability_empty_clear_and_reset() {
    // Program enables sonar mode, pings, reads 2 bytes, waits ~10,000 ticks, reads 2 more
    // bytes of the SAME ping (testing mid-ping snapshot immutability), pings again to pick up
    // the new profile, reads 2 bytes, waits ~10,000 ticks for empty clear, pings again, and
    // reads 1 byte (testing empty snapshot holding previous latch).
    let mut prog = Vec::new();
    emit_ld_hl(&mut prog, 0xc000);
    emit_write_mem(&mut prog, 0x6000, 0x01); // mode on
    // Ping 1:
    emit_write_mem(&mut prog, 0x4000, 0x01);
    emit_write_mem(&mut prog, 0x4000, 0x00);
    emit_read_to_hl(&mut prog, 0xa000); // sample 0 of ping 1
    emit_read_to_hl(&mut prog, 0xa000); // sample 1 of ping 1
    // Delay ~12,000 ticks (mid-ping profile update arrives during this delay).
    prog.extend([0x01, 0xc0, 0x00, 0x0b, 0x78, 0xb1, 0x20, 0xfb]);
    emit_read_to_hl(&mut prog, 0xa000); // sample 2 of ping 1 (still old snapshot!)
    emit_read_to_hl(&mut prog, 0xa000); // sample 3 (hold last of ping 1!)
    // Ping 2 (latches new profile):
    emit_write_mem(&mut prog, 0x4000, 0x01);
    emit_write_mem(&mut prog, 0x4000, 0x00);
    emit_read_to_hl(&mut prog, 0xa000);
    emit_read_to_hl(&mut prog, 0xa000);
    // Delay ~12,000 ticks (empty profile clear arrives during this delay).
    prog.extend([0x01, 0xc0, 0x00, 0x0b, 0x78, 0xb1, 0x20, 0xfb]);
    // Ping 3 (empty snapshot leaves sample latch at previous value!):
    emit_write_mem(&mut prog, 0x4000, 0x01);
    emit_write_mem(&mut prog, 0x4000, 0x00);
    emit_read_to_hl(&mut prog, 0xa000);
    emit_write_mem(&mut prog, 0xc0ff, 0xee);
    prog.extend([0x18, 0xfe]);

    // 1. Atomic rejection checks.
    let mut non_sonar = System::gb_power_on(
        GbConfig::dmg_handover(),
        make_rom(&[0x18, 0xfe], 0x00),
        None,
        INSTANCE,
    )
    .unwrap();
    assert_eq!(
        non_sonar.gb_submit_sonar_profile(Time::gb(0), 0, &[0x07]),
        Err(SubmitError::Invalid)
    );

    let mut sys = boot_sonar(&prog, 2);
    assert_eq!(
        sys.gb_submit_sonar_profile(Time::gb(0), 1, &[0x07]),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        sys.gb_submit_sonar_profile(Time::snes_master(0), 0, &[0x07]),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        sys.gb_submit_sonar_profile(Time::gb(u64::MAX), 0, &[0x07]),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        sys.gb_submit_sonar_profile(Time::gb(0), 0, &[0x07; SONAR_MAX_PROFILE_BYTES + 1]),
        Err(SubmitError::Invalid)
    );
    // Same-tick acceptance tie-break at tick 0: first submit [0x01], then [0x11, 0x22, 0x33].
    // Both apply before tick 0's cartridge strobe so [0x11, 0x22, 0x33] wins!
    sys.gb_submit_sonar_profile(Time::gb(0), 0, &[0x01])
        .unwrap();
    sys.gb_submit_sonar_profile(Time::gb(0), 0, &[0x11, 0x22, 0x33])
        .unwrap();
    // Mid-ping update at tick 4,000 (while ping 1 is in flight).
    sys.gb_submit_sonar_profile(Time::gb(4_000), 0, &[0x91, 0x92])
        .unwrap();
    // Empty payload clear at tick 32,000 (after ping 2 reads, before ping 3).
    sys.gb_submit_sonar_profile(Time::gb(32_000), 0, &[])
        .unwrap();

    run_to(&mut sys, 60_000);
    assert_eq!(sys.gb_peek(0xc0ff), 0xee);
    let reads: Vec<u8> = (0xc000..0xc007).map(|a| sys.gb_peek(a)).collect();
    assert_eq!(reads, vec![0x11, 0x22, 0x33, 0x33, 0x91, 0x92, 0x92]);

    // 2. Full-queue atomic rejection and past rejection.
    let mut qsys = boot_sonar(&[0x18, 0xfe], 2);
    run_to(&mut qsys, 100);
    assert_eq!(
        qsys.gb_submit_sonar_profile(Time::gb(99), 0, &[0x07]),
        Err(SubmitError::Past)
    );
    for i in 0..SONAR_EVENT_SLOTS {
        qsys.gb_submit_sonar_profile(Time::gb(1_000 + u64::try_from(i).unwrap()), 0, &[0x07])
            .unwrap();
    }
    let before_full = *qsys.gb_cart().sonar_regs().unwrap();
    assert_eq!(
        qsys.gb_submit_sonar_profile(Time::gb(5_000), 0, &[0x05]),
        Err(SubmitError::Full)
    );
    assert_eq!(*qsys.gb_cart().sonar_regs().unwrap(), before_full);

    // 3. Console reset clears mapper/in-flight echo state while preserving current
    //    environmental profile and future accepted events.
    let mut rprog = Vec::new();
    emit_ld_hl(&mut rprog, 0xc000);
    emit_write_mem(&mut rprog, 0x2000, 0x05); // switch ROM bank to 5
    emit_write_mem(&mut rprog, 0x6000, 0x01); // mode on
    emit_write_mem(&mut rprog, 0x4000, 0x01);
    emit_write_mem(&mut rprog, 0x4000, 0x00); // ping
    emit_read_to_hl(&mut rprog, 0xa000); // read byte 0 into $C000
    rprog.extend([0x18, 0xfe]);

    let mut rsys = boot_sonar(&rprog, 32);
    rsys.gb_submit_sonar_profile(Time::gb(0), 0, &[0x5a, 0x6b])
        .unwrap();
    rsys.gb_submit_sonar_profile(Time::gb(20_000), 0, &[0x7c])
        .unwrap();
    rsys.gb_submit_input(Time::gb(10_000), GbInput::Reset)
        .unwrap();
    run_to(&mut rsys, 5_000);
    assert_eq!(rsys.gb_peek(0xc000), 0x5a);
    assert_eq!(rsys.gb_cart().active_rom_banks(), [0, 5]);

    // Step across the reset tick 10,000.
    run_to(&mut rsys, 10_001);
    let after_rst = rsys.gb_cart().sonar_inspect().unwrap();
    assert_eq!(after_rst.rom_bank, 1);
    assert!(!after_rst.sonar_mode);
    assert!(!after_rst.ping_high);
    assert_eq!(after_rst.sample_latch, 0x00);
    assert_eq!(after_rst.active_len, 0);
    assert_eq!(after_rst.active_cursor, 0);
    assert_eq!(after_rst.current_len, 2); // environmental profile preserved!
    assert_eq!(after_rst.pending_events, 1); // future event preserved!

    // Program re-runs from $0100 after reset, pinging the preserved [0x5a, 0x6b] before tick 20,000.
    run_to(&mut rsys, 15_000);
    assert_eq!(rsys.gb_peek(0xc000), 0x5a);
    // At tick 20,000 the preserved future event replaces current_profile with [0x7c].
    run_to(&mut rsys, 25_000);
    assert_eq!(
        rsys.gb_cart().sonar_regs().unwrap().current_profile_slice(),
        &[0x7c]
    );
}

#[test]
fn sonar_mid_read_savestate_round_trip_determinism_and_split_invariance() {
    // Program pings, reads 6 samples with delays between them (so a mid-read cut lands
    // cleanly between samples 2 and 3), then pings again after a future profile arrives
    // and reads 200 samples (representative 30 m range polling workload).
    let mut prog = Vec::new();
    emit_ld_hl(&mut prog, 0xc000);
    emit_write_mem(&mut prog, 0x6000, 0x01);
    emit_write_mem(&mut prog, 0x4000, 0x01);
    emit_write_mem(&mut prog, 0x4000, 0x00);
    for _ in 0..6 {
        emit_read_to_hl(&mut prog, 0xa000);
        prog.extend([0x06, 0x20, 0x05, 0x20, 0xfd]); // short delay between reads
    }
    // Wait for future profile event at tick 40,000, then ping and poll 200 reads.
    prog.extend([0x01, 0x80, 0x01, 0x0b, 0x78, 0xb1, 0x20, 0xfb]);
    emit_write_mem(&mut prog, 0x4000, 0x01);
    emit_write_mem(&mut prog, 0x4000, 0x00);
    // LD B, 200; loop: LD A,($A000); LD (HL+),A; DEC B; JR NZ,-7 (0xF9)
    prog.extend([0x06, 200, 0xfa, 0x00, 0xa0, 0x22, 0x05, 0x20, 0xf9]);
    emit_write_mem(&mut prog, 0xc0ff, 0x33);
    prog.extend([0x18, 0xfe]);

    let mut full_profile = [0x07u8; SONAR_MAX_PROFILE_BYTES];
    full_profile[50] = 0x01; // isolated strong return
    full_profile[120] = 0x00; // bottom marker
    for slot in &mut full_profile[121..160] {
        *slot = 0x02; // near-bottom shading
    }
    for slot in &mut full_profile[160..] {
        *slot = 0x86; // deeper material with high bit preserved
    }

    let end_tick = 120_000;
    let setup = || {
        let mut sys = boot_sonar(&prog, 2);
        sys.gb_submit_sonar_profile(Time::gb(0), 0, &[0x07, 0x81, 0x02, 0x00, 0x03, 0xf5])
            .unwrap();
        sys.gb_submit_sonar_profile(Time::gb(40_000), 0, &full_profile)
            .unwrap();
        sys
    };

    let mut ref_a = setup();
    let mut ref_b = setup();
    run_to(&mut ref_a, end_tick);
    run_to(&mut ref_b, end_tick);
    assert_eq!(ref_a.gb_peek(0xc0ff), 0x33);
    let ref_hash = state_hash(&mut ref_a);
    assert_eq!(state_hash(&mut ref_b), ref_hash);
    assert_eq!(
        (0xc000..0xc006)
            .map(|a| ref_a.gb_peek(a))
            .collect::<Vec<_>>(),
        vec![0x07, 0x81, 0x02, 0x00, 0x03, 0xf5]
    );
    assert_eq!(ref_a.gb_peek(0xc006 + 50), 0x01);
    assert_eq!(ref_a.gb_peek(0xc006 + 120), 0x00);
    assert_eq!(ref_a.gb_peek(0xc006 + 160), 0x86);

    // Split invariance + mid-read Positional and File savestate round-trips.
    let mut split = setup();
    run_to(&mut split, 5_000);
    let mid_info = split.gb_cart().sonar_inspect().unwrap();
    assert!(mid_info.active_cursor > 0 && mid_info.active_cursor < 6);
    assert_eq!(mid_info.pending_events, 1);

    let mut pos_buf = vec![0u8; split.gb_positional_len()];
    let mut scratch = split.state_scratch();
    split.gb_encode(&mut pos_buf, &mut scratch).unwrap();
    let mut file_tools = split.gb_file_tools().unwrap();
    let mut file_buf = vec![0u8; file_tools.size_bound()];
    let file_len = split.gb_save_file(&mut file_buf, &mut file_tools).unwrap();

    // Continue split across multiple cuts including exact event tick 40,000.
    for cut in [7_500, 20_000, 40_000, 40_001, 75_000, end_tick] {
        run_to(&mut split, cut);
    }
    assert_eq!(state_hash(&mut split), ref_hash);

    // Restore mid-read Positional snapshot and resume to end_tick.
    split.gb_decode(&pos_buf, &mut scratch).unwrap();
    run_to(&mut split, end_tick);
    assert_eq!(state_hash(&mut split), ref_hash);

    // Restore mid-read File snapshot and resume to end_tick.
    split
        .gb_load_file(&file_buf[..file_len], &mut file_tools)
        .unwrap();
    run_to(&mut split, end_tick);
    assert_eq!(state_hash(&mut split), ref_hash);
}
