// SPDX-License-Identifier: MPL-2.0
use top_madam::{COLD_PBUS_LEN, mctl};
use top_state::{StateError, xxh64};
use top_time::{TdoStandard, TdoTimebase};

use super::{BIT_CLOCKS, LOAD_CLOCKS, Phase, TdoController, TdoPbusState, devices::pad_buttons};
use crate::{
    System,
    tdo::{
        Tdo, TdoProfile,
        tests::{boot_synthetic, file_bytes, positional_bytes, run_to},
    },
};

const NTSC: TdoTimebase = TdoTimebase::new(TdoStandard::Ntsc);
const LOOP: &[(u32, u32)] = &[(0, 0xEAFF_FFFE)];
const DST: u32 = 0x100;
const SRC: u32 = 0x200;
const INT1: u32 = 0x0340_0060;

#[test]
fn standard_pads_shift_msb_first_and_latch_at_load() {
    for (host, wire) in [
        (1 << 0, 0x0080),
        (1 << 1, 0x0100),
        (1 << 2, 0x0010),
        (1 << 3, 0x0020),
        (1 << 4, 0x0800),
        (1 << 5, 0x1000),
        (1 << 6, 0x0200),
        (1 << 7, 0x0400),
        (1 << 8, 0x0040),
        (1 << 9, 0x0000),
        (1 << 10, 0x0004),
        (1 << 11, 0x0008),
    ] {
        assert_eq!(pad_buttons(host), wire);
    }
    let mut link = TdoPbusState::power_on();
    assert!(link.set_controller(
        4,
        Some(TdoController::Pad {
            buttons: (1 << 0) | (1 << 10)
        }),
        NTSC
    ));
    assert!(!link.set_controller(8, None, NTSC));
    assert_eq!(link.exchange_word(0, 1, 0x6000_0000, false), u32::MAX);
    link.advance(LOAD_CLOCKS, 1);
    // Disconnect and change input after Load. The in-flight packets survive.
    assert!(link.set_controller(0, Some(TdoController::Pad { buttons: u16::MAX }), NTSC));
    assert!(link.set_controller(4, None, NTSC));
    for bit in 1..=32 {
        link.advance(LOAD_CLOCKS + bit * BIT_CLOCKS, 1);
        assert_eq!(u64::from(link.bits_shifted()), bit % 32);
    }
    let next = LOAD_CLOCKS + 32 * BIT_CLOCKS;
    assert_eq!(link.exchange_word(next, 1, 0x6000_0000, true), 0x8000_8084);
    for bit in 1..=32 {
        link.advance(next + bit * BIT_CLOCKS, 1);
    }
    let next = next + 32 * BIT_CLOCKS;
    assert_eq!(link.exchange_word(next, 1, 0, true), u32::MAX);
    link.advance(next + LOAD_CLOCKS, 1);
    assert_eq!(link.latched[0].packet[..2], [0x9F, 0xFC]);
    assert_eq!(link.output_command(0), Some(2));
    assert_eq!(link.output_command(4), None);
    assert!(link.validate(NTSC).is_ok());
}

#[test]
fn empty_chain_returns_pulled_up_bits() {
    let mut link = TdoPbusState::power_on();
    assert!(link.set_controller(0, None, NTSC));
    let _ = link.exchange_word(0, 1, 0, true);
    for _ in 0..33 {
        link.advance(link.next_edge().unwrap(), 1);
    }
    assert_eq!(link.next_edge(), None);
    assert_eq!(link.exchange_word(50_000, 1, 0, true), u32::MAX);
}

fn arm_dma(system: &mut System<Tdo>, count: u32) {
    let madam = &mut system.machine.sys.bus.madam;
    for (offset, value) in [
        (0x570, DST),
        (0x574, count),
        (0x578, SRC),
        (8, mctl::PBUS_DMA),
    ] {
        madam.write_word(offset, value);
    }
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
    let bus = &mut system.machine.sys.bus;
    assert!(bus.board.in_flight_active);
    let end = bus.board.in_flight_end;
    let tie = if grant_boundary {
        end
    } else {
        bus.board.in_flight_effect
    };
    // Place the last serial bit from an earlier frame at t-1, t or t+1.
    // Once it arrives, the newly armed descriptor can compete for RAM.
    bus.pbus.phase = Phase::Shift;
    bus.pbus.shifted = 31;
    bus.pbus.incoming_bit = 31;
    bus.pbus.next_edge = tie.checked_add_signed(i64::from(delta));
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
                assert!(split.machine.sys.bus.board.in_flight_active);
                assert_eq!(split.machine.sys.bus.board.in_flight_grant, arm_end);
                assert_eq!(split.tdo_madam().state().pbus_effect(), None);
            } else {
                run_to(&mut split, arm_end + 1);
                assert_eq!(
                    split.tdo_madam().state().pbus_effect(),
                    Some(arm_end + 2 * clock)
                );
                assert_eq!(
                    split.machine.sys.bus.board.arm_retry_at,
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
    broken.machine.sys.bus.pbus.shifted = 32;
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
            let board = &system.machine.sys.bus.board;
            (board.in_flight_active && board.in_flight_kind == 6).then_some(board.in_flight_end)
        })
        .expect("locked ARM read grant");
    arm_dma(&mut system, 0);

    run_to(&mut system, read_end + 1);
    let board = &system.machine.sys.bus.board;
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
