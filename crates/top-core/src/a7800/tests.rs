// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use core::num::NonZeroU64;

use top_6502::Direction;
use top_time::{A7800Timebase, Time};

use super::{
    A7800, A7800TimingProfile, BiosRole, BoardConfig, BusMaster, Config, FrameEnd, PowerOnError,
    RunError, Stop, System,
    board::Bios,
    decode::{Control, Decode, Target},
};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

fn config(region: A7800TimingProfile) -> Config {
    Config {
        cartridge: BoardConfig {
            region: match region {
                A7800TimingProfile::Ntsc => top_cart::a7800::Region::Ntsc,
                A7800TimingProfile::Pal => top_cart::a7800::Region::Pal,
            },
            ..BoardConfig::default()
        },
        ..Config::default()
    }
}

// Authored reset programs, with the reset vector pointing into the test BIOS.
pub(super) fn fixture(region: A7800TimingProfile, program: &[u8]) -> System<A7800> {
    configured(config(region), program)
}

pub(super) fn configured(config: Config, program: &[u8]) -> System<A7800> {
    let region = config.timing();
    let len = BiosRole::for_region(region).len();
    let mut image = vec![0xea; len];
    image[..program.len()].copy_from_slice(program);
    let [lo, hi] = (u16::MAX - u16::try_from(len - 1).unwrap()).to_le_bytes();
    image[len - 4..len - 2].copy_from_slice(&[lo, hi]);
    let payload = vec![0x5a; 0x8000];
    System::<A7800>::power_on(config, &payload, Bios::synthetic(&image), INSTANCE, None).unwrap()
}

fn run(machine: &mut System<A7800>, edge: u64) {
    machine
        .a7800_run_until_av(Time::a7800(edge), &mut ())
        .unwrap();
}

#[test]
fn decode_ranges_aliases_and_speeds() {
    let control = Control { bits: 2, writes: 1 };
    for (address, target, offset, slow) in [
        (0x0000, Target::Tia, 0, true),
        (0x031f, Target::Tia, 31, true),
        (0x0020, Target::Maria, 0, false),
        (0x033f, Target::Maria, 31, false),
        (0x0040, Target::Sram, 0x840, false),
        (0x20ff, Target::Sram, 0x8ff, false),
        (0x00ff, Target::Sram, 0x8ff, false),
        (0x0140, Target::Sram, 0x940, false),
        (0x21ff, Target::Sram, 0x9ff, false),
        (0x01ff, Target::Sram, 0x9ff, false),
        (0x0280, Target::Riot, 0x200, true),
        (0x03ff, Target::Riot, 0x27f, true),
        (0x0480, Target::Riot, 0, true),
        (0x05ff, Target::Riot, 0x7f, true),
        (0x1800, Target::Sram, 0, false),
        (0x1fff, Target::Sram, 0x7ff, false),
        (0x2000, Target::Sram, 0x800, false),
        (0x27ff, Target::Sram, 0xfff, false),
        (0xc000, Target::Bios, 0xc000, false),
        (0xffff, Target::Bios, 0xffff, false),
    ] {
        for master in [BusMaster::Sally, BusMaster::Maria] {
            let decode = Decode::new(control, address, master, true);
            assert_eq!(
                (decode.target, decode.address),
                (target, offset),
                "{address:04x}"
            );
            assert_eq!(decode.period(control), if slow { 132 } else { 88 });
        }
    }
    for address in [
        0x0240, 0x037f, 0x0400, 0x057f, 0x0600, 0x17ff, 0x2800, 0x3fff, 0x4000, 0xbfff,
    ] {
        assert_eq!(
            Decode::new(control, address, BusMaster::Sally, true).target,
            Target::Cart
        );
    }
    assert_eq!(
        Decode::new(control, 0xc000, BusMaster::Sally, false).target,
        Target::Cart
    );
    let cold = Control::default();
    for (address, target) in [
        (0x0040, Target::Tia),
        (0x0080, Target::Riot),
        (0x0480, Target::Riot),
        (0x1000, Target::Open),
        (0xc000, Target::Bios),
    ] {
        let decode = Decode::new(cold, address, BusMaster::Sally, true);
        assert_eq!(decode.target, target);
        assert_eq!(decode.period(cold), A7800Timebase::CPU_SLOW);
    }
}

#[test]
fn overlay_rom_and_open_bus_follow_latch() {
    for (region, base, ntsc_padding) in [
        (A7800TimingProfile::Ntsc, 0xf000, 0xff),
        (A7800TimingProfile::Pal, 0xc000, 0xa9),
    ] {
        let mut system = fixture(region, &[0xa9, 2, 0x85, 0x08]);
        for master in [BusMaster::Sally, BusMaster::Maria] {
            assert_eq!(system.a7800_peek(master, base), 0xa9);
            assert_eq!(system.a7800_peek(master, 0xc000), ntsc_padding);
        }
        run(&mut system, 1800);
        let m = &mut system.machine.sys;
        assert_eq!(m.bus.control.bits, 2);
        let cycle = Decode::new(m.bus.control, 0x031f, BusMaster::Sally, false);
        assert!(cycle.inptctrl);
        m.transfer(cycle, 0x031f, Direction::Write(0xf7), 1803);
        assert_eq!(m.bus.control.bits, 7);
        let cycle = Decode::new(m.bus.control, 0x0008, BusMaster::Sally, false);
        assert!(!cycle.inptctrl);
        m.transfer(cycle, 0x0008, Direction::Write(0xfd), 1814);
        assert_eq!(system.a7800_inptctrl(), 7);
        assert_eq!(system.a7800_peek(BusMaster::Sally, base), 0x5a);
        assert_eq!(system.a7800_peek(BusMaster::Sally, 0x2800), 0xfd);
        assert_eq!(system.a7800_peek(BusMaster::Maria, 0x001f), 0);
    }
}

#[test]
fn bios_resolution_requires_the_region_hash() {
    for region in [A7800TimingProfile::Ntsc, A7800TimingProfile::Pal] {
        let config = config(region);
        let role = BiosRole::for_region(region);
        assert!(matches!(System::a7800_power_on(config, &[], &[], INSTANCE),
            Err(PowerOnError::BiosMissing(actual)) if actual == role));
        let bad = vec![0; role.len()];
        assert!(
            matches!(System::a7800_power_on(config, &[], &[&bad], INSTANCE),
            Err(PowerOnError::BiosWrong(actual)) if actual == role)
        );
    }
}

#[test]
fn fallback_cuts_once_after_the_granted_effect() {
    let mut system = fixture(A7800TimingProfile::Ntsc, &[0xa9, 0xfd, 0x85, 8, 0xea]);
    // Seven reset cycles followed by immediate LDA and zero-page STA.
    let effect = 11 * 132 + 121;
    run(&mut system, effect);
    assert_eq!(system.a7800_inptctrl(), 0);
    let cut = Time::a7800(effect + 1);
    assert_eq!(
        system.a7800_run_until_av(Time::a7800(effect + 10_000), &mut ()),
        Err(RunError::Stopped {
            cut,
            reason: Stop::Atari2600Mode
        })
    );
    let receipt = system.a7800_boundary().unwrap();
    assert_eq!(
        (receipt.sequence, receipt.start, receipt.end, receipt.reason),
        (1, 0, cut.edge, FrameEnd::Atari2600HandOff)
    );
    assert!(!receipt.field_info(A7800TimingProfile::Ntsc).aligned);
    assert_eq!(system.a7800_inptctrl(), 13);
    assert_eq!(system.a7800_next_frame_cut(), None);
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    system.load(&mut slot).unwrap();
    assert_eq!(system.a7800_boundary(), Some(receipt));
}

#[test]
fn maria_field_is_free_running_when_disabled() {
    for region in [A7800TimingProfile::Ntsc, A7800TimingProfile::Pal] {
        let base_hi = if region == A7800TimingProfile::Ntsc {
            0xf0
        } else {
            0xc0
        };
        let mut system = fixture(region, &[0x4c, 0, base_hi]);
        let field = system.a7800_timebase().maria_field();
        run(&mut system, field - 1);
        assert_eq!(system.a7800_boundary(), None);
        run(&mut system, field);
        let receipt = system.a7800_boundary().unwrap();
        assert_eq!((receipt.reason, receipt.end), (FrameEnd::MariaField, field));
        assert_eq!(
            (
                system.a7800_maria().beam().line,
                system.a7800_maria().beam().dot
            ),
            (0, 0)
        );
        assert_eq!(system.a7800_inptctrl(), 0);
    }
}

#[test]
fn state_round_trips_on_both_sides_of_a_cpu_effect() {
    let program = [0xa9, 2, 0x85, 8, 0x4c, 4, 0xf0];
    for at in [11 * 132 + 120, 11 * 132 + 121, 11 * 132 + 122, 1915] {
        let mut system = fixture(A7800TimingProfile::Ntsc, &program);
        run(&mut system, at);
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let mut scratch = system.state_scratch();
        let mut checkpoint = vec![0; system.a7800_positional_len()];
        system.a7800_encode(&mut checkpoint, &mut scratch).unwrap();
        let mut tools = system.a7800_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let size = system.a7800_save_file(&mut file, &mut tools).unwrap();
        run(&mut system, at + 10_000);
        let mut expected = vec![0; checkpoint.len()];
        system.a7800_encode(&mut expected, &mut scratch).unwrap();

        system.load(&mut slot).unwrap();
        run(&mut system, at + 10_000);
        let mut actual = vec![0; expected.len()];
        system.a7800_encode(&mut actual, &mut scratch).unwrap();
        assert_eq!(actual, expected);

        system.a7800_decode(&checkpoint, &mut scratch).unwrap();
        run(&mut system, at + 10_000);
        system.a7800_encode(&mut actual, &mut scratch).unwrap();
        assert_eq!(actual, expected);

        system.a7800_load_file(&file[..size], &mut tools).unwrap();
        run(&mut system, at + 10_000);
        system.a7800_encode(&mut actual, &mut scratch).unwrap();
        assert_eq!(actual, expected);
    }
}

#[test]
#[ignore = "M-A78 general check: fill golden"]
fn flat_identity_golden() {
    let system = fixture(A7800TimingProfile::Ntsc, &[0x4c, 0, 0xf0]);
    panic!(
        "replace with identity assertions for schema {:016x} and fingerprint {:02x?}",
        system.a7800_schema_digest(),
        system.a7800_fingerprint()
    );
}

#[test]
fn bus_trace_switches_speed_on_the_next_grant_and_resolves_sram_aliases() {
    let program = [
        0xa9, 2, 0x85, 8, // LDA #2; STA INPTCTRL
        0xa9, 0x7b, 0x85, 0x40, // LDA #7B; STA 0040
        0xad, 0x40, 0x20, // LDA 2040
        0x8d, 0x80, 5, // STA 0580
        0xad, 0x80, 4, // LDA 0480
        0x4c, 0x11, 0xf0, // JMP F011
    ];
    let mut system = fixture(A7800TimingProfile::Ntsc, &program);
    let mut strobes = vec![];
    system
        .machine
        .sys
        .advance(
            0,
            4000,
            None,
            Some(&mut |event| {
                if let super::BoardEvent::CpuStrobe {
                    at, proposal, data, ..
                } = event
                {
                    strobes.push((at, proposal.pin_address, proposal.direction, data));
                }
                core::ops::ControlFlow::Continue(())
            }),
        )
        .unwrap();
    let latch = strobes
        .iter()
        .position(|&(_, addr, direction, _)| addr == 8 && matches!(direction, Direction::Write(2)))
        .unwrap();
    assert_eq!(strobes[latch], (11 * 132 + 121, 8, Direction::Write(2), 2));
    assert_eq!(strobes[latch + 1].0 - strobes[latch].0, 88);
    assert!(strobes.iter().any(|&(_, address, direction, read)| {
        address == 0x2040 && direction == Direction::Read && read == 0x7b
    }));
    assert!(strobes.iter().any(|&(_, address, direction, read)| {
        address == 0x0480 && direction == Direction::Read && read == 0x7b
    }));
}

#[test]
fn pad_and_pause_edges_precede_same_tick_input_strobes() {
    let mut system = fixture(
        A7800TimingProfile::Ntsc,
        &[0xa9, 0x02, 0x85, 0x08, 0xad, 0x80, 0x02, 0x4c, 7, 0xf0],
    );
    // The absolute read is the fourth cycle after the INPTCTRL write.
    let sample = 12 * 132 + 3 * 88 + 121;
    system
        .a7800_submit_input(
            Time::a7800(sample),
            super::Input::Pad {
                port: 0,
                buttons: 0x11,
            },
        )
        .unwrap();
    system
        .a7800_submit_input(Time::a7800(sample), super::Input::Pause { pressed: true })
        .unwrap();
    run(&mut system, sample);
    assert_eq!(system.a7800_peek(BusMaster::Sally, 0x0280), 0xff);
    run(&mut system, sample + 1);
    assert_eq!(system.a7800_peek(BusMaster::Sally, 0x0280), 0xef);
    assert_eq!(system.a7800_peek(BusMaster::Sally, 0x0282) & 8, 0);
    assert_eq!(system.a7800_peek(BusMaster::Sally, 0x000c) & 0x80, 0);
    assert_eq!(system.a7800_peek(BusMaster::Sally, 0x0009) & 0x80, 0x80);
    run(&mut system, sample + 12);
    assert_eq!(system.a7800_registers().a, 0xef);
}
