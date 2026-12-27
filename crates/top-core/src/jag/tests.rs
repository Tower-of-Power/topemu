// SPDX-License-Identifier: MPL-2.0
use alloc::{string::String, vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{FrameSink, PixelCode, Span};
use top_bus::{Apply, CycleKind, Event, Flow, Observer, ProbeEvent};
use top_time::Time;

use super::{
    Board, BootError, Cartridge, CartridgeFormat, Console, Executable, Expansion, Firmware, Jag,
    OPEN_BOOT_SHA1, Profile, Sideload, SideloadError,
    board::Board as FittedBoard,
    bus::{Arbiter, Beat, Target, arbiter::Request},
    debug::{DebugEvent, Variant},
    device::Signals,
    firmware::Image,
    machine::{BLITTER, CPU, DSP, GPU, OP, REFRESH},
    open_boot,
};
use crate::{
    Exec, Inspect, Play, ProfiledPlay, Rewind, RunOutcome, System, TableKind,
    exec::{Composition, Execution},
    profile::{Hooks, Stage},
};

const SP: [u8; 4] = [0x00, 0x20, 0x00, 0x00];
const PC: [u8; 4] = [0x00, 0xe0, 0x01, 0x00];
const MAILBOX: usize = 0x1000;
const RESULT: [u8; 2] = [0x58, 0x07];

fn firmware(profile: Profile) -> Firmware {
    let mut rom = vec![0xff; 0x2_0000];
    rom[..4].copy_from_slice(&SP);
    rom[4..8].copy_from_slice(&PC);
    // MOVE.W #imm,(abs.l), followed by BRA.S to itself. All bytes authored
    // for this fixture. The mailbox is installed through the real CPU port.
    let code = [
        0x33, 0xfc, 0x00, 0x19, 0x00, 0xf0, 0x00, 0x00, // MEMCON1, ROMHI
        0x33, 0xfc, 0x10, 0x0c, 0x00, 0xf0, 0x00, 0x02, // MEMCON2, big endian/64-bit
        0x33, 0xfc, 0x00, 0x00, 0x00, 0xf0, 0x00, 0x28, // VMODE
        0x33, 0xfc, 0x58, 0x07, 0x00, 0x00, 0x10, 0x00, // result
        0x60, 0xfe,
    ];
    rom[0x100..0x100 + code.len()].copy_from_slice(&code);
    Firmware {
        profile,
        console: Image::new(&rom),
        wave: Image::new(&[0; 0x1000]),
        expansion: (profile.board == Board::Cd).then(|| Image::new(&vec![0xff; 0x4_0000])),
        console_class: Console::Open,
        expansion_class: Expansion::Retail,
        memory_track: None,
        cd_eeprom_seed: None,
    }
}

fn system(seed: u64) -> System<Jag> {
    System::jag_power_on(firmware(Profile::default()), None, seed, NonZeroU64::MIN).unwrap()
}

#[test]
fn play_dram_uses_the_same_rows_lanes_and_clock_costs_as_the_transfer_engine() {
    let mut system = system(0);
    let machine = &mut system.machine.sys;
    machine.board.state.overlay_done = true;
    for memcon1 in [0, 1, 0x61] {
        for memcon2 in [0, 0x421, 0x10ff] {
            for owner in [CPU, GPU, DSP, BLITTER, OP] {
                for (offset, width) in [(0, 8), (1, 1), (2, 2), (5, 4), (0x1234, 4)] {
                    for kind in [CycleKind::Read, CycleKind::Write] {
                        let addr = if memcon1 & 1 == 0 { 0xc0_0000 } else { 0 } + offset;
                        let mut reference = Arbiter::new(machine.bus.period);
                        reference.state.memcon1 = memcon1;
                        reference.state.memcon2 = memcon2;
                        let mut fast = Arbiter::new(machine.bus.period);
                        fast.restore_state(&reference.state);
                        let data = 0x1122_3344_5566_7788;
                        let req = Request {
                            owner,
                            kind,
                            addr,
                            width,
                            data,
                            byte_enable: u8::MAX,
                            ..Request::default()
                        };
                        let (_, _, cold) =
                            reference.play_transfer(req, &mut machine.board, 0, None);
                        let (expected, _, warm) =
                            reference.play_transfer(req, &mut machine.board, 0, None);
                        let first =
                            fast.play_dram(&mut machine.board, owner, kind, addr, width, data);
                        let second =
                            fast.play_dram(&mut machine.board, owner, kind, addr, width, data);
                        if let Some(first) = first {
                            assert_eq!(first, (expected, cold));
                            assert_eq!(second, Some((expected, warm)));
                            assert_eq!(fast.repeat_rows(0), reference.repeat_rows(0));
                        }
                    }
                }
            }
        }
    }
}
fn power_on_with_profile(
    firmware: Firmware,
    cartridge: Option<super::Cartridge>,
    execution: super::ExecutionProfile,
) -> System<Jag> {
    System::jag_power_on_with_options(
        firmware,
        cartridge,
        alloc::sync::Arc::from([]),
        0,
        NonZeroU64::MIN,
        super::JagOptions {
            execution,
            ..Default::default()
        },
    )
    .unwrap()
}

fn play_system() -> System<Jag> {
    power_on_with_profile(
        firmware(Profile::default()),
        None,
        super::ExecutionProfile::Play,
    )
}

fn file_image(sys: &System<Jag>) -> Vec<u8> {
    let mut tools = sys.jag_file_tools().unwrap();
    let mut bytes = vec![0; tools.bound];
    let len = sys.jag_save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(len);
    bytes
}

#[test]
fn exact_and_play_refuse_each_others_states() {
    use top_state::{StateError, file::Error};

    let mut exact = system(0);
    let mut play = play_system();
    let (exact_fingerprint, exact_epoch, exact_schema) = exact.jag_state_identity();
    let (play_fingerprint, play_epoch, play_schema) = play.jag_state_identity();
    assert_ne!(play_fingerprint, exact_fingerprint);
    assert_eq!(exact_epoch, super::BEHAVIOUR_EPOCH);
    assert_eq!(play_epoch, super::PLAY_BEHAVIOUR_EPOCH);
    assert_eq!(play_schema, exact_schema);
    let period = exact.jag_timebase().system_period().get();
    run(&mut exact, &mut Play, 79 * period + 1);
    run(&mut play, &mut Play, 128 * period);
    let exact_pos = position(&exact);
    let play_pos = position(&play);
    let exact_file = file_image(&exact);
    let play_file = file_image(&play);

    for (sys, foreign_file, foreign_pos, original, required) in [
        (
            &mut exact,
            &play_file,
            &play_pos,
            &exact_pos,
            super::STATE_REQUIRES_PLAY,
        ),
        (
            &mut play,
            &exact_file,
            &exact_pos,
            &play_pos,
            super::STATE_REQUIRES_EXACT,
        ),
    ] {
        let mut tools = sys.jag_file_tools().unwrap();
        assert_eq!(
            sys.jag_load_file(foreign_file, &mut tools),
            Err(Error::Scalar(StateError::IncompatibleOption(required)))
        );
        let mut damaged = foreign_file.clone();
        *damaged.last_mut().unwrap() ^= 1;
        assert!(matches!(
            sys.jag_load_file(&damaged, &mut tools),
            Err(Error::Checksum(_))
        ));
        assert_eq!(
            sys.jag_decode(foreign_pos, &mut sys.state_scratch()),
            Err(StateError::Layout)
        );
        assert_eq!(&position(sys), original);
    }
}

#[test]
fn play_names_exact_for_an_earlier_exact_file() {
    let file = super::state::file_at_epoch(system(0), 17);
    let mut play = play_system();
    let mut tools = play.jag_file_tools().unwrap();
    let initial = position(&play);
    assert_eq!(
        play.jag_load_file(&file, &mut tools),
        Err(top_state::file::Error::Scalar(
            top_state::StateError::IncompatibleOption(super::STATE_REQUIRES_EXACT),
        )),
    );
    assert_eq!(position(&play), initial);
}

#[test]
fn legacy_play_file_names_the_older_build_in_both_profiles() {
    let file = super::state::file_at_epoch(play_system(), 19);
    let check = |sys: &mut System<Jag>| {
        let mut tools = sys.jag_file_tools().unwrap();
        let initial = position(sys);
        assert_eq!(
            sys.jag_load_file(&file, &mut tools),
            Err(top_state::file::Error::Scalar(
                top_state::StateError::IncompatibleOption(super::STATE_REQUIRES_OLDER_PLAY),
            )),
        );
        assert_eq!(position(sys), initial);
    };
    check(&mut system(0));
    check(&mut play_system());
}

#[test]
fn file_profile_refusal_requires_a_verified_jaguar_identity() {
    use top_state::file::Error;

    let mut exact = system(0);
    let initial = position(&exact);
    let mut bytes = file_image(&exact);
    let mut tools = exact.jag_file_tools().unwrap();
    // Alter only the epoch in the envelope. The identity chunk still
    // describes the original Exact file.
    bytes[6..10].copy_from_slice(&super::PLAY_BEHAVIOUR_EPOCH.to_be_bytes());
    assert_eq!(
        exact.jag_load_file(&bytes, &mut tools),
        Err(Error::Malformed)
    );
    bytes[6..10].copy_from_slice(&(super::PLAY_BEHAVIOUR_EPOCH + 1).to_be_bytes());
    assert_eq!(exact.jag_load_file(&bytes, &mut tools), Err(Error::Newer));
    assert_eq!(position(&exact), initial);
}

#[test]
fn play_rejects_an_observed_core_run_without_advancing() {
    let mut sys = play_system();
    let before = position(&sys);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let period = sys.jag_timebase().system_period().get();
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_until(&mut trace, Time::jag(64 * period), &mut slot),
        RunOutcome::InvalidPolicy
    );
    let mut capture = DebugCapture::default();
    assert_eq!(
        sys.jag_run_debug_until_av(
            Time::jag(64 * period),
            &mut slot,
            &mut capture,
            &mut (),
            &mut ()
        ),
        Err(top_state::StateError::IncompatibleOption(
            super::STATE_REQUIRES_EXACT
        ))
    );
    assert!(capture.retained.is_empty());
    assert!(trace.obs.0.is_empty());
    assert_eq!(position(&sys), before);
}

#[test]
fn play_turns_are_guest_anchored_across_cuts_and_file_restore() {
    let mut direct = play_system();
    let period = direct.jag_timebase().system_period().get();
    let advance = |sys: &mut System<Jag>, clocks: u64| {
        let mut slot = sys.slot();
        let requested = Time::jag(clocks * period + 7);
        let turn = Time::jag(requested.edge.div_ceil(64 * period) * 64 * period);
        assert_eq!(sys.jag_turn_cut(requested), Some(turn));
        assert_eq!(
            sys.run_until(&mut Play, requested, &mut slot),
            RunOutcome::Reached(turn)
        );
    };

    let power_on = file_image(&direct);
    advance(&mut direct, 2047);
    assert_eq!(direct.jag_dram()[MAILBOX..MAILBOX + 2], RESULT);

    let mut split = play_system();
    let mut tools = split.jag_file_tools().unwrap();
    split.jag_load_file(&power_on, &mut tools).unwrap();
    assert_eq!(file_image(&split), power_on);
    for clocks in [95, 155, 267, 1111] {
        advance(&mut split, clocks);
    }
    let at_cut = file_image(&split);
    let mut restored = play_system();
    restored.jag_load_file(&at_cut, &mut tools).unwrap();
    assert_eq!(position(&restored), position(&split));
    advance(&mut split, 2047);
    advance(&mut restored, 2047);
    let expected = file_image(&direct);
    assert_eq!(file_image(&split), expected);
    assert_eq!(file_image(&restored), expected);
}

#[test]
fn explicit_stock_keeps_jaguar_state_and_execution_identity() {
    let mut implicit = system(7);
    let mut explicit = System::jag_power_on_with_options(
        firmware(Profile::default()),
        None,
        alloc::sync::Arc::from([]),
        7,
        NonZeroU64::MIN,
        super::JagOptions::default(),
    )
    .unwrap();
    let at = 4096 * implicit.jag_timebase().system_period().get();
    run(&mut implicit, &mut Play, at);
    run(&mut explicit, &mut Play, at);
    assert_eq!(implicit.jag_state_identity(), explicit.jag_state_identity());
    let (mut scratch, mut cache) = implicit.hash_tools();
    let expected = implicit.state_hash(&mut scratch, &mut cache).unwrap();
    let (mut scratch, mut cache) = explicit.hash_tools();
    assert_eq!(
        explicit.state_hash(&mut scratch, &mut cache).unwrap(),
        expected
    );
}

#[test]
fn scaled_console_uses_one_grid_and_preserves_physical_rates() {
    for region in [super::JagStandard::Ntsc, super::JagStandard::Pal] {
        let profile = Profile {
            region,
            ..Profile::default()
        };
        let mut fast = System::jag_power_on_with_options(
            firmware(profile),
            None,
            alloc::sync::Arc::from([]),
            0,
            NonZeroU64::MIN,
            super::JagOptions {
                clock_scale: super::ClockScale::FiveFour,
                ..Default::default()
            },
        )
        .unwrap();
        let stock = System::jag_power_on(firmware(profile), None, 0, NonZeroU64::MIN).unwrap();
        let actual = fast.jag_timebase();
        let native = stock.jag_timebase();
        assert_eq!(
            actual.system_period().get() * 5,
            native.system_period().get() * 4
        );
        assert_eq!(actual.m68000_period() * 5, native.m68000_period() * 4);
        assert_eq!(actual.audio_48k_period(), native.audio_48k_period());
        assert_eq!(actual.sector_period(true), native.sector_period(true));
        assert_eq!(
            actual.external_half_period(false),
            native.external_half_period(false)
        );
        run(&mut fast, &mut Play, 4096 * actual.system_period().get());
        assert_eq!(&fast.jag_dram()[MAILBOX..MAILBOX + 2], &RESULT);
        let mut tools = fast.jag_file_tools().unwrap();
        let mut image = vec![0; tools.bound];
        let len = fast.jag_save_file(&mut image, &mut tools).unwrap();
        fast.jag_load_file(&image[..len], &mut tools).unwrap();
    }
}

#[test]
fn idle_branch_skip_is_observable_and_rechecks_after_reset() {
    for enabled in [false, true] {
        let mut sys = System::jag_power_on_with_options(
            firmware(Profile::default()),
            None,
            alloc::sync::Arc::from([]),
            0,
            NonZeroU64::MIN,
            super::JagOptions {
                idle_loop_skip: enabled,
                ..Default::default()
            },
        )
        .unwrap();
        let period = sys.jag_timebase().system_period().get();
        let reset = 2048 * period;
        assert!(sys.jag_schedule_reset(Time::jag(reset)));
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sys, &mut trace, 2 * reset);
        let skips: Vec<_> = trace
            .obs
            .0
            .iter()
            .filter_map(|&(master, event)| match event {
                Event::HardwareHypothesis {
                    id: top_bus::HackId::JagIdleLoopSkip,
                    at,
                } if master == CPU => Some(at),
                _ => None,
            })
            .collect();
        if enabled {
            assert!(skips.iter().any(|&at| at < reset));
            assert!(skips.iter().any(|&at| at > reset));
            assert!(!skips.contains(&reset));
        } else {
            assert!(skips.is_empty());
        }
        assert_eq!(&sys.jag_dram()[MAILBOX..MAILBOX + 2], &RESULT);
    }
}

#[derive(Default)]
struct Trace(Vec<(u8, Event)>);

impl Observer for Trace {
    const ENABLED: bool = true;
    type Reason = core::convert::Infallible;
    fn event(&mut self, master: u8, event: &Event) {
        self.0.push((master, *event));
    }
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Rewind for Trace {
    type Mark = usize;
    fn mark(&mut self) -> usize {
        self.0.len()
    }
    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

fn run<X: Exec>(sys: &mut System<Jag>, exec: &mut X, at: u64)
where
    X::Obs: Rewind,
{
    let mut recovery = sys.slot();
    let cut = Time::jag(at);
    assert!(matches!(sys.run_until(exec, cut, &mut recovery), RunOutcome::Reached(t) if t == cut));
}

/// An authored ABS file: MOVE.W #$1234,($2000).l then BRA.S to itself.
fn upload() -> Vec<u8> {
    let code = [0x33, 0xfc, 0x12, 0x34, 0x00, 0x00, 0x20, 0x00, 0x60, 0xfe];
    let mut file = vec![0; 0x24];
    file[..2].copy_from_slice(&[0x60, 0x1b]);
    file[0x02..0x06].copy_from_slice(&(u32::try_from(code.len()).unwrap()).to_be_bytes());
    file[0x0a..0x0e].copy_from_slice(&4_u32.to_be_bytes());
    file[0x16..0x1a].copy_from_slice(&0x4000_u32.to_be_bytes());
    file.extend_from_slice(&code);
    file
}

fn sideload_system(ready_pc: u32) -> System<Jag> {
    let firmware = firmware(Profile::default());
    let executable = Executable::parse(&upload()).unwrap();
    let sideload = Sideload::new(&firmware, executable, ready_pc).unwrap();
    System::jag_power_on_sideload(
        firmware,
        sideload,
        0,
        NonZeroU64::MIN,
        super::JagOptions::default(),
    )
    .unwrap()
}

#[test]
fn sideload_runs_after_the_boot_rom_and_restores_exactly() {
    // The fixture ROM's closing BRA.S is its ready boundary.
    let ready_pc = 0x00e0_0120;
    let mut dense = sideload_system(ready_pc);
    let s = dense.jag_timebase().system_period().get();
    let end = 640 * s;
    run(&mut dense, &mut Play, end);
    assert!(dense.jag_sideload_applied());
    assert_eq!(&dense.jag_dram()[MAILBOX..MAILBOX + 2], &RESULT);
    assert_eq!(&dense.jag_dram()[0x2000..0x2002], &[0x12, 0x34]);
    assert_eq!(&dense.jag_dram()[0x400a..0x400e], &[0; 4]);

    for split in [100 * s - 1, 200 * s, 300 * s + 1] {
        let mut sliced = sideload_system(ready_pc);
        let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sliced, &mut exact, split);
        let mut slot = sliced.slot();
        sliced.save(&mut slot).unwrap();
        run(&mut sliced, &mut exact, end);
        assert_eq!(position(&sliced), position(&dense));
        sliced.load(&mut slot).unwrap();
        run(&mut sliced, &mut Play, end);
        assert_eq!(position(&sliced), position(&dense));
    }

    // Same ROM without the launch option stays in the ROM.
    let mut plain = system(0);
    run(&mut plain, &mut Play, end);
    assert!(!plain.jag_sideload_applied());
    assert_eq!(&plain.jag_dram()[0x2000..0x2002], &[0, 0]);
    assert_ne!(plain.jag_state_identity().0, dense.jag_state_identity().0);
}

/// The program of `upload`, without its container, in the 512 KiB form that
/// leaves the boot header out.
fn headerless_upload() -> Vec<u8> {
    let mut image = vec![0xff; 0x8_0000 - 0x2000];
    image[..10].copy_from_slice(&upload()[0x24..]);
    image
}

fn headerless_system_with(execution: super::ExecutionProfile) -> System<Jag> {
    let firmware = firmware(Profile::default());
    let executable = Executable::headerless(&headerless_upload()).unwrap();
    let sideload = Sideload::new(&firmware, executable, 0x00e0_0120).unwrap();
    System::jag_power_on_sideload(
        firmware,
        sideload,
        0,
        NonZeroU64::MIN,
        super::JagOptions {
            execution,
            ..Default::default()
        },
    )
    .unwrap()
}

fn headerless_system() -> System<Jag> {
    headerless_system_with(super::ExecutionProfile::Exact)
}

#[test]
fn an_upload_in_the_window_starts_again_after_a_reset() {
    use super::{ExecutionProfile, SaveKind};

    for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
        let mut sys = headerless_system_with(execution);
        let mut saved = vec![0; 128];
        saved[..2].copy_from_slice(&[0xbe, 0xef]);
        assert!(sys.jag_seed_save(SaveKind::Cartridge, &saved));
        let s = sys.jag_timebase().system_period().get();
        let cut = |sys: &System<Jag>, ticks: u64| sys.jag_turn_cut(Time::jag(ticks * s)).unwrap();

        let end = cut(&sys, 2000).edge;
        run(&mut sys, &mut Play, end);
        assert!(sys.jag_sideload_applied());
        assert_eq!(&sys.jag_dram()[0x2000..0x2002], &[0x12, 0x34]);

        let reset = cut(&sys, 2100);
        assert!(sys.jag_schedule_reset(reset));
        let end = cut(&sys, 2120).edge;
        run(&mut sys, &mut Play, end);
        assert!(!sys.jag_sideload_applied(), "the boot ROM runs first");
        let end = cut(&sys, 4100).edge;
        run(&mut sys, &mut Play, end);
        assert!(sys.jag_sideload_applied());
        let save = sys.jag_save_image(SaveKind::Cartridge).unwrap();
        assert_eq!(save.bytes, saved);
    }
}

#[test]
fn a_headerless_image_runs_from_the_cartridge_window_and_keeps_an_eeprom() {
    let mut dense = headerless_system();
    let s = dense.jag_timebase().system_period().get();
    let end = 2000 * s;
    run(&mut dense, &mut Play, end);
    assert!(dense.jag_sideload_applied());
    assert_eq!(&dense.jag_dram()[0x2000..0x2002], &[0x12, 0x34]);
    let save = dense.jag_save_image(super::SaveKind::Cartridge).unwrap();
    assert_eq!(save.bytes.len(), 128);

    // The upload is not in DRAM: only its result and the ROM's mailbox are.
    let mut plain = system(0);
    run(&mut plain, &mut Play, end);
    let mut expected = plain.jag_dram().to_vec();
    expected[0x2000..0x2002].copy_from_slice(&[0x12, 0x34]);
    assert_eq!(dense.jag_dram(), expected);

    let split = 300 * s + 1;
    let mut sliced = headerless_system();
    run(&mut sliced, &mut Play, split);
    let mut slot = sliced.slot();
    sliced.save(&mut slot).unwrap();
    run(&mut sliced, &mut Play, end);
    sliced.load(&mut slot).unwrap();
    run(&mut sliced, &mut Play, end);
    assert_eq!(position(&sliced), position(&dense));

    // A cartridge with the very bytes the upload was fitted as is another
    // machine, and neither takes the other's state.
    let mut whole = vec![0xff; 0x2000];
    whole.extend_from_slice(&headerless_upload());
    let mut cartridge = System::jag_power_on(
        firmware(Profile::default()),
        Some(&whole),
        0,
        NonZeroU64::MIN,
    )
    .unwrap();
    run(&mut cartridge, &mut Play, end);
    assert_ne!(
        cartridge.jag_state_identity().0,
        dense.jag_state_identity().0
    );
    let (upload_file, cartridge_file) = (file_image(&dense), file_image(&cartridge));
    for (sys, foreign) in [
        (&mut dense, &cartridge_file),
        (&mut cartridge, &upload_file),
    ] {
        let before = position(sys);
        let mut tools = sys.jag_file_tools().unwrap();
        assert!(sys.jag_load_file(foreign, &mut tools).is_err());
        assert_eq!(position(sys), before);
    }
}

/// Code that starts the board's USB controller, passes a word through its RAM,
/// programs a word of flash and starts an erase.
fn skunkboard_system(execution: super::ExecutionProfile) -> System<Jag> {
    fn store(code: &mut Vec<u8>, writes: &[(u32, u16)]) {
        for (addr, value) in writes {
            code.extend_from_slice(&[0x33, 0xfc]);
            code.extend_from_slice(&value.to_be_bytes());
            code.extend_from_slice(&addr.to_be_bytes());
        }
    }

    let mut code = Vec::new();
    store(
        &mut code,
        &[
            (0x00f0_0000, 0x001b), // ROMHI and a 16-bit cartridge
            (0x00f0_0002, 0x100c),
            (0x00c0_0000, 0x7bad),
            (0x00c0_0000, 0x4004),
            (0x00c0_0000, 0x1800),
            (0x0080_0000, 0x5807),
            (0x00c0_0000, 0x4000),
            (0x00c0_0000, 0x1800),
            (0x0080_036a, 0x9098),
            (0x0080_1c94, 0xc501),
            (0x0080_036a, 0x8088),
            (0x0080_4000, 0x1234),
        ],
    );
    // Longer than the time to program a word.
    code.extend_from_slice(&[0x4e, 0x71].repeat(64));
    for (from, to) in [(0x00c0_0000_u32, 0x1000_u32), (0x0080_4000, 0x1002)] {
        code.extend_from_slice(&[0x33, 0xf9]);
        code.extend_from_slice(&from.to_be_bytes());
        code.extend_from_slice(&to.to_be_bytes());
    }
    store(
        &mut code,
        &[
            (0x0080_036a, 0x9098),
            (0x0080_1c94, 0xc501),
            (0x0080_036a, 0x8008),
            (0x0080_036a, 0x9098),
            (0x0080_1c94, 0xc501),
            (0x0080_8000, 0x8480),
        ],
    );
    code.extend_from_slice(&[0x60, 0xfe]);

    let mut firmware = firmware(Profile::default());
    let mut rom = firmware.console.bytes.to_vec();
    rom[0x100..0x100 + code.len()].copy_from_slice(&code);
    firmware.console = Image::new(&rom);
    let board = super::Cartridge::skunkboard(&[0; 0x2000]).unwrap();
    power_on_with_profile(firmware, Some(board), execution)
}

#[test]
fn a_skunkboard_answers_the_window_and_keeps_its_flash() {
    use super::{ExecutionProfile, SaveKind};

    for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
        let mut dense = skunkboard_system(execution);
        let s = dense.jag_timebase().system_period().get();
        let split = dense.jag_turn_cut(Time::jag(3000 * s)).unwrap().edge;
        let end = dense.jag_turn_cut(Time::jag(20_000 * s)).unwrap().edge;
        run(&mut dense, &mut Play, end);
        assert_eq!(&dense.jag_dram()[0x1000..0x1004], &[0x58, 0x07, 0x12, 0x34]);
        let save = dense.jag_save_image(SaveKind::Cartridge).unwrap();
        assert_eq!((save.bytes.len(), save.generation), (0x80_0000, 1));
        assert_eq!(save.bytes[0x4000..0x4004], [0x12, 0x34, 0xff, 0xff]);
        // The erase runs for 0.4 seconds.
        let board = dense.machine.sys.board.cart.skunkboard.as_ref().unwrap();
        assert!(board.deadline().is_some_and(|due| due > end));

        // Before and after the split the board is in different steps.
        let mut sliced = skunkboard_system(execution);
        run(&mut sliced, &mut Play, split);
        let mut slot = sliced.slot();
        sliced.save(&mut slot).unwrap();
        run(&mut sliced, &mut Play, end);
        sliced.load(&mut slot).unwrap();
        run(&mut sliced, &mut Play, end);
        assert_eq!(position(&sliced), position(&dense));

        // A File in the middle of the erase, into a machine at power-on.
        let file = file_image(&dense);
        let mut fresh = skunkboard_system(execution);
        let mut tools = fresh.jag_file_tools().unwrap();
        fresh.jag_load_file(&file, &mut tools).unwrap();
        assert_eq!(position(&fresh), position(&dense));
    }
}

#[test]
fn a_skunkboard_is_another_machine_and_starts_from_its_saved_flash() {
    let mut firmware = firmware(Profile::default());
    let image = [0; 0x2000];
    let plain = System::jag_power_on(firmware.clone(), Some(&image), 0, NonZeroU64::MIN).unwrap();
    let start = |firmware: &Firmware| {
        let board = super::Cartridge::skunkboard(&image).unwrap();
        System::jag_power_on_cartridge(firmware.clone(), Some(board), 0, NonZeroU64::MIN)
    };
    let mut board = start(&firmware).unwrap();
    assert_ne!(plain.jag_state_identity().0, board.jag_state_identity().0);

    let mut flash = vec![0xff; 0x80_0000];
    flash[0x2000] = 0x42;
    assert!(!board.jag_seed_save(super::SaveKind::Cartridge, &flash[1..]));
    assert!(board.jag_seed_save(super::SaveKind::Cartridge, &flash));
    let save = board.jag_save_image(super::SaveKind::Cartridge).unwrap();
    assert_eq!(save.bytes, flash);

    // Memory Track is a cartridge of its own.
    firmware = self::firmware(Profile {
        board: Board::Cd,
        ..Profile::default()
    });
    assert!(start(&firmware).is_ok());
    firmware.memory_track = Some(super::MemoryTrack::Am29f010);
    assert!(start(&firmware).is_err());
}

/// A program that waits for the host, sends a text and asks for a line.
#[test]
fn a_connected_computer_gets_the_text_once_and_answers() {
    use super::ExecutionProfile;

    #[derive(Default)]
    struct Text(Vec<u8>);
    impl top_bus::av::FrameSink for Text {
        fn span(&mut self, _: top_bus::av::Span, _: &[top_bus::av::PixelCode]) {}
        fn debug_log(&mut self, _: u64, _: Option<u8>, text: &[u8]) {
            self.0.extend_from_slice(text);
        }
    }
    struct Silent;
    impl top_bus::av::AudioSink for Silent {
        fn push(&mut self, _: top_bus::av::PcmBatch<'_>) {}
    }

    let mut code = Vec::new();
    let store = |code: &mut Vec<u8>, writes: &[(u32, u16)]| {
        for (addr, value) in writes {
            code.extend_from_slice(&[0x33, 0xfc]);
            code.extend_from_slice(&value.to_be_bytes());
            code.extend_from_slice(&addr.to_be_bytes());
        }
    };
    // Set the address and read the word there until it has this value.
    let wait = |code: &mut Vec<u8>, addr: u16, value: u16| {
        store(code, &[(0x00c0_0000, addr)]);
        code.extend_from_slice(&[0x0c, 0x79]); // CMPI.W #value,$800000
        code.extend_from_slice(&value.to_be_bytes());
        code.extend_from_slice(&0x0080_0000_u32.to_be_bytes());
        code.extend_from_slice(&[0x66, 0xee]); // BNE to the address write
    };
    store(
        &mut code,
        &[
            (0x00f0_0000, 0x001b),
            (0x00f0_0002, 0x100c),
            (0x00c0_0000, 0x7bad),
            (0x00c0_0000, 0x4004),
        ],
    );
    wait(&mut code, 0x27ea, 0xffff);
    store(
        &mut code,
        &[
            (0x00c0_0000, 0x1800),
            (0x0080_0000, 0x4869),
            (0x0080_0000, 0x0000),
            (0x00c0_0000, 0x27ea),
            (0x0080_0000, 3),
        ],
    );
    wait(&mut code, 0x27ea, 0xffff);
    store(
        &mut code,
        &[
            (0x00c0_0000, 0x1800),
            (0x0080_0000, 0xffff),
            (0x0080_0000, 2),
            (0x00c0_0000, 0x27ea),
            (0x0080_0000, 4),
        ],
    );
    wait(&mut code, 0x37ea, 1);
    store(&mut code, &[(0x0000_1000, 0x600d)]);
    code.extend_from_slice(&[0x60, 0xfe]);

    let mut firmware = firmware(Profile::default());
    let mut rom = firmware.console.bytes.to_vec();
    rom[0x100..0x100 + code.len()].copy_from_slice(&code);
    firmware.console = Image::new(&rom);
    let board = super::Cartridge::skunkboard(&[0; 0x2000]).unwrap();
    let start = |host: bool, execution| {
        let board = board.clone();
        let board = if host {
            board.with_host_console()
        } else {
            board
        };
        power_on_with_profile(firmware.clone(), Some(board), execution)
    };
    for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
        let mut plain = start(false, execution);
        let mut system = start(true, execution);
        assert_ne!(plain.jag_state_identity().0, system.jag_state_identity().0);
        // Ten of the host's polls.
        let end = system.jag_timebase().ticks_per_second() / 100;
        let mut text = Text::default();
        for sys in [&mut plain, &mut system] {
            let mut slot = sys.slot();
            while sys.cut().edge < end {
                let next = sys.cut().edge + end / 16;
                let next = sys.jag_turn_cut(Time::jag(next)).unwrap();
                sys.jag_run_until_av(&mut Play, next, &mut slot, &mut text, &mut Silent);
            }
        }
        assert_eq!(plain.jag_dram()[0x1000..0x1002], [0, 0]);
        assert_eq!(system.jag_dram()[0x1000..0x1002], [0x60, 0x0d]);
        assert_eq!(text.0, b"Hi");

        let file = file_image(&system);
        let mut fresh = start(true, execution);
        let mut tools = fresh.jag_file_tools().unwrap();
        fresh.jag_load_file(&file, &mut tools).unwrap();
        assert_eq!(position(&fresh), position(&system));
        assert!(plain.jag_load_file(&file, &mut tools).is_err());
    }
}

/// Code that asks a GameDrive for its versions, then uses its paging and write
/// enable through the block at `$E01000`.
fn gamedrive_system(execution: super::ExecutionProfile) -> System<Jag> {
    const NOP: [u8; 2] = [0x4e, 0x71];
    let store = |code: &mut Vec<u8>, addr: u32, value: u16| {
        code.extend_from_slice(&[0x33, 0xfc]);
        code.extend_from_slice(&value.to_be_bytes());
        code.extend_from_slice(&addr.to_be_bytes());
    };
    let copy = |code: &mut Vec<u8>, from: u32, to: u32| {
        code.extend_from_slice(&[0x33, 0xf9]);
        code.extend_from_slice(&from.to_be_bytes());
        code.extend_from_slice(&to.to_be_bytes());
    };
    let call = |code: &mut Vec<u8>, function: u32, argument: u32| {
        code.extend_from_slice(&[0x20, 0x3c]); // MOVE.L #argument,D0
        code.extend_from_slice(&argument.to_be_bytes());
        code.extend_from_slice(&[0x4e, 0xb9]); // JSR
        code.extend_from_slice(&(0x00e0_1000 + 4 * function).to_be_bytes());
    };
    let handshake = |code: &mut Vec<u8>| {
        store(code, 0x00f1_6002, 0x0010);
        store(code, 0x00f1_6002, 0x0011);
        code.extend_from_slice(&NOP.repeat(64));
    };

    let mut code = Vec::new();
    store(&mut code, 0x00f0_0000, 0x001b); // ROMHI and a 16-bit cartridge
    store(&mut code, 0x00f0_0002, 0x100c);
    handshake(&mut code);
    for byte in [12, 0, 0, 0] {
        store(&mut code, 0x00f1_6004, byte);
        code.extend_from_slice(&NOP.repeat(16));
    }
    handshake(&mut code);
    for index in 0..4 {
        store(&mut code, 0x00f1_6004, 0);
        code.extend_from_slice(&NOP.repeat(16));
        copy(&mut code, 0x00f1_6004, 0x1000 + 2 * index);
    }
    store(&mut code, 0x00f1_6002, 0);
    call(&mut code, 5, 0x0001_000f);
    copy(&mut code, 0x0090_0000, 0x1008);
    store(&mut code, 0x0090_0000, 0x4242);
    copy(&mut code, 0x0090_0000, 0x100a);
    call(&mut code, 4, 1);
    store(&mut code, 0x0090_0000, 0x4242);
    copy(&mut code, 0x0090_0000, 0x100c);
    call(&mut code, 3, 0);
    code.extend_from_slice(&[0x23, 0xc0, 0x00, 0x00, 0x10, 0x10]); // MOVE.L D0,$1010
    code.extend_from_slice(&[0x60, 0xfe]);

    let mut firmware = firmware(Profile::default());
    let mut rom = firmware.console.bytes.to_vec();
    rom[0x100..0x100 + code.len()].copy_from_slice(&code);
    let block = top_cart::gamedrive::gdbios::block();
    rom[0x1000..0x1000 + block.len()].copy_from_slice(&block);
    firmware.console = Image::new(&rom);
    let mut image = vec![0; 0x100_0000];
    image[0x0f0_0000..0x0f0_0002].copy_from_slice(&[0xfa, 0xce]);
    let board = super::Cartridge::gamedrive(&image).unwrap();
    power_on_with_profile(firmware, Some(board), execution)
}

#[test]
fn a_gamedrive_answers_its_link_and_shows_every_bank() {
    use super::{ExecutionProfile, SaveKind};

    for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
        let mut dense = gamedrive_system(execution);
        let s = dense.jag_timebase().system_period().get();
        let split = dense.jag_turn_cut(Time::jag(3000 * s)).unwrap().edge;
        let end = dense.jag_turn_cut(Time::jag(40_000 * s)).unwrap().edge;
        run(&mut dense, &mut Play, end);
        assert_eq!(
            &dense.jag_dram()[0x1000..0x1008],
            &[0x00, 0x01, 0x00, 0x11, 0x00, 0x01, 0x00, 0x00]
        );
        assert_eq!(
            &dense.jag_dram()[0x1008..0x100e],
            &[0xfa, 0xce, 0xfa, 0xce, 0x42, 0x42]
        );
        assert_eq!(&dense.jag_dram()[0x1010..0x1014], &[0, 0, 1, 0]);
        // The save is the ordinary EEPROM.
        let save = dense.jag_save_image(SaveKind::Cartridge).unwrap();
        assert_eq!(save.bytes.len(), 128);

        // The split falls inside the packet.
        let mut sliced = gamedrive_system(execution);
        run(&mut sliced, &mut Play, split);
        let mut slot = sliced.slot();
        sliced.save(&mut slot).unwrap();
        run(&mut sliced, &mut Play, end);
        sliced.load(&mut slot).unwrap();
        run(&mut sliced, &mut Play, end);
        assert_eq!(position(&sliced), position(&dense));

        let file = file_image(&dense);
        let mut fresh = gamedrive_system(execution);
        let mut tools = fresh.jag_file_tools().unwrap();
        fresh.jag_load_file(&file, &mut tools).unwrap();
        assert_eq!(position(&fresh), position(&dense));
    }
}

/// Authored Skunkboard program that prints text, reads a queued host input
/// line, reads a preloaded file, and creates/writes a new file.
fn skunkboard_files_firmware() -> Firmware {
    let mut code = Vec::new();
    let store = |code: &mut Vec<u8>, writes: &[(u32, u16)]| {
        for (addr, value) in writes {
            code.extend_from_slice(&[0x33, 0xfc]);
            code.extend_from_slice(&value.to_be_bytes());
            code.extend_from_slice(&addr.to_be_bytes());
        }
    };
    let copy = |code: &mut Vec<u8>, from: u32, to: u32| {
        code.extend_from_slice(&[0x33, 0xf9]);
        code.extend_from_slice(&from.to_be_bytes());
        code.extend_from_slice(&to.to_be_bytes());
    };
    let wait = |code: &mut Vec<u8>, addr: u16, value: u16| {
        store(code, &[(0x00c0_0000, addr)]);
        code.extend_from_slice(&[0x0c, 0x79]); // CMPI.W #value,$800000
        code.extend_from_slice(&value.to_be_bytes());
        code.extend_from_slice(&0x0080_0000_u32.to_be_bytes());
        code.extend_from_slice(&[0x66, 0xee]); // BNE to the address write
    };
    let send_block = |code: &mut Vec<u8>, words: &[u16], len: u16| {
        wait(code, 0x27ea, 0xffff);
        store(code, &[(0x00c0_0000, 0x1800)]);
        for &word in words {
            store(code, &[(0x0080_0000, word)]);
        }
        store(code, &[(0x00c0_0000, 0x27ea), (0x0080_0000, len)]);
    };

    // Configure memory map and release Skunkboard controller into HPI mode.
    store(
        &mut code,
        &[
            (0x00f0_0000, 0x001b),
            (0x00f0_0002, 0x100c),
            (0x00c0_0000, 0x7bad),
            (0x00c0_0000, 0x4004),
        ],
    );
    // 1. Print "SKUNK\0".
    send_block(&mut code, &[0x534b, 0x554e, 0x4b00], 6);
    // 2. ReadLine -> expect "GO\0" (length 3) in buffer 1 ($2800).
    send_block(&mut code, &[0xffff, 2], 4);
    wait(&mut code, 0x37ea, 3);
    store(&mut code, &[(0x00c0_0000, 0x2800)]);
    copy(&mut code, 0x0080_0000, 0x0000_1000);
    store(&mut code, &[(0x00c0_0000, 0x37ea), (0x0080_0000, 0)]);
    // 3. Open "seed.txt" and read 4 bytes ("JAG!") into $1002..$1006.
    send_block(
        &mut code,
        &[0xffff, 4, 0x7365, 0x6564, 0x2e74, 0x7874, 0x0000],
        13,
    );
    send_block(&mut code, &[0xffff, 6], 4);
    wait(&mut code, 0x37ea, 4);
    store(&mut code, &[(0x00c0_0000, 0x2800)]);
    copy(&mut code, 0x0080_0000, 0x0000_1002);
    store(&mut code, &[(0x00c0_0000, 0x2802)]);
    copy(&mut code, 0x0080_0000, 0x0000_1004);
    store(&mut code, &[(0x00c0_0000, 0x37ea), (0x0080_0000, 0)]);
    // 4. Create "out.txt", write "OK", close, mark $1006 = $600D, spin.
    send_block(&mut code, &[0xffff, 3, 0x6f75, 0x742e, 0x7478, 0x7400], 12);
    send_block(&mut code, &[0xffff, 5, 0x4f4b], 6);
    send_block(&mut code, &[0xffff, 7], 4);
    wait(&mut code, 0x27ea, 0xffff);
    store(&mut code, &[(0x0000_1006, 0x600d)]);
    code.extend_from_slice(&[0x60, 0xfe]);

    let mut firmware = firmware(Profile::default());
    let mut rom = firmware.console.bytes.to_vec();
    rom[0x100..0x100 + code.len()].copy_from_slice(&code);
    firmware.console = Image::new(&rom);
    firmware
}

#[test]
fn skunkboard_host_files_and_input_work_across_profiles_and_saves() {
    use super::{ExecutionProfile, HostFileImage};

    #[derive(Default)]
    struct Text(Vec<u8>);
    impl top_bus::av::FrameSink for Text {
        fn span(&mut self, _: top_bus::av::Span, _: &[top_bus::av::PixelCode]) {}
        fn debug_log(&mut self, _: u64, _: Option<u8>, text: &[u8]) {
            self.0.extend_from_slice(text);
        }
    }
    struct Silent;
    impl top_bus::av::AudioSink for Silent {
        fn push(&mut self, _: top_bus::av::PcmBatch<'_>) {}
    }

    let firmware = skunkboard_files_firmware();
    let initial = HostFileImage::from_entries(&[("seed.txt", b"JAG!".as_slice())]).unwrap();
    let start = |with_files: bool, execution| {
        let board = super::Cartridge::skunkboard(&[0; 0x2000]).unwrap();
        let board = if with_files {
            board
                .with_host_files(initial.clone())
                .with_host_input(&[b"GO".as_slice()])
                .unwrap()
        } else {
            board.with_host_console()
        };
        power_on_with_profile(firmware.clone(), Some(board), execution)
    };

    for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
        let plain = start(false, execution);
        let mut dense = start(true, execution);
        assert!(plain.jag_host_files().is_none());
        assert!(dense.jag_uses_dev_host());
        assert_ne!(plain.jag_state_identity().0, dense.jag_state_identity().0);

        let end = dense.jag_timebase().ticks_per_second() / 40; // 25 ms (~25 polls)
        let mid = dense.jag_turn_cut(Time::jag(end / 3)).unwrap().edge;
        let end = dense.jag_turn_cut(Time::jag(end)).unwrap().edge;
        let mut text = Text::default();
        let mut slot = dense.slot();
        while dense.cut().edge < end {
            let next = (dense.cut().edge + end / 20).min(end);
            let next = dense.jag_turn_cut(Time::jag(next)).unwrap();
            dense.jag_run_until_av(&mut Play, next, &mut slot, &mut text, &mut Silent);
        }
        assert_eq!(text.0, b"SKUNK");
        assert_eq!(&dense.jag_dram()[0x1000..0x1008], b"GOJAG!\x60\x0d");
        assert!(dense.jag_host_files_generation().unwrap() >= 2);
        assert_eq!(
            dense.jag_host_files().unwrap(),
            vec![
                (String::from("out.txt"), b"OK".to_vec()),
                (String::from("seed.txt"), b"JAG!".to_vec()),
            ]
        );

        // Mid-run Slot save/restore reaches identical final state and files.
        let mut sliced = start(true, execution);
        let mut sliced_slot = sliced.slot();
        run(&mut sliced, &mut Play, mid);
        sliced.save(&mut sliced_slot).unwrap();
        run(&mut sliced, &mut Play, end);
        sliced.load(&mut sliced_slot).unwrap();
        run(&mut sliced, &mut Play, end);
        assert_eq!(position(&sliced), position(&dense));
        assert_eq!(sliced.jag_host_files(), dense.jag_host_files());

        // File save/restore reproduces the virtual store and refuses mismatched configs.
        let file = file_image(&dense);
        let mut fresh = start(true, execution);
        let mut tools = fresh.jag_file_tools().unwrap();
        fresh.jag_load_file(&file, &mut tools).unwrap();
        assert_eq!(position(&fresh), position(&dense));
        assert_eq!(fresh.jag_host_files(), dense.jag_host_files());
        let mut plain_mut = plain;
        assert!(plain_mut.jag_load_file(&file, &mut tools).is_err());
    }
}

/// Authored GameDrive program that prints text via GDBIOS 26, reads a
/// preloaded file, creates and writes a new file, and reads it back.
fn gamedrive_files_firmware() -> Firmware {
    let store = |code: &mut Vec<u8>, addr: u32, value: u16| {
        code.extend_from_slice(&[0x33, 0xfc]);
        code.extend_from_slice(&value.to_be_bytes());
        code.extend_from_slice(&addr.to_be_bytes());
    };
    let set_arg0 = |code: &mut Vec<u8>, value: u32| {
        code.extend_from_slice(&[0x20, 0x3c]); // MOVE.L #value,D0
        code.extend_from_slice(&value.to_be_bytes());
    };
    let set_count = |code: &mut Vec<u8>, value: u32| {
        code.extend_from_slice(&[0x22, 0x3c]); // MOVE.L #value,D1
        code.extend_from_slice(&value.to_be_bytes());
    };
    let set_ptr = |code: &mut Vec<u8>, value: u32| {
        code.extend_from_slice(&[0x20, 0x7c]); // MOVEA.L #value,A0
        code.extend_from_slice(&value.to_be_bytes());
    };
    let jsr_gdbios = |code: &mut Vec<u8>, function: u32| {
        code.extend_from_slice(&[0x4e, 0xb9]); // JSR
        code.extend_from_slice(&(0x00e0_1000 + 4 * function).to_be_bytes());
    };

    // Place strings in ROM at $E00800+:
    // $E00800: "GD-OK\0"
    // $E00810: "sub/in.txt\0"
    // $E00820: "sub/out.bin\0"
    // $E00830: "DATA"
    let mut code = Vec::new();
    store(&mut code, 0x00f0_0000, 0x001b);
    store(&mut code, 0x00f0_0002, 0x100c);
    set_ptr(&mut code, 0x00e0_0800);
    jsr_gdbios(&mut code, 26);
    jsr_gdbios(&mut code, 9);
    code.extend_from_slice(&[0x23, 0xc0, 0x00, 0x00, 0x10, 0x00]); // MOVE.L D0,$1000
    set_ptr(&mut code, 0x00e0_0810);
    set_arg0(&mut code, 1);
    jsr_gdbios(&mut code, 10);
    code.extend_from_slice(&[0x24, 0x00]); // MOVE.L D0,D2
    code.extend_from_slice(&[0x20, 0x02]); // MOVE.L D2,D0
    set_ptr(&mut code, 0x0000_1010);
    set_count(&mut code, 4);
    jsr_gdbios(&mut code, 13);
    code.extend_from_slice(&[0x20, 0x02]); // MOVE.L D2,D0
    jsr_gdbios(&mut code, 11);
    set_ptr(&mut code, 0x00e0_0820);
    set_arg0(&mut code, 0x0a);
    jsr_gdbios(&mut code, 10);
    code.extend_from_slice(&[0x24, 0x00]); // MOVE.L D0,D2
    code.extend_from_slice(&[0x20, 0x02]); // MOVE.L D2,D0
    set_ptr(&mut code, 0x00e0_0830);
    set_count(&mut code, 4);
    jsr_gdbios(&mut code, 14);
    code.extend_from_slice(&[0x20, 0x02]); // MOVE.L D2,D0
    jsr_gdbios(&mut code, 11);
    set_ptr(&mut code, 0x00e0_0820);
    set_arg0(&mut code, 1);
    jsr_gdbios(&mut code, 10);
    code.extend_from_slice(&[0x24, 0x00]); // MOVE.L D0,D2
    code.extend_from_slice(&[0x20, 0x02]); // MOVE.L D2,D0
    set_count(&mut code, 1);
    jsr_gdbios(&mut code, 12);
    code.extend_from_slice(&[0x20, 0x02]); // MOVE.L D2,D0
    set_ptr(&mut code, 0x0000_1014);
    set_count(&mut code, 3);
    jsr_gdbios(&mut code, 13);
    code.extend_from_slice(&[0x20, 0x02]); // MOVE.L D2,D0
    jsr_gdbios(&mut code, 11);
    store(&mut code, 0x0000_1018, 0x600d);
    code.extend_from_slice(&[0x60, 0xfe]);

    let mut firmware = firmware(Profile::default());
    let mut rom = firmware.console.bytes.to_vec();
    rom[0x100..0x100 + code.len()].copy_from_slice(&code);
    rom[0x800..0x806].copy_from_slice(b"GD-OK\0");
    rom[0x810..0x81b].copy_from_slice(b"sub/in.txt\0");
    rom[0x820..0x82c].copy_from_slice(b"sub/out.bin\0");
    rom[0x830..0x834].copy_from_slice(b"DATA");
    let block = top_cart::gamedrive::gdbios::block();
    rom[0x1000..0x1000 + block.len()].copy_from_slice(&block);
    firmware.console = Image::new(&rom);
    firmware
}

#[test]
fn gamedrive_host_files_and_text_work_across_profiles_and_saves() {
    use super::{ExecutionProfile, HostFileImage};

    #[derive(Default)]
    struct Text(Vec<u8>);
    impl top_bus::av::FrameSink for Text {
        fn span(&mut self, _: top_bus::av::Span, _: &[top_bus::av::PixelCode]) {}
        fn debug_log(&mut self, _: u64, _: Option<u8>, text: &[u8]) {
            self.0.extend_from_slice(text);
        }
    }
    struct Silent;
    impl top_bus::av::AudioSink for Silent {
        fn push(&mut self, _: top_bus::av::PcmBatch<'_>) {}
    }

    let firmware = gamedrive_files_firmware();

    let initial = HostFileImage::from_entries(&[("sub/in.txt", b"CARD".as_slice())]).unwrap();
    let image = vec![0; 0x2000];
    let start = |with_files: bool, execution| {
        let board = super::Cartridge::gamedrive(&image).unwrap();
        let board = if with_files {
            board.with_host_files(initial.clone())
        } else {
            board
        };
        power_on_with_profile(firmware.clone(), Some(board), execution)
    };

    for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
        let mut plain = start(false, execution);
        let mut dense = start(true, execution);
        assert!(!plain.jag_uses_dev_host());
        assert!(dense.jag_uses_dev_host());
        assert_ne!(plain.jag_state_identity().0, dense.jag_state_identity().0);

        let s = dense.jag_timebase().system_period().get();
        let split = dense.jag_turn_cut(Time::jag(800 * s)).unwrap().edge;
        let end = dense.jag_turn_cut(Time::jag(20_000 * s)).unwrap().edge;
        let mut text = Text::default();
        let mut slot = dense.slot();
        dense.jag_run_until_av(&mut Play, Time::jag(end), &mut slot, &mut text, &mut Silent);
        assert_eq!(text.0, b"GD-OK");
        assert_eq!(&dense.jag_dram()[0x1000..0x1004], &[0, 0, 0, 1]);
        assert_eq!(&dense.jag_dram()[0x1010..0x101a], b"CARDATA\0\x60\x0d");
        assert!(dense.jag_host_files_generation().unwrap() >= 2);
        assert_eq!(
            dense.jag_host_files().unwrap(),
            vec![
                (String::from("sub/in.txt"), b"CARD".to_vec()),
                (String::from("sub/out.bin"), b"DATA".to_vec()),
            ]
        );

        // Plain GameDrive (no virtual card attached) reports card absent (0).
        run(&mut plain, &mut Play, end);
        assert_eq!(&plain.jag_dram()[0x1000..0x1004], &[0, 0, 0, 0]);
        assert_eq!(plain.jag_host_files(), None);

        // Mid-run Slot save/restore reaches identical final state and files.
        let mut sliced = start(true, execution);
        let mut sliced_slot = sliced.slot();
        run(&mut sliced, &mut Play, split);
        sliced.save(&mut sliced_slot).unwrap();
        run(&mut sliced, &mut Play, end);
        sliced.load(&mut sliced_slot).unwrap();
        run(&mut sliced, &mut Play, end);
        assert_eq!(position(&sliced), position(&dense));
        assert_eq!(sliced.jag_host_files(), dense.jag_host_files());

        // File save/restore reproduces the virtual store and refuses detached configs.
        let file = file_image(&dense);
        let mut fresh = start(true, execution);
        let mut tools = fresh.jag_file_tools().unwrap();
        fresh.jag_load_file(&file, &mut tools).unwrap();
        assert_eq!(position(&fresh), position(&dense));
        assert_eq!(fresh.jag_host_files(), dense.jag_host_files());
        assert!(plain.jag_load_file(&file, &mut tools).is_err());
    }
}

#[test]
fn sideload_is_refused_for_retail_roms_and_integrity_mode() {
    let mut retail = firmware(Profile::default());
    retail.console_class = Console::SeriesK;
    let executable = Executable::parse(&upload()).unwrap();
    assert_eq!(
        Sideload::new(&retail, executable.clone(), 0x00e0_0120).err(),
        Some(SideloadError::Firmware)
    );
    let open = firmware(Profile::default());
    assert_eq!(
        Sideload::new(&open, executable, 0x00e0_0121).err(),
        Some(SideloadError::ReadyPc)
    );
    assert!(sideload_system(0x00e0_0120).jag_is_sideload());
}

#[test]
fn bootstrap_mailbox_and_exact_play_split_restore() {
    let mut dense = system(0);
    let s = dense.jag_timebase().system_period().get();
    let end = 640 * s;
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut dense, &mut exact, end);
    assert!(dense.jag_video_setup_seen());
    assert_eq!(&dense.jag_dram()[MAILBOX..MAILBOX + 2], &RESULT);
    assert!(exact.obs.0.iter().any(|&(master, event)| master == CPU
        && matches!(
            event,
            Event::Cycle {
                addr: 0,
                data: 0x0020,
                ..
            }
        )));

    for split in [17 * s - 1, 17 * s, 17 * s + 1] {
        let mut sliced = system(0);
        let mut observed = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sliced, &mut observed, split);
        assert_round_trips(&mut sliced, |sys| run(sys, &mut Play, end));
        let mut slot = sliced.slot();
        sliced.save(&mut slot).unwrap();
        let mark = observed.obs.mark();
        run(&mut sliced, &mut observed, end);
        assert_eq!(observed.obs.0, exact.obs.0);
        sliced.load(&mut slot).unwrap();
        observed.obs.rewind(&mark);
        run(&mut sliced, &mut observed, end);
        assert_eq!(observed.obs.0, exact.obs.0);
        assert_eq!(position(&sliced), position(&dense));
    }
    let mut play = system(0);
    run(&mut play, &mut Play, end);
    assert_eq!(position(&play), position(&dense));
}

fn position(sys: &System<Jag>) -> Vec<u8> {
    let mut out = vec![0; sys.jag_positional_len()];
    sys.jag_encode(&mut out, &mut sys.state_scratch()).unwrap();
    out
}

// Compare the native continuation after advancing past the snapshot cut.
// Leave the fixture at the captured cut so its device-specific assertions
// can check observable effects independently of the serialized bytes.
fn assert_round_trips(sys: &mut System<Jag>, advance: impl Fn(&mut System<Jag>)) {
    let before = position(sys);
    let mut slot = sys.slot();
    sys.save(&mut slot).unwrap();
    let mut tools = sys.jag_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = sys.jag_save_file(&mut file, &mut tools).unwrap();

    advance(sys);
    let expected = position(sys);
    sys.load(&mut slot).unwrap();
    assert_eq!(position(sys), before, "Slot at the split");
    advance(sys);
    assert_eq!(position(sys), expected, "Slot continuation");

    sys.jag_decode(&before, &mut sys.state_scratch()).unwrap();
    assert_eq!(position(sys), before, "Positional at the split");
    advance(sys);
    assert_eq!(position(sys), expected, "Positional continuation");

    sys.jag_load_file(&file[..len], &mut tools).unwrap();
    assert_eq!(position(sys), before, "File at the split");
    advance(sys);
    assert_eq!(position(sys), expected, "File continuation");
    sys.load(&mut slot).unwrap();
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Video(Vec<(Span, Vec<PixelCode>)>);

impl FrameSink for Video {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.0.push((span, codes.to_vec()));
    }
}

fn capture<X: Exec>(sys: &mut System<Jag>, exec: &mut X, at: u64) -> (Video, JerryPcm)
where
    X::Obs: Rewind,
{
    let mut slot = sys.slot();
    let cut = Time::jag(at);
    let (mut video, mut audio) = (Video::default(), JerryPcm::default());
    assert!(matches!(
        sys.jag_run_until_av(exec, cut, &mut slot, &mut video, &mut audio),
        RunOutcome::Reached(t) if t == cut
    ));
    (video, audio)
}

#[test]
fn idle_spans_match_plain_ticks_across_cuts_and_restores() {
    fn make(video: bool) -> System<Jag> {
        let mut fitted = firmware(Profile::default());
        let writes = [
            (0xf0_0000_u32, 0x0019_u16), // ROMHI
            (0xf0_0002, 0x110c),         // REFRATE 1
            (0xf0_0052, 0x003f),         // PIT divider
            (0xf0_0050, 0x001f),         // PIT every 2048 clocks
            (0xf0_00e0, 0x0008),         // route PIT to IPL2
            (0xf0_0028, 0x0e00 | u16::from(video)),
            (0x00_1000, 0x5807), // mailbox
        ];
        let mut program = Vec::new();
        for (addr, word) in writes {
            program.extend_from_slice(&[0x33, 0xfc]); // MOVE.W #imm,(abs.l)
            program.extend_from_slice(&word.to_be_bytes());
            program.extend_from_slice(&addr.to_be_bytes());
        }
        program.extend_from_slice(&[0x4e, 0x72, 0x27, 0x00]); // STOP with IPL2 masked
        fitted.console.bytes[0x100..0x100 + program.len()].copy_from_slice(&program);
        fitted.console = Image::new(&fitted.console.bytes);
        System::jag_power_on(fitted, None, 0, NonZeroU64::MIN).unwrap()
    }

    fn file(sys: &mut System<Jag>) -> Vec<u8> {
        let mut tools = sys.jag_file_tools().unwrap();
        let mut image = vec![0; tools.bound];
        let len = sys.jag_save_file(&mut image, &mut tools).unwrap();
        image.truncate(len);
        image
    }

    fn hash(sys: &mut System<Jag>) -> u64 {
        let (mut scratch, mut cache) = sys.hash_tools();
        sys.state_hash(&mut scratch, &mut cache).unwrap()
    }

    for video in [false, true] {
        let mut plain = make(video);
        let mut fast = make(video);
        let p = plain.jag_timebase().system_period().get();
        let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
        let reset = Time::jag(3000 * p + 1);
        assert!(plain.jag_schedule_reset(reset));
        assert!(fast.jag_schedule_reset(reset));
        for cut in [13 * p, 900 * p + 1, 2100 * p - 1] {
            assert_eq!(
                capture(&mut fast, &mut Play, cut),
                capture(&mut plain, &mut exact, cut)
            );
            assert_eq!(position(&fast), position(&plain));
            assert_eq!(hash(&mut fast), hash(&mut plain));
        }

        assert_eq!(file(&mut fast), file(&mut plain));
        let end = 5500 * p;
        let trace_start = exact.obs.0.len();
        let expected = capture(&mut plain, &mut exact, end);
        let (spans, pcm) = &expected;
        assert_eq!(!spans.0.is_empty(), video);
        assert!(!pcm.0.is_empty());
        assert_round_trips(&mut fast, |sys| {
            assert_eq!(capture(sys, &mut Play, end), expected);
            assert_eq!(position(sys), position(&plain));
        });
        let mut resumed = Inspect::trace(Trace::default(), TableKind::Exact);
        assert_eq!(capture(&mut fast, &mut resumed, end), expected);
        assert_eq!(resumed.obs.0, exact.obs.0[trace_start..]);
        assert_eq!(&plain.jag_dram()[MAILBOX..MAILBOX + 2], &RESULT);
        assert!(exact.obs.0.iter().any(|&(master, _)| master == REFRESH));
    }
}

#[test]
fn bus_tas_hold_and_refresh_grants_round_trip() {
    let make = || {
        let mut fitted = firmware(Profile::default());
        let code = [
            0x33, 0xfc, 0x00, 0x19, 0x00, 0xf0, 0x00, 0x00, // MEMCON1
            0x33, 0xfc, 0x11, 0x0c, 0x00, 0xf0, 0x00, 0x02, // REFRATE 1
            0x4a, 0xf9, 0x00, 0x00, 0x10, 0x00, // TAS ($1000).L
            0x60, 0xf8, // BRA.S back to TAS
        ];
        fitted.console.bytes[0x100..0x100 + code.len()].copy_from_slice(&code);
        fitted.console = Image::new(&fitted.console.bytes);
        System::jag_power_on(fitted, None, 0, NonZeroU64::MIN).unwrap()
    };
    let mut baseline = make();
    let end = 1400 * baseline.jag_timebase().system_period().get();
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut baseline, &mut exact, end);
    let hold = exact
        .obs
        .0
        .iter()
        .find_map(|&(master, event)| match event {
            Event::Cycle {
                kind: CycleKind::RmwRead,
                effect,
                ..
            } if master == CPU => Some(effect),
            _ => None,
        })
        .expect("TAS read");
    let refresh_due = exact
        .obs
        .0
        .iter()
        .find_map(|&(master, event)| match event {
            Event::Cycle {
                addr: 0xf0_0002,
                kind: CycleKind::Write,
                effect,
                ..
            } if master == CPU => {
                Some(effect + 128 * baseline.jag_timebase().system_period().get())
            }
            _ => None,
        })
        .expect("MEMCON2 refresh configuration");
    // Refresh holds the bus without an ordinary CPU/DMA transfer. The trace
    // reports it as a cycle of its own master, for the bus timeline.
    let period = baseline.jag_timebase().system_period().get();
    let mut seeking = make();
    let mut recovery = seeking.slot();
    let refresh_cut = (1..=128)
        .find_map(|step| {
            let at = refresh_due + step * period;
            assert!(matches!(
                seeking.run_until(&mut Play, Time::jag(at), &mut recovery),
                RunOutcome::Reached(cut) if cut.edge == at
            ));
            let bus = &seeking.machine.sys.bus;
            (bus.release() > at && bus.effect_deadline().is_none()
            && !exact.obs.0.iter().any(|&(master, event)| {
                master != REFRESH
                    && matches!(event, Event::Cycle { grant, end, .. } if grant < at && at < end)
            })).then_some(at)
        })
        .expect("refresh release tail");
    for cut in [
        hold,
        hold + 1,
        refresh_cut - period,
        refresh_cut,
        refresh_cut + period,
    ] {
        let mut split = make();
        run(&mut split, &mut Play, cut);
        assert_round_trips(&mut split, |sys| run(sys, &mut Play, end));
        run(&mut split, &mut Play, end);
        assert_eq!(position(&split), position(&baseline));
    }
}

#[test]
fn files_and_positional_refuse_wrong_identity_atomically() {
    let mut source = system(0);
    let s = source.jag_timebase().system_period().get();
    run(&mut source, &mut Play, 17 * s);
    let bytes = position(&source);
    let mut tools = source.jag_file_tools().unwrap();
    let mut image = vec![0; tools.bound];
    let len = source.jag_save_file(&mut image, &mut tools).unwrap();
    let mut restored = system(0);
    let mut scratch = restored.state_scratch();
    restored.jag_decode(&bytes, &mut scratch).unwrap();
    assert_eq!(position(&restored), bytes);
    restored.jag_load_file(&image[..len], &mut tools).unwrap();
    assert_eq!(position(&restored), bytes);

    let mut other = system(1);
    let before = position(&other);
    let mut scratch = other.state_scratch();
    let mut other_tools = other.jag_file_tools().unwrap();
    assert!(other.jag_decode(&bytes, &mut scratch).is_err());
    assert!(
        other
            .jag_load_file(&image[..len], &mut other_tools)
            .is_err()
    );
    assert!(
        other
            .jag_load_file(&image[..len - 1], &mut other_tools)
            .is_err()
    );
    assert_eq!(position(&other), before);
}

fn request(owner: u8, ready: u64) -> Request {
    Request {
        owner,
        ready,
        width: 2,
        byte_enable: u8::MAX,
        kind: CycleKind::Read,
        ..Request::default()
    }
}

#[test]
fn all_rank_pairs_ready_before_on_after_a_free_edge() {
    // Highest first: the normal rows of the bus.rs note 4 rank table.
    const NORMAL: [u8; 5] = [OP, DSP, GPU, BLITTER, CPU];
    for higher in NORMAL {
        for lower in NORMAL.into_iter().skip_while(|&m| m != higher).skip(1) {
            for ready in [9, 10, 11] {
                let mut bus = Arbiter::new(1);
                bus.post(request(higher, ready));
                bus.post(request(lower, 10));
                assert_eq!(
                    bus.winner(10, false, [false; 2], None),
                    Some(if ready <= 10 { higher } else { lower })
                );
            }
        }
    }
}

#[test]
fn priorities_recheck_dma_bushi_boost_and_refresh() {
    let mut bus = Arbiter::new(1);
    for master in [CPU, GPU, BLITTER, OP, DSP] {
        bus.post(Request {
            dma: master == DSP || master == GPU,
            ..request(master, 0)
        });
    }
    assert_eq!(bus.winner(0, false, [true, true], None), Some(DSP));
    assert_eq!(bus.winner(0, true, [true, false], None), Some(GPU));
    assert_eq!(bus.winner(0, true, [false; 2], None), Some(BLITTER));
    assert_eq!(bus.winner(0, false, [false; 2], None), Some(OP));
    bus.refresh_config(0x110c, 0);
    for n in 1..8 {
        bus.refresh(n * 128, false);
        assert_eq!(bus.winner(n * 128, false, [true; 2], None), Some(DSP));
    }
    bus.refresh(8 * 128, false);
    assert_eq!(bus.winner(8 * 128, false, [true; 2], None), Some(REFRESH));

    let mut boosted = Arbiter::new(1);
    boosted.post(request(CPU, 0));
    boosted.post(request(GPU, 0));
    assert_eq!(boosted.winner(0, false, [false; 2], None), Some(GPU));
    boosted.state.boost = true;
    assert_eq!(boosted.winner(0, false, [false; 2], None), Some(CPU));
}

fn effects() -> (FittedBoard, Arbiter) {
    let mut board = FittedBoard::new(
        firmware(Profile::default()),
        None,
        alloc::sync::Arc::from([]),
        super::JagTimebase::new(super::JagStandard::Ntsc, top_time::Ratio::IDENTITY).unwrap(),
        super::CdSpeed::Native,
    );
    board.state.overlay_done = true;
    let mut bus = Arbiter::new(1);
    bus.state.memcon1 = 0x61;
    bus.state.memcon2 = 0x100c;
    (board, bus)
}

#[test]
fn play_op_leaves_a_phrase_tied_to_wrapped_hdb_for_the_timed_bus() {
    let (mut board, mut bus) = effects();
    bus.refresh_config(0x110c, 8);
    let raster = &mut board.tom.raster;
    for (reg, value) in [
        (0x04, 0x402), // HC starts at HDB1 in the second half.
        (0x28, 1),
        (0x2e, 7),
        (0x38, 0x402),
        (0x3a, 1), // HDB2 follows after wrapping to the first half.
        (0x48, 32),
    ] {
        raster.write(reg, value, u16::MAX);
    }
    board.op.engine.write(0x20, 0x2000, u16::MAX);
    let branch = (0x401_u64 << 24) | (0x7ff << 3) | 3;
    assert!(board.dram.write(0x2000, &branch.to_be_bytes()));
    assert!(board.dram.write(0x2008, &0x0c_u64.to_be_bytes()));
    let mut signals = Signals::default();
    let mut play = Play;
    let mut run = Execution::new_reference(&mut play, Time::jag(137), Jag::table(TableKind::Fast));
    for at in 129..=136 {
        board.tom.raster.tick(at, 1, &mut ());
        board
            .op
            .sample_video(at, &board.tom.raster, &mut bus, &mut ());
        super::play::video::handoff(&mut board, &mut bus, at, &mut signals, &mut run);
        if at == 129 {
            assert_eq!(board.tom.raster.clocks_to_next_hdb(), Some(7));
            assert_eq!(board.op.engine.transfer().unwrap().address, 0x2008);
            assert_eq!(bus.release(), 134);
        }
        assert_eq!(signals.tom & (1 << 2), 0);
    }
    // The branch retired inline at the first HDB. The tied STOP was not
    // applied. The next HDB supersedes that pass and allows refresh to win.
    assert_eq!(bus.release(), 134);
    assert_eq!(board.op.engine.transfer().unwrap().address, 0x2000);
    bus.refresh(136, true);
    assert_eq!(bus.winner(136, false, [false; 2], None), Some(REFRESH));
}

#[test]
fn page_and_lane_effects_and_op_gpu_ordering() {
    for ready in [9, 10, 11] {
        let (mut board, mut bus) = effects();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut exec =
            Execution::new_reference(&mut trace, Time::jag(80), Jag::table(TableKind::Exact));
        assert!(board.dram.write(0, &[1, 2, 3, 4, 5, 6, 7, 8]));
        bus.post(Request {
            kind: CycleKind::Write,
            width: 2,
            addr: 2,
            data: 0xabcd,
            ..request(GPU, ready)
        });
        let op = Request {
            width: 8,
            ..request(OP, 10)
        };
        bus.post(op);
        let boundary = ready.min(10);
        let owner = bus.winner(boundary, false, [false; 2], None).unwrap();
        bus.grant(boundary, owner, &board);
        let effect = bus.effect_deadline().unwrap();
        assert_eq!(effect, boundary + 5);
        bus.effect(effect, &mut board, &mut exec);
        let next = bus.winner(effect, false, [false; 2], None).unwrap();
        bus.grant(effect, next, &board);
        assert_eq!(bus.effect_deadline(), Some(effect + 2));
        bus.effect(effect + 2, &mut board, &mut exec);
        let expected = if ready < 10 {
            0x0102_abcd_0506_0708
        } else {
            0x0102_0304_0506_0708
        };
        assert_eq!(bus.dma_access(op), Some(expected));
        assert_eq!(&board.dram.bytes()[..8], &[1, 2, 0xab, 0xcd, 5, 6, 7, 8]);
    }

    let (mut board, mut bus) = effects();
    let mut play = Play;
    let mut exec =
        Execution::new_reference(&mut play, Time::jag(1000), Jag::table(TableKind::Fast));
    bus.post(request(OP, 0));
    bus.grant(0, OP, &board);
    bus.effect(5, &mut board, &mut exec);
    bus.post(Request {
        addr: 0x800,
        ..request(GPU, 5)
    });
    bus.grant(5, GPU, &board);
    assert_eq!(bus.effect_deadline(), Some(10));

    let (board, mut bus) = effects();
    bus.post(Request {
        kind: CycleKind::RmwRead,
        ..request(CPU, 0)
    });
    bus.grant(0, CPU, &board);
    bus.post(request(GPU, 0));
    assert_eq!(bus.winner(1, false, [true; 2], None), None);
}

fn mmio(
    board: &mut FittedBoard,
    bus: &mut Arbiter,
    addr: u32,
    word: u16,
    kind: CycleKind,
    at: u64,
) -> u64 {
    let [a, b] = word.to_be_bytes();
    board
        .effect(
            Beat {
                addr,
                target: Target::Asic,
                len: 2,
                lanes: 0xc0,
                byte_enable: u8::MAX,
                data: [a, b, 0, 0, 0, 0, 0, 0],
            },
            CPU,
            kind,
            at,
            bus,
        )
        .0
}

fn local_risc_program(variant: Variant, words: &[u16], registers: &[(u8, u32)]) -> System<Jag> {
    let mut fitted = firmware(Profile::default());
    fitted.console.bytes[0x100..0x102].copy_from_slice(&[0x60, 0xfe]); // BRA.S to itself.
    fitted.console = Image::new(&fitted.console.bytes);
    let mut sys = System::jag_power_on(fitted, None, 0, NonZeroU64::MIN).unwrap();
    let machine = &mut sys.machine.sys;
    // Host writes commit whole longs, so pad an odd program with a NOP.
    let pad = (words.len() % 2 == 1).then_some(57 << 10);
    for (index, word) in (0..).zip(words.iter().copied().chain(pad)) {
        mmio(
            &mut machine.board,
            &mut machine.bus,
            variant.sram_base() + 2 * index,
            word,
            CycleKind::Write,
            0,
        );
    }
    let risc = match variant {
        Variant::Gpu => &mut machine.board.gpu,
        Variant::Dsp => &mut machine.board.jerry.dsp,
    };
    for &(reg, value) in registers {
        risc.set_register(0, reg, value);
    }
    assert!(risc.write_local(variant.control_base() + 0x14, 1));
    sys
}

/// The Play schedule keeps a wave table load inside the DSP's batch. The
/// loaded data and the stop must match the Exact schedule.
#[test]
fn play_schedule_loads_the_wave_table_with_exact_data() {
    const EXPECTED: [u32; 2] = [0x1234_5678, 0x9abc_def1];

    fn run(execution: super::ExecutionProfile) -> ([u32; 2], bool) {
        let mut fitted = firmware(Profile::default());
        fitted.console.bytes[0x100..0x102].copy_from_slice(&[0x60, 0xfe]); // BRA.S to itself.
        fitted.console = Image::new(&fitted.console.bytes);
        let mut wave = [0_u8; 0x1000];
        wave[0..4].copy_from_slice(&EXPECTED[0].to_be_bytes());
        wave[4..8].copy_from_slice(&EXPECTED[1].to_be_bytes());
        fitted.wave = Image::new(&wave);
        let mut sys = power_on_with_profile(fitted, None, execution);
        let period = sys.jag_timebase().system_period().get();
        let machine = &mut sys.machine.sys;
        let words: [u16; 4] = [
            41 << 10 | 1,          // LOAD (r0),r1 from the wave table.
            2 << 10 | 4 << 5,      // ADDQ #4,r0.
            41 << 10 | 2,          // LOAD (r0),r2.
            47 << 10 | 4 << 5 | 3, // STORE r3,(r4), stop the DSP.
        ];
        for (index, word) in (0..).zip(words) {
            mmio(
                &mut machine.board,
                &mut machine.bus,
                Variant::Dsp.sram_base() + 2 * index,
                word,
                CycleKind::Write,
                0,
            );
        }
        let dsp = &mut machine.board.jerry.dsp;
        for (reg, value) in [(0, 0xf1_d000), (3, 0), (4, 0xf1_a114)] {
            dsp.set_register(0, reg, value);
        }
        assert!(dsp.write_local(Variant::Dsp.control_base() + 0x14, 1));
        let mut slot = sys.slot();
        let cut = Time::jag(256 * period);
        assert_eq!(
            sys.run_until(&mut Play, cut, &mut slot),
            RunOutcome::Reached(cut)
        );
        let dsp = &sys.machine.sys.board.jerry.dsp;
        ([dsp.registers(0)[1], dsp.registers(0)[2]], dsp.running())
    }

    let exact = run(super::ExecutionProfile::Exact);
    assert_eq!(exact, (EXPECTED, false));
    assert_eq!(run(super::ExecutionProfile::Play), exact);
}

fn lockstep_each_system_clock(
    make: fn() -> System<Jag>,
    clocks: u64,
    mut inspect: impl FnMut(&System<Jag>, u64),
) -> Trace {
    let mut plain = make();
    let mut play = make();
    let period = plain.jag_timebase().system_period().get();
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut plain_recovery = plain.slot();
    let mut play_recovery = play.slot();
    let mut origin = play.slot();
    let start = Time::jag(period);
    // Let the first edge consume the setup's host SRAM port reservations.
    for (sys, recovery) in [
        (&mut play, &mut play_recovery),
        (&mut plain, &mut plain_recovery),
    ] {
        assert!(
            matches!(sys.run_until(&mut exact, start, recovery), RunOutcome::Reached(t) if t == start)
        );
        exact.obs.0.clear();
    }
    play.save(&mut origin).unwrap();
    let (mut plain_scratch, mut plain_cache) = plain.hash_tools();
    let (mut play_scratch, mut play_cache) = play.hash_tools();
    for clock in 2..=clocks {
        let cut = Time::jag(clock * period);
        assert!(
            matches!(plain.run_until(&mut exact, cut, &mut plain_recovery), RunOutcome::Reached(t) if t == cut)
        );
        // Replay Play in one call so it uses the cached deadlines and can
        // skip intermediate clocks before reaching this comparison cut.
        play.load(&mut origin).unwrap();
        assert!(
            matches!(play.run_until(&mut Play, cut, &mut play_recovery), RunOutcome::Reached(t) if t == cut)
        );
        assert_eq!(
            play.state_hash(&mut play_scratch, &mut play_cache).unwrap(),
            plain
                .state_hash(&mut plain_scratch, &mut plain_cache)
                .unwrap(),
            "system clock {clock}"
        );
        inspect(&plain, cut.edge - period);
    }
    exact.obs
}

#[test]
fn gpu_local_launch_holds_lower_rank_through_internal_blitter_clocks() {
    use super::device::Device;

    fn make() -> System<Jag> {
        let mut sys = local_risc_program(
            Variant::Gpu,
            &[47 << 10 | 1, 47 << 10 | 2 << 5 | 3], // Start the blit, then stop the GPU.
            &[(0, 0xf0_2238), (1, 0x2001_0040), (2, 0xf0_2114)],
        );
        let machine = &mut sys.machine.sys;
        // 16-bit pixel mode, empty clip rectangle, 48 clipped pixels.
        for (addr, word) in [
            (0xf0_2204, 1),
            (0xf0_2206, 0x0020),
            (0xf0_223c, 1),
            (0xf0_223e, 48),
        ] {
            mmio(
                &mut machine.board,
                &mut machine.bus,
                addr,
                word,
                CycleKind::Write,
                0,
            );
        }
        let dsp = &mut machine.board.jerry.dsp;
        assert!(dsp.write_local(0xf1_a110, 0xe0_0100));
        assert!(dsp.write_local(0xf1_a114, 0x0801)); // External fetches hold at rank 7.
        sys
    }

    let mut contested = false;
    let trace = lockstep_each_system_clock(make, 72, |sys, at| {
        let machine = &sys.machine.sys;
        contested |= machine.board.blitter.held_rank() == Some(5)
            && machine.board.blitter.deadline().is_some()
            && machine.board.jerry.held_rank() == Some(7)
            && machine.bus.debug_waiting(at) & (1 << DSP) != 0
            && machine.bus.can_grant(at);
    });
    assert!(contested, "rank 5 must hold off the waiting rank-7 fetch");
    assert!(
        !trace
            .0
            .iter()
            .any(|&(master, _)| master == GPU || master == BLITTER)
    );
}

#[test]
fn dsp_local_serial_write_moves_play_deadline_before_the_audio_cut() {
    fn make() -> System<Jag> {
        local_risc_program(
            Variant::Dsp,
            &[
                46 << 10 | 1,          // STOREW r1,(r0), start internal serial mode.
                46 << 10 | 2 << 5 | 3, // STOREW r3,(r2), shorten the serial divider.
                47 << 10 | 4 << 5 | 3, // STORE r3,(r4), stop the DSP.
            ],
            &[(0, 0xf1_a156), (1, 5), (2, 0xf1_a152), (4, 0xf1_a114)],
        )
    }

    let mut sampled = false;
    let trace = lockstep_each_system_clock(make, 96, |sys, at| {
        let machine = &sys.machine.sys;
        let period = machine.bus.period;
        let chip = &machine.board.jerry.chip;
        if chip.serial_output().word_select == Some(true) {
            assert!(!machine.board.jerry.dsp.running());
            assert_eq!(chip.serial_debug(period), (0, 5, Some(period)));
            assert!(at < sys.jag_timebase().audio_48k_period());
            sampled = true;
        }
    });
    assert!(sampled, "Jerry must sample the new deadline");
    assert!(!trace.0.iter().any(|&(master, _)| master == DSP));
}

const STARTUP_BLIT: usize = 0x4000;
const STARTUP_GPU: usize = 0x5000;
const STARTUP_LIST: usize = 0x2000;
const STARTUP_HEADER: u64 = (0x3000 / 8) << 43 | (0x2010 / 8) << 24 | 100 << 14;

/// A console program that starts the GPU, blitter and Object Processor with
/// 68000 writes alone, straight out of reset.
fn startup_firmware() -> Firmware {
    let mut fitted = firmware(Profile::default());
    let mut code = Vec::new();
    let halves = |value: u32| {
        let bytes = value.to_be_bytes();
        [
            u16::from_be_bytes([bytes[0], bytes[1]]),
            u16::from_be_bytes([bytes[2], bytes[3]]),
        ]
    };
    let word = |code: &mut Vec<u16>, value: u16, address: u32| {
        code.extend([0x33fc, value]);
        code.extend(halves(address));
    };
    let long = |code: &mut Vec<u16>, value: u32, address: u32| {
        code.push(0x23fc);
        code.extend(halves(value));
        code.extend(halves(address));
    };
    word(&mut code, 0x0019, 0x00f0_0000); // MEMCON1: ROMHI.
    word(&mut code, 0x100c, 0x00f0_0002); // MEMCON2.
    long(&mut code, 0, 0x4000);
    long(&mut code, 0, 0x5000);
    // MOVEI #$5000,r0; MOVEI #$5807A55A,r1; STORE r1,(r0); JR self; NOP.
    let gpu = [
        38 << 10,
        0x5000,
        0,
        38 << 10 | 1,
        0xa55a,
        0x5807,
        47 << 10 | 1,
        53 << 10 | 31 << 5,
        57 << 10,
        57 << 10, // Completes the last longword.
    ];
    for (address, value) in (0..).map(|n| 0x00f0_3000 + 2 * n).zip(gpu) {
        word(&mut code, value, address);
    }
    // The control longword latches its high half first.
    word(&mut code, 0, 0x00f0_2114);
    word(&mut code, 1, 0x00f0_2116);
    // One four-pixel pattern fill at $4000.
    for (register, value) in [
        (0x00, 0x4000),
        (0x04, 0x4220),
        (0x0c, 0),
        (0x3c, 0x0001_0004),
        (0x68, 0x5807_5807),
        (0x6c, 0x5807_5807),
        (0x38, 0x0001_0000),
    ] {
        long(&mut code, value, 0x00f0_2200 + register);
    }
    // One bitmap and a stop object, then OLP and a short video timing.
    let header = STARTUP_HEADER.to_be_bytes();
    let (high, low) = header.split_at(4);
    for (half, address) in [(high, 0x2000), (low, 0x2004)] {
        let value = half.try_into().expect("four bytes");
        long(&mut code, u32::from_be_bytes(value), address);
    }
    long(&mut code, 0, 0x2008);
    long(&mut code, 1 << 28 | 1 << 18 | 1 << 15 | 4 << 12, 0x200c);
    long(&mut code, 0, 0x2010);
    long(&mut code, 4, 0x2014);
    for (value, offset) in [
        (0x2000, 0x20),
        (0, 0x22),
        (255, 0x2e),
        (48, 0x3c),
        (0, 0x46),
        (0x7ff, 0x48),
        (0x7ff, 0x4e),
        (1, 0x28),
    ] {
        word(&mut code, value, 0x00f0_0000 + offset);
    }
    code.push(0x60fe);
    for (dst, word) in fitted.console.bytes[0x100..].chunks_exact_mut(2).zip(code) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    fitted.console = Image::new(&fitted.console.bytes);
    fitted
}

fn startup() -> System<Jag> {
    System::jag_power_on(startup_firmware(), None, 0, NonZeroU64::MIN).unwrap()
}

fn assert_started(sys: &System<Jag>) {
    let dram = sys.jag_dram();
    assert_eq!(
        &dram[STARTUP_GPU..STARTUP_GPU + 4],
        &[0x58, 0x07, 0xa5, 0x5a]
    );
    assert_eq!(
        &dram[STARTUP_BLIT..STARTUP_BLIT + 8],
        &[0x58, 0x07, 0x58, 0x07, 0x58, 0x07, 0x58, 0x07]
    );
    // The Object Processor wrote the bitmap header back.
    assert_ne!(
        &dram[STARTUP_LIST..STARTUP_LIST + 8],
        &STARTUP_HEADER.to_be_bytes()
    );
}

#[test]
fn guest_starts_gpu_op_and_blitter_from_cold_reset() {
    let mut dense = startup();
    assert!(!dense.machine.sys.board.gpu.running());
    assert_eq!(dense.machine.sys.board.gpu.pc(), 0xf0_3000);
    let s = dense.jag_timebase().system_period().get();
    let end = 8192 * s;
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut dense, &mut exact, end);
    assert_started(&dense);
    for master in [GPU, BLITTER, OP] {
        assert!(
            exact
                .obs
                .0
                .iter()
                .any(|&(m, event)| m == master && matches!(event, Event::Cycle { .. }))
        );
    }

    let mut play = startup();
    run(&mut play, &mut Play, end);
    assert_eq!(position(&play), position(&dense));

    for split in [300 * s + 1, 1200 * s, 2500 * s - 1] {
        let mut sliced = startup();
        run(&mut sliced, &mut Play, split);
        let bytes = position(&sliced);
        let mut restored = startup();
        let mut scratch = restored.state_scratch();
        restored.jag_decode(&bytes, &mut scratch).unwrap();
        run(&mut restored, &mut Play, end);
        assert_eq!(position(&restored), position(&dense), "split {split}");
    }
}

/// Work and number of entries for each stage.
#[derive(Clone, Copy)]
struct Stages<'a>(&'a [core::cell::Cell<(u64, u64)>; Stage::ALL.len()]);

impl Hooks for Stages<'_> {
    type Guard = ();
    fn scope(self, stage: Stage) {
        let cell = &self.0[stage as usize];
        cell.set((cell.get().0, cell.get().1 + 1));
    }
    fn work(self, stage: Stage, count: u64) {
        let cell = &self.0[stage as usize];
        cell.set((cell.get().0 + count, cell.get().1));
    }
}

#[test]
fn measured_stages_change_nothing_and_count_the_work_of_each_component() {
    use super::ExecutionProfile;

    for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
        for (firmware, start, expected) in [
            (
                startup_firmware as fn() -> Firmware,
                (|_| {}) as fn(&mut System<Jag>),
                &[
                    Stage::M68000,
                    Stage::JagGpu,
                    Stage::JagBlitter,
                    Stage::JagObjects,
                ][..],
            ),
            (
                jerry_firmware,
                start_jerry_program,
                &[Stage::M68000, Stage::JagDsp],
            ),
        ] {
            let boot = || {
                let mut sys = power_on_with_profile(firmware(), None, execution);
                start(&mut sys);
                sys
            };
            let (mut plain, mut measured) = (boot(), boot());
            let end = 8192 * plain.jag_timebase().system_period().get();
            run(&mut plain, &mut Play, end);
            let cells = core::array::from_fn(|_| core::cell::Cell::default());
            run(&mut measured, &mut ProfiledPlay(Stages(&cells)), end);
            assert_eq!(position(&measured), position(&plain), "{execution:?}");
            for &stage in expected {
                let (work, entered) = cells[stage as usize].get();
                assert!(work > 0 && entered > 0, "{execution:?} {}", stage.label());
            }
        }
    }
}

#[test]
fn sampled_jaguar_stages_preserve_output_and_count_every_component_with_sparse_callbacks() {
    use super::ExecutionProfile;
    use crate::profile::{Callbacks, SampleCallbacks};
    use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

    static CALLS: AtomicU64 = AtomicU64::new(0);
    static PENDING: AtomicBool = AtomicBool::new(false);
    static TIMED: [AtomicBool; Stage::ALL.len()] =
        [const { AtomicBool::new(false) }; Stage::ALL.len()];
    static SEGMENTS: [AtomicU64; Stage::ALL.len()] =
        [const { AtomicU64::new(0) }; Stage::ALL.len()];
    static WORK: [AtomicU64; Stage::ALL.len()] = [const { AtomicU64::new(0) }; Stage::ALL.len()];

    let hooks = Callbacks {
        enter: |stage| assert_eq!(stage, Stage::Scheduler),
        exit: |stage| assert_eq!(stage, Stage::Scheduler),
        work: |_, _| panic!("sampled work must be batched"),
        sampling: Some(SampleCallbacks {
            boundary: |previous, next| {
                CALLS.fetch_add(1, Relaxed);
                if PENDING.swap(next, Relaxed) {
                    TIMED[previous as usize].store(true, Relaxed);
                }
            },
            totals: |stage, segments, work| {
                SEGMENTS[stage as usize].fetch_add(segments, Relaxed);
                WORK[stage as usize].fetch_add(work, Relaxed);
            },
        }),
        inclusive_regions: false,
    };

    for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
        let boot = || power_on_with_profile(startup_firmware(), None, execution);
        let mut plain = boot();
        let end = 8192 * plain.jag_timebase().system_period().get();
        let expected = capture(&mut plain, &mut Play, end);
        let cells = core::array::from_fn(|_| core::cell::Cell::default());
        let mut full = boot();
        assert_eq!(
            capture(&mut full, &mut ProfiledPlay(Stages(&cells)), end),
            expected
        );

        let mut sampled = boot();
        let mut slot = sampled.slot();
        let (mut video, mut audio) = (Video::default(), JerryPcm::default());
        let cut = Time::jag(end);
        assert_eq!(
            sampled.jag_run_profiled_until_av(hooks, cut, &mut slot, &mut video, &mut audio),
            RunOutcome::Reached(cut)
        );
        assert_eq!((video, audio), expected);
        assert_eq!(position(&sampled), position(&plain));
        assert!(!PENDING.load(Relaxed));
        for stage in [
            Stage::M68000,
            Stage::JagGpu,
            Stage::JagBlitter,
            Stage::JagObjects,
        ] {
            assert!(WORK[stage as usize].load(Relaxed) > 0, "{stage:?}");
        }
        let visits: u64 = cells.iter().map(|cell| cell.get().1).sum();
        for stage in Stage::ALL {
            let i = stage as usize;
            let (work, entries) = cells[i].get();
            let segments = if stage == Stage::Scheduler {
                visits + 1
            } else {
                entries
            };
            assert_eq!(SEGMENTS[i].swap(0, Relaxed), segments, "{stage:?}");
            assert_eq!(WORK[i].swap(0, Relaxed), work, "{stage:?}");
            assert_eq!(TIMED[i].swap(false, Relaxed), segments > 0, "{stage:?}");
        }
        let callbacks = CALLS.swap(0, Relaxed);
        assert!(
            callbacks * 16 < visits,
            "{callbacks} callbacks for {visits} visits"
        );
    }
}

#[test]
fn soft_reset_returns_to_the_same_start_up_state() {
    let mut sys = startup();
    let s = sys.jag_timebase().system_period().get();
    let reset = 8192 * s;
    assert!(sys.jag_schedule_reset(Time::jag(reset)));
    run(&mut sys, &mut Play, reset);
    assert_started(&sys);
    run(&mut sys, &mut Play, reset + 1);
    assert!(!sys.machine.sys.board.gpu.running());
    assert_eq!(sys.machine.sys.board.gpu.pc(), 0xf0_3000);
    // The program clears its outputs and rebuilds the list, then repeats.
    run(&mut sys, &mut Play, 2 * reset);
    assert_started(&sys);
}

#[test]
fn int1_iack_and_int2_keep_separate_latches() {
    for edge in [9, 10, 11] {
        let (mut board, mut bus) = effects();
        mmio(&mut board, &mut bus, 0xf0_00e0, 4, CycleKind::Write, 0);
        board.settle(0, &mut Signals::default(), &mut bus);
        for at in 9..=11 {
            let ipl_before = board.state.ipl.level;
            if at == 10 {
                assert_eq!(ipl_before, if edge < at { 2 } else { 0 });
                mmio(&mut board, &mut bus, 0xf0_00e2, 0, CycleKind::Write, at);
                let beat = Beat {
                    target: Target::Iack,
                    len: 2,
                    ..Beat::default()
                };
                assert_eq!(
                    board.effect(beat, CPU, CycleKind::Iack, at, &mut bus).0,
                    0x40
                );
            }
            board.settle(
                at,
                &mut Signals {
                    tom: if edge == at { 4 } else { 0 },
                    ..Signals::default()
                },
                &mut bus,
            );
        }
        assert_eq!(board.state.ipl.level, if edge > 10 { 2 } else { 0 });
        assert_eq!(bus.state.boost, edge > 10);
        assert_eq!(board.tom.status(), 4);
    }
}

#[test]
fn reset_at_or_before_mailbox_cancels_the_uncommitted_effect() {
    let mut first = system(0);
    let end = first.jag_timebase().system_period().get() * 640;
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut first, &mut trace, end);
    let t = trace
        .obs
        .0
        .iter()
        .find_map(|&(_, event)| match event {
            Event::Cycle {
                kind: CycleKind::Write,
                addr,
                effect,
                ..
            } if addr as usize == MAILBOX => Some(effect),
            _ => None,
        })
        .unwrap();
    for reset in [t - 1, t, t + 1] {
        let mut sys = system(0);
        assert!(sys.jag_schedule_reset(Time::jag(reset)));
        run(&mut sys, &mut Play, reset);
        assert_round_trips(&mut sys, |sys| run(sys, &mut Play, reset + 1));
        run(&mut sys, &mut Play, reset + 1);
        assert_eq!(
            &sys.jag_dram()[MAILBOX..MAILBOX + 2],
            if reset > t { &RESULT } else { &[0; 2] }
        );
        assert!(!sys.jag_video_setup_seen());
    }
}

#[test]
fn firmware_missing_role_diagnostic_names_selection() {
    let err = Firmware::resolve(
        Profile::default(),
        Console::ModelM,
        Expansion::Retail,
        None,
        None,
        None,
    )
    .err()
    .unwrap();
    assert!(alloc::format!("{err}").contains("jag-console-boot (Model M, 131072 bytes"));
}

/// The role that stops a resolution without a wave image, or the refusal.
fn console_verdict(board: Board, console: Console, bytes: Option<&[u8]>) -> BootError {
    let profile = Profile {
        board,
        ..Profile::default()
    };
    Firmware::resolve(profile, console, Expansion::Retail, bytes, None, None)
        .err()
        .unwrap()
}

#[test]
fn the_topemu_boot_rom_is_bundled_and_only_matches_its_own_class() {
    let image = open_boot::image();
    let pinned = include_str!("../../../../firmware/jag-open/sha256");
    let digest = alloc::format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(&image));
    assert_eq!(pinned.split_whitespace().next(), Some(digest.as_str()));
    assert_eq!(
        alloc::format!("{:x}", <sha1::Sha1 as sha1::Digest>::digest(&image)),
        OPEN_BOOT_SHA1
    );

    let accepted = |error: BootError| {
        matches!(
            error,
            BootError::Image {
                role: super::Role::Wave,
                ..
            }
        )
    };
    let refused = |error: BootError, wanted: super::Role| matches!(error, BootError::Image { role, found: Some(_), .. } if role == wanted);
    let cart = Board::Cart;
    assert!(accepted(console_verdict(cart, Console::TopEmu, None)));
    assert!(accepted(console_verdict(
        cart,
        Console::TopEmu,
        Some(&image)
    )));
    let other = vec![0xff; image.len()];
    assert!(refused(
        console_verdict(cart, Console::TopEmu, Some(&other)),
        super::Role::Console
    ));
    assert!(accepted(console_verdict(cart, Console::Open, Some(&other))));
    for (board, console, bytes) in [
        (cart, Console::Open, Some(image.as_slice())),
        (Board::Cd, Console::TopEmu, None),
        (Board::Cd, Console::Open, Some(other.as_slice())),
    ] {
        assert!(matches!(
            console_verdict(board, console, bytes),
            BootError::Pairing { .. }
        ));
    }
}

#[test]
fn boot_rom_classes_keep_their_identity_numbers() {
    let classes = [
        Console::SeriesK,
        Console::ModelM,
        Console::Stubulator93,
        Console::Stubulator94,
        Console::Open,
        Console::TopEmu,
    ];
    assert_eq!(classes.map(|class| class as u8), [0, 1, 2, 3, 4, 5]);
    assert!(!super::sideload::development(Console::TopEmu));
}

/// Run until the program at the entry has written its last word at `$10000C`,
/// for at most `quarters` of an emulated second. The ROM needs about one second
/// to clear the memory, and one and a half more for its start screen.
fn starts_within(system: &mut System<Jag>, quarters: u64) -> bool {
    let quarter = 26_590_906 / 4 * system.jag_timebase().system_period().get();
    (1..=quarters).any(|n| {
        run(system, &mut Play, n * quarter);
        system.jag_dram()[0x10_000c..0x10_0010] != [0; 4]
    })
}

#[test]
#[ignore = "runs about one emulated second"]
fn the_topemu_boot_rom_starts_a_cartridge() {
    // Stores SR, SSP and the vector at $100, then a marker. All bytes authored
    // for this test. The header asks for a 32-bit bus and a short start.
    let code = [
        0x23, 0xc8, 0x00, 0x10, 0x00, 0x00, // MOVE.L A0,$100000
        0x40, 0xf9, 0x00, 0x10, 0x00, 0x04, // MOVE.W SR,$100004
        0x23, 0xcf, 0x00, 0x10, 0x00, 0x08, // MOVE.L SP,$100008
        0x33, 0xfc, 0x58, 0x07, 0x00, 0x10, 0x00, 0x0c, // MOVE.W #$5807,$10000c
        0x60, 0xfe,
    ];
    let mut image = vec![0xff; 0x10_0000];
    image[0x400..0x404].fill(4);
    image[0x404..0x408].copy_from_slice(&0x0080_2000_u32.to_be_bytes());
    image[0x408..0x40c].copy_from_slice(&1_u32.to_be_bytes());
    image[0x2000..0x2000 + code.len()].copy_from_slice(&code);

    let mut firmware = firmware(Profile::default());
    firmware.console = Image::new(&open_boot::image());
    firmware.console_class = Console::TopEmu;
    let cartridge = Cartridge::parse(&image, CartridgeFormat::J64).unwrap();
    let mut system =
        System::jag_power_on_cartridge(firmware, Some(cartridge), 0, NonZeroU64::MIN).unwrap();
    assert!(system.jag_uses_open_boot());
    assert!(starts_within(&mut system, 8));

    let result = &system.jag_dram()[0x10_0000..0x10_000e];
    assert_eq!(result[..4], 0x0080_2000_u32.to_be_bytes());
    assert_eq!(result[4..6], [0x20, 0x00]);
    assert_eq!(result[8..12], 0x4000_u32.to_be_bytes());
    assert_eq!(result[12..], [0x58, 0x07]);
}

#[test]
#[ignore = "runs about three emulated seconds"]
fn the_topemu_boot_rom_starts_an_image_without_its_boot_header() {
    let start = |image: &[u8], quarters: u64| {
        let mut firmware = firmware(Profile::default());
        firmware.console = Image::new(&open_boot::image());
        firmware.console_class = Console::TopEmu;
        let cartridge = Executable::headerless(image).unwrap().cartridge().unwrap();
        assert!(cartridge.bytes()[..0x2000].iter().all(|&byte| byte == 0xff));
        let mut system =
            System::jag_power_on_cartridge(firmware, Some(cartridge), 0, NonZeroU64::MIN).unwrap();
        let started = starts_within(&mut system, quarters);
        assert!(!system.jag_is_sideload());
        (
            started,
            system.jag_dram()[0x10_0000..0x10_0010].to_vec(),
            system.machine.sys.bus.state.memcon1,
        )
    };

    // Stores the entry address and a long of its own image, which reads back
    // whole only at the image's width.
    let code = [
        0x23, 0xc8, 0x00, 0x10, 0x00, 0x00, // MOVE.L A0,$100000
        0x23, 0xf9, 0x00, 0x80, 0x20, 0x20, 0x00, 0x10, 0x00, 0x04, // MOVE.L $802020,$100004
        0x40, 0xf9, 0x00, 0x10, 0x00, 0x08, // MOVE.W SR,$100008
        0x23, 0xcf, 0x00, 0x10, 0x00, 0x0c, // MOVE.L SP,$10000c
        0x60, 0xfe,
    ];
    let mut image = vec![0xff; 0x10_0000 - 0x2000];
    image[..code.len()].copy_from_slice(&code);
    image[0x20..0x24].copy_from_slice(&[0x58, 0x07, 0xa5, 0xc3]);
    let (started, result, memcon1) = start(&image, 14);
    assert!(started);
    assert_eq!(memcon1, 0x1865);
    assert_eq!(result[..4], 0x0080_2000_u32.to_be_bytes());
    assert_eq!(result[4..8], [0x58, 0x07, 0xa5, 0xc3]);
    assert_eq!(result[8..10], [0x20, 0x00]);
    assert_eq!(result[12..], 0x4000_u32.to_be_bytes());

    // An image with no program in it stays on the ROM's own screen.
    let (started, result, memcon1) = start(&vec![0xff; 0x10_0000 - 0x2000], 6);
    assert!(!started);
    assert_eq!(memcon1, 0x1861);
    assert_eq!(result, [0; 16]);
}

#[test]
fn cpu_accepts_tom_vector_and_faults_on_unclaimed_cpu_space() {
    for level in [1, 2] {
        let mut firmware = firmware(Profile::default());
        let code = [
            0x33, 0xfc, 0x00, 0x19, 0x00, 0xf0, 0x00, 0x00, // MEMCON1
            0x33, 0xfc, 0x10, 0x0c, 0x00, 0xf0, 0x00, 0x02, // MEMCON2
            0x23, 0xfc, 0x00, 0xe0, 0x01, 0x80, 0x00, 0x00, 0x01, 0x00, // vector 64
            0x23, 0xfc, 0x00, 0xe0, 0x01, 0x90, 0x00, 0x00, 0x00, 0x60, // vector 24
            0x4e, 0x72, 0x20, 0x00, // STOP with IPL unmasked
            0x60, 0xfe,
        ];
        firmware.console.bytes[0x100..0x100 + code.len()].copy_from_slice(&code);
        firmware.console.bytes[0x180..0x18a]
            .copy_from_slice(&[0x33, 0xfc, 0x58, 0x07, 0, 0, 0x10, 0, 0x60, 0xfe]);
        firmware.console.bytes[0x190..0x19a]
            .copy_from_slice(&[0x33, 0xfc, 0xbe, 0x24, 0, 0, 0x10, 0, 0x60, 0xfe]);
        firmware.console = Image::new(&firmware.console.bytes);
        let mut sys = System::jag_power_on(firmware, None, 0, NonZeroU64::MIN).unwrap();
        let s = sys.jag_timebase().system_period().get();
        let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sys, &mut exact, 512 * s);
        sys.machine.sys.board.state.ipl = top_bus::Received {
            level,
            edge_id: 1,
            since: 512 * s - 1,
        };
        let mut before_irq = sys.slot();
        sys.save(&mut before_irq).unwrap();
        run(&mut sys, &mut exact, 1024 * s);
        // Level 1 is fault injection outside the board's supported IPL
        // values. Only the reachable level-2 continuation can be restored.
        if level == 2 {
            let iack = exact
                .obs
                .0
                .iter()
                .find_map(|&(master, event)| match event {
                    Event::Cycle {
                        kind: CycleKind::Iack,
                        grant,
                        effect,
                        ..
                    } if master == CPU => Some((grant, effect)),
                    _ => None,
                })
                .unwrap();
            let finished = position(&sys);
            for at in [iack.0 - 1, iack.0, iack.1, iack.1 + 1] {
                sys.load(&mut before_irq).unwrap();
                run(&mut sys, &mut Play, at);
                assert_round_trips(&mut sys, |sys| run(sys, &mut Play, 1024 * s));
                run(&mut sys, &mut Play, 1024 * s);
                assert_eq!(position(&sys), finished);
            }
        }
        assert!(exact.obs.0.iter().any(|&(master, event)| master == CPU && matches!(
            event, Event::Cycle { kind: CycleKind::Iack, status, .. }
                if status == if level == 2 { top_bus::CycleStatus::Ok } else { top_bus::CycleStatus::BusError }
        )));
        let expected = if level == 2 { RESULT } else { [0xbe, 0x24] };
        assert_eq!(&sys.jag_dram()[MAILBOX..MAILBOX + 2], &expected);
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct JerryPcm(Vec<(u64, [i16; 2])>);

impl top_bus::av::AudioSink for JerryPcm {
    fn push(&mut self, batch: top_bus::av::PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.0
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

fn jerry_firmware() -> Firmware {
    let mut firmware = firmware(Profile::default());
    let mut wave = [0; 0x1000];
    wave[..4].copy_from_slice(&(-4660i32).to_be_bytes());
    firmware.wave = Image::new(&wave);
    firmware
}

fn jerry_program() -> System<Jag> {
    let mut sys = System::jag_power_on(jerry_firmware(), None, 0, NonZeroU64::MIN).unwrap();
    start_jerry_program(&mut sys);
    sys
}

fn start_jerry_program(sys: &mut System<Jag>) {
    let machine = &mut sys.machine.sys;
    // Authored DSP code reads a synthetic wave coefficient, writes distinct
    // values to the two TX registers, and stops through its own D_CTRL.
    let words = [
        38 << 10,
        0xd000,
        0x00f1,       // MOVEI wave,r0
        41 << 10 | 1, // LOAD (r0),r1
        38 << 10 | 2,
        0xa148,
        0x00f1,                // MOVEI LTXD,r2
        47 << 10 | 2 << 5 | 1, // STORE r1,(r2)
        38 << 10 | 1,
        0x1234,
        0, // MOVEI #4660,r1
        38 << 10 | 2,
        0xa14c,
        0x00f1,                // MOVEI RTXD,r2
        47 << 10 | 2 << 5 | 1, // STORE r1,(r2)
        38 << 10 | 2,
        0xa114,
        0x00f1,                // MOVEI D_CTRL,r2
        47 << 10 | 2 << 5 | 3, // STORE r3,(r2)
    ];
    for (n, word) in (0..).zip(words) {
        mmio(
            &mut machine.board,
            &mut machine.bus,
            0xf1_b000 + 2 * n,
            word,
            CycleKind::Write,
            0,
        );
    }
    for (addr, word) in [(0xf1_a114, 0), (0xf1_a116, 1), (0xf1_a156, 0x15)] {
        mmio(
            &mut machine.board,
            &mut machine.bus,
            addr,
            word,
            CycleKind::Write,
            0,
        );
    }
}

fn jerry_audio<X: Exec>(sys: &mut System<Jag>, exec: &mut X, at: u64, pcm: &mut JerryPcm)
where
    X::Obs: Rewind,
{
    let mut recovery = sys.slot();
    let cut = Time::jag(at);
    assert!(matches!(
        sys.jag_run_until_av(exec, cut, &mut recovery, &mut (), pcm),
        RunOutcome::Reached(t) if t == cut
    ));
}

#[test]
fn jerry_dsp_wave_audio_exact_play_and_mid_word_restore() {
    let mut reference = jerry_program();
    let grid = reference.jag_timebase();
    let system = grid.system_period().get();
    let period = grid.audio_48k_period();
    let end = 5 * period + 1;
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut expected = JerryPcm::default();
    jerry_audio(&mut reference, &mut exact, end, &mut expected);

    let frame = 64 * 9 * system;
    let mean = i16::try_from(4660 * (2 * period - frame) / period).unwrap();
    assert_eq!(
        expected.0,
        [
            (0, [0; 2]),
            (1, [mean, -mean]),
            (2, [4660, -4660]),
            (3, [4660, -4660]),
            (4, [4660, -4660])
        ]
    );
    // AUD1 of the authored NTSC vector above. Derive the mixed box from
    // the two clock periods; the other four boxes hold a constant level.
    let pairs: Vec<_> = expected.0.iter().map(|&(_, pair)| pair).collect();
    assert_eq!(
        top_bus::av::audio_digest(0, &pairs),
        Some(0x345c_9359_c764_1794)
    );
    assert!(
        !exact.obs.0.iter().any(|&(master, _)| master == DSP),
        "the DSP reaches the wave ROM and Jerry on its local bus"
    );

    // The early cuts fall inside the wave load, the stores and the stop.
    let program = (1..=8).map(|n| 4 * n * system);
    for split in program.chain([period, frame, frame + 13 * 9 * system + 1]) {
        let mut play = jerry_program();
        let mut pcm = JerryPcm::default();
        jerry_audio(&mut play, &mut Play, split, &mut pcm);
        let prefix = pcm.0.len();
        assert_round_trips(&mut play, |sys| {
            let mut suffix = JerryPcm::default();
            jerry_audio(sys, &mut Play, end, &mut suffix);
            assert_eq!(suffix.0, expected.0[prefix..]);
        });
        let saved = position(&play);
        let mut tools = play.jag_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let len = play.jag_save_file(&mut file, &mut tools).unwrap();
        jerry_audio(&mut play, &mut Play, end, &mut pcm);
        assert_eq!(pcm, expected);
        assert_eq!(position(&play), position(&reference));

        let mut restored =
            System::jag_power_on(jerry_firmware(), None, 0, NonZeroU64::MIN).unwrap();
        restored.jag_load_file(&file[..len], &mut tools).unwrap();
        assert_eq!(
            restored.machine.sys.board.jerry.ram.bytes(),
            reference.machine.sys.board.jerry.ram.bytes()
        );
        assert_eq!(position(&restored), saved);
        pcm.0.truncate(prefix);
        jerry_audio(&mut restored, &mut Play, end, &mut pcm);
        assert_eq!(pcm, expected);
        assert_eq!(position(&restored), position(&reference));
    }
}

#[test]
fn jerry_routes_dint_and_dsp_timer_latches_independently() {
    let (mut board, mut bus) = effects();
    board.gpu.write_local(0xf0_2114, 1);
    let at = 16;
    for (addr, word) in [
        (0xf0_00e0, 0x10),
        (0xf1_0020, 0x06),
        (0xf1_a114, 0),
        (0xf1_a116, 2),
    ] {
        mmio(&mut board, &mut bus, addr, word, CycleKind::Write, at);
    }
    // Begin with both enables already installed before the DSP strobe.
    board.settle(at, &mut Signals::default(), &mut bus);
    mmio(&mut board, &mut bus, 0xf1_a116, 2, CycleKind::Write, at + 1);
    board.settle(at + 1, &mut Signals::default(), &mut bus);
    assert_eq!(
        mmio(&mut board, &mut bus, 0xf1_0020, 0, CycleKind::Read, at + 1),
        2
    );
    assert!(board.state.dint);
    assert_eq!(board.state.ipl.level, 2);
    assert_eq!(board.tom.status() & 0x10, 0x10);
    assert_eq!(board.gpu.read_local(0xf0_2114).unwrap() & (1 << 7), 1 << 7);

    for (addr, word) in [
        (0xf1_0020, 0x0204),
        (0xf1_0000, 1),
        (0xf1_0002, 0),
        (0xf1_a100, 0),
    ] {
        mmio(&mut board, &mut bus, addr, word, CycleKind::Write, at + 2);
    }
    board.settle(at + 2, &mut Signals::default(), &mut bus);
    assert!(!board.state.dint);
    let expiry = at + 4;
    let mut signals = Signals {
        jerry: board.jerry.sample(expiry, bus.period, None, &mut ()),
        ..Signals::default()
    };
    mmio(
        &mut board,
        &mut bus,
        0xf1_a102,
        1 << 11,
        CycleKind::Write,
        expiry,
    );
    board.settle(expiry, &mut signals, &mut bus);
    assert!(board.state.dint);
    assert_eq!(board.jerry.dsp.read_local(0xf1_a114).unwrap() & (1 << 8), 0);
    let mut signals = Signals {
        jerry: board.jerry.sample(expiry + 2, bus.period, None, &mut ()),
        ..Signals::default()
    };
    board.settle(expiry + 2, &mut signals, &mut bus);
    assert_eq!(
        board.jerry.dsp.read_local(0xf1_a114).unwrap() & (1 << 8),
        1 << 8
    );
}

fn blitter_system() -> System<Jag> {
    let mut sys = blitter_program(&[
        (0x00, 0x1800),
        (0x04, 0x1818),
        (0x0c, 2),
        (0x24, 0x1700),
        (0x28, 0x1818),
        (0x3c, 0x1_0003),
        (0x38, 0x0180_0001),
    ]);
    let dram = &mut sys.machine.sys.board.dram;
    assert!(dram.write(0x1700, &[0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18]));
    assert!(dram.write(0x1800, &[0xb0, 0xb1, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7]));
    sys
}

fn blitter_program(registers: &[(u32, u32)]) -> System<Jag> {
    power_on_with_profile(
        blitter_firmware(registers),
        None,
        super::ExecutionProfile::Exact,
    )
}

fn blitter_firmware(registers: &[(u32, u32)]) -> Firmware {
    let mut fitted = firmware(Profile::default());
    // Extend the mailbox program with ordinary 68000 longword MMIO writes.
    let mut offset = 0x120;
    for &(reg, value) in registers {
        fitted.console.bytes[offset..offset + 2].copy_from_slice(&0x23fc_u16.to_be_bytes());
        fitted.console.bytes[offset + 2..offset + 6].copy_from_slice(&value.to_be_bytes());
        fitted.console.bytes[offset + 6..offset + 10]
            .copy_from_slice(&(0xf0_2200_u32 + reg).to_be_bytes());
        offset += 10;
    }
    fitted.console.bytes[offset..offset + 2].copy_from_slice(&[0x60, 0xfe]);
    fitted.console = Image::new(&fitted.console.bytes);
    fitted
}

#[cfg(feature = "jag-play-stats")]
#[test]
fn play_blitter_fallback_counts_commands_and_exact_service() {
    // Two 16-bit pixel writes into Tom's line buffer. Each uses a single
    // two-clock ASIC beat, and no local blitter ticks are requested.
    let firmware = blitter_firmware(&[
        (0x00, 0xf0_0400),
        (0x04, 0x1_1020),
        (0x3c, 0x1_0002),
        (0x6c, 0x1122),
        (0x38, 0x0001_0000),
    ]);
    let mut measured = power_on_with_profile(firmware.clone(), None, super::ExecutionProfile::Play);
    let mut reference = power_on_with_profile(firmware, None, super::ExecutionProfile::Play);
    assert_eq!(measured.jag_blitter_fallback_stats(), None);
    measured.jag_start_blitter_fallback_stats();
    let period = measured.jag_timebase().system_period().get();
    let end = 2048 * period;
    run(&mut measured, &mut Play, end);
    run(&mut reference, &mut Play, end);

    let stats = super::BlitterFallbackStats {
        bus_target: super::BlitterFallbackCount {
            commands: 1,
            system_ticks: 4,
        },
        ..Default::default()
    };
    assert_eq!(measured.jag_blitter_fallback_stats(), Some(stats));
    assert_eq!(file_image(&measured), file_image(&reference));
    let image = file_image(&reference);
    let mut tools = measured.jag_file_tools().unwrap();
    measured.jag_load_file(&image, &mut tools).unwrap();
    assert_eq!(measured.jag_blitter_fallback_stats(), Some(stats));
}

#[test]
fn play_blitter_preserves_a_declined_prefix_and_observes_one_end() {
    use super::{blitter::Blitter, debug::Capture, device::Device};

    #[derive(Default)]
    struct Ends(Vec<bool>);

    impl Capture for Ends {
        const ENABLED: bool = true;

        fn push(&mut self, event: DebugEvent) {
            if let DebugEvent::BlitEnd { aborted } = event {
                self.0.push(aborted);
            }
        }
    }

    for dest in [0xf0_0400, 0x1800] {
        let at = 10;
        let (mut board, mut bus) = effects();
        assert!(board.dram.write(0x1700, &[0x12, 0x34]));
        for (reg, value) in [
            (0x00, dest),
            (0x04, 0x1_1020),
            (0x24, 0x1700),
            (0x28, 0x1_1020),
            (0x3c, 0x1_0001),
            (0x38, 0x0180_0001_u32),
        ] {
            let [a, b, c, d] = value.to_be_bytes();
            mmio(
                &mut board,
                &mut bus,
                0xf0_2200 + reg,
                u16::from_be_bytes([a, b]),
                CycleKind::Write,
                at,
            );
            mmio(
                &mut board,
                &mut bus,
                0xf0_2202 + reg,
                u16::from_be_bytes([c, d]),
                CycleKind::Write,
                at,
            );
        }
        let cells = core::array::from_fn(|_| core::cell::Cell::default());
        let hooks = Stages(&cells);
        let visits = || cells[Stage::JagBlitter as usize].get().1;
        super::play::blit::launch(&mut board, &mut bus, at, hooks);
        assert_eq!(visits(), 1);
        let blitter = &mut board.blitter;
        let due = blitter.deadline().unwrap();
        assert!(due > at);
        let mut ends = Ends::default();
        blitter.observe_edge(true, true, &board.tom.raster, &mut ends);
        assert!(ends.0.is_empty());

        let mut restored = Blitter::from_state(&blitter.state()).unwrap();
        assert!(restored.valid_at(&bus.state, at + 1, bus.period, true));
        assert!(!restored.valid_at(&bus.state, at + 1, bus.period, false));
        // Neither the inline command's busy period nor a refused prefix
        // posts more work before its deadline.
        for edge in at..due {
            restored.post(edge, &mut bus, hooks);
        }
        assert_eq!(visits(), 1);
        assert!(restored.posted().is_none());
        let mut signals = Signals::default();
        restored.effects(due, &mut signals);
        restored.post(due, &mut bus, hooks);
        assert_eq!(visits(), 1 + u64::from(dest == 0xf0_0400));
        restored.observe_edge(true, false, &board.tom.raster, &mut ends);
        assert_eq!(restored.deadline(), None);

        if dest == 0xf0_0400 {
            // Cold source phrase (five clocks) plus one turnaround tick.
            assert_eq!(due, at + 6);
            assert_eq!(restored.posted().unwrap().1.address, dest);
            assert_eq!(signals.gpu, 0);
            assert!(ends.0.is_empty());
        } else {
            assert_eq!(&board.dram.bytes()[0x1800..0x1802], &[0x12, 0x34]);
            assert!(restored.posted().is_none());
            assert_eq!(signals.gpu, 1 << 4);
            assert_eq!(ends.0, [false]);
        }
    }
}

#[test]
fn blitter_arbiter_effect_cut_and_exact_play_restore() {
    let mut dense = blitter_system();
    let period = dense.jag_timebase().system_period().get();
    let end = 2048 * period;
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut dense, &mut exact, end);
    let cycles: Vec<_> = exact
        .obs
        .0
        .iter()
        .filter_map(|&(master, event)| match event {
            Event::Cycle {
                seq,
                addr,
                kind,
                request,
                grant,
                effect,
                ..
            } if master == BLITTER => Some((seq, addr, kind, request, grant, effect)),
            _ => None,
        })
        .collect();
    assert_eq!(cycles.len(), 3);
    let [source, background, write] = cycles.as_slice() else {
        unreachable!()
    };
    assert_eq!((source.0, source.1, source.2), (0, 0x1700, CycleKind::Read));
    assert_eq!(
        (background.0, background.1, background.2),
        (1, 0x1800, CycleKind::Read)
    );
    assert_eq!((write.0, write.1, write.2), (2, 0x1800, CycleKind::Write));
    assert_eq!(
        (
            source.5 - source.4,
            background.5 - background.4,
            write.5 - write.4
        ),
        (2 * period, 9 * period, 2 * period)
    );
    assert_eq!(write.3, background.5 + period);
    let original = [0xb0, 0xb1, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7];
    let expected = [0xb0, 0xb1, 0x11, 0x12, 0x13, 0xb5, 0xb6, 0xb7];
    assert_eq!(&dense.jag_dram()[0x1800..0x1808], &expected);
    assert_eq!(dense.jag_blitter_status(), 0x805);

    for split in [
        source.4 + 1,
        background.5 + 1,
        write.5 - 1,
        write.5,
        write.5 + 1,
    ] {
        let mut sliced = blitter_system();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sliced, &mut trace, split);
        assert_eq!(
            &sliced.jag_dram()[0x1800..0x1808],
            if split <= write.5 {
                &original
            } else {
                &expected
            }
        );
        assert_eq!(sliced.jag_blitter_status() & 1, u32::from(split > write.5));
        assert_round_trips(&mut sliced, |sys| run(sys, &mut Play, end));
        run(&mut sliced, &mut trace, end);
        assert_eq!(trace.obs.0, exact.obs.0);
        assert_eq!(position(&sliced), position(&dense));
    }
}

#[test]
fn blitter_computed_z_slots_and_pending_write_restore() {
    const COLOUR_BEFORE: [u8; 8] = [0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7];
    const COLOUR_AFTER: [u8; 8] = [0xc0, 0xc1, 0x22, 0x22, 0xc4, 0xc5, 0x44, 0x44];
    const Z_BEFORE: [u8; 8] = [0x10, 0x01, 0x20, 0xff, 0x30, 0x03, 0x40, 0xff];
    const Z_AFTER: [u8; 8] = [0x10, 0x01, 0x20, 0x02, 0x30, 0x03, 0x40, 0x04];

    let make = || {
        let mut sys = blitter_program(&[
            (0x00, 0x1800),
            (0x04, 0x1060), // 16bpp, phrase, depth one phrase after colour
            (0x3c, 0x1_0004),
            (0x58, 0x3003_4004),
            (0x5c, 0x1001_2002),
            (0x68, 0x3333_4444),
            (0x6c, 0x1111_2222),
            (0x74, 0x0001_0000),
            (0x38, 0x0009_2038), // Z equal inhibit, PATD, GOURZ, D/DZ/Z slots
        ]);
        let dram = &mut sys.machine.sys.board.dram;
        assert!(dram.write(0x1800, &COLOUR_BEFORE));
        assert!(dram.write(0x1808, &Z_BEFORE));
        sys
    };

    let mut dense = make();
    let period = dense.jag_timebase().system_period().get();
    let end = 2048 * period;
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut dense, &mut exact, end);
    let cycles: Vec<_> = exact
        .obs
        .0
        .iter()
        .filter_map(|&(master, event)| match event {
            Event::Cycle {
                seq,
                addr,
                kind,
                request,
                grant,
                effect,
                ..
            } if master == BLITTER => Some((seq, addr, kind, request, grant, effect)),
            _ => None,
        })
        .collect();
    let [colour_read, depth_read, colour_write, depth_write] = cycles.as_slice() else {
        panic!("expected four computed-Z bus slots, got {cycles:?}");
    };
    assert_eq!(
        cycles.iter().map(|c| (c.0, c.1, c.2)).collect::<Vec<_>>(),
        [
            (0, 0x1800, CycleKind::Read),
            (1, 0x1808, CycleKind::Read),
            (2, 0x1800, CycleKind::Write),
            (3, 0x1808, CycleKind::Write),
        ]
    );
    for cycle in [depth_read, colour_write, depth_write] {
        assert_eq!(cycle.5 - cycle.4, 2 * period); // same DRAM row
    }
    assert_eq!(depth_read.3, colour_read.5);
    assert_eq!(colour_write.3, depth_read.5 + period);
    assert_eq!(depth_write.3, colour_write.5);
    assert_eq!(&dense.jag_dram()[0x1800..0x1808], &COLOUR_AFTER);
    assert_eq!(&dense.jag_dram()[0x1808..0x1810], &Z_AFTER);
    assert_eq!(dense.jag_blitter_status(), 0x805);

    let mut sliced = make();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    // Cuts exclude the effect at the cut, so colour has retired and Z is pending.
    run(&mut sliced, &mut trace, depth_write.5);
    assert_eq!(sliced.jag_blitter_status(), 0x1400);
    assert_eq!(&sliced.jag_dram()[0x1800..0x1808], &COLOUR_AFTER);
    assert_eq!(&sliced.jag_dram()[0x1808..0x1810], &Z_BEFORE);
    assert_round_trips(&mut sliced, |sys| run(sys, &mut Play, end));

    let at_cut = position(&sliced);
    let mut file_tools = sliced.jag_file_tools().unwrap();
    let mut image = vec![0; file_tools.bound];
    let len = sliced.jag_save_file(&mut image, &mut file_tools).unwrap();
    let mut rebound = make();
    rebound
        .jag_load_file(&image[..len], &mut file_tools)
        .unwrap();
    assert_eq!(position(&rebound), at_cut);
    run(&mut rebound, &mut Play, end);
    run(&mut sliced, &mut trace, end);
    assert_eq!(trace.obs.0, exact.obs.0);
    assert_eq!(position(&rebound), position(&dense));
    assert_eq!(position(&sliced), position(&dense));
}

#[test]
fn blitter_collision_cut_restores_paused_bus_and_resumes_once() {
    let make = || {
        let mut sys = blitter_program(&[
            (0x00, 0x1800),
            (0x04, 0x1_1060), // 16bpp, pixel, depth one phrase after colour
            (0x3c, 0x1_0002),
            (0x40, 1), // First bit inhibits, second bit permits.
            (0x58, 0x3344),
            (0x68, 0x1122),
            (0x78, 4),
            (0x38, 0x0401_0020), // Font expansion, pattern, depth write.
            (0x78, 5),
        ]);
        assert!(sys.machine.sys.board.dram.write(0x1800, &[0xab; 16]));
        sys
    };

    let mut dense = make();
    let period = dense.jag_timebase().system_period().get();
    let end = 2048 * period;
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut dense, &mut exact, end);
    let strobe_at = |address, word| {
        exact
            .obs
            .0
            .iter()
            .find_map(|&(master, event)| match event {
                Event::Cycle {
                    addr,
                    data,
                    kind: CycleKind::Write,
                    effect,
                    ..
                } if master == CPU && addr == address && data == word => Some(effect),
                _ => None,
            })
            .unwrap()
    };
    let launch = strobe_at(0xf0_223a, 0x20);
    let resume = strobe_at(0xf0_227a, 5);
    let transfers: Vec<_> = exact
        .obs
        .0
        .iter()
        .filter_map(|&(master, event)| match event {
            Event::Cycle {
                seq,
                addr,
                kind,
                request,
                grant,
                effect,
                ..
            } if master == BLITTER => Some((seq, addr, kind, request, grant, effect)),
            _ => None,
        })
        .collect();
    let [colour, depth] = transfers.as_slice() else {
        panic!("expected one colour and one Z write, got {transfers:?}");
    };
    assert_eq!(
        (colour.0, colour.1, colour.2),
        (0, 0x1802, CycleKind::Write)
    );
    assert_eq!((depth.0, depth.1, depth.2), (1, 0x180a, CycleKind::Write));
    assert_eq!(colour.3, resume + 2 * period); // Held colour, then suppressed Z.
    assert_eq!(depth.3, colour.5);
    assert_eq!(depth.5 - depth.4, 2 * period);
    assert_eq!(dense.jag_blitter_status(), 0x805);
    assert_eq!(&dense.jag_dram()[0x1800..0x1804], &[0xab, 0xab, 0x11, 0x22]);
    assert_eq!(&dense.jag_dram()[0x1808..0x180c], &[0xab, 0xab, 0x33, 0x44]);

    for split in [launch + period + 1, resume] {
        let mut sliced = make();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sliced, &mut trace, split);
        assert_eq!(sliced.jag_blitter_status(), 0x2_1202);
        assert_eq!(&sliced.jag_dram()[0x1800..0x1810], &[0xab; 16]);
        assert!(!trace.obs.0.iter().any(|&(master, _)| master == BLITTER));
        assert_round_trips(&mut sliced, |sys| run(sys, &mut Play, end));

        let bytes = position(&sliced);
        let mut tools = sliced.jag_file_tools().unwrap();
        let mut image = vec![0; tools.bound];
        let len = sliced.jag_save_file(&mut image, &mut tools).unwrap();
        let mut restored = make();
        restored
            .jag_decode(&bytes, &mut restored.state_scratch())
            .unwrap();
        assert_eq!(position(&restored), bytes);
        restored.jag_load_file(&image[..len], &mut tools).unwrap();
        assert_eq!(position(&restored), bytes);

        run(&mut restored, &mut Play, end);
        run(&mut sliced, &mut trace, end);
        assert_eq!(trace.obs.0, exact.obs.0);
        assert_eq!(position(&restored), position(&dense));
        assert_eq!(position(&sliced), position(&dense));
    }
}

#[test]
fn blitter_font_phrase_services_unaligned_beats_and_latches_priority() {
    use super::device::Device;

    let (mut board, mut bus) = effects();
    bus.state.memcon2 = 0x1004; // 16-bit DRAM, big-endian lane order.
    assert!(board.dram.write(0x1701, &[0x81, 2, 3, 4, 5, 6, 7, 8]));
    assert!(board.dram.write(0x1800, &[0xbb; 8]));
    for (offset, data) in [
        (0x00, 0x1800_u32),
        (0x04, 0x1818),
        (0x24, 0x1700),
        (0x28, 0x1818),
        (0x30, 1),
        (0x3c, 0x1_0008),
        (0x68, 0x4142_4344),
        (0x6c, 0x4546_4748),
        (0x38, 0x2401_0004), // High-priority font prefetch.
        (0x38, 0x0001_0000), // Program a normal priority fill while active.
    ] {
        for (delta, chunk) in [0, 2].into_iter().zip(data.to_be_bytes().chunks_exact(2)) {
            let beat = Beat {
                addr: 0xf0_2200 + offset + delta,
                len: 2,
                data: [chunk[0], chunk[1], 0, 0, 0, 0, 0, 0],
                byte_enable: u8::MAX,
                ..Beat::default()
            };
            board.blitter.access(beat, true);
        }
    }

    bus.post(Request {
        addr: 0x1a00,
        ..request(OP, 0)
    });
    bus.post(Request {
        addr: 0x1c00,
        ..request(CPU, 0)
    });
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut exec =
        Execution::new_reference(&mut trace, Time::jag(64), Jag::table(TableKind::Exact));
    let mut signals = Signals::default();
    for at in 0..64 {
        board.blitter.effects(at, &mut signals);
        bus.effect(at, &mut board, &mut exec);
        board.blitter.finish_bus(&mut bus, &mut signals);
        board.blitter.post(at, &mut bus, ());
        let hold = board.blitter.held_rank();
        if let Some(owner) = bus.winner(at, board.blitter.bushi(), [false; 2], hold) {
            bus.grant(at, owner, &board);
        }
    }

    let timing: Vec<_> = trace
        .obs
        .0
        .iter()
        .filter_map(|&(master, event)| match event {
            Event::Cycle {
                addr,
                request,
                grant,
                effect,
                ..
            } => Some((master, addr, request, grant, effect)),
            _ => None,
        })
        .collect();
    assert_eq!(
        timing,
        [
            (BLITTER, 0x1701, 0, 0, 13),   // Five physical beats.
            (BLITTER, 0x1800, 13, 13, 24), // Implicit background read.
            (BLITTER, 0x1800, 25, 25, 33), // BUSHI holds through the turnaround tick.
            (OP, 0x1a00, 0, 33, 38),       // Waits for the whole high-priority blit.
            (CPU, 0x1c00, 0, 38, 45),
        ]
    );
    assert_eq!(
        &board.dram.bytes()[0x1800..0x1808],
        &[0x45, 0xbb, 0xbb, 0xbb, 0xbb, 0xbb, 0xbb, 0x44]
    );
    assert_eq!(board.blitter.status(), 0x805);
    assert_eq!(signals.gpu & (1 << 4), 1 << 4);
}

#[test]
fn tom_field_digest_survives_retained_capture_and_file_restore() {
    use top_bus::av::{FieldWriter, PixelCode, SourceId, SourceLine, SourceSpan};

    let capture = |split: bool| {
        let mut sys = system(0);
        let raster = &mut sys.machine.sys.board.tom.raster;
        for (addr, word) in [
            (0x2e, 7),
            (0x3e, 1),
            (0x38, 2),
            (0x3a, 2),
            (0x3c, 5),
            (0x48, 2),
            (0x1000, 0xabcd),
            (0x1002, 0x1234),
            (0x28, 0x201),
        ] {
            raster.write(addr, word, u16::MAX);
        }
        let period = sys.jag_timebase().system_period().get();
        let mut recovery = sys.slot();
        let mut lines = [SourceLine::default(); 2];
        let mut spans = [SourceSpan::default(); 16];
        let mut codes = [PixelCode(0); 16];
        let mut video = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        if split {
            let at = Time::jag(3 * period);
            assert!(matches!(
                sys.jag_run_until_av(&mut Play, at, &mut recovery, &mut video, &mut ()),
                RunOutcome::Reached(cut) if cut == at
            ));
            assert_round_trips(&mut sys, |sys| run(sys, &mut Play, 16 * period));
            let mut tools = sys.jag_file_tools().unwrap();
            let mut image = vec![0; tools.bound];
            let len = sys.jag_save_file(&mut image, &mut tools).unwrap();
            sys = system(0);
            sys.jag_load_file(&image[..len], &mut tools).unwrap();
            recovery = sys.slot();
        }
        let at = Time::jag(16 * period);
        assert!(matches!(
            sys.jag_run_until_av(&mut Play, at, &mut recovery, &mut video, &mut ()),
            RunOutcome::Reached(cut) if cut == at
        ));
        let info = sys.jag_last_field_info().unwrap();
        assert_eq!((info.start, info.end), (0, at.edge));
        let field = video.finish_source(info, SourceId::JagTom, 0);
        assert!(field.codes.contains(&PixelCode(0x1100_abcd)));
        assert!(field.codes.contains(&PixelCode(0x1100_1234)));
        field.digest().unwrap()
    };
    assert_eq!(capture(false), capture(true));
}

#[test]
fn authored_cartridge_runs_through_the_retained_av_entry_after_a_cut() {
    let mut boot = firmware(Profile::default());
    let code = [
        0x33, 0xfc, 0x00, 0x19, 0x00, 0xf0, 0x00, 0x00, // MEMCON1, ROMHI
        0x4e, 0xf9, 0x00, 0x80, 0x00, 0x00, // JMP cartridge
    ];
    boot.console.bytes[0x100..0x100 + code.len()].copy_from_slice(&code);
    boot.console = Image::new(&boot.console.bytes);
    let cart = [0x33, 0xfc, 0x58, 0x07, 0x00, 0x00, 0x10, 0x00, 0x60, 0xfe];
    let mut system = System::jag_power_on(boot, Some(&cart), 0, NonZeroU64::MIN).unwrap();
    let mut slot = system.slot();
    let period = system.jag_timebase().system_period().get();
    let paused = Time::jag(13 * period);
    let resumed = Time::jag(1024 * period);
    assert!(matches!(
        system.jag_run_until_av(&mut Play, paused, &mut slot, &mut (), &mut ()),
        RunOutcome::Reached(cut) if cut == paused
    ));
    assert_eq!(&system.jag_dram()[MAILBOX..MAILBOX + 2], &[0; 2]);
    assert!(matches!(
        system.jag_run_until_av(&mut Play, resumed, &mut slot, &mut (), &mut ()),
        RunOutcome::Reached(cut) if cut == resumed
    ));
    assert_eq!(&system.jag_dram()[MAILBOX..MAILBOX + 2], &RESULT);
}

#[derive(Default)]
struct DebugCapture {
    start: bool,
    slot: bool,
    stop_on_gpu_write: bool,
    retained: Vec<(u64, DebugEvent)>,
}
impl super::debug::Debugger for DebugCapture {
    fn check(&mut self, at: u64, events: &[DebugEvent]) -> Option<u64> {
        if self.start
            && events.iter().any(|event| {
                matches!(
                    event,
                    DebugEvent::RiscStart {
                        variant: Variant::Gpu,
                        pc: 0xf0_3000,
                        ..
                    }
                )
            })
        {
            return Some(at);
        }
        if self.slot
            && events.iter().any(|event| {
                matches!(
                    event,
                    DebugEvent::RiscRetire {
                        variant: Variant::Gpu,
                        pc: 0xf0_3002,
                        ..
                    }
                )
            })
        {
            return Some(at + 1);
        }
        if self.stop_on_gpu_write && events.iter().any(|event| matches!(event,
            DebugEvent::DramWrite { access, .. } if access.master == GPU && access.address == 0x1008
        )) {
            return Some(at);
        }
        None
    }

    fn retain(&mut self, at: u64, events: &[DebugEvent]) {
        self.retained
            .extend(events.iter().copied().map(|event| (at, event)));
    }
}

fn debug_gpu_program(sys: &mut System<Jag>) {
    let board = &mut sys.machine.sys.board;
    board.gpu.write_local(0xf0_210c, 7);
    // JR +2; MOVEQ #7,R2; NOP (skipped); STORE R2,(R1); JR -1; NOP.
    for (addr, first, second) in [
        (
            0xf0_3000,
            (53_u32 << 10) | (2 << 5),
            (35 << 10) | (7 << 5) | 2,
        ),
        (0xf0_3004, 57 << 10, (47 << 10) | (1 << 5) | 2),
        (0xf0_3008, (53 << 10) | (31 << 5), 57 << 10),
    ] {
        board.gpu.write_local(addr, first << 16 | second);
        board.sync_gpu_word(addr);
    }
    board.gpu.set_register(0, 1, 0x1008);
    board.gpu.write_local(0xf0_2110, 0xf0_3000);
    board.gpu.write_local(0xf0_2114, 1);
}

#[test]
fn debugger_gpu_branch_retirement_and_dram_effects_keep_the_play_cut() {
    let mut observed = system(0);
    let mut reference = system(0);
    let period = observed.jag_timebase().system_period().get();
    let mut capture = DebugCapture::default();
    let mut recovery = observed.slot();
    let boot = 512 * period;
    observed
        .jag_run_debug_until_av(
            Time::jag(boot),
            &mut recovery,
            &mut capture,
            &mut (),
            &mut (),
        )
        .unwrap();
    run(&mut reference, &mut Play, boot);
    assert!(capture.retained.iter().any(|&(_, event)| matches!(event,
        DebugEvent::DramWrite { access, .. } if access.master == CPU && access.address == 0x1000
    )));

    debug_gpu_program(&mut observed);
    debug_gpu_program(&mut reference);
    capture.start = true;
    let end = Time::jag(1024 * period);
    let cut = observed
        .jag_run_debug_until_av(end, &mut recovery, &mut capture, &mut (), &mut ())
        .unwrap();
    assert!(cut.edge < end.edge);
    assert_eq!(observed.jag_debug_gpu().pc(), 0xf0_3000);
    assert_eq!(observed.jag_debug_gpu().registers(0)[2], 0);
    assert_round_trips(&mut observed, |sys| run(sys, &mut Play, end.edge));
    run(&mut reference, &mut Play, cut.edge);
    assert_eq!(position(&observed), position(&reference));

    capture.start = false;
    capture.slot = true;
    let cut = observed
        .jag_run_debug_until_av(end, &mut recovery, &mut capture, &mut (), &mut ())
        .unwrap();
    assert!(cut.edge < end.edge);
    assert_eq!(observed.jag_debug_gpu().registers(0)[2], 7);
    assert!(capture.retained.iter().any(|&(_, event)| matches!(
        event,
        DebugEvent::RiscRetire {
            variant: Variant::Gpu,
            pc: 0xf0_3000,
            branch: true
        }
    )));
    capture.slot = false;
    capture.stop_on_gpu_write = true;
    let before_write = observed
        .jag_run_debug_until_av(end, &mut recovery, &mut capture, &mut (), &mut ())
        .unwrap();
    assert!(before_write.edge < end.edge);
    assert_eq!(&observed.jag_dram()[0x1008..0x100c], &[0; 4]);
    assert_round_trips(&mut observed, |sys| run(sys, &mut Play, end.edge));
    assert!(!capture.retained.iter().any(|&(_, event)| matches!(event,
        DebugEvent::DramWrite { access, .. } if access.master == GPU
    )));
    capture.stop_on_gpu_write = false;
    observed
        .jag_run_debug_until_av(end, &mut recovery, &mut capture, &mut (), &mut ())
        .unwrap();
    run(&mut reference, &mut Play, end.edge);
    assert_eq!(position(&observed), position(&reference));
    assert!(capture.retained.iter().any(|&(_, event)| matches!(event,
        DebugEvent::DramWrite { access, .. } if access.master == GPU && access.address == 0x1008
            && access.pc == Some(0xf0_3006) && access.data == 7
    )));
}

#[test]
fn debugger_faults_observe_only_the_retained_taken_slot() {
    use top_bus::guest::GuestDiagnosticKind;

    struct FaultCapture {
        enabled: bool,
        found: Vec<(GuestDiagnosticKind, u32)>,
    }

    impl super::debug::Debugger for FaultCapture {
        fn faults_enabled(&self) -> bool {
            self.enabled
        }

        fn check(&mut self, _: u64, _: &[DebugEvent]) -> Option<u64> {
            None
        }

        fn retain(&mut self, _: u64, events: &[DebugEvent]) {
            self.found
                .extend(events.iter().filter_map(|&event| match event {
                    DebugEvent::GuestFault(diagnostic) => {
                        Some((diagnostic.kind, diagnostic.address))
                    }
                    _ => None,
                }));
        }
    }

    let execute = |condition: u32, faults| {
        let mut sys = system(0);
        let period = sys.jag_timebase().system_period().get();
        run(&mut sys, &mut Play, 512 * period);
        debug_gpu_program(&mut sys);
        let board = &mut sys.machine.sys.board;
        // JR +3, MOVEI R0 with its two literal words, then a local loop.
        for (addr, first, second) in [
            (0xf0_3000, (53_u32 << 10) | (3 << 5) | condition, 38 << 10),
            (0xf0_3004, 0x1234, 0xabcd),
        ] {
            board.gpu.write_local(addr, first << 16 | second);
            board.sync_gpu_word(addr);
        }
        let mut capture = FaultCapture {
            enabled: faults,
            found: Vec::new(),
        };
        let mut slot = sys.slot();
        let end = Time::jag(640 * period);
        sys.jag_run_debug_until_av(end, &mut slot, &mut capture, &mut (), &mut ())
            .unwrap();
        (position(&sys), capture.found)
    };

    let (observed, found) = execute(0, true);
    assert_eq!(found, [(GuestDiagnosticKind::JagSlotMove, 0xf0_3002)]);
    let (unobserved, found) = execute(0, false);
    assert!(found.is_empty());
    assert_eq!(observed, unobserved);
    assert!(execute(3, true).1.is_empty());
}

#[test]
fn pad_state_replays_identically_across_a_positional_restore() {
    let held = [
        super::Pad {
            rows: [0x3f, 0x08, 0, 0x11],
            pro: 0x15,
        },
        super::Pad {
            rows: [0x01, 0x10, 0x1f, 0],
            pro: 0,
        },
    ];
    let mut first = system(7);
    let period = first.jag_timebase().system_period().get();
    let mut slot = first.slot();
    let mut run_to = |sys: &mut System<Jag>, at: u64| {
        let at = Time::jag(at * period);
        assert!(matches!(
            sys.jag_run_until_av(&mut Play, at, &mut slot, &mut (), &mut ()),
            RunOutcome::Reached(cut) if cut == at
        ));
    };
    run_to(&mut first, 64);
    first.jag_set_pad(0, held[0]);
    first.jag_set_pad(1, held[1]);
    let saved = position(&first);
    let mut second = system(7);
    second
        .jag_decode(&saved, &mut second.state_scratch())
        .unwrap();
    for port in 0..2 {
        assert_eq!(second.jag_pad(port), held[usize::from(port)]);
    }
    run_to(&mut first, 128);
    run_to(&mut second, 128);
    assert_eq!(position(&first), position(&second));
}

#[test]
fn pending_rotary_mouse_and_armed_port_poll_round_trip() {
    use super::Controller;

    let mut sys = system(0);
    assert!(sys.jag_attach(0, Controller::Rotary));
    assert!(sys.jag_attach(1, Controller::MouseSt));
    sys.jag_move(0, 3, 0);
    sys.jag_move(1, 2, -3);
    sys.jag_set_mouse_buttons(1, 3);
    let select = Beat {
        addr: 0xf1_4000,
        len: 2,
        data: [0x81, 0xfe, 0, 0, 0, 0, 0, 0],
        lanes: 0xc0,
        byte_enable: 0xc0,
        ..Beat::default()
    };
    let ports = &mut sys.machine.sys.board.ports;
    ports.access(select, true, super::JagStandard::Ntsc, true);
    assert_round_trips(&mut sys, |sys| {
        let ports = &mut sys.machine.sys.board.ports;
        let first = ports.access(select, false, super::JagStandard::Ntsc, true);
        let next = ports.access(select, false, super::JagStandard::Ntsc, true);
        assert_eq!(
            first, next,
            "a read disarms both encoders until the next write"
        );
    });
}

#[test]
fn authored_boot_fixture_decides_cartridge_acceptance() {
    // Use a signature stand-in defined by this synthetic firmware. The
    // loader sees the same format and profile in both cases.
    let mut boot = firmware(Profile::default());
    let code = [
        0x33, 0xfc, 0x00, 0x19, 0x00, 0xf0, 0x00, 0x00, // MEMCON1, ROMHI
        0x0c, 0x79, 0x5a, 0x17, 0x00, 0x80, 0x04, 0x08, // CMPI.W #$5A17,$800408
        0x66, 0x06, // BNE to refusal loop
        0x4e, 0xf9, 0x00, 0x80, 0x20, 0x00, // JMP cartridge
        0x60, 0xfe, // refusal loop
    ];
    boot.console.bytes[0x100..0x100 + code.len()].copy_from_slice(&code);
    boot.console = Image::new(&boot.console.bytes);
    let mut cart = vec![0; 0x200a];
    cart[0x400..0x404].copy_from_slice(&[4; 4]);
    cart[0x404..0x408].copy_from_slice(&0x80_2000_u32.to_be_bytes());
    cart[0x2000..].copy_from_slice(&[0x33, 0xfc, 0x58, 0x07, 0x00, 0x00, 0x10, 0x00, 0x60, 0xfe]);

    for (signature, expected) in [(0, [0; 2]), (0x5a17_u16, RESULT)] {
        cart[0x408..0x40a].copy_from_slice(&signature.to_be_bytes());
        let cartridge = super::Cartridge::parse(&cart, super::CartridgeFormat::J64).unwrap();
        for profile in [
            super::ExecutionProfile::Exact,
            super::ExecutionProfile::Play,
        ] {
            let mut sys = power_on_with_profile(boot.clone(), Some(cartridge.clone()), profile);
            let mut slot = sys.slot();
            let end = Time::jag(2048 * sys.jag_timebase().system_period().get());
            assert!(matches!(
                sys.jag_run_until_av(&mut Play, end, &mut slot, &mut (), &mut ()),
                RunOutcome::Reached(cut) if cut == end
            ));
            assert_eq!(sys.jag_dram()[MAILBOX..MAILBOX + 2], expected);
        }
    }
}

#[test]
fn cartridge_file_restores_mid_command_and_busy_save() {
    use super::{SaveKind, device::Device};

    let make = || {
        System::jag_power_on(
            firmware(Profile::default()),
            Some(&[0x60, 0xfe]),
            0,
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let mut sys = make();
    assert!(sys.jag_seed_save(SaveKind::Cartridge, &[0x33; 128]));
    assert!(!sys.jag_seed_save(SaveKind::Cartridge, &[0; 127]));
    let clock = |sys: &mut System<Jag>, data: u16, count: u8| {
        let cart = &mut sys.machine.sys.board.cart;
        for bit in (0..count).rev() {
            let beat = super::bus::Beat {
                addr: 0xf1_4801,
                len: 1,
                data: [u8::from(data & (1 << bit) != 0), 0, 0, 0, 0, 0, 0, 0],
                byte_enable: 0x80,
                ..super::bus::Beat::default()
            };
            assert_eq!(cart.mmio(beat, true, 0), None);
        }
    };
    clock(&mut sys, 0x130, 9); // EWEN
    sys.machine.sys.board.cart.reset();
    clock(&mut sys, 0x145, 9); // WRITE word 5
    clock(&mut sys, 0xab, 8);
    assert_round_trips(&mut sys, |sys| clock(sys, 0xcd, 8));

    let mut tools = sys.jag_file_tools().unwrap();
    let mut bytes = vec![0; tools.bound];
    let len = sys.jag_save_file(&mut bytes, &mut tools).unwrap();
    let mut restored = make();
    restored.jag_load_file(&bytes[..len], &mut tools).unwrap();
    clock(&mut restored, 0xcd, 8);
    let save = restored.jag_save_image(SaveKind::Cartridge).unwrap();
    assert_eq!(save.generation, 1);
    assert_eq!(save.bytes[8..14], [0x33, 0x33, 0xab, 0xcd, 0x33, 0x33]);
    assert!(!restored.machine.sys.board.cart.data_out());

    assert_round_trips(&mut restored, |sys| {
        let device = &mut sys.machine.sys.board.cart;
        device.host_cut(device.deadline().unwrap());
        assert!(device.data_out());
    });
    let len = restored.jag_save_file(&mut bytes, &mut tools).unwrap();
    let mut busy = make();
    busy.jag_load_file(&bytes[..len], &mut tools).unwrap();
    let device = &mut busy.machine.sys.board.cart;
    let deadline = device.deadline().unwrap();
    device.host_cut(deadline - 1);
    assert!(!device.data_out());
    device.host_cut(deadline);
    assert!(device.data_out());
}

#[path = "op_tests.rs"]
mod op_tests;

mod cd {
    use alloc::sync::Arc;

    use top_bus::CycleKind;

    use super::*;
    use crate::{
        CdIndex, CdLayout, CdMedia, CdRawStatus, CdSector, CdSession, CdTrack, CdTrackExtent,
    };

    const SECTOR_BYTES: usize = 2352;
    const STORED_GAP: u32 = 154;
    const BOOT_INDEX: u32 = 155;
    const MARKER: [u8; 4] = *b"ATRI";

    fn disc(readable: bool) -> CdMedia {
        let sessions = vec![
            CdSession {
                first_track: 1,
                last_track: 1,
                start: 150,
                lead_out: 152,
            },
            CdSession {
                first_track: 2,
                last_track: 2,
                start: 153,
                lead_out: 155,
            },
        ];
        let tracks: Vec<_> = sessions
            .iter()
            .map(|session| CdTrack {
                start: session.start,
                index_one: session.start,
                data: false,
            })
            .collect();
        let extents: Vec<_> = sessions
            .iter()
            .map(|session| CdTrackExtent {
                start: session.start,
                stored_start: session.start,
                index_one: session.start,
                program_end: session.lead_out,
                raw_program_end: session.lead_out,
                end: session.lead_out,
                indices: vec![CdIndex {
                    number: 1,
                    absolute: session.start,
                }]
                .into_boxed_slice(),
                stored_pregap: CdRawStatus::Stored,
                virtual_pregap: CdRawStatus::Synthesized,
            })
            .collect();
        let layout =
            CdLayout::new(sessions.into_boxed_slice(), extents.into_boxed_slice()).unwrap();
        let disc = CdMedia::with_layout(tracks.into_boxed_slice(), Arc::new(layout)).unwrap();
        if !readable {
            return disc;
        }
        let mut raw = [0; 2352];
        for pair in raw.chunks_exact_mut(4) {
            pair.copy_from_slice(&[0x22, 0x11, 0x44, 0x33]);
        }
        disc.with_sectors(
            // A disc with a layout stores its timeline from frame 0.
            (0..155)
                .map(|frame| CdSector {
                    raw: if frame < 150 { [0; SECTOR_BYTES] } else { raw },
                    subcode: [0; 96],
                })
                .collect(),
        )
        .unwrap()
    }

    fn expansion(readable: bool) -> System<Jag> {
        with_disc(disc(readable))
    }

    fn with_disc(disc: CdMedia) -> System<Jag> {
        with_speed(disc, super::super::CdSpeed::Native)
    }

    fn with_speed(disc: CdMedia, speed: super::super::CdSpeed) -> System<Jag> {
        let profile = Profile {
            board: Board::Cd,
            ..Profile::default()
        };
        let mut fw = firmware(profile);
        fw.expansion = Some(Image::new(&vec![0x5a; 0x4_0000]));
        System::jag_power_on_with_options(
            fw,
            Some(
                super::super::Cartridge::parse(&[0xa5, 0xa5], super::super::CartridgeFormat::Raw)
                    .unwrap(),
            ),
            Arc::from([disc]),
            0,
            NonZeroU64::MIN,
            super::super::JagOptions {
                cd_speed: speed,
                ..Default::default()
            },
        )
        .unwrap()
    }

    fn data_disc(
        virtual_status: CdRawStatus,
        stored_status: CdRawStatus,
        program_raw: bool,
    ) -> (CdMedia, Vec<u8>) {
        let first = disc(false);
        let original = first.layout().unwrap();
        let mut sessions = original.sessions().to_vec();
        let mut extents = original.tracks().to_vec();
        let mut tracks = first.tracks().to_vec();
        let lead_out = BOOT_INDEX + 1;
        sessions[1].lead_out = lead_out;
        tracks[1].index_one = BOOT_INDEX;
        extents[1] = CdTrackExtent {
            start: STORED_GAP - 1,
            stored_start: STORED_GAP,
            index_one: BOOT_INDEX,
            program_end: lead_out,
            raw_program_end: if program_raw { lead_out } else { BOOT_INDEX },
            end: lead_out,
            indices: vec![
                CdIndex {
                    number: 0,
                    absolute: STORED_GAP,
                },
                CdIndex {
                    number: 1,
                    absolute: BOOT_INDEX,
                },
            ]
            .into_boxed_slice(),
            stored_pregap: stored_status,
            virtual_pregap: virtual_status,
        };
        let empty = CdSector {
            raw: [0; SECTOR_BYTES],
            subcode: [0; 96],
        };
        let mut sectors = vec![empty; usize::try_from(lead_out).unwrap()];
        let mut guest = vec![0x77; 2 * SECTOR_BYTES];
        guest[..60].copy_from_slice(&MARKER.repeat(15)); // One word short of sync.
        guest[60..64].copy_from_slice(&[0x11, 0x22, 0x33, 0x45]);
        let sync = SECTOR_BYTES - 32;
        guest[sync..sync + 64].copy_from_slice(&MARKER.repeat(16));
        guest[sync + 64..sync + 68].copy_from_slice(&[0x12, 0x34, 0xab, 0xcd]);
        for (sector, bytes) in sectors[STORED_GAP as usize..]
            .iter_mut()
            .zip(guest.chunks_exact(SECTOR_BYTES))
        {
            for (bin, words) in sector.raw.chunks_exact_mut(2).zip(bytes.chunks_exact(2)) {
                bin.copy_from_slice(&[words[1], words[0]]);
            }
        }
        let layout =
            CdLayout::new(sessions.into_boxed_slice(), extents.into_boxed_slice()).unwrap();
        let media = CdMedia::with_layout(tracks.into_boxed_slice(), Arc::new(layout))
            .unwrap()
            .with_sectors(sectors.into_boxed_slice())
            .unwrap();
        (media, guest)
    }

    fn seek_msf(sys: &mut System<Jag>, mode: u16, frame: u16) -> u64 {
        let period = sys.jag_timebase().sector_period(false);
        sample(sys, period);
        access(sys, 4, Some(1 << 16));
        access(sys, 0x10, Some(7));
        command(sys, 0x1500 | mode);
        assert_eq!(reply(sys), 0x1700 | mode);
        command(sys, 0x1102);
        let seek = command(sys, 0x1200 | frame);
        sample(sys, seek + period);
        let turn = sys.machine.sys.board.cd.as_ref().unwrap().drive.turn();
        initial_playback_start(sys, seek + period + turn)
    }

    fn initial_playback_start(sys: &System<Jag>, ready: u64) -> u64 {
        let pair = sys.jag_timebase().serial_pair_period(false);
        ready.div_ceil(pair) * pair
    }

    fn access(sys: &mut System<Jag>, offset: u8, value: Option<u32>) -> u32 {
        use super::super::device::Device;
        let edge = sys.cut().edge;
        let mut data = [0; 8];
        data[..4].copy_from_slice(&value.unwrap_or_default().to_be_bytes());
        let cd = sys.machine.sys.board.cd.as_mut().unwrap();
        let result = cd
            .mmio(
                Beat {
                    target: Target::Butch,
                    addr: 0xdf_ff00 + u32::from(offset),
                    len: 4,
                    data,
                    byte_enable: 0xf0,
                    lanes: 0xf0,
                },
                value.is_some(),
                edge,
            )
            .unwrap();
        if value.is_some() {
            cd.effects(edge, &mut Signals::default());
        }
        u32::try_from(result).unwrap()
    }

    fn sample(sys: &mut System<Jag>, at: u64) -> Signals {
        use super::super::device::Device;
        sys.machine.set_cut(Time::jag(at));
        let cd = sys.machine.sys.board.cd.as_mut().unwrap();
        let mut signals = Signals::default();
        cd.sample_observed(at, true, &mut signals, &mut ());
        cd.effects(at, &mut signals);
        signals
    }

    fn command(sys: &mut System<Jag>, word: u16) -> u64 {
        let cd = sys.machine.sys.board.cd.as_ref().unwrap();
        let at = sys.cut().edge + cd.drive.turn();
        access(sys, 8, Some(u32::from(word)));
        assert_eq!(access(sys, 0, None) & (1 << 12), 0);
        sample(sys, at);
        assert_ne!(access(sys, 0, None) & (1 << 12), 0);
        at
    }

    fn reply(sys: &mut System<Jag>) -> u16 {
        let turn = sys.machine.sys.board.cd.as_ref().unwrap().drive.turn();
        sample(sys, sys.cut().edge + turn);
        assert_ne!(access(sys, 0, None) & (1 << 13), 0);
        access(sys, 4, None);
        assert_ne!(access(sys, 0, None) & (1 << 13), 0);
        let value = access(sys, 8, None);
        assert_eq!(access(sys, 0, None) & (1 << 13), 0);
        u16::try_from(value & 0xffff).unwrap()
    }

    // The DSA reply dialect follows the single-source baseline in Butch notes 2–3.
    #[test]
    fn cd_transport_two_sessions_and_tray_generation() {
        let mut sys = expansion(true);
        let sector = sys.jag_timebase().sector_period(false);
        sample(&mut sys, sector);
        access(&mut sys, 4, Some(1 << 16));
        command(&mut sys, 0x0301);
        for expected in [0x2002, 0x2102, 0x2200, 0x2302, 0x2405, 0x0400] {
            assert_eq!(reply(&mut sys), expected);
        }
        command(&mut sys, 0x1400);
        for expected in [0x6001, 0x6101, 0x6200, 0x6302, 0x6400] {
            assert_eq!(reply(&mut sys), expected);
        }
        let turn = sys.machine.sys.board.cd.as_ref().unwrap().drive.turn();
        let next = sys.cut().edge + turn;
        sample(&mut sys, next);
        assert_eq!(access(&mut sys, 0, None) & (1 << 13), 0);
        assert_eq!(access(&mut sys, 8, None), 0xffff_0400);

        let seek = command(&mut sys, 0x0102);
        command(&mut sys, 0x0200);
        sample(&mut sys, seek + sector);
        assert_eq!(reply(&mut sys), 0x0102);
        assert_eq!(reply(&mut sys), 0x0200);
        let seek = command(&mut sys, 0x0102);
        assert!(sys.jag_set_cd_tray(true, Some(0)));
        assert!(sys.jag_set_cd_tray(false, None));
        sample(&mut sys, seek + sector + turn);
        assert_eq!(access(&mut sys, 0, None) & (1 << 13), 0);
        command(&mut sys, 0x0300);
        assert_eq!(reply(&mut sys), 0x0408);

        assert!(sys.jag_set_cd_tray(false, Some(0)));
        command(&mut sys, 0x5400);
        assert_eq!(reply(&mut sys), 0x5400);
        let ready = sys
            .machine
            .sys
            .board
            .cd
            .as_ref()
            .unwrap()
            .drive
            .deadline(sys.cut().edge, false)
            .unwrap();
        sample(&mut sys, ready);
        command(&mut sys, 0x5400);
        assert_eq!(reply(&mut sys), 0x5402);
    }

    #[test]
    fn device_debug_observes_dsa_and_first_audio_sector() {
        #[derive(Default)]
        struct Events(Vec<DebugEvent>);

        impl super::super::debug::Capture for Events {
            const ENABLED: bool = true;

            fn push(&mut self, event: DebugEvent) {
                self.0.push(event);
            }

            fn audio_enabled(&self) -> bool {
                true
            }

            fn cd_enabled(&self) -> bool {
                true
            }
        }

        let mut sys = expansion(true);
        let grid = sys.jag_timebase();
        let period = grid.sector_period(false);
        sample(&mut sys, period);
        access(&mut sys, 4, Some(1 << 16));
        access(&mut sys, 0x10, Some(7));
        access(&mut sys, 8, Some(0x0101));

        let (second, tracks) = sys.jag_debug_toc(1).unwrap();
        assert_eq!((second.first_track, second.lead_out), (2, 155));
        assert_eq!(tracks.len(), 1);
        assert!(sys.jag_debug_toc(2).is_none());

        let mut events = Events::default();
        let cd = sys.machine.sys.board.cd.as_mut().unwrap();
        let turn = cd.drive.turn();
        let seek = period + turn;
        let done = seek + period;
        let mut pins = Signals::default();
        let pair = grid.serial_pair_period(false);
        cd.sample_observed(seek, true, &mut pins, &mut events);
        cd.sample_observed(done, true, &mut pins, &mut events);
        let reply_at = done + turn;
        cd.sample_observed(reply_at, true, &mut pins, &mut events);
        let playback_at = reply_at.div_ceil(pair) * pair;
        if playback_at != reply_at {
            cd.sample_observed(playback_at, true, &mut pins, &mut events);
        }
        assert!(events.0.contains(&DebugEvent::DsaCommand(0x0101)));
        assert!(events.0.contains(&DebugEvent::DsaReply(0x0101)));
        assert!(events.0.contains(&DebugEvent::CdSector {
            disc: Some(0),
            frame: 150,
            readable: true,
        }));
        assert!(events.0.contains(&DebugEvent::CdAudio([0x1122, 0x3344])));
        assert!(pins.jerry_serial.is_some());
    }

    #[test]
    fn cd_native_data_cadence_audio_pins_and_bad_sector() {
        for (mode, double) in [(0x01, false), (0x02, false), (0x09, false), (0x0a, true)] {
            let mut sys = expansion(true);
            let grid = sys.jag_timebase();
            let sector = grid.sector_period(false);
            sample(&mut sys, sector);
            access(&mut sys, 0, Some((1 << 18) | 3));
            access(&mut sys, 4, Some(1 << 16));
            access(&mut sys, 0x10, Some(7));
            command(&mut sys, 0x1500 | mode);
            assert_eq!(reply(&mut sys), 0x1700 | mode);
            let seek = command(&mut sys, 0x0101);
            sample(&mut sys, seek + sector);
            let turn = sys.machine.sys.board.cd.as_ref().unwrap().drive.turn();
            let start = initial_playback_start(&sys, seek + sector + turn);
            let half = grid.external_half_period(double);
            let system = grid.system_period().get();
            let mut jerry = top_jerry::Jerry::default();
            jerry.write(0xa156, 0x14, 0xffff, start, system);
            for edge in 0..=8 * 64 {
                let at = start + edge * half;
                let signal = sample(&mut sys, at);
                assert!(signal.jerry_serial.is_some());
                let _ = jerry.sample(at, system, signal.jerry_serial);
                assert_eq!(signal.jerry, u8::from(edge == 8 * 64));
            }
            assert_eq!(jerry.read(0xa14a, start, system), Some(0x1122));
            assert_eq!(jerry.read(0xa14e, start, system), Some(0x3344));
            assert_ne!(access(&mut sys, 0, None) & (1 << 9), 0);
            for port in [0x24, 0x28, 0x24, 0x28, 0x24, 0x28, 0x24, 0x28] {
                assert_eq!(access(&mut sys, port, None), 0x3344_1122);
            }
            assert_eq!(access(&mut sys, 0x10, None) & 0x10, 0);
        }

        let mut sys = expansion(false);
        let sector = sys.jag_timebase().sector_period(false);
        sample(&mut sys, sector);
        access(&mut sys, 4, Some(1 << 16));
        access(&mut sys, 0x10, Some(7));
        command(&mut sys, 0x113c); // Invalid MSF seconds (60).
        let bad_seek = command(&mut sys, 0x1200);
        assert!(bad_seek > sector);
        assert_eq!(reply(&mut sys), 0x0401);
        let seek = command(&mut sys, 0x0101);
        sample(&mut sys, seek + sector);
        let turn = sys.machine.sys.board.cd.as_ref().unwrap().drive.turn();
        let start = initial_playback_start(&sys, seek + sector + turn);
        let pins = sample(&mut sys, start).jerry_serial.unwrap();
        assert!(pins.word_select && !pins.clock && !pins.data);
        assert_ne!(access(&mut sys, 0, None) & (1 << 14), 0);
        assert_eq!(access(&mut sys, 0x24, None), 0);
    }

    #[test]
    fn fixed_data_speed_sustains_two_sectors_with_fifo_overrun() {
        use super::super::CdSpeed;

        for (speed, mode, double) in [
            (CdSpeed::Native, 0x09, false),
            (CdSpeed::Native, 0x0a, true),
            (CdSpeed::X1, 0x0a, false),
            (CdSpeed::X2, 0x09, true),
            (CdSpeed::X2, 0x02, false),
        ] {
            let mut sys = with_speed(disc(true), speed);
            let stock = with_disc(disc(true));
            assert_eq!(
                sys.jag_state_identity() == stock.jag_state_identity(),
                speed == CdSpeed::Native
            );
            let grid = sys.jag_timebase();
            let start = seek_msf(&mut sys, mode, 0);
            let half = grid.external_half_period(double);
            let end = start + 2 * grid.sector_period(double);
            // Do not drain the 16-pair FIFO. The serializer continues
            // through both sectors and clocks out the last bit.
            for at in (start..=end + half).step_by(usize::try_from(half).unwrap()) {
                assert!(sample(&mut sys, at).jerry_serial.is_some());
            }
            let idle_half = grid.external_half_period(false);
            let pins = sample(&mut sys, end + 2 * idle_half).jerry_serial.unwrap();
            assert!(pins.word_select && !pins.clock && !pins.data);
            for _ in 0..16 {
                assert_eq!(access(&mut sys, 0x24, None), 0x3344_1122);
            }
            assert_eq!(access(&mut sys, 0x24, None), 0);
        }
    }

    #[test]
    fn retail_or_cartridge_launch_refuses_an_unqualified_cd_override() {
        use super::super::{CdSpeed, JagBootError, JagOptions};

        let mut cd = firmware(Profile {
            board: Board::Cd,
            ..Profile::default()
        });
        cd.console_class = Console::SeriesK;
        for firmware in [firmware(Profile::default()), cd] {
            for speed in [CdSpeed::X1, CdSpeed::X2] {
                assert!(matches!(
                    System::jag_power_on_with_options(
                        firmware.clone(),
                        None,
                        Arc::from([]),
                        0,
                        NonZeroU64::MIN,
                        JagOptions {
                            cd_speed: speed,
                            ..Default::default()
                        },
                    ),
                    Err(JagBootError::CdSpeedUnavailable)
                ));
            }
        }
    }

    #[test]
    fn cd_speed_change_waits_for_the_next_sector() {
        let mut sys = expansion(true);
        let grid = sys.jag_timebase();
        let sector = grid.sector_period(false);
        let half = grid.external_half_period(false);
        sample(&mut sys, sector);
        access(&mut sys, 4, Some(1 << 16));
        access(&mut sys, 0x10, Some(3));
        command(&mut sys, 0x1509);
        assert_eq!(reply(&mut sys), 0x1709);
        let seek = command(&mut sys, 0x0101);
        sample(&mut sys, seek + sector);
        let turn = sys.machine.sys.board.cd.as_ref().unwrap().drive.turn();
        let start = initial_playback_start(&sys, seek + sector + turn);

        for edge in 0..sector / half {
            let at = start + edge * half;
            assert!(sample(&mut sys, at).jerry_serial.is_some());
            let cd = sys.machine.sys.board.cd.as_mut().unwrap();
            if edge == 1 {
                cd.drive.command(0x150a, at, &mut cd.chip);
            }
            assert_eq!(cd.drive.deadline(at + 1, true), Some(at + half));
        }

        let boundary = start + sector;
        assert!(sample(&mut sys, boundary).jerry_serial.is_some());
        let cd = sys.machine.sys.board.cd.as_ref().unwrap();
        assert_eq!(
            cd.drive.deadline(boundary + 1, true),
            Some(boundary + grid.external_half_period(true))
        );
    }

    #[test]
    fn cd_sync_and_payload_cross_stored_pregap_boundary() {
        let (media, expected) = data_disc(CdRawStatus::Synthesized, CdRawStatus::Stored, true);
        let mut sys = with_disc(media);
        let grid = sys.jag_timebase();
        let start = seek_msf(&mut sys, 0x0a, 4);
        let half = grid.external_half_period(true);
        let system = grid.system_period().get();
        let mut jerry = top_jerry::Jerry::default();
        jerry.write(0xa156, 0x14, 0xffff, start, system);
        let mut received = Vec::new();
        // Include the leading false marker, both halves of the real marker
        // and the payload. Clock one more bit to latch the last right word.
        let pair_count = SECTOR_BYTES / 4 + 9;
        for edge in 0..=u64::try_from(pair_count).unwrap() * 64 + 1 {
            let at = start + edge * half;
            let signals = sample(&mut sys, at);
            assert!(signals.jerry_serial.is_some());
            let _ = jerry.sample(at, system, signals.jerry_serial);
            if edge != 0 && edge % 64 == 0 && received.len() < pair_count * 4 {
                let port = if edge & 64 == 0 { 0x24 } else { 0x28 };
                received.extend_from_slice(&access(&mut sys, port, None).to_be_bytes());
            }
        }
        assert_eq!(received, expected[2..][..pair_count * 4]);
        let sync = MARKER.repeat(16);
        assert_eq!(
            received.windows(sync.len()).position(|bytes| bytes == sync),
            Some(SECTOR_BYTES - 32 - 2)
        );
        assert_eq!(jerry.read(0xa14a, start, system), Some(0x1234));
        assert_eq!(jerry.read(0xa14e, start, system), Some(0xabcd));
    }

    #[test]
    fn cd_declared_and_missing_pregaps() {
        for mode in [1, 9] {
            for status in [CdRawStatus::Synthesized, CdRawStatus::Unavailable] {
                let (media, _) = data_disc(status, CdRawStatus::Stored, true);
                let mut sys = with_disc(media);
                let start = seek_msf(&mut sys, mode, 3);
                let pins = sample(&mut sys, start).jerry_serial.unwrap();
                let missing = status == CdRawStatus::Unavailable;
                assert!(pins.word_select && !pins.clock && !pins.data);
                assert_eq!(access(&mut sys, 0, None) & (1 << 14) != 0, missing);
                // The first FIFO entry completes with the second left word.
                assert_eq!(access(&mut sys, 0x10, None) & 0x10, 0);
                let half = sys.jag_timebase().external_half_period(false);
                for edge in 1..=64 {
                    sample(&mut sys, start + edge * half);
                }
                assert_eq!(access(&mut sys, 0x10, None) & 0x10 == 0, missing);
                assert_eq!(access(&mut sys, 0x24, None), 0);
            }
        }

        for mode in [1, 9] {
            let (media, _) = data_disc(CdRawStatus::Synthesized, CdRawStatus::Unavailable, true);
            let mut sys = with_disc(media);
            let start = seek_msf(&mut sys, mode, 4);
            let pins = sample(&mut sys, start).jerry_serial.unwrap();
            let data = mode & 8 != 0;
            assert!(pins.word_select && !pins.clock && !pins.data);
            assert_eq!(access(&mut sys, 0, None) & (1 << 14) != 0, data);
            let half = sys.jag_timebase().external_half_period(false);
            for edge in 1..=64 {
                sample(&mut sys, start + edge * half);
            }
            assert_eq!(
                access(&mut sys, 0x24, None),
                if data { 0 } else { 0x5249_4154 }
            );
        }
    }

    #[test]
    fn cd_undumped_session_pause_is_silent_and_seekable() {
        for mode in [1, 9] {
            let mut sys = with_disc(disc(true));
            let start = seek_msf(&mut sys, mode, 2);
            let half = sys.jag_timebase().external_half_period(false);
            let edges = sys.jag_timebase().sector_period(false) / half;
            // One pause frame, then the first pair of the second session.
            let mut first = [0; 2];
            for edge in 0..edges + 64 {
                let pins = sample(&mut sys, start + edge * half).jerry_serial.unwrap();
                if edge < edges {
                    assert!(!pins.data);
                } else if pins.clock && edge > edges + 1 {
                    let half = usize::from(edge > edges + 33);
                    first[half] = first[half] << 1 | u32::from(pins.data);
                }
            }
            assert_eq!(first, [0x1122, 0x3344 >> 1]);
            assert_eq!(access(&mut sys, 0, None) & (1 << 14), 0);
        }
    }

    #[test]
    fn cd_unavailable_next_sector_finishes_last_good_serial_word() {
        let (media, _) = data_disc(CdRawStatus::Synthesized, CdRawStatus::Stored, false);
        let mut sys = with_disc(media);
        let grid = sys.jag_timebase();
        let start = seek_msf(&mut sys, 9, 4);
        let half = grid.external_half_period(false);
        let system = grid.system_period().get();
        let boundary = grid.sector_period(false) / half;
        let mut jerry = top_jerry::Jerry::default();
        jerry.write(0xa156, 0x14, 0xffff, start, system);
        for edge in 0..=boundary + 1 {
            let at = start + edge * half;
            let signals = sample(&mut sys, at);
            assert!(signals.jerry_serial.is_some());
            let _ = jerry.sample(at, system, signals.jerry_serial);
            if edge != 0 && edge % 64 == 0 && edge < boundary {
                assert_ne!(access(&mut sys, 0x24, None), 0);
            }
        }
        assert_ne!(access(&mut sys, 0, None) & (1 << 14), 0);
        assert_eq!(access(&mut sys, 0x10, None) & 0x10, 0);
        assert_eq!(jerry.read(0xa14e, start, system), Some(0x5249));
        let pins = sample(&mut sys, start + (boundary + 2) * half)
            .jerry_serial
            .unwrap();
        assert!(pins.word_select && !pins.clock && !pins.data);
    }

    // Idle SSI behavior follows the single-source baseline in Butch note 6.
    #[test]
    fn cd_stop_pause_and_resume_keep_slave_ssi_cadence() {
        let mut sys = expansion(true);
        let grid = sys.jag_timebase();
        let sector = grid.sector_period(false);
        let system = grid.system_period().get();
        let half = grid.external_half_period(false);
        sample(&mut sys, sector);
        access(&mut sys, 4, Some(1 << 16));
        access(&mut sys, 0x10, Some(7));
        access(&mut sys, 0x14, Some(0xf2));
        let seek = command(&mut sys, 0x0101);
        let seeking = seek.div_ceil(64 * half) * 64 * half;
        for edge in 0..64 {
            let pins = sample(&mut sys, seeking + edge * half)
                .jerry_serial
                .unwrap();
            assert!(!pins.data);
        }
        assert_eq!(access(&mut sys, 0x18, None), 0);
        assert_eq!(access(&mut sys, 0, None) & ((1 << 10) | (1 << 14)), 0);
        sample(&mut sys, seek + sector);
        let turn = sys.machine.sys.board.cd.as_ref().unwrap().drive.turn();
        let start = initial_playback_start(&sys, seek + sector + turn);
        let mut jerry = top_jerry::Jerry::default();
        jerry.write(0xa156, 0x14, 0xffff, start, system);

        for edge in 0..7 * 64 {
            let at = start + edge * half;
            let phase = edge % 64;
            let frame = edge / 64;
            let signal = sample(&mut sys, at);
            let pins = signal.jerry_serial.unwrap();
            let cd = sys.machine.sys.board.cd.as_ref().unwrap();
            assert_eq!(cd.serial_data(at + half - 1), Some(pins.data));
            assert_eq!(pins.clock, phase % 2 == 1);
            assert_eq!(pins.word_select, phase < 32);
            let received = jerry.sample(at, system, Some(pins));
            assert_eq!(
                jerry.settle(received.sources, None).contains(1),
                phase == 32
            );

            if phase == 13 {
                let cd = sys.machine.sys.board.cd.as_mut().unwrap();
                match frame {
                    0 => {
                        assert_eq!(cd.drive.deadline(at + 1, false), Some(start + 64 * half));
                        cd.drive.command(0x0400, at, &mut cd.chip);
                    }
                    2 => cd.drive.command(0x0500, at, &mut cd.chip),
                    3 => {
                        assert_eq!(cd.chip.fifo_view().len, 1);
                        cd.chip.flush_fifo();
                        cd.drive.command(0x0200, at, &mut cd.chip);
                    }
                    _ => {}
                }
                if [0, 3].contains(&frame) {
                    access(&mut sys, 0x14, Some(0xf2)); // Acknowledge the real sector.
                }
            }
            if [1, 2, 4, 5, 6].contains(&frame) {
                assert!(!pins.data);
                assert_eq!(access(&mut sys, 0x10, None) & 0x10, 0);
                assert_eq!(access(&mut sys, 0x18, None), 0);
                assert_eq!(access(&mut sys, 0, None) & ((1 << 10) | (1 << 14)), 0);
            }
            if phase == 1 && [1, 2, 4, 5, 6].contains(&frame) {
                let right = if [1, 4].contains(&frame) { 0x3344 } else { 0 };
                assert_eq!(jerry.read(0xa14e, at, system), Some(right));
            }
            if phase == 33 {
                let left = if [0, 3].contains(&frame) { 0x1122 } else { 0 };
                assert_eq!(jerry.read(0xa14a, at, system), Some(left));
            }
        }
    }

    #[test]
    fn cd_idle_midframe_restore_and_listener_gate() {
        let mut sys = expansion(true);
        assert!(sys.jag_set_cd_tray(false, None));
        let grid = sys.jag_timebase();
        let system = grid.system_period().get();
        let half = grid.external_half_period(false);
        let chip = &mut sys.machine.sys.board.jerry.chip;
        chip.write(0xa156, 0x15, 0xffff, 0, system);
        access(&mut sys, 0x10, Some(7));
        let cd = sys.machine.sys.board.cd.as_ref().unwrap();
        assert_eq!(cd.deadline(0, false), None);
        assert_eq!(cd.deadline(0, true), Some(0));
        run(&mut sys, &mut Play, 11 * half + 1);
        let now = sys.cut().edge;
        let chip = &mut sys.machine.sys.board.jerry.chip;
        chip.write(0xa156, 0x14, 0xffff, now, system);
        run(&mut sys, &mut Play, 81 * half + 1);
        assert_eq!(
            sys.machine
                .sys
                .board
                .jerry
                .chip
                .read(0xa152, 81 * half, system),
            Some(1)
        );
        assert_eq!(sys.jag_debug_audio().half_period, Some(half));
        assert_eq!(sys.jag_debug_audio().rx, [0; 2]);
        assert_eq!(access(&mut sys, 0x10, None) & 0x10, 0);
        assert_round_trips(&mut sys, |sys| {
            run(sys, &mut Play, 128 * half + 1);
            assert_eq!(sys.jag_debug_audio().rx, [0; 2]);
            assert_eq!(access(sys, 0x10, None) & 0x10, 0);
        });
        let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut slot = sys.slot();
        sys.save(&mut slot).unwrap();
        run(&mut sys, &mut exact, 128 * half + 1);
        let expected = position(&sys);
        sys.load(&mut slot).unwrap();
        run(&mut sys, &mut Play, 128 * half + 1);
        assert_eq!(position(&sys), expected);
    }

    #[test]
    fn play_cd_idle_serial_survives_clock_source_changes() {
        use top_state::{Pod, Xxh64};

        let firmware = firmware(Profile {
            board: Board::Cd,
            ..Profile::default()
        });
        let mut exact = power_on_with_profile(
            firmware.clone(),
            None,
            super::super::ExecutionProfile::Exact,
        );
        let mut play = power_on_with_profile(firmware, None, super::super::ExecutionProfile::Play);
        let period = exact.jag_timebase().system_period().get();
        let serial = |sys: &System<Jag>| {
            let mut hash = Xxh64::new(0);
            sys.machine.sys.board.jerry.chip.put_file(&mut hash);
            hash.finish()
        };
        for sys in [&mut exact, &mut play] {
            access(sys, 0x10, Some(7));
        }
        let mut observed = Inspect::trace(Trace::default(), TableKind::Exact);
        for (mode, clocks) in [(0x14, 512), (0x15, 2048), (0x14, 2816)] {
            for sys in [&mut exact, &mut play] {
                let at = sys.cut().edge;
                sys.machine
                    .sys
                    .board
                    .jerry
                    .chip
                    .write(0xa156, mode, u16::MAX, at, period);
            }
            run(&mut exact, &mut observed, clocks * period);
            run(&mut play, &mut Play, clocks * period);
            assert_eq!(serial(&play), serial(&exact));
            assert_eq!(play.jag_debug_audio().rx, [0; 2]);
            assert_eq!(access(&mut play, 0x10, None) & 0x10, 0);
        }
    }

    #[test]
    fn cd_midword_restore_preserves_jerry_pins_and_fifo() {
        let (media, _) = data_disc(CdRawStatus::Synthesized, CdRawStatus::Stored, true);
        let mut baseline = with_disc(media.clone());
        let mut split = with_disc(media.clone());
        let mut restored = with_disc(media);
        let grid = baseline.jag_timebase();
        let sector = grid.sector_period(false);
        let half = grid.external_half_period(true);
        let turn = baseline.machine.sys.board.cd.as_ref().unwrap().drive.turn();
        let command_at = sector + 1;
        let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut baseline, &mut exact, command_at);
        run(&mut split, &mut Play, command_at);
        for sys in [&mut baseline, &mut split] {
            sys.machine.sys.board.jerry.chip.write(
                0xa156,
                0x14,
                0xffff,
                command_at,
                grid.system_period().get(),
            );
            access(sys, 4, Some(1 << 16));
            access(sys, 0x10, Some(7));
            access(sys, 8, Some(0x150a));
        }
        let seek_at = command_at + 2 * turn + 1;
        run(&mut baseline, &mut exact, seek_at);
        run(&mut split, &mut Play, seek_at);
        for sys in [&mut baseline, &mut split] {
            access(sys, 8, None);
            access(sys, 8, Some(0x0102));
        }
        let serial_at = initial_playback_start(&split, seek_at + sector + 2 * turn);
        run(&mut split, &mut Play, serial_at + 13 * half);
        let end = serial_at + 200 * half;
        assert_round_trips(&mut split, |sys| run(sys, &mut Play, end));
        assert_round_trips(&mut split, |sys| {
            assert!(sys.jag_set_cd_tray(true, Some(0)));
            run(sys, &mut Play, end);
            assert_eq!(
                access(sys, 0x10, None) & 0x10,
                0,
                "eject clears queued data"
            );
        });
        let snapshot = position(&split);
        restored
            .jag_decode(&snapshot, &mut restored.state_scratch())
            .unwrap();

        run(&mut baseline, &mut exact, end);
        run(&mut split, &mut Play, end);
        run(&mut restored, &mut Play, end);
        assert_eq!(position(&split), position(&baseline));
        assert_eq!(position(&restored), position(&baseline));
        assert_eq!(access(&mut baseline, 0x24, None), 0x5249_4154);
        assert_eq!(access(&mut restored, 0x28, None), 0x5249_4154);
        let jerry = &restored.machine.sys.board.jerry.chip;
        assert_eq!(
            jerry.read(0xa14a, end, grid.system_period().get()),
            Some(0x4154)
        );
        assert_eq!(
            jerry.read(0xa14e, end, grid.system_period().get()),
            Some(0x5249)
        );

        // Jerry still receives routed media data when it drives its bit clock.
        let system = grid.system_period().get();
        access(&mut split, 0x10, Some(4)); // Leave FIFO enabled and turn off the serial route.
        for (sys, routed) in [(&mut split, false), (&mut restored, true)] {
            sys.machine
                .sys
                .board
                .jerry
                .chip
                .write(0xa156, 0x15, 0xffff, end, system);
            run(sys, &mut Play, end + 2048 * system);
            for word in sys.jag_debug_audio().rx {
                assert_eq!(word != 0 && word != u16::MAX, routed);
            }
        }
    }

    fn storage(part: Option<super::super::MemoryTrack>) -> System<Jag> {
        let boot = Firmware::synthetic_cd(&[], &[0x12, 0x34]);
        let boot = match part {
            Some(part) => boot.with_memory_track(part),
            None => boot,
        };
        let cart = part.map(|_| {
            super::super::Cartridge::parse(&[0x60, 0xfe], super::super::CartridgeFormat::Raw)
                .unwrap()
        });
        let mut sys = System::jag_power_on_cartridge(boot, cart, 0, NonZeroU64::MIN).unwrap();
        sys.machine.sys.board.state.overlay_done = true;
        sys.machine.sys.bus.state.memcon1 = 3;
        sys
    }

    fn track_word(sys: &mut System<Jag>, offset: u32, data: Option<u16>, at: u64) -> u16 {
        let board = &mut sys.machine.sys.board;
        let bus = &mut sys.machine.sys.bus;
        let addr = 0x80_0000 + 4 * offset;
        let kind = if data.is_some() {
            CycleKind::Write
        } else {
            CycleKind::Read
        };
        let mut bytes = [0; 8];
        bytes[..2].copy_from_slice(&data.unwrap_or_default().to_be_bytes());
        let target = board.decode(addr, CPU, kind, 5, bus.state.memcon1);
        let beat = Beat {
            target,
            addr,
            len: 2,
            byte_enable: 0xc0,
            data: bytes,
            ..Beat::default()
        };
        u16::try_from(board.effect(beat, CPU, kind, at, bus).0).unwrap()
    }

    fn track_command(sys: &mut System<Jag>, command: u16, at: u64) {
        track_word(sys, 0x5555, Some(0xaa), at);
        track_word(sys, 0x2aaa, Some(0x55), at);
        track_word(sys, 0x5555, Some(command), at);
    }

    #[test]
    fn absent_memory_track_and_cd_eeprom_have_separate_selects() {
        use super::super::SaveKind;
        let mut sys = storage(None);
        assert!(sys.jag_save_image(SaveKind::MemoryTrack).is_none());
        assert!(!sys.jag_seed_save(SaveKind::MemoryTrack, &[]));
        assert_eq!(track_word(&mut sys, 0, None, 0), 0x1234);
        access(&mut sys, 0, Some(0));
        track_command(&mut sys, 0x90, 0);
        assert_eq!(track_word(&mut sys, 0, None, 0), 0xffff);

        assert!(sys.jag_seed_save(SaveKind::CdUnit, &[0x55; 128]));
        assert!(!sys.jag_seed_save(SaveKind::CdUnit, &[0; 127]));
        let bits = |sys: &mut System<Jag>, data: u16, count: u8| {
            for bit in (0..count).rev() {
                let di = if data & (1 << bit) != 0 { 4 } else { 0 };
                access(sys, 0x2c, Some(di));
                access(sys, 0x2c, Some(di | 2));
            }
        };
        bits(&mut sys, 0x130, 9); // EWEN
        access(&mut sys, 0x2c, Some(1));
        bits(&mut sys, 0x143, 9); // WRITE word 3
        bits(&mut sys, 0xa2, 8);
        assert_round_trips(&mut sys, |sys| {
            bits(sys, 0x4c, 8);
            access(sys, 0x2c, Some(1));
            access(sys, 0x2c, Some(0));
        });
        let mut tools = sys.jag_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let size = sys.jag_save_file(&mut file, &mut tools).unwrap();
        let mut restored = storage(None);
        restored.jag_load_file(&file[..size], &mut tools).unwrap();
        bits(&mut restored, 0x4c, 8);
        access(&mut restored, 0x2c, Some(1));
        access(&mut restored, 0x2c, Some(0));
        assert_eq!(access(&mut restored, 0x2c, None), 0);
        let deadline = restored
            .machine
            .sys
            .board
            .cd
            .as_ref()
            .unwrap()
            .nvm
            .eeprom
            .deadline()
            .unwrap();
        sample(&mut restored, deadline);
        assert_eq!(access(&mut restored, 0x2c, None), 8);
        bits(&mut restored, 0x183, 9); // READ word 3
        assert_eq!(access(&mut restored, 0x2c, None), 0); // dummy bit
        let mut word = 0;
        for _ in 0..16 {
            bits(&mut restored, 0, 1);
            word = (word << 1) | (access(&mut restored, 0x2c, None) >> 3);
        }
        assert_eq!(word, 0xa24c);
        let saved = restored.jag_save_image(SaveKind::CdUnit).unwrap();
        assert_eq!(saved.generation, 1);
        assert_eq!(saved.bytes[4..10], [0x55, 0x55, 0xa2, 0x4c, 0x55, 0x55]);
    }

    #[test]
    fn atmel_flash_formats_a_page_after_positional_restore() {
        use super::super::{MemoryTrack, SaveKind};
        let part = Some(MemoryTrack::At29c010);
        let mut sys = storage(part);
        assert!(sys.jag_save_image(SaveKind::Cartridge).is_none());
        assert_eq!(track_word(&mut sys, 0, None, 0), 0x1234);
        access(&mut sys, 0, Some(0));
        sys.machine.sys.bus.state.memcon1 = 5;
        assert_eq!(track_word(&mut sys, 0, None, 0), 0x60fe);
        sys.machine.sys.bus.state.memcon1 = 3;
        assert_eq!(track_word(&mut sys, 0, None, 0), 0xff);

        let rate = sys.jag_timebase().ticks_per_second();
        let id_delay = rate.div_ceil(100);
        track_command(&mut sys, 0x90, 0);
        assert_eq!(track_word(&mut sys, 0, None, id_delay - 1), 0xff);
        assert_eq!(track_word(&mut sys, 0, None, id_delay), 0x1f);
        assert_eq!(track_word(&mut sys, 1, None, id_delay), 0xd5);
        track_word(&mut sys, 0, Some(0xf0), id_delay);
        assert_eq!(track_word(&mut sys, 0, None, id_delay), 0x1f);
        track_command(&mut sys, 0xf0, id_delay);
        let at = 2 * id_delay;
        assert_eq!(track_word(&mut sys, 0, None, at), 0xff);

        let mut staged = storage(part);
        access(&mut staged, 0, Some(0));
        track_command(&mut staged, 0xa0, 0);
        for i in 0..64 {
            track_word(&mut staged, i, Some(0xda), 0);
        }
        assert_round_trips(&mut staged, |sys| {
            for i in 64..128 {
                track_word(sys, i, Some(0xda), 0);
            }
        });
        let bytes = position(&staged);
        let mut restored = storage(part);
        restored
            .jag_decode(&bytes, &mut restored.state_scratch())
            .unwrap();
        for i in 64..128 {
            track_word(&mut restored, i, Some(0xda), 0);
        }
        let load = (rate * 150).div_ceil(1_000_000);
        assert_eq!(track_word(&mut restored, 127, None, load - 1), 0xff);
        assert_eq!(track_word(&mut restored, 127, None, load), 0x7f);
        assert_eq!(
            track_word(&mut restored, 127, None, load + id_delay - 1),
            0x7f
        );
        assert_eq!(
            restored
                .jag_save_image(SaveKind::MemoryTrack)
                .unwrap()
                .generation,
            0
        );
        assert_eq!(track_word(&mut restored, 127, None, load + id_delay), 0xda);
        let save = restored.jag_save_image(SaveKind::MemoryTrack).unwrap();
        assert_eq!(save.generation, 1);
        assert_eq!(save.bytes[..128], [0xda; 128]);
        assert_eq!(save.bytes[128], 0xff);
    }

    #[test]
    fn amd_flash_restores_unlock_and_busy_erase_and_toggles_per_read() {
        use super::super::{MemoryTrack, SaveKind};
        let part = Some(MemoryTrack::Am29f010);
        let mut sys = storage(part);
        let mut seed = vec![0xff; 0x2_0000];
        seed[0x4000] = 0x6f;
        seed[0x8000] = 0x5a;
        assert!(sys.jag_seed_save(SaveKind::MemoryTrack, &seed));
        access(&mut sys, 0, Some(0));
        track_command(&mut sys, 0x90, 0);
        assert_eq!(track_word(&mut sys, 0, None, 0), 1);
        assert_eq!(track_word(&mut sys, 1, None, 0), 0x20);
        track_word(&mut sys, 1, Some(0xf0), 0);

        track_command(&mut sys, 0xa0, 0);
        track_word(&mut sys, 0x4000, Some(0xf3), 0);
        let rate = sys.jag_timebase().ticks_per_second();
        let program = (rate * 14).div_ceil(1_000_000);
        let first = track_word(&mut sys, 0x4000, None, program - 1);
        let next = track_word(&mut sys, 0x4000, None, program - 1);
        assert_eq!(first ^ next, 0x40);
        assert_eq!(first & 0x80, 0);
        assert_eq!(track_word(&mut sys, 0x4000, None, program), 0x63);

        // Save the completed program and staged erase prefix. The following
        // erase is also serialized with its polling toggle in flight.
        track_command(&mut sys, 0x80, program);
        track_word(&mut sys, 0x5555, Some(0xaa), program);
        track_word(&mut sys, 0x2aaa, Some(0x55), program);
        let mut tools = sys.jag_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let size = sys.jag_save_file(&mut file, &mut tools).unwrap();
        let mut restored = storage(part);
        restored.jag_load_file(&file[..size], &mut tools).unwrap();
        track_word(&mut restored, 0x4000, Some(0x30), 0);
        let first = track_word(&mut restored, 0x4000, None, 0);
        assert_eq!(first & 0x80, 0);

        assert_round_trips(&mut restored, |sys| {
            assert_eq!(track_word(sys, 0x4000, None, rate - 1), first ^ 0x40);
            assert_eq!(track_word(sys, 0x4000, None, rate), 0xff);
        });
        let size = restored.jag_save_file(&mut file, &mut tools).unwrap();
        sys.jag_load_file(&file[..size], &mut tools).unwrap();
        assert_eq!(track_word(&mut sys, 0x4000, None, rate - 1), first ^ 0x40);
        assert_eq!(track_word(&mut sys, 0x4000, None, rate), 0xff);
        assert_eq!(track_word(&mut sys, 0x8000, None, rate), 0x5a);
        assert_eq!(
            sys.jag_save_image(SaveKind::MemoryTrack)
                .unwrap()
                .generation,
            2
        );

        track_command(&mut sys, 0x80, rate);
        track_command(&mut sys, 0x10, rate);
        assert_eq!(track_word(&mut sys, 0x8000, None, 2 * rate), 0xff);
    }

    #[test]
    fn cd_rom_selection_and_inflight_file_and_positional_parity() {
        let mut exact = expansion(true);
        let mut play = expansion(true);
        let mut restored = expansion(true);
        let system = exact.jag_timebase().system_period().get();
        let turn = exact.machine.sys.board.cd.as_ref().unwrap().drive.turn();
        for sys in [&mut exact, &mut play] {
            // Look at the configured map: until the first MEMCON1 write the
            // console ROM repeats over the whole space.
            sys.machine.sys.board.state.overlay_done = true;
            let board = &sys.machine.sys.board;
            assert_eq!(
                board.decode(0x80_0000, CPU, CycleKind::Read, 5, 1),
                Target::Expansion
            );
            access(sys, 0, Some(0));
            assert_eq!(
                sys.machine
                    .sys
                    .board
                    .decode(0x80_0000, CPU, CycleKind::Read, 5, 1),
                Target::Cart
            );
            sys.machine.sys.board.state.overlay_done = false;
            access(sys, 0, Some(1 << 18));
            access(sys, 4, Some(1 << 16));
            access(sys, 8, Some(0x5400));
        }

        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut exact, &mut trace, turn + 10 * system);
        run(&mut play, &mut Play, turn - 1);
        assert_round_trips(&mut play, |sys| run(sys, &mut Play, turn + 10 * system));
        let positional = position(&play);
        restored
            .jag_decode(&positional, &mut restored.state_scratch())
            .unwrap();
        let mut tools = play.jag_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let size = play.jag_save_file(&mut file, &mut tools).unwrap();
        run(&mut play, &mut Play, turn + 10 * system);
        run(&mut restored, &mut Play, turn + 10 * system);
        assert_eq!(position(&restored), position(&exact));
        assert_eq!(position(&play), position(&exact));

        restored.jag_load_file(&file[..size], &mut tools).unwrap();
        run(&mut restored, &mut Play, turn + 10 * system);
        assert_eq!(position(&restored), position(&exact));
    }
}

#[test]
fn device_view_reads_are_passive_and_audio_retains_only_committed_frames() {
    struct AudioCapture {
        stop_at_output: bool,
        frames: Vec<(u64, [i16; 2])>,
    }

    impl super::debug::Debugger for AudioCapture {
        fn audio_enabled(&self) -> bool {
            true
        }

        fn check(&mut self, at: u64, events: &[DebugEvent]) -> Option<u64> {
            (self.stop_at_output && events.iter().any(|e| matches!(e, DebugEvent::I2sOutput(_))))
                .then_some(at)
        }

        fn retain(&mut self, at: u64, events: &[DebugEvent]) {
            for event in events {
                if let DebugEvent::I2sOutput(pair) = *event {
                    self.frames.push((at, pair));
                }
            }
        }
    }

    let mut observed = system(0);
    let mut reference = system(0);
    let period = observed.jag_timebase().system_period().get();
    let start = 512 * period;
    for machine in [&mut observed, &mut reference] {
        run(machine, &mut Play, start);
        let chip = &mut machine.machine.sys.board.jerry.chip;
        for (reg, value) in [(0xa14a, 0xffff), (0xa14e, 2), (0xa152, 0), (0xa156, 5)] {
            chip.write(reg, value, u16::MAX, start, period);
        }
    }
    let status = observed.jag_debug_audio();
    assert_eq!(status.half_period, Some(period));
    assert!(observed.jag_debug_cd().is_none());
    let _ = observed.jag_debug_ports();
    let _ = observed.jag_save_image(super::SaveKind::Cartridge);
    assert_eq!(position(&observed), position(&reference));

    let mut capture = AudioCapture {
        stop_at_output: true,
        frames: Vec::new(),
    };
    let mut slot = observed.slot();
    let target = Time::jag(start + 256 * period);
    let cut = observed
        .jag_run_debug_until_av(target, &mut slot, &mut capture, &mut (), &mut ())
        .unwrap();
    assert!(cut.edge < target.edge);
    assert!(capture.frames.is_empty());

    capture.stop_at_output = false;
    observed
        .jag_run_debug_until_av(target, &mut slot, &mut capture, &mut (), &mut ())
        .unwrap();
    assert_eq!(capture.frames.first(), Some(&(cut.edge, [2, -1])));

    run(&mut reference, &mut Play, target.edge);
    assert_eq!(position(&observed), position(&reference));
}

#[test]
fn arbiter_reports_waiters_and_dram_row_changes() {
    use super::debug::Capture;

    #[derive(Default)]
    struct BusEvents(Vec<DebugEvent>);

    impl Capture for BusEvents {
        const ENABLED: bool = true;
        fn bus_timeline_enabled(&self) -> bool {
            true
        }
        fn push(&mut self, event: DebugEvent) {
            self.0.push(event);
        }
    }

    let (mut board, mut bus) = effects();
    let mut debug = BusEvents::default();
    let mut play = Play;
    let mut exec = Execution::new_reference(&mut play, Time::jag(100), Jag::table(TableKind::Fast));
    bus.post(request(OP, 0));
    bus.post(request(GPU, 0));
    bus.post(Request {
        addr: 0x800,
        ..request(DSP, 10)
    });
    bus.grant_observed(0, OP, &board, &mut debug);
    assert_eq!(bus.debug_waiting(0), 1 << GPU);
    bus.effect(5, &mut board, &mut exec);
    bus.grant_observed(5, GPU, &board, &mut debug);
    assert_eq!(bus.debug_waiting(5), 0);
    bus.effect(7, &mut board, &mut exec);
    assert_eq!(bus.debug_waiting(10), 1 << DSP);
    bus.grant_observed(10, DSP, &board, &mut debug);
    assert_eq!(
        debug.0,
        [
            DebugEvent::BusPage {
                bank: 0,
                row: 0,
                address: 0
            },
            DebugEvent::BusPage {
                bank: 0,
                row: 1,
                address: 0x800
            },
        ]
    );
}

fn push_68k_word(code: &mut Vec<u16>, value: u16, addr: u32) {
    let [b0, b1, b2, b3] = addr.to_be_bytes();
    code.extend([
        0x33fc,
        value,
        u16::from_be_bytes([b0, b1]),
        u16::from_be_bytes([b2, b3]),
    ]);
}

fn push_68k_long(code: &mut Vec<u16>, value: u32, addr: u32) {
    let [v0, v1, v2, v3] = value.to_be_bytes();
    let [a0, a1, a2, a3] = addr.to_be_bytes();
    code.extend([
        0x23fc,
        u16::from_be_bytes([v0, v1]),
        u16::from_be_bytes([v2, v3]),
        u16::from_be_bytes([a0, a1]),
        u16::from_be_bytes([a2, a3]),
    ]);
}

const fn jrisc_ins(op: u16, a: u16, b: u16) -> u16 {
    (op << 10) | (a << 5) | b
}

fn jrisc_movei(words: &mut Vec<u16>, reg: u16, value: u32) {
    let [b0, b1, b2, b3] = value.to_be_bytes();
    words.extend([
        jrisc_ins(38, 0, reg),
        u16::from_be_bytes([b2, b3]),
        u16::from_be_bytes([b0, b1]),
    ]);
}

fn jrisc_jr_back(words: &mut Vec<u16>, target: usize, cc: u16) {
    let delta = isize::try_from(target).unwrap() - isize::try_from(words.len() + 1).unwrap();
    assert!(
        (-16..=15).contains(&delta),
        "JR offset {delta} out of range"
    );
    let off = u16::try_from(delta.rem_euclid(32)).unwrap();
    words.extend([jrisc_ins(53, off, cc), jrisc_ins(57, 0, 0)]);
}

fn build_console_rom_with_irq_handler(words: &[u16]) -> Firmware {
    let mut fitted = firmware(Profile::default());
    let mut rom = fitted.console.bytes.to_vec();
    for (dst, word) in rom[0x100..].chunks_exact_mut(2).zip(words) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    // Level-2 IRQ handler placed directly in console ROM at $00e0_0300.
    let mut handler = Vec::new();
    push_68k_word(&mut handler, 0x3f00, 0x00f1_0020); // Clear/disable JINTCTRL.
    push_68k_word(&mut handler, 0x1f00, 0x00f0_00e0); // Clear/disable INT1.
    push_68k_word(&mut handler, 0x0000, 0x00f0_00e2); // Release INT2 boost.
    push_68k_word(&mut handler, 0xbeef, 0x0000_1004); // Wake marker in DRAM.
    handler.push(0x4e73); // RTE.
    for (dst, word) in rom[0x300..].chunks_exact_mut(2).zip(&handler) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    fitted.console = Image::new(&rom);
    fitted
}

fn preload_risc_sram(sys: &mut System<Jag>, variant: Variant, words: &[u16]) {
    let machine = &mut sys.machine.sys;
    let pad = (words.len() % 2 == 1).then_some(jrisc_ins(57, 0, 0));
    for (idx, word) in (0_u32..).zip(words.iter().copied().chain(pad)) {
        mmio(
            &mut machine.board,
            &mut machine.bus,
            variant.sram_base() + 2 * idx,
            word,
            CycleKind::Write,
            0,
        );
    }
}

fn make_gpu_wake_system() -> System<Jag> {
    let mut cpu = Vec::new();
    push_68k_word(&mut cpu, 0x0019, 0x00f0_0000); // MEMCON1: ROMHI.
    push_68k_word(&mut cpu, 0x100c, 0x00f0_0002); // MEMCON2.
    push_68k_long(&mut cpu, 0x00e0_0300, 0x0000_0100); // Vector $40 -> ROM handler.
    push_68k_word(&mut cpu, 0x0002, 0x00f0_00e0); // INT1: enable GPU IRQ.
    push_68k_word(&mut cpu, 0x0000, 0x00f0_2114);
    push_68k_word(&mut cpu, 0x0001, 0x00f0_2116); // G_CTRL: GO.
    cpu.extend([0x4e72, 0x2000, 0x60fe]); // STOP #$2000; BRA.S -2.

    let mut gpu = Vec::new();
    jrisc_movei(&mut gpu, 0, 0x0000_1008); // DRAM counter target.
    jrisc_movei(&mut gpu, 1, 0x00f0_3800); // GPU SRAM scratch.
    jrisc_movei(&mut gpu, 2, 16); // Iterations before waking the 68000.
    jrisc_movei(&mut gpu, 3, 0x00f0_2114); // G_CTRL.
    jrisc_movei(&mut gpu, 4, 2); // CPUINT strobe + stop GPU.
    let top = gpu.len();
    gpu.extend([
        jrisc_ins(2, 1, 5),  // ADDQ #1,r5
        jrisc_ins(47, 1, 5), // STORE r5,(r1)
        jrisc_ins(41, 1, 6), // LOAD (r1),r6
        jrisc_ins(0, 6, 7),  // ADD r6,r7
        jrisc_ins(6, 1, 2),  // SUBQ #1,r2
    ]);
    jrisc_jr_back(&mut gpu, top, 1);
    gpu.extend([jrisc_ins(47, 0, 7), jrisc_ins(47, 3, 4)]);

    let mut sys = System::jag_power_on(
        build_console_rom_with_irq_handler(&cpu),
        None,
        0,
        NonZeroU64::MIN,
    )
    .unwrap();
    preload_risc_sram(&mut sys, Variant::Gpu, &gpu);
    sys
}

fn make_dsp_wake_system() -> System<Jag> {
    let mut cpu = Vec::new();
    push_68k_word(&mut cpu, 0x0019, 0x00f0_0000);
    push_68k_word(&mut cpu, 0x100c, 0x00f0_0002);
    push_68k_long(&mut cpu, 0x00e0_0300, 0x0000_0100);
    push_68k_word(&mut cpu, 0x0015, 0x00f1_a156); // SMODE: internal clock.
    push_68k_word(&mut cpu, 0x0000, 0x00f1_a114);
    push_68k_word(&mut cpu, 0x0001, 0x00f1_a116); // D_CTRL: GO.
    push_68k_word(&mut cpu, 0x0010, 0x00f0_00e0); // INT1: enable Jerry IRQ.
    push_68k_word(&mut cpu, 0x0004, 0x00f1_0020); // JINTCTRL: enable Timer 1.
    push_68k_word(&mut cpu, 0x0007, 0x00f1_0000); // JPIT1 = 7 -> 8*32 = 256 clocks.
    push_68k_word(&mut cpu, 0x001f, 0x00f1_0002); // JPIT2 = 31.
    cpu.extend([0x4e72, 0x2000, 0x60fe]); // STOP #$2000; BRA.S -2.

    let mut dsp = Vec::new();
    jrisc_movei(&mut dsp, 0, 0x00f1_b800); // DSP SRAM scratch.
    jrisc_movei(&mut dsp, 1, 0x00f1_a148); // LTXD.
    let top = dsp.len();
    dsp.extend([
        jrisc_ins(2, 3, 2),  // ADDQ #3,r2
        jrisc_ins(47, 0, 2), // STORE r2,(r0)
        jrisc_ins(41, 0, 3), // LOAD (r0),r3
        jrisc_ins(47, 1, 3), // STORE r3,(r1)
    ]);
    jrisc_jr_back(&mut dsp, top, 0);

    let mut sys = System::jag_power_on(
        build_console_rom_with_irq_handler(&cpu),
        None,
        0,
        NonZeroU64::MIN,
    )
    .unwrap();
    preload_risc_sram(&mut sys, Variant::Dsp, &dsp);
    sys
}

#[test]
fn exact_dormant_cpu_skip_matches_observed_across_gpu_and_dsp_wake() {
    for (label, make) in [
        ("gpu_wake", make_gpu_wake_system as fn() -> System<Jag>),
        ("dsp_wake", make_dsp_wake_system as fn() -> System<Jag>),
    ] {
        let mut plain = make();
        let mut fast = make();
        let period = plain.jag_timebase().system_period().get();
        let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
        let (mut plain_scratch, mut plain_cache) = plain.hash_tools();
        let (mut fast_scratch, mut fast_cache) = fast.hash_tools();

        // Single-pass run over 2200 clocks proves dormant entry, skip, wake,
        // and IRQ handler completion match observed Exact bit-for-bit.
        run(&mut plain, &mut exact, 2200 * period);
        run(&mut fast, &mut Play, 2200 * period);
        assert_eq!(
            fast.state_hash(&mut fast_scratch, &mut fast_cache).unwrap(),
            plain
                .state_hash(&mut plain_scratch, &mut plain_cache)
                .unwrap(),
            "{label}: full pass hash mismatch"
        );
        assert_eq!(
            &fast.jag_dram()[0x1004..0x1006],
            &[0xbe, 0xef],
            "{label}: 68000 never ran wake handler"
        );

        // Now verify every sampled cut (even/odd dormant clocks, non-system
        // edge wake, exact wake edge, and post-wake) from power-on.
        let mut plain = make();
        let mut fast = make();
        let mut origin = fast.slot();
        fast.save(&mut origin).unwrap();
        let mut cuts: Vec<u64> = (320..=2200)
            .step_by(17)
            .chain([
                500, 501, 502, 503, 700, 701, 702, 703, 950, 951, 952, 953, 1150, 1151, 1152, 1153,
                1450, 1451, 1452, 1453, 2200,
            ])
            .collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut saw_dormant = false;
        let mut saw_wake = false;
        for clock in cuts {
            let cut = clock * period;
            run(&mut plain, &mut exact, cut);
            fast.load(&mut origin).unwrap();
            run(&mut fast, &mut Play, cut);
            if fast.machine.sys.cpu.skipped_now(u64::MAX)
                > top_bus::Master::now(&fast.machine.sys.cpu)
            {
                saw_dormant = true;
            }
            if fast.jag_dram()[0x1004..0x1006] == [0xbe, 0xef] {
                saw_wake = true;
            }
            assert_eq!(
                fast.state_hash(&mut fast_scratch, &mut fast_cache).unwrap(),
                plain
                    .state_hash(&mut plain_scratch, &mut plain_cache)
                    .unwrap(),
                "{label}: cut clock={clock} hash mismatch"
            );
        }
        assert!(saw_dormant, "{label}: 68000 never entered STOP");
        assert!(saw_wake, "{label}: 68000 never woke from STOP");
    }
}

fn build_play_parity_firmware() -> Firmware {
    let mut cpu = Vec::new();
    push_68k_word(&mut cpu, 0x0019, 0x00f0_0000); // MEMCON1: ROMHI.
    push_68k_word(&mut cpu, 0x140c, 0x00f0_0002); // MEMCON2: 64-bit DRAM + refresh.

    // GPU SRAM program: tight inner loop with ALU, IMULTN/IMACN/RESMAC,
    // own-SRAM LOAD/STORE, and a periodic DRAM progress store.
    let mut gpu = Vec::new();
    jrisc_movei(&mut gpu, 0, 0x0000_2000);
    jrisc_movei(&mut gpu, 1, 0x00f0_3800);
    jrisc_movei(&mut gpu, 14, 0x00f0_3800);
    let outer = gpu.len();
    gpu.push(jrisc_ins(35, 16, 2)); // MOVEQ #16,r2
    let inner = gpu.len();
    gpu.extend([
        jrisc_ins(2, 1, 3),  // ADDQ #1,r3
        jrisc_ins(47, 1, 3), // STORE r3,(r1)
        jrisc_ins(41, 1, 4), // LOAD (r1),r4
        jrisc_ins(18, 3, 4), // IMULTN r3,r4
        jrisc_ins(20, 3, 4), // IMACN r3,r4
        jrisc_ins(19, 0, 5), // RESMAC r5
        jrisc_ins(49, 1, 5), // STORE r5,(r14+4)
        jrisc_ins(43, 1, 6), // LOAD (r14+4),r6
        jrisc_ins(0, 6, 7),  // ADD r6,r7
        jrisc_ins(6, 1, 2),  // SUBQ #1,r2
    ]);
    jrisc_jr_back(&mut gpu, inner, 1);
    gpu.push(jrisc_ins(47, 0, 7)); // STORE r7,(r0) -> DRAM
    jrisc_jr_back(&mut gpu, outer, 0);
    if gpu.len() % 2 != 0 {
        gpu.push(jrisc_ins(57, 0, 0));
    }
    for (idx, word) in gpu.into_iter().enumerate() {
        push_68k_word(
            &mut cpu,
            word,
            0x00f0_3000 + 2 * u32::try_from(idx).unwrap(),
        );
    }

    // DSP SRAM program: wave ROM read + LTXD/RTXD stores + DRAM progress.
    let mut dsp = Vec::new();
    jrisc_movei(&mut dsp, 0, 0x0000_2004);
    jrisc_movei(&mut dsp, 1, 0x00f1_d000);
    jrisc_movei(&mut dsp, 2, 0x00f1_a148);
    jrisc_movei(&mut dsp, 3, 0x00f1_a14c);
    let dsp_top = dsp.len();
    dsp.extend([
        jrisc_ins(2, 1, 4),  // ADDQ #1,r4
        jrisc_ins(41, 1, 5), // LOAD (r1),r5 (wave ROM)
        jrisc_ins(0, 4, 5),  // ADD r4,r5
        jrisc_ins(47, 2, 5), // STORE r5,(r2)
        jrisc_ins(47, 3, 5), // STORE r5,(r3)
        jrisc_ins(47, 0, 4), // STORE r4,(r0)
    ]);
    jrisc_jr_back(&mut dsp, dsp_top, 0);
    if dsp.len() % 2 != 0 {
        dsp.push(jrisc_ins(57, 0, 0));
    }
    for (idx, word) in dsp.into_iter().enumerate() {
        push_68k_word(
            &mut cpu,
            word,
            0x00f1_b000 + 2 * u32::try_from(idx).unwrap(),
        );
    }

    push_68k_word(&mut cpu, 0x0015, 0x00f1_a156); // SMODE: internal serial clock.
    push_68k_word(&mut cpu, 0x0000, 0x00f1_a114);
    push_68k_word(&mut cpu, 0x0001, 0x00f1_a116); // D_CTRL: GO.
    push_68k_word(&mut cpu, 0x0000, 0x00f0_2114);
    push_68k_word(&mut cpu, 0x0001, 0x00f0_2116); // G_CTRL: GO.
    push_68k_word(&mut cpu, 0x001f, 0x00f0_0050); // Tom PIT0.
    push_68k_word(&mut cpu, 0x0007, 0x00f0_0052); // Tom PIT1.
    cpu.extend([0x5279, 0x0000, 0x2008, 0x60f8]); // ADDQ.W #1,($2008).l; BRA.S -8.

    let mut fitted = build_console_rom_with_irq_handler(&cpu);
    let mut wave = [0_u8; 0x1000];
    wave[..4].copy_from_slice(&0x0000_1234_u32.to_be_bytes());
    fitted.wave = Image::new(&wave);
    fitted
}

#[test]
fn play_profile_sram_blocks_and_cheaper_edges_preserve_state_and_av_parity() {
    let fitted = build_play_parity_firmware();

    // Zero savestate identity / epoch drift check.
    assert_eq!(super::BEHAVIOUR_EPOCH, 18);
    assert_eq!(super::PLAY_BEHAVIOUR_EPOCH, 1002);

    let mut direct = power_on_with_profile(fitted.clone(), None, super::ExecutionProfile::Play);
    let mut split = power_on_with_profile(fitted.clone(), None, super::ExecutionProfile::Play);
    let mut exact = power_on_with_profile(fitted.clone(), None, super::ExecutionProfile::Exact);
    let period = direct.jag_timebase().system_period().get();
    let end = 64 * 128 * period; // 128 Play turns = 8192 system clocks.

    let mut direct_pcm = JerryPcm::default();
    jerry_audio(&mut direct, &mut Play, end, &mut direct_pcm);
    let mut exact_pcm = JerryPcm::default();
    jerry_audio(&mut exact, &mut Play, end, &mut exact_pcm);

    let mut split_pcm = JerryPcm::default();
    for turns in [1_u64, 3, 7, 19, 53, 97, 128] {
        let cut = 64 * turns * period;
        jerry_audio(&mut split, &mut Play, cut, &mut split_pcm);
        if turns == 53 {
            let saved_file = file_image(&split);
            let mut restored =
                power_on_with_profile(fitted.clone(), None, super::ExecutionProfile::Play);
            let mut tools = restored.jag_file_tools().unwrap();
            restored.jag_load_file(&saved_file, &mut tools).unwrap();
            assert_eq!(position(&restored), position(&split));
            let mut tail_pcm = JerryPcm::default();
            jerry_audio(&mut restored, &mut Play, end, &mut tail_pcm);
            assert_eq!(position(&restored), position(&direct));
            assert_eq!(file_image(&restored), file_image(&direct));
            let mut combined = split_pcm.0.clone();
            combined.extend_from_slice(&tail_pcm.0);
            assert_eq!(combined, direct_pcm.0);
        }
    }

    assert_eq!(position(&split), position(&direct));
    assert_eq!(file_image(&split), file_image(&direct));
    assert_eq!(split_pcm, direct_pcm);
    // All three actors made real progress and emitted audio in both Exact and Play.
    for sys in [&direct, &exact] {
        assert_ne!(&sys.jag_dram()[0x2000..0x2004], &[0; 4], "GPU progress");
        assert_ne!(&sys.jag_dram()[0x2004..0x2008], &[0; 4], "DSP progress");
        assert_ne!(&sys.jag_dram()[0x2008..0x200a], &[0; 2], "68000 progress");
    }
    assert!(direct_pcm.0.iter().any(|&(_, pair)| pair != [0, 0]));
    assert!(exact_pcm.0.iter().any(|&(_, pair)| pair != [0, 0]));
}

#[test]
fn play_risc_edge_does_not_deliver_edge_irq_to_gpu_early_when_dsp_is_ahead() {
    let mut sys = play_system();
    let period = sys.jag_timebase().system_period().get();
    // Place ADDQ #1,r1; NOP at GPU SRAM base ($00f0_3000) and start GPU with
    // IRQ line 1 enabled while the DSP has already run ahead of clock 1.
    preload_risc_sram(
        &mut sys,
        Variant::Gpu,
        &[jrisc_ins(2, 1, 1), jrisc_ins(57, 0, 0)],
    );
    let machine = &mut sys.machine.sys;
    machine.board.jerry.dsp.align_play_clock(8);
    machine.board.gpu.set_register(0, 31, 0x00f0_3fc0);
    assert!(machine.board.gpu.write_local(0x00f0_2100, 1 << 5)); // G_FLAGS: enable IRQ 1.
    assert!(machine.board.gpu.write_local(0x00f0_2114, 1)); // G_CTRL: GO.

    // On clock 1, DSP is ahead (now = 8 > 1) so risc_edge must not settle
    // this edge's GPU IRQ before the GPU retires its clock-1 instruction.
    let mut play = Play;
    let mut run = Execution::new_reference(
        &mut play,
        Time::jag(4 * period),
        Jag::table(TableKind::Fast),
    );
    let mut signals = Signals {
        gpu: 1 << 1,
        ..Signals::default()
    };
    let (_, settled) = super::play::risc_edge(machine, period, 1, &mut signals, &mut run);
    assert!(settled);
    assert_eq!(signals.gpu, 0);
    assert_eq!(machine.board.gpu.registers(0)[1], 1);
    assert_eq!(machine.board.gpu.pc(), 0x00f0_3002);

    // On clock 2, the settled IRQ is now visible and enters vector 1 ($00f0_3010).
    let (_, settled) = super::play::risc_edge(machine, 2 * period, 2, &mut signals, &mut run);
    assert!(settled);
    assert_eq!(machine.board.gpu.pc(), 0x00f0_3010);
}
