// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use core::num::NonZeroU64;

use top_6502::Direction;
use top_time::{A7800Timebase, Time};

use super::{
    A7800, A7800Ext, A7800StateExt, A7800TimingProfile, Bios, BiosRole, BoardConfig, BusMaster,
    Config, FrameEnd, Machine, PowerOnError, System,
    decode::{Control, Decode, Target},
    owner,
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
    sound_fixture(config(region), program, 0x8000)
}

pub(super) fn configured(config: Config, program: &[u8]) -> System<A7800> {
    sound_fixture(config, program, 0x8000)
}

fn sound_fixture(config: Config, program: &[u8], payload_len: usize) -> System<A7800> {
    let region = config.timing();
    let len = BiosRole::for_region(region).image_len();
    let mut image = vec![0xea; len];
    image[..program.len()].copy_from_slice(program);
    let [lo, hi] = (u16::MAX - u16::try_from(len - 1).unwrap()).to_le_bytes();
    image[len - 4..len - 2].copy_from_slice(&[lo, hi]);
    let payload = vec![0x5a; payload_len];
    A7800::power_on_with_bios(config, &payload, Bios::synthetic(&image), INSTANCE, None).unwrap()
}

/// Place the machine in an authored state at the current cut.
pub(super) fn tamper<T>(system: &mut System<A7800>, op: impl FnOnce(&mut Machine) -> T) -> T {
    let cut = system.cut();
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let value = op(pass.machine_mut());
    pass.commit(cut);
    value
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
        tamper(&mut system, |m| {
            assert_eq!(m.bus.control.bits, 2);
            let cycle = Decode::new(m.bus.control, 0x031f, BusMaster::Sally, false);
            assert!(cycle.inptctrl);
            m.transfer(cycle, 0x031f, Direction::Write(0xf7), 1803);
            assert_eq!(m.bus.control.bits, 7);
            let cycle = Decode::new(m.bus.control, 0x0008, BusMaster::Sally, false);
            assert!(!cycle.inptctrl);
            m.transfer(cycle, 0x0008, Direction::Write(0xfd), 1814);
        });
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
        let bad = vec![0; role.image_len()];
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
    assert_eq!(system.a7800_run_until(cut), Ok(cut));
    let receipt = system.a7800_boundary().unwrap();
    assert_eq!(
        (receipt.sequence, receipt.start, receipt.end, receipt.reason),
        (1, 0, cut.edge, FrameEnd::Atari2600HandOff)
    );
    assert!(!receipt.field_info(A7800TimingProfile::Ntsc).aligned);
    assert_eq!(system.a7800_inptctrl(), 13);
    assert!(system.a7800_next_frame_cut().is_some());
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    system.load(&mut slot).unwrap();
    let after = Time::a7800(effect + 10_000);
    assert_eq!(system.a7800_run_until(after), Ok(after));
    assert_eq!(system.a7800_boundary(), Some(receipt));
    system.load(&mut slot).unwrap();
    assert_eq!(system.a7800_boundary(), Some(receipt));
}

#[test]
fn compatibility_mapper_snoops_tia_writes_and_masks_cartridge_addresses() {
    // 3F's bank command is an A12-low transfer directed to the TIA as well.
    let mut cart = [0; 8192];
    for (value, bank) in (0..).zip(cart.chunks_exact_mut(2048)) {
        bank.fill(value);
    }
    let mut system = A7800::assemble(
        Config::default(),
        &cart,
        Bios::synthetic(&[0; 4096]),
        INSTANCE,
        None,
        None,
        None,
        None,
        Some(top_cart::A2600Scheme::ThreeF),
    )
    .unwrap();
    tamper(&mut system, |machine| {
        machine.bus.control = Control {
            bits: 13,
            writes: 2,
        };
        let mut proposal = machine.cpu.proposal().unwrap();
        proposal.pin_address = 0xc03f;
        proposal.direction = Direction::Write(2);
        let decode = Decode::new(
            machine.bus.control,
            proposal.pin_address,
            BusMaster::Sally,
            false,
        );
        assert_eq!(decode.target, Target::Tia);
        assert_eq!(decode.period(machine.bus.control), A7800Timebase::CPU_SLOW);
        machine.transfer_cpu(decode, proposal, 121);
    });
    for address in [0x1000, 0x7000, 0xf000] {
        assert_eq!(system.a7800_peek(BusMaster::Sally, address), 2);
    }
    assert_eq!(system.a7800_peek(BusMaster::Sally, 0xf800), 3);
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
fn flat_identity_golden() {
    let system = fixture(A7800TimingProfile::Ntsc, &[0x4c, 0, 0xf0]);
    assert_eq!(system.a7800_schema_digest(), 0xae4b_a118_dcb5_f165);
    assert_eq!(
        system.a7800_fingerprint(),
        [
            0x29, 0x95, 0x64, 0xc9, 0x2a, 0x50, 0x45, 0x24, 0x05, 0xee, 0x2c, 0x12, 0x53, 0x1c,
            0xdb, 0x92
        ]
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
    tamper(&mut system, |m| {
        m.advance(
            0,
            None,
            super::slots::Trace {
                target: 4000,
                guest: false,
                callback: Some(&mut |event, _| {
                    if let super::BoardEvent::CpuStrobe {
                        at, proposal, data, ..
                    } = event
                    {
                        strobes.push((at, proposal.pin_address, proposal.direction, data));
                    }
                    super::slots::TraceControl::Continue
                }),
            },
        )
    })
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

mod cartridge_sound {
    use super::*;
    use alloc::vec::Vec;
    use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
    use top_cart::a7800::{Irq, Pokey};

    const ENTER_7800: &[u8] = &[0xa9, 3, 0x85, 8];

    fn fitted(pokey: Pokey, irq: Irq, program: &[u8], region: A7800TimingProfile) -> System<A7800> {
        let mut config = config(region);
        config.cartridge.pokey = pokey;
        config.cartridge.irq = irq;
        let mut bios = ENTER_7800.to_vec();
        bios.extend_from_slice(program);
        sound_fixture(config, &bios, 0x8000)
    }

    fn write(system: &mut System<A7800>, address: u16, data: u8) {
        tamper(system, |m| {
            let decoded = Decode::new(m.bus.control, address, BusMaster::Sally, false);
            m.transfer(decoded, address, Direction::Write(data), 2000);
        });
    }

    #[test]
    fn music_driver_replays_pokey_and_tia_on_sally() {
        use top_music::{compiler, format, rom::a7800};

        let song = format::read_song(include_str!(
            "../../../top-music/tests/fixtures/a7800.topsong"
        ))
        .unwrap();
        let music = compiler::a7800::compile(&song, 0, compiler::Options::default()).unwrap();
        let stream = a7800::pack(&music.fields, music.loop_field, 0xf200).unwrap();
        // The fixture enters 7800 mode at $F000. Run the default replay at
        // $F100 with the stream at $F200 and inspect both chips after RTS.
        let mut program = vec![
            0xa2, 0xff, 0x9a, // Set the stack pointer.
            0xa9, 0, 0xa2, 0xf2, // Stream in A/X.
            0x20, 0, 0xf1, // JSR ts_init.
            0x20, 0x1d, 0xf1, // JSR ts_frame.
            0x4c, 0x11, 0xf0, // Idle at $F011.
        ];
        program.resize(0x100 - ENTER_7800.len(), 0xea);
        program.extend_from_slice(a7800::REPLAY);
        program.resize(0x200 - ENTER_7800.len(), 0xea);
        program.extend_from_slice(&stream);
        let mut system = fitted(
            Pokey::At0450,
            Irq::default(),
            &program,
            A7800TimingProfile::Ntsc,
        );
        run(&mut system, 100_000);
        let chip = system.a7800_pokey_debug()[0].unwrap();
        assert_eq!(chip.skctl, 3);
        assert_eq!(chip.audctl, 0x50);
        assert_eq!(chip.audf, [0xeb, 7, 0, 0]);
        assert_eq!(chip.audc, [0, 0xa8, 0, 0]);
        let voice = system.machine().bus.tia.audio.view().channels[0];
        assert_eq!((voice.control, voice.frequency, voice.volume), (12, 11, 12));
    }

    #[test]
    fn pokey_decode_and_mirrors_are_visible_to_both_bus_masters() {
        for (fit, base, mirror, index) in [
            (Pokey::At0440, 0x0440, 0x0440, 1),
            (Pokey::At0450, 0x0450, 0x0450, 0),
            (Pokey::At0800, 0x0800, 0x0ff0, 0),
            (Pokey::At4000, 0x4000, 0x7ff0, 0),
        ] {
            let mut system = fitted(
                fit,
                Irq::default(),
                &[0x4c, 4, 0xf0],
                A7800TimingProfile::Ntsc,
            );
            run(&mut system, 2000);
            for master in [BusMaster::Sally, BusMaster::Maria] {
                assert_eq!(system.a7800_peek(master, base + 14), 0xf7);
                assert_eq!(system.a7800_peek(master, mirror + 14), 0xf7);
            }
            write(&mut system, mirror + 1, 0x1b);
            let audio = system.a7800_cartridge_pokey_audio();
            assert_eq!(audio[index].unwrap().stems, [11, 0, 0, 0]);
            assert!(audio[1 - index].is_none());
        }
    }

    #[test]
    fn pokey_write_only_overlay_leaves_rom_visible_to_both_masters() {
        let config = config(A7800TimingProfile::Ntsc);
        let mut system = sound_fixture(config, &[0xa9, 3, 0x85, 8, 0x4c, 4, 0xf0], 0xc000);
        // CART2 will build the BankSet ROM. A 48 KiB flat ROM gives this
        // witness the same low-window overlap through the board's bus path.
        let overlay = BoardConfig {
            bankset: true,
            pokey: Pokey::At4000,
            ..config.cartridge
        };
        assert!(overlay.pokey_4000_write_only(2 * 0xc000));
        run(&mut system, 2000);
        tamper(&mut system, |m| {
            m.bus.sound = super::super::sound::ConnectorSound::new(overlay, 2 * 0xc000);
        });
        write(&mut system, 0x7ff1, 0x1b);
        assert_eq!(
            system.a7800_cartridge_pokey_audio()[0].unwrap().stems,
            [11, 0, 0, 0]
        );
        for master in [BusMaster::Sally, BusMaster::Maria] {
            assert_eq!(system.a7800_peek(master, 0x400e), 0x5a);
            assert_eq!(system.a7800_peek(master, 0x7ffe), 0x5a);
        }
    }

    fn half_clock(system: &System<A7800>) -> u64 {
        let state = system.machine().bus.sound.snapshot()[0].unwrap();
        let mut chip = top_pokey::Pokey::new();
        top_state::Stateful::load_scalars(&mut chip, &state);
        chip.half_clock()
    }

    #[test]
    fn pokey_keeps_both_half_clocks_in_halt_and_rdy_slots() {
        use super::super::{BoardEvent, CpuWait};
        use core::ops::ControlFlow;

        let fixture = || {
            let mut config = config(A7800TimingProfile::Ntsc);
            config.cartridge.pokey = Pokey::At0450;
            let mut system = sound_fixture(
                config,
                &[
                    0xa9, 2, 0x85, 8, 0x85, 8, // Open the two-write HALT gate.
                    0x85, 0x24, // MARIA WSYNC.
                    0x4c, 8, 0xf0,
                ],
                0x8000,
            );
            tamper(&mut system, |m| {
                m.maria.write_register(0x2c, 0x18);
                m.maria.write_register(0x30, 0);
                m.maria.write_register(0x3c, 0x40);
                assert!(m.bus.ram.write(0, &[0, 0x19, 0, 0, 0x19, 0]));
                assert!(m.bus.ram.write(0x100, &[0, 0]));
            });
            system
        };
        let mut probe = fixture();
        let (mut halt, mut rdy) = (None, None);
        probe
            .a7800_run_observed(
                Time::a7800(18 * A7800Timebase::MARIA_LINE),
                None,
                &mut |event| {
                    if let BoardEvent::CpuHold { at, end, wait, .. } = event {
                        let first = match wait {
                            CpuWait::Halt => &mut halt,
                            CpuWait::Rdy => &mut rdy,
                        };
                        first.get_or_insert((at, end));
                    }
                    ControlFlow::Continue(())
                },
            )
            .unwrap();
        for (grant, end) in [halt.unwrap(), rdy.unwrap()] {
            let mut system = fixture();
            run(&mut system, grant + (end - grant) / 2);
            let before = half_clock(&system);
            run(&mut system, grant + (end - grant) / 2 + 1);
            assert_eq!(half_clock(&system), before + 1);
            let mut slot = system.slot();
            system.save(&mut slot).unwrap();
            run(&mut system, end);
            assert_eq!(half_clock(&system), before + 2);
            system.load(&mut slot).unwrap();
            run(&mut system, end);
            assert_eq!(half_clock(&system), before + 2);
        }
    }

    #[test]
    fn pokey_uses_one_clock_per_slow_and_fast_slot() {
        let mut system = fitted(
            Pokey::At0450,
            Irq::default(),
            &[0x4c, 4, 0xf0],
            A7800TimingProfile::Ntsc,
        );
        let slow = A7800Timebase::CPU_SLOW;
        let fast = A7800Timebase::CPU_FAST;
        let master = A7800Timebase::MASTER_PERIOD;
        let switch = 12 * slow;
        for (edge, expected) in [
            (slow / 2, 0),
            (slow / 2 + 1, 1),
            (slow - master, 1),
            (slow - master + 1, 2),
            (switch + fast / 2, 24),
            (switch + fast / 2 + 1, 25),
            (switch + fast - master, 25),
            (switch + fast - master + 1, 26),
        ] {
            run(&mut system, edge);
            assert_eq!(half_clock(&system), expected);
        }
    }

    #[test]
    fn pokey_irqen_write_at_timer_completion_is_seen_before_sally_poll() {
        use super::super::BoardEvent;
        use core::ops::ControlFlow;

        // Enable IRQ at T+4 after STIMER. The next store is at T+8, on
        // the first fast timer pulse (POKEY quirk 4).
        for (register, asserted) in [(0x5e, false), (0x50, true)] {
            let mut system = fitted(
                Pokey::At0450,
                Irq {
                    pokey_1: true,
                    ..Irq::default()
                },
                &[
                    0x58, // CLI
                    0xa2, 0, // Acknowledge value for STX.
                    0xa9, 3, 0x8d, 0x5f, 4, // Start chip.
                    0xa9, 0x40, 0x8d, 0x58, 4, // Fast timer 1.
                    0xa9, 1, 0x8d, 0x59, 4, // STIMER.
                    0x8d, 0x5e, 4, // Enable timer IRQ.
                    0x8e, register, 4, // Acknowledge the pulse or leave it pending.
                    0x4c, 28, 0xf0,
                ],
                A7800TimingProfile::Ntsc,
            );
            let mut store = None;
            let mut sampled = None;
            system
                .a7800_run_observed(Time::a7800(5300), None, &mut |event| {
                    match event {
                        BoardEvent::CpuStrobe { at, proposal, .. }
                            if proposal.direction == Direction::Write(0)
                                && proposal.pin_address == (0x0400 | u16::from(register)) =>
                        {
                            store = Some(at);
                        }
                        BoardEvent::CpuSample { at, lines } if store == Some(at) => {
                            sampled = Some(lines.irq_low);
                        }
                        _ => {}
                    }
                    ControlFlow::Continue(())
                })
                .unwrap();
            assert_eq!(sampled, Some(asserted));
        }
    }

    #[test]
    fn pokey_irq_routes_are_independent_and_level_sensitive() {
        for routes in [
            Irq::default(),
            Irq {
                pokey_1: true,
                ..Irq::default()
            },
            Irq {
                pokey_2: true,
                ..Irq::default()
            },
            Irq {
                pokey_1: true,
                pokey_2: true,
                ym2151: false,
            },
        ] {
            let mut system = fitted(
                Pokey::Dual0440And0450,
                routes,
                &[0x4c, 4, 0xf0],
                A7800TimingProfile::Ntsc,
            );
            run(&mut system, 2000);
            for base in [0x0440, 0x0450] {
                write(&mut system, base + 15, 3); // Start POKEY.
                write(&mut system, base + 8, 0x40); // Timer 1 fast clock.
                write(&mut system, base + 14, 1); // Enable timer 1 IRQ.
                write(&mut system, base + 9, 0); // STIMER.
            }
            run(&mut system, 5000);
            for base in [0x0440, 0x0450] {
                assert_eq!(system.a7800_peek(BusMaster::Sally, base + 14) & 1, 0);
            }
            assert_eq!(
                system.machine().cartridge_irq_low(),
                routes.pokey_1 || routes.pokey_2
            );
            write(&mut system, 0x045e, 0);
            assert_eq!(system.a7800_peek(BusMaster::Sally, 0x045e) & 1, 1);
            assert_eq!(system.a7800_peek(BusMaster::Sally, 0x044e) & 1, 0);
            assert_eq!(system.machine().cartridge_irq_low(), routes.pokey_2);
            write(&mut system, 0x044e, 0);
            assert!(!system.machine().cartridge_irq_low());
        }
    }

    #[derive(Default)]
    struct Pcm(Vec<[i16; 2]>);

    impl FrameSink for Pcm {
        fn span(&mut self, _: Span, _: &[PixelCode]) {}

        fn pcm(&mut self, batch: PcmBatch<'_>) {
            assert_eq!(batch.rate, 48_000);
            assert_eq!(batch.first, self.0.len() as u64);
            self.0.extend_from_slice(batch.frames);
        }
    }

    fn pcm_stream(region: A7800TimingProfile) -> Vec<[i16; 2]> {
        let base_hi = if region == A7800TimingProfile::Ntsc {
            0xf0
        } else {
            0xc0
        };
        let mut system = fitted(
            Pokey::Dual0440And0450,
            Irq::default(),
            &[
                0xa9, 3, 0x8d, 0x5f, 4, // Start POKEY 1.
                0xa9, 0x44, 0x8d, 0x58, 4, // Timer 1 fast, filter by timer 3.
                0xa9, 0xaf, 0x8d, 0x51, 4, // Toggle channel 1, full volume.
                0xa9, 0, 0x8d, 0x59, 4, // STIMER.
                0xa9, 0x17, 0x8d, 0x41, 4, // POKEY 2 steady DAC.
                0xad, 0x80, 2, // Slow RIOT read in the loop.
                0x4c, 29, base_hi,
            ],
            region,
        );
        let mut pcm = Pcm::default();
        let checkpoint = Time::a7800(25_001);
        let end = Time::a7800(200_000);
        system.a7800_run_until_av(checkpoint, &mut pcm).unwrap();
        let split = pcm.0.len();
        let mut file_tools = system.a7800_file_tools().unwrap();
        let mut file = vec![0; file_tools.bound];
        let saved = system.a7800_save_file(&mut file, &mut file_tools).unwrap();
        system.a7800_run_until_av(end, &mut pcm).unwrap();
        system
            .a7800_load_file(&file[..saved], &mut file_tools)
            .unwrap();
        let mut replay = Pcm(pcm.0[..split].to_vec());
        system.a7800_run_until_av(end, &mut replay).unwrap();
        assert_eq!(pcm.0, replay.0);
        assert_eq!(pcm.0[0], [0; 2]);
        assert!(
            pcm.0
                .iter()
                .all(|frame| frame[0] == frame[1] && frame[0] >= 0)
        );
        assert!(pcm.0[split..].windows(2).any(|pair| pair[0] != pair[1]));
        pcm.0
    }

    fn pcm_digest(region: A7800TimingProfile) -> u64 {
        let bytes: Vec<u8> = pcm_stream(region)
            .iter()
            .flatten()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        top_state::xxh64(0, &bytes)
    }

    #[test]
    fn pokey_pcm_phase_and_restore_ntsc() {
        pcm_stream(A7800TimingProfile::Ntsc);
    }

    #[test]
    fn pokey_pcm_phase_and_restore_pal() {
        pcm_stream(A7800TimingProfile::Pal);
    }

    #[test]
    fn pokey_pcm_golden_ntsc() {
        assert_eq!(pcm_digest(A7800TimingProfile::Ntsc), 0x0ef1_1f19_261d_4feb);
    }

    #[test]
    fn pokey_pcm_golden_pal() {
        assert_eq!(pcm_digest(A7800TimingProfile::Pal), 0xfa33_f87b_ff1d_33c0);
    }
}

mod xm {
    use top_cart::a7800::{Controller, Expansion, Pokey};

    use super::*;
    use crate::a7800::HscMedia;

    fn boot(
        region: A7800TimingProfile,
        expansion: Expansion,
        media: HscMedia<'_>,
    ) -> System<A7800> {
        let mut config = config(region);
        config.cartridge.expansion = expansion;
        config.cartridge.controllers[1] = Controller::AtariVox;
        config.cartridge.pokey = Pokey::At0450;
        let hsc = crate::a7800::expansion::HighScore::with_sram(media).unwrap();
        let mut firmware = vec![0xea; BiosRole::for_region(region).image_len()];
        let length = firmware.len();
        firmware[..7].copy_from_slice(&[
            0xa9,
            3,
            0x85,
            8,
            0x4c,
            4,
            if length == 4096 { 0xf0 } else { 0xc0 },
        ]);
        firmware[length - 4..length - 2]
            .copy_from_slice(&(0u16.wrapping_sub(u16::try_from(length).unwrap())).to_le_bytes());
        let payload = vec![
            if expansion == Expansion::Xm {
                0x5a
            } else {
                0x6a
            };
            0x8000
        ];
        let mut system = A7800::assemble(
            config,
            &payload,
            Bios::synthetic(&firmware),
            INSTANCE,
            None,
            Some(hsc),
            None,
            None,
            None,
        )
        .unwrap();
        run(&mut system, 2000);
        system
    }

    fn write(system: &mut System<A7800>, address: u16, data: u8) {
        let at = system.cut().edge;
        tamper(system, |m| {
            let decoded = Decode::new(m.bus.control, address, BusMaster::Sally, false);
            m.transfer(decoded, address, Direction::Write(data), at);
        });
    }

    #[test]
    fn register_decode_and_ram_priority_follow_a7800() {
        let mut system = boot(A7800TimingProfile::Ntsc, Expansion::Xm, HscMedia::default());
        let cpu = BusMaster::Sally;
        let dma = BusMaster::Maria;
        for address in [
            0x0400, 0x044e, 0x045e, 0x0460, 0x0461, 0x0470, 0x0471, 0x0472, 0x0478, 0x047c, 0x047f,
            0x3000,
        ] {
            assert_eq!(system.a7800_peek(cpu, address), 0xff);
        }
        assert_eq!(system.a7800_peek(cpu, 0x8000), 0x5a);
        assert!(system.a7800_xm_ram_page(16).is_none());
        write(&mut system, 0x0451, 0x1b);
        assert_eq!(system.a7800_xm_pokey_audio().unwrap().stems, [0; 4]);

        write(&mut system, 0x0478, 0xef);
        write(&mut system, 0x047c, 0xfe);
        write(&mut system, 0x0470, 0xf0);
        write(&mut system, 0x0451, 0x1b);
        assert_eq!(system.a7800_peek(cpu, 0x0460), 0xff);
        assert_eq!(system.a7800_peek(cpu, 0x0461), 0);
        assert_eq!(system.a7800_xm_pokey_audio().unwrap().stems, [11, 0, 0, 0]);
        assert_eq!(
            system.a7800_cartridge_pokey_audio()[0].unwrap().stems,
            [0; 4]
        );

        write(&mut system, 0x4000, 0x11);
        write(&mut system, 0x6100, 0x22);
        assert_eq!(system.a7800_xm_ram_pages(cpu), Some([15, 14]));
        assert_eq!(system.a7800_xm_ram_pages(dma), Some([14, 15]));
        assert_eq!(system.a7800_peek(cpu, 0x4000), 0x11);
        assert_eq!(system.a7800_peek(dma, 0x4000), 0);
        assert_eq!(system.a7800_peek(dma, 0x6000), 0x11);
        write(&mut system, 0x0470, 0xf3);
        assert_eq!(system.a7800_peek(cpu, 0x6000), 0x22);
        write(&mut system, 0x6000, 0x33);
        assert_eq!(system.a7800_xm_ram_page(14).unwrap()[0], 0x33);
        assert_eq!(system.a7800_peek(cpu, 0x6000), 0x22);
        write(&mut system, 0x0472, 2);
        write(&mut system, 0x6100, 0x44);
        assert_eq!(system.a7800_peek(cpu, 0x6100), 0x22);

        write(&mut system, 0x0472, 1);
        write(&mut system, 0x8000, 0x66);
        write(&mut system, 0xf123, 0x77);
        assert_eq!(system.a7800_peek(dma, 0x8000), 0x66);
        assert_eq!(system.a7800_xm_ram_page(5).unwrap()[0x1123], 0x77);
        assert_eq!(system.a7800_peek(cpu, 0xf123), 0xea);
    }

    #[test]
    fn hsc_and_xm_share_sram_across_power_cycles() {
        let rom = [0x7b; 4096];
        let media = HscMedia {
            rom: Some(&rom),
            sram: None,
        };
        let mut hsc = boot(A7800TimingProfile::Ntsc, Expansion::HighScore, media);
        write(&mut hsc, 0x1000, 0x23);
        let mut xm = boot(
            A7800TimingProfile::Ntsc,
            Expansion::Xm,
            HscMedia {
                rom: media.rom,
                sram: hsc.a7800_hsc_sram(),
            },
        );
        let cpu = BusMaster::Sally;
        assert_eq!(xm.a7800_peek(cpu, 0x1000), 0x23);
        assert_eq!(xm.a7800_peek(cpu, 0x3000), 0xff);
        write(&mut xm, 0x0470, 0x28);
        assert_eq!(xm.a7800_peek(cpu, 0x3000), 0x7b);
        write(&mut xm, 0x4000, 0x55);
        write(&mut xm, 0x17ff, 0x24);
        let media = HscMedia {
            rom: None,
            sram: xm.a7800_hsc_sram(),
        };
        let fresh = boot(A7800TimingProfile::Ntsc, Expansion::Xm, media);
        assert_eq!(fresh.a7800_hsc_sram().unwrap()[2047], 0x24);
        assert_eq!(fresh.a7800_xm_ram_page(0).unwrap()[0], 0);
        let hsc = boot(
            A7800TimingProfile::Ntsc,
            Expansion::HighScore,
            HscMedia {
                rom: Some(&rom),
                ..media
            },
        );
        assert_eq!(hsc.a7800_peek(cpu, 0x17ff), 0x24);
    }

    #[test]
    fn crystal_phase_and_fm_timer_survive_a_file_cut_on_both_timebases() {
        for region in [A7800TimingProfile::Ntsc, A7800TimingProfile::Pal] {
            let mut system = boot(region, Expansion::Xm, HscMedia::default());
            assert!(system.a7800_eeprom().is_some());
            let hz = A7800Timebase::new(region).ticks_per_second();
            let elapsed = (system.cut().edge - 1) * 315_000_000 / (hz * 88);
            let edge = |n: u64| (n * hz * 88).div_ceil(315_000_000);
            assert_eq!(
                u64::from(system.a7800_xm_ym2151().unwrap().frame_phase()),
                elapsed % 64,
            );
            write(&mut system, 0x0470, 0x80);
            for (register, value) in [(0x10, 0xff), (0x11, 3), (0x14, 5)] {
                write(&mut system, 0x0460, register);
                write(&mut system, 0x0461, value);
            }
            write(&mut system, 0x0470, 0);
            let deadline = edge(elapsed + 64);
            run(&mut system, deadline);
            let mut tools = system.a7800_file_tools().unwrap();
            let mut file = vec![0; tools.bound];
            let size = system.a7800_save_file(&mut file, &mut tools).unwrap();
            assert_eq!(system.a7800_xm_ym2151().unwrap().read(1), 0);
            run(&mut system, deadline + 1);
            assert_eq!(system.a7800_peek(BusMaster::Sally, 0x0461), 0xff);
            assert_eq!(system.a7800_xm_ym2151().unwrap().read(1), 1);
            let expected = *system.a7800_xm_ym2151().unwrap();
            system.a7800_load_file(&file[..size], &mut tools).unwrap();
            run(&mut system, deadline + 1);
            assert_eq!(*system.a7800_xm_ym2151().unwrap(), expected);
            write(&mut system, 0x0470, 0x80);
            assert_eq!(system.a7800_peek(BusMaster::Sally, 0x0461), 1);
            assert!(!system.machine().cartridge_irq_low());
        }
    }
}
