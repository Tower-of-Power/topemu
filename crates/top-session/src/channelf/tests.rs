// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_core::channelf::{button, switch};
use top_host_api::{ControlError, DeviceInput, DevicePath};

use super::*;

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};
const RIGHT: DevicePath = DevicePath::port(0);
const LEFT: DevicePath = DevicePath::port(1);

/// Counts its starts in register 3, selects tone 1 and writes a red cell in the
/// palette column 126 of row 5, which gives that row a light grey background.
/// Then it copies ports 0, 1 and 4 to registers 0 to 2 for ever.
fn session() -> ChannelFSession {
    console(Model::FirstNtsc, None)
}

fn console(model: Model, cartridge: Option<Image>) -> ChannelFSession {
    let program = [
        0x43, 0x1f, 0x53, // LR A,3; INC; LR 3,A
        0x20, 0x40, 0xb1, // LI $40; OUTS 1: red
        0x20, 0x01, 0xb4, // LI $01; OUTS 4: column 126
        0x20, 0x7a, 0xb5, // LI $7A; OUTS 5: tone 1, row 5
        0x20, 0x20, 0xb0, 0x70, 0xb0, // the write strobe
        0x20, 0x08, 0x51, 0x31, 0x94, 0xfe, // a wait of more than a line
        0x70, 0xb1, 0xb4, // LIS 0; OUTS 1; OUTS 4
        0xa0, 0x50, 0xa1, 0x51, 0xa4, 0x52, // loop: INS; LR
        0x90, 0xf9, // BR loop
    ];
    ChannelFSession::boot(
        ChannelFBoot {
            model,
            firmware: Firmware::authored(&program),
            cartridge,
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

struct Sound {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl top_host_api::AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.first = batch.first;
        self.frames.extend_from_slice(batch.frames);
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// Run one field and return its picture size, its pixels and its sound.
fn run(session: &mut ChannelFSession) -> ([u32; 2], Vec<u32>, Sound) {
    let mut sound = Sound {
        first: 0,
        frames: Vec::new(),
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut NoEffects,
    };
    assert!(matches!(
        session.run_frame(RETAIN, &mut out),
        RunOutcome::FrameDone
    ));
    let VideoOut::Software(frame) = out.video else {
        panic!("no picture");
    };
    let pixels = frame
        .pixels
        .chunks(frame.pitch as usize)
        .take(frame.height as usize)
        .flat_map(|row| row.chunks_exact(4).take(frame.width as usize))
        .map(|pixel| u32::from_ne_bytes(pixel.try_into().unwrap()) & 0x00ff_ffff)
        .collect();
    ([frame.width, frame.height], pixels, sound)
}

fn device(path: DevicePath, actions: u32) -> HostEventKind {
    HostEventKind::Device {
        path,
        input: DeviceInput {
            actions,
            ..DeviceInput::default()
        },
    }
}

fn event(session: &mut ChannelFSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn register(session: &ChannelFSession, index: usize) -> u8 {
    let cpu = session.system().machine().board().cpu();
    cpu.registers().scratchpad[index]
}

/// The switches of ports 0, 1 and 4 as the program saw them. A closed switch
/// reads 0.
fn seen(session: &ChannelFSession) -> [u8; 3] {
    [
        !register(session, 0) & 0x0f,
        !register(session, 1),
        !register(session, 2),
    ]
}

#[test]
fn a_field_has_a_picture_and_its_sound() {
    let mut session = session();
    let (.., first) = run(&mut session);
    assert!(session.digests().is_some());
    let (size, pixels, sound) = run(&mut session);
    let info = session.av_info();
    assert_eq!(size, [102, 232]);
    assert_eq!([info.width, info.height], size);
    // The window starts at row 4, so row 5 is at lines 4 to 7. The palette
    // column is outside.
    for (line, row) in pixels.chunks_exact(102).enumerate() {
        let expected = if line / 4 == 1 {
            0x00e0_e0e0
        } else {
            0x0010_1010
        };
        assert!(row.iter().all(|pixel| *pixel == expected), "line {line}");
    }
    // 2,661,120 ticks are 792.98 frames.
    assert!((792..=793).contains(&sound.frames.len()));
    assert_eq!((first.first, sound.first), (0, first.frames.len() as u64));
    assert_eq!(
        sound.first + sound.frames.len() as u64,
        session.system().channelf_audio_position()
    );
    assert!(sound.frames.iter().any(|frame| frame[0] > 0));
    assert!(session.digests().is_some());
}

#[test]
fn every_switch_has_a_control() {
    let mut session = session();
    let hand = [
        (4, switch::FORWARD),
        (5, switch::BACK),
        (6, switch::LEFT),
        (7, switch::RIGHT),
        (16, switch::TWIST_COUNTER_CLOCKWISE),
        (17, switch::TWIST_CLOCKWISE),
        (18, switch::PULL),
        (19, switch::PUSH),
    ];
    for (bit, closed) in hand {
        event(&mut session, device(RIGHT, 1 << bit)).unwrap();
        run(&mut session);
        assert_eq!(seen(&session), [0, closed, 0], "right {bit}");
        event(&mut session, device(RIGHT, 0)).unwrap();
        event(&mut session, device(LEFT, 1 << bit)).unwrap();
        run(&mut session);
        assert_eq!(seen(&session), [0, 0, closed], "left {bit}");
        event(&mut session, device(LEFT, 0)).unwrap();
    }
    for (bit, pressed) in [
        (1, button::TIME),
        (9, button::MODE),
        (2, button::HOLD),
        (3, button::START),
    ] {
        event(&mut session, device(DevicePath::CONSOLE, 1 << bit)).unwrap();
        run(&mut session);
        assert_eq!(seen(&session), [pressed, 0, 0], "console {bit}");
    }
}

#[test]
fn reset_acts_once_when_it_is_pressed() {
    let mut session = session();
    run(&mut session);
    let count = register(&session, 3);
    for (actions, expected) in [(1 << 16, 1), (1 << 16 | 1 << 1, 1), (0, 1), (1 << 16, 2)] {
        event(&mut session, device(DevicePath::CONSOLE, actions)).unwrap();
        let state = session.device_state(DevicePath::CONSOLE).unwrap();
        assert_eq!(state.actions, actions);
        run(&mut session);
        assert_eq!(register(&session, 3), count.wrapping_add(expected));
    }
    // A state with the button held does not press it again.
    let bytes = session.save_bytes(StateContext::File).unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    event(&mut session, device(DevicePath::CONSOLE, 1 << 16)).unwrap();
    run(&mut session);
    assert_eq!(register(&session, 3), count.wrapping_add(2));
}

#[test]
fn a_sample_is_checked_before_anything_changes() {
    let mut session = session();
    run(&mut session);
    event(&mut session, device(LEFT, 1 << 4 | 1 << 17)).unwrap();
    let held = session.system().machine().panel();
    let cut = session.cut();
    let moved = |edge| Time { edge, ..cut };
    let pad = HostEventKind::Pad {
        port: 0,
        buttons: 1,
    };
    for (kind, at, error) in [
        (pad, cut, EventError::Unsupported),
        (device(DevicePath::port(2), 0), cut, EventError::Unsupported),
        (device(LEFT, 1 << 8), cut, EventError::Refused),
        (
            device(DevicePath::CONSOLE, 1 << 4),
            cut,
            EventError::Refused,
        ),
        (device(LEFT, 0), moved(cut.edge + 1), EventError::Refused),
        (device(LEFT, 0), moved(cut.edge - 1), EventError::Past),
    ] {
        let at = Some(at);
        assert_eq!(session.push_event(HostEvent { at, kind }), Err(error));
    }
    assert_eq!(session.system().machine().panel(), held);
    assert_eq!(session.set_device(1, CHANNELF_HAND), Ok(()));
    assert_eq!(session.set_device(1, 0), Err(ControlError::Invalid));
    assert_eq!(
        session.set_device(2, CHANNELF_HAND),
        Err(ControlError::Invalid)
    );
}

#[test]
fn a_state_continues_the_run_it_was_saved_in() {
    let mut session = session();
    event(&mut session, device(LEFT, 1 << 18)).unwrap();
    run(&mut session);
    let bytes = session.save_bytes(StateContext::File).unwrap();
    event(&mut session, device(LEFT, 0)).unwrap();
    let after = run(&mut session);
    let changed = session.state_hash().unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert!(session.retained_picture().is_none());
    // The switches are the saved ones until the host sends an event.
    assert_eq!(session.device_state(LEFT).unwrap().actions, 1 << 18);
    event(&mut session, device(LEFT, 0)).unwrap();
    let again = run(&mut session);
    assert_eq!(session.state_hash().unwrap(), changed);
    assert!(again.1 == after.1 && again.2.frames == after.2.frames);

    // A damaged file leaves the machine alone.
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(session.load_bytes(StateContext::File, &damaged).is_err());
    assert!(session.load_bytes(StateContext::File, &bytes[1..]).is_err());
    assert_eq!(session.state_hash().unwrap(), changed);
}

#[test]
fn the_reset_button_keeps_the_registers_and_the_power_switch_does_not() {
    let mut session = session();
    run(&mut session);
    let (cut, count) = (session.cut(), register(&session, 3));
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(session.cut(), cut);
    run(&mut session);
    assert_eq!(register(&session, 3), count.wrapping_add(1));
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.cut().edge, 0);
    assert!(session.retained_picture().is_none() && session.digests().is_none());
    run(&mut session);
    assert_eq!(register(&session, 3), count);
}

#[test]
fn pal_keeps_five_lines_per_row_and_restores_the_pcm_phase() {
    for model in [Model::FirstPal, Model::SecondPal] {
        let mut session = console(model, None);
        let info = session.av_info();
        assert_eq!(info.fps.numerator, 16_000_000);
        assert_eq!(info.fps.denominator.get(), 319_488);
        let start = session.cut();
        let (size, _, first) = run(&mut session);
        assert_eq!(size, [102, 290]);
        let field = session.capture.field().unwrap();
        assert_eq!(field.info.start, start);
        assert_eq!(field.info.end, session.cut());
        assert_eq!(field.lines.len(), 312);
        for (index, line) in field.lines.iter().enumerate() {
            assert_eq!(line.origin.domain, start.domain);
            assert_eq!(line.origin.edge, index as u64 * 1024);
        }
        assert!((958..=959).contains(&first.frames.len()));
        let saved = session.save_bytes(StateContext::File).unwrap();
        let (_, pixels, sound) = run(&mut session);
        for (line, row) in pixels.chunks_exact(102).enumerate() {
            let colour = if line / 5 == 1 {
                0x00e0_e0e0
            } else {
                0x0010_1010
            };
            assert!(row.iter().all(|pixel| *pixel == colour));
        }
        let expected = session.state_hash().unwrap();
        session.load_bytes(StateContext::File, &saved).unwrap();
        let (_, again, audio) = run(&mut session);
        assert!(pixels == again && sound.frames == audio.frames);
        assert_eq!(session.state_hash().unwrap(), expected);
        assert!(session.digests().is_some());
    }
}

fn codes(texts: &[&str]) -> top_cheats::Patches {
    use top_cheats::{Kind, Patches, System, decode};

    Patches::from_patches(
        texts
            .iter()
            .map(|text| decode(System::ChannelF, Kind::Ram, text).unwrap()),
    )
}

#[test]
fn achievements_follow_the_bus_and_cheats_only_write_mounted_ram() {
    use top_core::channelf::CartridgeBoard;
    use top_host_api::{AchievementConsole, AchievementMemory, EnhancementClass};

    let image = Image {
        board: CartridgeBoard::RomRam {
            ram_base: 0x2800,
            ram_len: 0x800,
            light: true,
        },
        rom: vec![0x5a; 0x800],
    };
    let mut session = console(Model::SecondNtsc, Some(image));
    assert_eq!(session.cartridge_ram_codes(), Some(0x3040..0x3840));
    let clean = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(
        session.achievement_console(),
        Some(AchievementConsole::ChannelF)
    );
    session
        .set_patches(codes(&["3f:12", "3040:34", "383f:56"]))
        .unwrap();
    for invalid in ["1040:ab", "3840:01", "10840:01", "40:01"] {
        assert!(session.set_patches(codes(&["3f:78", invalid])).is_err());
    }
    assert!(
        session
            .integrity()
            .enhancements
            .contains(&EnhancementClass::MachineAltering)
    );
    assert_eq!(session.read_achievement_byte(0x3f), Some(0));
    run(&mut session);
    let before = (session.cut(), session.state_hash().unwrap());
    let mut seam = [0; 2];
    assert_eq!(session.read_achievement_memory(0x3f, &mut seam), 2);
    assert_eq!(seam, [0x12, 0]);
    assert_eq!(session.read_achievement_byte(0x40 + 5 * 128 + 126), Some(2));
    assert_eq!(session.read_achievement_byte(0x840), Some(0x43));
    assert_eq!(session.read_achievement_byte(0x1040), Some(0x5a));
    assert_eq!(session.read_achievement_byte(0x3040), Some(0x34));
    assert_eq!(session.read_achievement_byte(0x383f), Some(0x56));
    assert_eq!(session.read_achievement_byte(0x1_0840), None);
    assert_eq!(session.read_achievement_byte(u32::MAX), None);
    assert_eq!(session.view(0).unwrap()[63], 0x12);
    assert_eq!(session.view(1).unwrap()[0], 0x34);
    assert_eq!((session.cut(), session.state_hash().unwrap()), before);
    session.load_bytes(StateContext::File, &clean).unwrap();
    assert_eq!(session.read_achievement_byte(0x3040), Some(0));
    run(&mut session);
    assert_eq!(session.read_achievement_byte(0x3040), Some(0x34));
    session.set_patches(codes(&[])).unwrap();
    assert!(session.integrity().enhancements.is_empty());
}

#[test]
fn channel_f_achievement_reads_follow_the_selected_multi_cartridge_bank() {
    use top_core::channelf::CartridgeBoard;
    use top_host_api::AchievementMemory;

    let firmware = Firmware::authored(&[
        0x2a, 0x30, 0x00, // DCI 3000, the bank latch
        0x71, 0x17, // LIS 1, ST
        0x90, 0xff, // branch to itself
    ]);
    let mut rom = vec![0x11; 0x4000];
    rom[0x2000..].fill(0x22);
    let boot = ChannelFBoot {
        model: Model::FirstNtsc,
        firmware,
        cartridge: Some(Image {
            board: CartridgeBoard::Multi,
            rom,
        }),
    };
    let mut session = ChannelFSession::boot(boot, NonZeroU64::MIN).unwrap();
    assert_eq!(session.read_achievement_byte(0x1040), Some(0x11));
    assert_eq!(session.cartridge_ram_codes(), Some(0x3040..0x3840));
    run(&mut session);
    assert_eq!(session.read_achievement_byte(0x1040), Some(0x22));
    assert_eq!(session.read_achievement_byte(0x303f), Some(0x22));
    assert_eq!(session.read_achievement_byte(0x3040), Some(0));
}

#[test]
fn both_2102_boards_expose_one_byte_per_bit_and_stop_at_the_last_bit() {
    use top_core::channelf::CartridgeBoard;
    use top_host_api::AchievementMemory;

    let mut empty = session();
    assert!(empty.set_patches(codes(&["10840:01"])).is_err());
    assert_eq!(empty.descriptors().len(), 1);
    assert_eq!(empty.cartridge_ram_codes(), None);
    for board in [CartridgeBoard::RamAt20, CartridgeBoard::RamAt24] {
        let mut session = console(
            Model::FirstPal,
            Some(Image {
                board,
                rom: vec![0; 1024],
            }),
        );
        assert_eq!(session.cartridge_ram_codes(), Some(0x1_0840..0x1_0c40));
        session
            .set_patches(codes(&["10840:01", "10c3f:01"]))
            .unwrap();
        assert!(session.set_patches(codes(&["10840:02"])).is_err());
        assert!(session.set_patches(codes(&["3040:ff"])).is_err());
        run(&mut session);
        assert_eq!(session.read_achievement_byte(0x1_0840), Some(1));
        let mut tail = [9; 3];
        assert_eq!(session.read_achievement_memory(0x1_0c3e, &mut tail), 2);
        assert_eq!(tail, [0, 1, 9]);
    }
}

mod debugger {
    use top_core::cartridge::channelf::Board;
    use top_host_api::{
        CHANNELF_BUS, CHANNELF_CPU as CPU, CHANNELF_PORTS, CHANNELF_RAM, CHANNELF_ROMC,
        CHANNELF_SCRATCH, ChannelFCommand, ChannelFDriver, ChannelFProbeExt, DebugError,
        FamilyCommand, Rule, RuleSelector, StepUnit, StopDetail, StopReason, WorkspaceCommand,
        channelf_watch,
    };

    use super::*;

    fn boot(program: &[u8], cartridge: Option<Image>) -> ChannelFSession {
        ChannelFSession::boot(
            ChannelFBoot {
                model: Model::FirstNtsc,
                firmware: Firmware::authored(program),
                cartridge,
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    fn stop(session: &mut ChannelFSession) -> StopReason {
        let mut sound = Sound {
            first: 0,
            frames: Vec::new(),
        };
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut sound,
            effects: &mut NoEffects,
        };
        let RunOutcome::Stopped(reason) = session.run_frame(RETAIN, &mut out) else {
            panic!("expected debugger stop");
        };
        assert!(!reason.stops.is_empty());
        assert_eq!(session.cut(), reason.cut);
        reason
    }

    fn breakpoint(pc: u32) -> Rule {
        Rule {
            source: CPU,
            selector: RuleSelector::Instruction { pc },
        }
    }

    fn trace(session: &mut ChannelFSession, command: ChannelFCommand) {
        WorkspaceCommand::Family(FamilyCommand::ChannelF(command))
            .apply(session.probe().unwrap())
            .unwrap();
    }

    #[test]
    fn channelf_fetch_breakpoints_and_steps_follow_the_cartridge_pc() {
        // JMP 0800. The cartridge loads A, saves HU and loops to 0800.
        let cart = Image {
            board: Board::Standard,
            rom: vec![0x20, 0x42, 0x5a, 0x90, 0xfc],
        };
        let mut s = boot(&[0x29, 0x08, 0], Some(cart));
        assert!(s.caps().probe);
        assert_eq!(s.location(CPU), Err(DebugError::Unavailable));
        trace(&mut s, ChannelFCommand::Record(true));
        let id = s.set_rule(breakpoint(0x800)).unwrap();
        assert_eq!(
            s.replace_rule(id, breakpoint(0x10000)),
            Err(DebugError::InvalidTarget)
        );
        let reason = stop(&mut s);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(
            reason.stops[0].location.as_ref().unwrap().bytes,
            [0x20, 0x42]
        );
        let view = s
            .probe()
            .unwrap()
            .channelf_ext()
            .unwrap()
            .channelf_processor();
        assert_eq!(view.fetch, Some((ChannelFDriver::Psu(2), 0x800)));
        // JMP left its high byte in A. The fetched LI has not executed yet.
        assert_eq!(view.a, 0x08);
        assert_eq!(view.devices.len(), 3);
        assert!(!view.divergent());
        assert!(
            view.devices
                .iter()
                .all(|d| d.pc0 == 0x801 && d.dc1.is_none())
        );
        let rows = s.listing(CPU, 0x800, 3).unwrap();
        assert_eq!(rows[0].text, "LI H'42'");
        assert_eq!(rows[2].text, "BR H'0800'");
        assert_eq!(
            s.disassemble(CPU, 0xffff, &[0x90, 0x02]).unwrap(),
            "BR H'0002'"
        );
        assert_eq!(s.disassemble(CPU, 0, &[0x29, 0]), None);
        let unit = StepUnit::Instruction { master: CPU };
        s.step(unit).unwrap();
        assert_eq!(stop(&mut s).stops[0].detail, StopDetail::Step(unit));
        assert_eq!(s.location(CPU).unwrap().pc, 0x802);
        assert_eq!(s.channelf_processor().a, 0x42);
        assert_eq!(stop(&mut s).stops[0].rule_id, id);
        assert_eq!(s.rule_status(id).unwrap().matches, 2);
        let registers = s.registers(CPU).unwrap();
        let value = |name| registers.iter().find(|r| r.name == name).unwrap().value;
        assert_eq!((value("H"), value("HU"), value("HL")), (0x4200, 0x42, 0));
        assert_eq!(value("PC0"), 0x800);
        assert_eq!(s.register_flags(CPU, "W").len(), 5);
        let log = s.channelf_trace();
        let last = log.cycles.last().unwrap();
        assert_eq!((last.romc, last.data, last.pc0), (0, 0x20, Some(0x800)));
        assert_eq!(last.driver, ChannelFDriver::Psu(2));
        s.clear_rule(id).unwrap();
    }

    #[test]
    fn channelf_smi_step_over_and_out_use_the_hardware_return_pc() {
        // PI 0800, then wait. The subroutine swaps the data counters and returns.
        let cart = Image {
            board: Board::Multi,
            rom: vec![0x2a, 0x28, 0, 0x2c, 0x1c],
        };
        let mut s = boot(&[0x28, 8, 0, 0x90, 0xff], Some(cart));
        let step = |s: &mut ChannelFSession, unit, pc| {
            let id = s.step(unit).unwrap();
            assert_eq!(stop(s).stops[0].rule_id, id);
            assert_eq!(s.location(CPU).unwrap().pc, pc);
        };
        step(&mut s, StepUnit::Instruction { master: CPU }, 0);
        let bytes = s.save_bytes(StateContext::File).unwrap();
        step(&mut s, StepUnit::Over { master: CPU }, 3);
        s.load_bytes(StateContext::File, &bytes).unwrap();
        assert_eq!(s.location(CPU).unwrap().pc, 0);
        step(
            &mut s,
            StepUnit::RunTo {
                master: CPU,
                pc: 0x804,
            },
            0x804,
        );
        let view = s.channelf_processor();
        assert_eq!(view.fetch, Some((ChannelFDriver::Smi, 0x804)));
        assert_eq!(view.devices[0].dc0, 0x2800);
        assert_eq!(view.devices[2].dc1, Some(0x2800));
        assert_eq!(view.devices[2].pc1, 3);
        assert_eq!(s.memory_len(CHANNELF_RAM), Some(2048));
        step(&mut s, StepUnit::Out { master: CPU }, 3);
    }

    #[test]
    fn channelf_cycle_rules_watch_unchanged_writes_and_port_gating() {
        // ISAR = 3F, write zero through I, disable buffers, select low tone.
        let mut s = boot(
            &[
                0x67, 0x6f, 0x70, 0x5d, 0x20, 0x40, 0xb0, 0x20, 0xc0, 0xb5, 0x90, 0xff,
            ],
            None,
        );
        event(&mut s, device(RIGHT, 1 << 7)).unwrap();
        event(&mut s, device(LEFT, 1 << 18)).unwrap();
        event(&mut s, device(DevicePath::CONSOLE, 1 << 1)).unwrap();
        let watch = s.set_rule(channelf_watch(CHANNELF_SCRATCH, 63)).unwrap();
        assert_eq!(stop(&mut s).stops[0].rule_id, watch);
        assert_eq!(s.channelf_processor().isar, 56);
        let mut scratch = [0xff; 64];
        s.peek(CHANNELF_SCRATCH, 0, &mut scratch).unwrap();
        assert_eq!(scratch, [0; 64]);
        s.set_rule(channelf_watch(CHANNELF_PORTS, 0)).unwrap();
        assert!(matches!(
            stop(&mut s).stops[0].detail,
            StopDetail::Access {
                address: 0,
                value: Some(0x40),
                ..
            }
        ));
        let ports = s.channelf_ports();
        assert!(ports.gated);
        assert_eq!(
            (ports.buttons, ports.right, ports.left),
            (button::TIME, switch::RIGHT, switch::PULL)
        );
        assert_eq!(ports.reads, [0x4e, 0x3e, 0, 0]);
        let bus = s.set_rule(channelf_watch(CHANNELF_ROMC, 0x1a)).unwrap();
        assert_eq!(stop(&mut s).stops[0].rule_id, bus);
        assert_eq!(s.channelf_ports().select, 3);
        assert_eq!(s.channelf_ports().charge, 0xffff_0000);
        let mut refused = [0x55; 2];
        assert_eq!(
            s.peek(CHANNELF_BUS, 0xffff, &mut refused),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(refused, [0x55; 2]);
    }

    #[test]
    fn channelf_pal_breakpoint_resumes_on_the_same_clock_without_reapplying_cheats() {
        for model in [Model::FirstPal, Model::SecondPal] {
            let start = || {
                let mut session = console(model, None);
                session.set_patches(codes(&["03:12"])).unwrap();
                session
            };
            let mut plain = start();
            let mut observed = start();
            trace(&mut observed, ChannelFCommand::Record(true));
            let id = observed.set_rule(breakpoint(17)).unwrap();
            let reason = stop(&mut observed);
            let at = reason.stops[0].at;
            assert_eq!(at.domain, plain.cut().domain);
            assert_eq!(reason.cut, Time::lynx(at.edge + 8));
            assert_eq!(observed.channelf_video().rows, 4..62);
            // The program has already incremented the patched register.
            assert_eq!(register(&observed, 3), 0x13);
            observed.clear_rule(id).unwrap();
            let (_, pixels, sound) = run(&mut plain);
            let (_, resumed, audio) = run(&mut observed);
            assert_eq!(observed.cut(), Time::lynx(319_488));
            assert!(pixels == resumed && sound.frames == audio.frames);
            assert_eq!(observed.digests(), plain.digests());
            assert_eq!(observed.state_hash().unwrap(), plain.state_hash().unwrap());
        }
    }

    #[test]
    fn channelf_trace_and_resumed_field_preserve_state_picture_and_sound() {
        let mut plain = session();
        let mut observed = session();
        trace(&mut observed, ChannelFCommand::Record(true));
        let id = observed.set_rule(breakpoint(17)).unwrap();
        let reason = stop(&mut observed);
        assert!(!reason.field_finalized);
        let video = observed.channelf_video();
        assert_eq!(video.write, (126, 5, 1));
        assert!(video.pending && !video.strobe);
        observed.clear_rule(id).unwrap();
        let (_, expected, sound) = run(&mut plain);
        let (_, actual, audio) = run(&mut observed);
        assert!(actual == expected && audio.frames == sound.frames);
        assert_eq!(observed.digests(), plain.digests());
        assert_eq!(observed.state_hash().unwrap(), plain.state_hash().unwrap());
        let bytes = observed.save_bytes(StateContext::File).unwrap();
        assert_eq!(bytes, plain.save_bytes(StateContext::File).unwrap());
        let view = observed.channelf_video();
        assert_eq!((view.columns, view.rows), (4..106, 4..62));
        assert_eq!(view.cells.len(), 128 * 64);
        assert_eq!(view.cells[5 * 128 + 126], 1);
        assert_eq!(view.palette[5], [1, 0]);
        assert_eq!(view.rgb[5 * 128 + 4], [0xe0; 3]);
        assert!(observed.channelf_ports().charge < 0xffff_0000);
        let cycles = observed.channelf_trace().cycles;
        assert_eq!(cycles.len(), 256);
        assert!(
            cycles
                .windows(2)
                .all(|pair| pair[0].end_phi + u64::from(pair[1].length) == pair[1].end_phi)
        );
        trace(&mut observed, ChannelFCommand::Record(false));
        trace(&mut observed, ChannelFCommand::Clear);
        assert!(observed.channelf_trace().cycles.is_empty());
        trace(&mut observed, ChannelFCommand::Record(true));
        observed.step(StepUnit::Field).unwrap();
        assert!(stop(&mut observed).field_finalized);
        observed.load_bytes(StateContext::File, &bytes).unwrap();
        assert!(observed.rule_hits().is_empty() && observed.channelf_trace().cycles.is_empty());
        assert!(!observed.armed());
    }
}
