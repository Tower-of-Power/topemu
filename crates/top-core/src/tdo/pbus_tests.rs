// SPDX-License-Identifier: MPL-2.0
use top_madam::{COLD_PBUS_LEN, mctl};
use top_state::{StateError, xxh64};
use top_time::{TdoStandard, TdoTimebase};

use crate::{
    System,
    tdo::{
        Tdo, TdoFaultProbe, TdoProfile,
        prelude::*,
        tests::{boot_synthetic, file_bytes, positional_bytes, run_faults_to, run_to, tamper},
    },
};
use top_tdo::pbus_chain::{BIT_CLOCKS, LOAD_CLOCKS, Phase, TdoController, TdoPbusState};

const NTSC: TdoTimebase = TdoTimebase::new(TdoStandard::Ntsc);
const LOOP: &[(u32, u32)] = &[(0, 0xEAFF_FFFE)];
const DST: u32 = 0x100;
const SRC: u32 = 0x200;
const INT1: u32 = 0x0340_0060;

fn arm_dma(system: &mut System<Tdo>, count: u32) {
    tamper(system, |m| {
        let madam = &mut m.bus.madam;
        for (offset, value) in [
            (0x570, DST),
            (0x574, count),
            (0x578, SRC),
            (8, mctl::PBUS_DMA),
        ] {
            madam.write_word(offset, value);
        }
    });
}

fn dram_word(system: &System<Tdo>, offset: u32) -> u32 {
    let offset = offset as usize;
    u32::from_be_bytes(system.tdo_dram()[offset..offset + 4].try_into().unwrap())
}

fn digest(system: &System<Tdo>) -> u64 {
    xxh64(0, &positional_bytes(system))
}

fn arm_tie(grant_boundary: bool, delta: i32) -> (System<Tdo>, u64, u64) {
    let mut system = boot_synthetic(TdoProfile::Fz1Usa, LOOP);
    run_to(&mut system, 1);
    let board = &system.machine().bus.board;
    assert!(board.in_flight_active);
    let end = board.in_flight_end;
    let tie = if grant_boundary {
        end
    } else {
        board.in_flight_effect
    };
    // Place the last serial bit from an earlier frame at t-1, t or t+1.
    // Once it arrives, the newly armed descriptor can compete for RAM.
    tamper(&mut system, |m| {
        let pbus = &mut m.bus.pbus;
        pbus.phase = Phase::Shift;
        pbus.shifted = 31;
        pbus.incoming_bit = 31;
        pbus.next_edge = tie.checked_add_signed(i64::from(delta));
    });
    arm_dma(&mut system, 0);
    (system, tie, end)
}

#[test]
fn pbus_dma_respects_arm_strobe_and_fresh_grant_ties() {
    for grant_boundary in [false, true] {
        for delta in [-1, 0, 1] {
            let (mut straight, tie, arm_end) = arm_tie(grant_boundary, delta);
            let clock = u64::from(straight.tdo_timebase().dspp());
            let end = arm_end + 80 * clock;
            run_to(&mut straight, end);

            let (mut split, _, _) = arm_tie(grant_boundary, delta);
            run_to(&mut split, tie - 1);
            run_to(&mut split, tie);
            run_to(&mut split, tie + 1);
            let mut slot = split.slot();
            split.save(&mut slot).unwrap();

            if grant_boundary && delta == 1 {
                assert!(split.machine().bus.board.in_flight_active);
                assert_eq!(split.machine().bus.board.in_flight_grant, arm_end);
                assert_eq!(split.tdo_madam().state().pbus_effect(), None);
            } else {
                run_to(&mut split, arm_end + 1);
                assert_eq!(
                    split.tdo_madam().state().pbus_effect(),
                    Some(arm_end + 2 * clock)
                );
                assert_eq!(
                    split.machine().bus.board.arm_retry_at,
                    Some(arm_end + 2 * clock)
                );
                assert_eq!(dram_word(&split, DST), 0);
                assert_eq!(split.tdo_peek_word(INT1) & 1, 0);
            }
            run_to(&mut split, end);
            assert_eq!(split.tdo_madam().pbus_len(), COLD_PBUS_LEN);
            assert_eq!(dram_word(&split, DST), u32::MAX);
            assert_eq!(split.tdo_peek_word(INT1) & 1, 1);
            assert_eq!(digest(&straight), digest(&split));
            split.load(&mut slot).unwrap();
            run_to(&mut split, end);
            assert_eq!(digest(&straight), digest(&split));
        }
    }
}

fn chain_dma() -> System<Tdo> {
    let mut system = boot_synthetic(TdoProfile::Fz1Usa, LOOP);
    assert!(system.tdo_set_pad(0, Some(1 << 5)));
    assert!(system.tdo_set_pad(7, Some(1 << 11)));
    arm_dma(&mut system, 4);
    system
}

#[test]
fn a_debugger_sees_every_player_bus_write_to_ram() {
    use crate::tdo::debug::{RamWriter, checked_ram_writes};

    let mut system = chain_dma();
    let clock = u64::from(system.tdo_timebase().dspp());
    let end = (2 + LOAD_CLOCKS + 32 * BIT_CLOCKS + 200) * clock;
    let writes = checked_ram_writes(&mut system, crate::Time::tdo(end));
    let last = writes
        .iter()
        .rfind(|write| write.offset == DST + 4)
        .expect("the second DMA word");
    assert_eq!(last.writer, RamWriter::PlayerBusDma);
    assert_eq!(last.bytes, 0x9000_8008_u32.to_be_bytes());
}

#[test]
fn completion_and_final_wire_edges_survive_each_state_format() {
    let mut straight = chain_dma();
    let clock = u64::from(straight.tdo_timebase().dspp());
    // The looping ARM fetch can hold the slot as the first wire word ends.
    let first_wire = (2 + LOAD_CLOCKS + 32 * BIT_CLOCKS) * clock;
    let mut witness = chain_dma();
    run_to(&mut witness, first_wire);
    let complete = (1..=140)
        .find_map(|step| {
            run_to(&mut witness, first_wire + step * clock);
            witness.tdo_madam().state().pbus_effect()
        })
        .expect("second DMA grant after the first wire word");
    let last_bit = complete + 32 * BIT_CLOCKS * clock;
    let end = last_bit + 2;
    run_to(&mut straight, end);
    let expected = digest(&straight);

    for edge in [complete, last_bit] {
        for cut in [edge - 1, edge, edge + 1] {
            let mut split = chain_dma();
            run_to(&mut split, cut);
            let done = cut > complete;
            assert_eq!(split.tdo_peek_word(INT1) & 1, u32::from(done));
            assert_eq!(
                dram_word(&split, DST + 4),
                if done { 0x9000_8008 } else { 0 }
            );
            assert_eq!(
                split.tdo_pbus().bits_shifted(),
                if edge == last_bit && cut <= last_bit {
                    31
                } else {
                    0
                }
            );
            assert_eq!(
                split.tdo_pbus().next_edge().is_some(),
                done && cut <= last_bit
            );

            let mut slot = split.slot();
            split.save(&mut slot).unwrap();
            let pos = positional_bytes(&split);
            let file = file_bytes(&split);
            run_to(&mut split, end);
            assert_eq!(digest(&split), expected);
            split.load(&mut slot).unwrap();
            run_to(&mut split, end);
            assert_eq!(digest(&split), expected);

            let mut restored = chain_dma();
            let mut scratch = restored.state_scratch();
            restored.tdo_load_positional(&pos, &mut scratch).unwrap();
            run_to(&mut restored, end);
            assert_eq!(digest(&restored), expected);
            let mut tools = restored.tdo_file_tools().unwrap();
            restored.tdo_load_file(&file, &mut tools).unwrap();
            run_to(&mut restored, end);
            assert_eq!(digest(&restored), expected);
        }
    }
}

#[test]
fn malformed_link_is_rejected_without_committing_the_target() {
    let mut broken = chain_dma();
    tamper(&mut broken, |m| m.bus.pbus.shifted = 32);
    let mut slot = broken.slot();
    broken.save(&mut slot).unwrap();
    let pos = positional_bytes(&broken);
    let file = file_bytes(&broken);

    let mut live = chain_dma();
    run_to(&mut live, 1);
    let before = digest(&live);
    assert_eq!(live.load(&mut slot), Err(StateError::InvalidScalar));
    let mut scratch = live.state_scratch();
    assert_eq!(
        live.tdo_load_positional(&pos, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    let mut tools = live.tdo_file_tools().unwrap();
    assert!(live.tdo_load_file(&file, &mut tools).is_err());
    assert_eq!(digest(&live), before);
}

#[test]
fn guest_mmio_arms_channel_eight_and_writes_physical_ram_under_rom_shadow() {
    // ARMv3 words assembled with llvm-mc for armeb-none-eabi.
    let mut system = boot_synthetic(
        TdoProfile::Fz1Usa,
        &[
            (0x00, 0xE59F_0020), // ldr r0, [pc, #32]
            (0x04, 0xE3A0_1C01), // mov r1, #0x100
            (0x08, 0xE580_1570), // str r1, [r0, #0x570]
            (0x0C, 0xE3A0_1004), // mov r1, #4
            (0x10, 0xE580_1574), // str r1, [r0, #0x574]
            (0x14, 0xE3A0_1C02), // mov r1, #0x200
            (0x18, 0xE580_1578), // str r1, [r0, #0x578]
            (0x1C, 0xE3A0_1902), // mov r1, #0x8000
            (0x20, 0xE580_1008), // str r1, [r0, #8]
            (0x24, 0xEAFF_FFFE), // b .
            (0x28, 0x0330_0000),
        ],
    );
    let clock = u64::from(system.tdo_timebase().dspp());
    run_to(&mut system, (1000 + LOAD_CLOCKS + 32 * BIT_CLOCKS) * clock);

    assert!(system.tdo_overlay_active());
    assert_eq!(system.tdo_peek_word(DST), 0);
    assert_eq!(dram_word(&system, DST), u32::MAX);
    assert_eq!(dram_word(&system, DST + 4), 0x8000_FFFF);
    assert_eq!(system.tdo_madam().peek_word(0x570), DST + 8);
    assert_eq!(system.tdo_madam().peek_word(0x578), SRC + 8);
    assert_eq!(system.tdo_peek_word(INT1) & 1, 1);
}

// The guest clears the previous completion, then programs a 200-byte
// descriptor on raster line 6 of each field.
const FIELD_DMA: &[(u32, u32)] = &[
    (0x00, 0xE59F_003C), // ldr r0, =MADAM
    (0x04, 0xE59F_203C), // ldr r2, =CLIO
    (0x08, 0xE592_3034), // wait: ldr r3, [r2, #0x34]
    (0x0C, 0xE3C3_3B02), // bic r3, r3, #0x800
    (0x10, 0xE353_0006), // cmp r3, #6
    (0x14, 0x1AFF_FFFB), // bne wait
    (0x18, 0xE3A0_1001), // mov r1, #1
    (0x1C, 0xE582_1064), // str r1, [r2, #0x64]
    (0x20, 0xE3A0_1C01), // mov r1, #DST
    (0x24, 0xE580_1570), // str r1, [r0, #0x570]
    (0x28, 0xE3A0_1C02), // mov r1, #SRC
    (0x2C, 0xE580_1578), // str r1, [r0, #0x578]
    (0x30, 0xE3A0_10C4), // mov r1, #0xc4
    (0x34, 0xE580_1574), // str r1, [r0, #0x574]
    (0x38, 0xE3A0_1902), // mov r1, #0x8000
    (0x3C, 0xE580_1008), // str r1, [r0, #8]
    (0x40, 0xEA00_0001), // b leave
    (0x44, 0x0330_0000),
    (0x48, 0x0340_0000),
    (0x4C, 0xE592_3034), // leave: ldr r3, [r2, #0x34]
    (0x50, 0xE3C3_3B02), // bic r3, r3, #0x800
    (0x54, 0xE353_0006), // cmp r3, #6
    (0x58, 0x0AFF_FFFB), // beq leave
    (0x5C, 0xEAFF_FFE9), // b wait
];

#[test]
fn full_live_arm_frames_complete_and_latch_fresh_pad_each_field() {
    const WORD_CLOCKS: u64 = 6_400;
    let mut system = boot_synthetic(TdoProfile::Fz1Usa, FIELD_DMA);
    let clock = u64::from(system.tdo_timebase().dspp());
    let line = u64::from(system.tdo_timebase().line());

    for (buttons, pad_word) in [(0, 0x8000_FFFF), (0x0D0F, 0x81FC_FFFF), (0, 0x8000_FFFF)] {
        let start = system.cut().edge;
        let field_end = system.next_tdo_field_cut().edge;
        assert!(system.tdo_set_pad(0, Some(buttons)));
        // Find Beat 0 by its Load edge. The guest arms on line 6.
        run_to(&mut system, start + 7 * line);
        let load = system.tdo_pbus().next_edge().unwrap();
        assert!(system.tdo_pbus().load_pending());
        assert_eq!(dram_word(&system, DST), u32::MAX);
        assert!(system.tdo_pbus().frame_open());
        let first = load - 12_500 * clock;
        let mut wire_end = load + WORD_CLOCKS * clock;
        let mut bus_wait = 0;
        for word in 1..50 {
            run_to(&mut system, wire_end);
            // The serial register empties first. A live ARM fetch can hold
            // RAM before the next two-B-tick PBUS grant takes effect.
            let effect = (0..64)
                .find_map(|step| {
                    run_to(&mut system, wire_end + step * clock);
                    system.tdo_madam().state().pbus_effect()
                })
                .expect("next PBUS grant");
            assert!(effect >= wire_end + 2 * clock);
            bus_wait += effect - wire_end;
            // Both cuts exclude this beat. Beat 0 already used four bytes.
            for cut in [effect - 1, effect] {
                run_to(&mut system, cut);
                assert_eq!(system.tdo_madam().pbus_len(), (49 - word) * 4);
                assert_ne!(system.tdo_madam().mctl() & mctl::PBUS_DMA, 0);
                assert!(system.tdo_pbus().frame_open());
                assert_eq!(system.tdo_peek_word(INT1) & 1, 0);
            }
            run_to(&mut system, effect + 1);
            let complete = word == 49;
            assert_eq!(
                system.tdo_madam().pbus_len(),
                if complete {
                    COLD_PBUS_LEN
                } else {
                    (48 - word) * 4
                }
            );
            assert_eq!(
                dram_word(&system, DST + word * 4),
                if word == 1 { pad_word } else { u32::MAX }
            );
            assert!(!system.tdo_pbus().load_pending());
            assert_eq!(system.tdo_madam().mctl() & mctl::PBUS_DMA == 0, complete);
            assert_eq!(system.tdo_pbus().frame_open(), !complete);
            assert_eq!(system.tdo_peek_word(INT1) & 1, u32::from(complete));
            wire_end = effect + WORD_CLOCKS * clock;
        }
        let complete = wire_end - WORD_CLOCKS * clock;
        assert_eq!(complete - first - bus_wait, 326_100 * clock); // 13.044 ms
        assert_eq!(wire_end - first - bus_wait, 332_500 * clock); // 13.300 ms
        run_to(&mut system, wire_end - 1);
        run_to(&mut system, wire_end);
        assert_eq!(system.tdo_pbus().bits_shifted(), 31);
        assert_eq!(system.tdo_pbus().next_edge(), Some(wire_end));
        run_to(&mut system, wire_end + 1);
        assert_eq!(system.tdo_pbus().next_edge(), None);
        assert!(wire_end < field_end);
        run_to(&mut system, field_end);
    }
}

#[test]
fn rearm_after_completion_waits_for_the_last_outgoing_bit() {
    let mut system = boot_synthetic(
        TdoProfile::Fz1Usa,
        &[
            (0x00, 0xE59F_0030), // ldr r0, =MADAM
            (0x04, 0xE59F_2030), // ldr r2, =CLIO
            (0x08, 0xE592_3060), // wait: ldr r3, [r2, #0x60]
            (0x0C, 0xE313_0001), // tst r3, #1
            (0x10, 0x0AFF_FFFC), // beq wait
            (0x14, 0xE3A0_1C01), // mov r1, #DST
            (0x18, 0xE580_1570), // str r1, [r0, #0x570]
            (0x1C, 0xE3A0_1C02), // mov r1, #SRC
            (0x20, 0xE580_1578), // str r1, [r0, #0x578]
            (0x24, 0xE3A0_1004), // mov r1, #4
            (0x28, 0xE580_1574), // str r1, [r0, #0x574]
            (0x2C, 0xE3A0_1902), // mov r1, #0x8000
            (0x30, 0xE580_1008), // str r1, [r0, #8]
            (0x34, 0xEAFF_FFFE), // b .
            (0x38, 0x0330_0000),
            (0x3C, 0x0340_0000),
        ],
    );
    assert!(system.tdo_set_pad(0, Some(1 << 5)));
    assert!(system.tdo_set_pad(7, Some(1 << 11)));
    // Seed the first descriptor. The guest observes its IRQ and re-arms.
    arm_dma(&mut system, 4);
    let clock = u64::from(system.tdo_timebase().dspp());
    let first_wire_end = (2 + LOAD_CLOCKS + 32 * BIT_CLOCKS) * clock;
    let strobe = (0..32 * BIT_CLOCKS)
        .find_map(|step| {
            let cut = first_wire_end + step * clock + 1;
            run_to(&mut system, cut);
            let board = &system.machine().bus.board;
            (board.in_flight_active
                && board.in_flight_addr == 0x0330_0008
                && board.in_flight_data == mctl::PBUS_DMA
                && board.in_flight_effect > cut)
                .then_some(board.in_flight_effect)
        })
        .expect("guest PLAYXEN write following PBUS completion");
    assert!(system.tdo_set_pad(0, Some(0x0D0F)));
    assert!(system.tdo_set_pad(7, None));

    let bits_left = 31 - u64::from(system.tdo_pbus().bits_shifted());
    let tail = system.tdo_pbus().next_edge().unwrap() + bits_left * BIT_CLOCKS * clock;
    assert!(strobe + 1 < tail - 1);
    for cut in [strobe - 1, strobe, strobe + 1] {
        run_to(&mut system, cut);
        assert_eq!(system.tdo_peek_word(INT1) & 1, 1);
        assert_eq!(system.tdo_madam().pbus_len(), 4);
        assert_eq!(system.tdo_madam().peek_word(0x578), SRC);
        assert_eq!(system.tdo_madam().state().pbus_requested(), cut > strobe);
        assert_eq!(system.tdo_madam().state().pbus_effect(), None);
        assert!(!system.tdo_pbus().frame_open());
        assert!(!system.tdo_pbus().load_pending());
    }
    for cut in [tail - 1, tail, tail + 1] {
        run_to(&mut system, cut);
        assert!(!system.tdo_pbus().frame_open());
        assert!(!system.tdo_pbus().load_pending());
        assert_eq!(system.tdo_madam().peek_word(0x570), DST);
        assert_eq!(
            system.tdo_pbus().peek_latched_packet(0).unwrap().2[..2],
            [0x90, 0]
        );
        assert_eq!(system.tdo_pbus().next_edge(), (cut <= tail).then_some(tail));
    }
    run_to(&mut system, tail + 64 * clock);
    assert!(system.tdo_pbus().load_pending());
    let load = system.tdo_pbus().next_edge().unwrap();
    for cut in [load - 1, load, load + 1] {
        run_to(&mut system, cut);
        let expected = if cut > load { [0x81, 0xFC] } else { [0x90, 0] };
        assert_eq!(
            system.tdo_pbus().peek_latched_packet(0).unwrap().2[..2],
            expected
        );
    }
    run_to(&mut system, load + (6_400 + 64) * clock);
    assert_eq!(dram_word(&system, DST + 4), 0x81FC_FFFF);
}

#[test]
fn live_arm_descriptor_rewrite_or_cancel_while_wire_is_active() {
    for (offset, register, value, cancelled) in [
        (0x574, 0xE580_2574, 3, false),
        (0x574, 0xE580_2574, u32::MAX, true),
        (0x008, 0xE580_2008, 0, true),
    ] {
        let mut system = boot_synthetic(
            TdoProfile::Fz1Usa,
            &[
                (0x00, 0xE59F_0028), // ldr r0, =MADAM
                (0x04, 0xE59F_2028), // ldr r2, =value
                (0x08, 0xE3A0_1008), // mov r1, #8
                (0x0C, 0xE580_1574), // str r1, [r0, #0x574]
                (0x10, 0xE3A0_1902), // mov r1, #0x8000
                (0x14, 0xE580_1008), // str r1, [r0, #8]
                (0x18, 0xE3A0_1C01), // mov r1, #DST
                (0x1C, 0xE281_1003), // add r1, r1, #3
                (0x20, 0xE580_1570), // str r1, [r0, #0x570]
                (0x24, 0xE580_1578), // str r1, [r0, #0x578]
                (0x28, register),    // str r2, [r0, #offset]
                (0x2C, 0xEAFF_FFFE), // b .
                (0x30, 0x0330_0000),
                (0x34, value),
            ],
        );
        let clock = u64::from(system.tdo_timebase().dspp());
        let strobe = (0..2000)
            .find_map(|step| {
                let cut = step * clock + 1;
                run_to(&mut system, cut);
                let board = &system.machine().bus.board;
                (board.in_flight_active
                    && board.in_flight_addr == 0x0330_0000 + offset
                    && board.in_flight_data == value
                    && board.in_flight_effect > cut)
                    .then_some(board.in_flight_effect)
            })
            .expect("live ARM rewrite");
        let load = system.tdo_pbus().next_edge().unwrap();
        let mut faults = TdoFaultProbe::default();
        for cut in [strobe - 1, strobe, strobe + 1] {
            run_faults_to(&mut system, cut, &mut faults);
            let mut found = faults.found().iter().map(|d| d.kind);
            let expected = (cut > strobe && !cancelled)
                .then_some(top_bus::guest::GuestDiagnosticKind::TdoPbusRewrite);
            assert_eq!(found.next(), expected);
            assert_eq!(found.next(), None);
            assert_eq!(system.tdo_pbus().next_edge(), Some(load));
            assert_eq!(system.tdo_pbus().frame_open(), cut <= strobe || !cancelled);
            assert_eq!(
                system.tdo_madam().state().pbus_requested(),
                cut <= strobe || !cancelled
            );
            assert_eq!(system.tdo_madam().peek_word(0x570), DST);
            assert_eq!(system.tdo_madam().peek_word(0x578), DST);
            assert_eq!(system.tdo_madam().state().pbus_effect(), None);
        }
        if cancelled {
            // Re-arm before the wire idles. The active word must finish first.
            arm_dma(&mut system, 4);
        }
        let tail = load + 6_400 * clock;
        for cut in [tail - 1, tail, tail + 1] {
            run_to(&mut system, cut);
            assert!(!system.tdo_pbus().load_pending());
            assert_eq!(dram_word(&system, DST), 0);
            assert_eq!(system.tdo_peek_word(INT1) & 1, 0);
        }
        run_to(&mut system, tail + 64 * clock);
        if cancelled {
            assert!(system.tdo_pbus().load_pending());
            assert_eq!(dram_word(&system, DST), u32::MAX);
            assert_eq!(system.tdo_peek_word(INT1) & 1, 0);
        } else {
            assert!(!system.tdo_pbus().load_pending());
            assert_eq!(dram_word(&system, DST), 0x8000_FFFF);
            assert_eq!(system.tdo_peek_word(INT1) & 1, 1);
        }
    }
}

#[test]
fn locked_arm_swap_excludes_pbus_until_the_write_releases_ram() {
    let mut system = boot_synthetic(
        TdoProfile::Fz1Usa,
        &[
            (0x00, 0xE59F_F000), // ldr pc, [pc]
            (0x08, 0x0300_0010),
            (0x10, 0xE3A0_0C01), // mov r0, #0x100
            (0x14, 0xE3A0_305A), // mov r3, #0x5a
            (0x18, 0xE100_2093), // swp r2, r3, [r0]
            (0x1C, 0xEAFF_FFFE), // b .
        ],
    );
    let clock = u64::from(system.tdo_timebase().dspp());
    let read_end = (0..1000)
        .find_map(|step| {
            run_to(&mut system, step * clock + 1);
            let board = &system.machine().bus.board;
            (board.in_flight_active && board.in_flight_kind == 6).then_some(board.in_flight_end)
        })
        .expect("locked ARM read grant");
    arm_dma(&mut system, 0);

    run_to(&mut system, read_end + 1);
    let board = &system.machine().bus.board;
    assert!(board.in_flight_active && board.in_flight_kind == 7);
    assert!(board.arm_swap_locked);
    assert_eq!(system.tdo_madam().state().pbus_effect(), None);
    let write_end = board.in_flight_end;

    run_to(&mut system, write_end + 1);
    assert_eq!(system.tdo_registers().r[2], 0);
    assert_eq!(dram_word(&system, DST), 0x5A);
    assert_eq!(
        system.tdo_madam().state().pbus_effect(),
        Some(write_end + 2 * clock)
    );
    run_to(&mut system, write_end + 2 * clock + 1);
    assert_eq!(dram_word(&system, DST), u32::MAX);
    assert_eq!(system.tdo_peek_word(INT1) & 1, 1);
}

#[test]
fn dma_writes_are_attributed_to_channel_eight_and_watched_once() {
    use alloc::vec::Vec;
    use core::convert::Infallible;
    use top_bus::{Apply, CycleKind, Event, Flow, Observer, ProbeEvent, SourceId};
    use top_time::Time;

    use crate::{Inspect, Rewind, RunOutcome, TableKind, tdo::PBUS_MASTER_ID};

    #[derive(Default)]
    struct Writes {
        applies: Vec<Apply>,
        watches: Vec<(u32, u32, u64)>,
    }

    impl Observer for Writes {
        type Reason = Infallible;
        const ENABLED: bool = true;

        fn event(&mut self, _: u8, _: &Event) {}

        fn apply(&mut self, _: u16, event: &Apply) {
            if event.source == SourceId::Master(PBUS_MASTER_ID) {
                self.applies.push(*event);
            }
        }

        fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
            if !Self::ENABLED {
                return Flow::Continue;
            }
            if let ProbeEvent::After {
                master: PBUS_MASTER_ID,
                addr,
                kind: CycleKind::Write,
                data,
                at,
                ..
            } = *event
            {
                self.watches.push((addr, data, at));
            }
            Flow::Continue
        }
    }

    impl Rewind for Writes {
        type Mark = (usize, usize);

        fn mark(&mut self) -> Self::Mark {
            (self.applies.len(), self.watches.len())
        }

        fn rewind(&mut self, &(applies, watches): &Self::Mark) {
            self.applies.truncate(applies);
            self.watches.truncate(watches);
        }
    }

    let mut system = chain_dma();
    let mut slot = system.slot();
    let mut observer = Inspect::trace(Writes::default(), TableKind::Exact);
    let clock = u64::from(system.tdo_timebase().dspp());
    let end = Time::tdo((LOAD_CLOCKS + 32 * BIT_CLOCKS + 200) * clock);
    assert_eq!(
        system.run_until(&mut observer, end, &mut slot),
        RunOutcome::Reached(end)
    );
    let [first, second] = observer.obs.applies.as_slice() else {
        panic!("one physical write per channel 8 beat");
    };
    assert_eq!((first.addr, first.written), (DST, u32::MAX));
    assert_eq!((second.addr, second.written), (DST + 4, 0x9000_8008));
    assert_eq!(
        observer.obs.watches,
        [
            (DST, u32::MAX, first.at.edge),
            (DST + 4, 0x9000_8008, second.at.edge)
        ]
    );
    let before = digest(&system);
    let _ = system.tdo_peek_word(INT1);
    let _ = system.tdo_peek_word(0x0330_0574);
    assert_eq!(digest(&system), before);

    let mut unobserved = chain_dma();
    run_to(&mut unobserved, end.edge);
    assert_eq!(digest(&unobserved), before);
}

mod devices;
