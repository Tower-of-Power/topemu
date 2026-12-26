// SPDX-License-Identifier: MPL-2.0

use alloc::vec;
use core::{num::NonZeroU8, num::NonZeroU64};
use top_core::gba::{
    CartInput, GbaConsole, GbaCut, GbaEntry, GbaFirmwareSource, GbaInput, KeyMask, SensorSample,
    Size,
    cart::{CatalogRecord, Overrides, RtcSeed, SaveHardware, Sensors},
    resolve_gba_firmware,
};
use top_host_api::{
    CoreSession, DevicePath, EventError, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind,
    Level, RumbleMotor, RunControl, RunOutcome, StateContext, VideoOut,
    clock::{CivilTime, ClockAct},
};

use super::*;

const STARTUP: u64 = 74_928_750;
const FIELD: u64 = 105_336_000;
const KEYS: u32 = 0x0400_0130;

pub(super) fn launch(instance: u64) -> GbaSession {
    // ARM B . executes forever without guests, hardware media, or a stock BIOS.
    launch_program(instance, &[0xeaff_fffe, 0])
}

fn launch_program(instance: u64, program: &[u32]) -> GbaSession {
    let (boot, bytes) =
        resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
    let rom = program.iter().flat_map(|word| word.to_le_bytes()).collect();
    let pak = GbaGamePak::resolve(
        rom,
        Overrides {
            save: Some(SaveHardware::Sram32K),
            rtc: Some(true),
            ..Overrides::default()
        },
        None,
    )
    .unwrap();
    GbaSession::launch(
        GbaConsole::Agb001,
        NonZeroU64::new(instance).unwrap(),
        GbaFirmware { boot, bytes },
        Some(pak),
        GbaCartInputs {
            save: Some(vec![0xa7; 32768].into_boxed_slice()),
            rtc: RtcSeed {
                second: 37,
                subsecond: 12,
                ..RtcSeed::default()
            },
        },
    )
    .unwrap()
}

struct Sink;

impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

pub(super) fn run(
    session: &mut GbaSession,
    video: bool,
) -> (RunOutcome, Option<top_host_api::FieldInfo>) {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    let result = session.run_frame(
        RunControl {
            video,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    );
    let info = match out.video {
        VideoOut::Software(frame) => frame.field.copied(),
        _ => None,
    };
    (result, info)
}

fn keys(bits: u16) -> GbaInput {
    GbaInput::Keys(KeyMask::new(bits).unwrap())
}

#[test]
fn startup_slot_file_positional_and_rewind() {
    let mut session = launch(1);
    let zero = session.checkpoint().unwrap();
    assert!(session.configure_rewind(4 * 1024 * 1024, 4));
    assert!(session.capture_rewind().unwrap().is_some());
    session.push_input(GbaCut::new(0), keys(1)).unwrap();
    let (result, field) = run(&mut session, true);
    assert_eq!(result, RunOutcome::FrameDone);
    assert_eq!(session.cut().edge(), STARTUP);
    assert!(field.unwrap().complete);
    assert_eq!(
        session.debug_peek(session.cut(), KEYS, Size::Word).unwrap(),
        0x03fe
    );
    let mut slot = session.checkpoint().unwrap();
    let positional = session.save_bytes(StateContext::SameBinary).unwrap();
    let file = session.save_bytes(StateContext::File).unwrap();
    assert!(session.capture_rewind().unwrap().is_some());
    assert_eq!(run(&mut session, false).0, RunOutcome::FrameDone);
    assert_eq!(session.cut().edge(), STARTUP + FIELD);
    assert!(session.take_save_notice().is_none());
    session.rewind(1).unwrap();
    assert!(session.take_save_notice().is_none());
    assert_eq!(session.cut().edge(), STARTUP);
    assert_eq!(
        session.save_bytes(StateContext::SameBinary).unwrap(),
        positional
    );
    session.restore_checkpoint(&mut slot).unwrap();
    let mut receiver = launch(2);
    receiver.load_bytes(StateContext::File, &file).unwrap();
    assert_eq!(
        receiver
            .debug_peek(receiver.cut(), KEYS, Size::Word)
            .unwrap(),
        0x03fe
    );
    receiver
        .load_bytes(StateContext::SameBinary, &positional)
        .unwrap();
    assert_eq!(receiver.cut().edge(), STARTUP);
    drop(zero);
}

#[test]
fn rewind_restores_the_battery_image_and_keeps_saving_without_a_notice() {
    use crate::WriteAck;

    let program = [
        0xe59f_0014, // LDR r0, =KEYINPUT
        0xe59f_1014, // LDR r1, =SRAM
        0xe1d0_20b0, // poll: LDRH r2, [r0]
        0xe202_2003, // AND r2, r2, #3
        0xe352_0003, // CMP r2, #3
        0x15c1_2000, // STRBNE r2, [r1]
        0xeaff_fffa, // B poll
        KEYS,
        0x0e00_0000,
    ];
    let mut session = launch_program(1, &program);
    let initial = session.confirmed_save().unwrap().0.to_vec();
    let mut battery = initial.clone();
    let mut saves = saves::GbaSaves::open(
        saves::GbaSaveKey {
            media_sha256: [0; 32],
            hardware: SaveHardware::Sram32K,
            seat: SeatId(0),
        },
        Some(&initial),
    )
    .unwrap();
    let mut publish = |session: &GbaSession, battery: &mut Vec<u8>| {
        saves.confirm(session.confirmed_save().unwrap().0).unwrap();
        let (write, base) = saves.offer_with_base().unwrap();
        let mut image = base.to_vec();
        for page in write.pages() {
            image[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
        }
        *battery = image;
        let id = write.id();
        assert!(saves.acknowledge(id, WriteAck::Complete));
    };
    let save_with_button = |session: &mut GbaSession, button| {
        session.push_input(session.cut(), keys(button)).unwrap();
        assert_eq!(run(session, false).0, RunOutcome::FrameDone);
    };

    assert!(session.configure_rewind(4 * 1024 * 1024, 4));
    assert_eq!(run(&mut session, false).0, RunOutcome::FrameDone);
    assert!(session.capture_rewind().unwrap().is_some());
    let state = session.save_bytes(StateContext::File).unwrap();
    save_with_button(&mut session, 1);
    publish(&session, &mut battery);
    assert_eq!(battery[0], 2);

    session.rewind(1).unwrap();
    assert!(session.take_save_notice().is_none());
    publish(&session, &mut battery);
    assert_eq!(battery, initial);

    save_with_button(&mut session, 2);
    publish(&session, &mut battery);
    assert_eq!(battery[0], 1);

    session.load_bytes(StateContext::File, &state).unwrap();
    assert!(session.take_save_notice().is_some());
    assert!(session.take_save_notice().is_none());
    save_with_button(&mut session, 1);
    assert!(session.confirmed_save().is_none());
    assert_eq!(battery[0], 1);
}

#[test]
fn run_ahead_only_publishes_future_picture() {
    let mut session = launch(1);
    session.set_run_ahead(NonZeroU8::new(1));
    let (_, field) = run(&mut session, true);
    assert_eq!(field.unwrap().end.edge, STARTUP + FIELD);
    assert_eq!(session.cut().edge(), STARTUP);
    assert_eq!(session.confirmed_save().unwrap().0[0], 0xa7);
}

#[test]
fn cold_movie_records_save_clock_sensor_and_live_mutation() {
    let mut session = launch(1);
    session.start_recording().unwrap();
    session
        .push_input(
            GbaCut::new(0),
            GbaInput::Cartridge(CartInput::Sensors(SensorSample::default())),
        )
        .unwrap();
    session.push_input(GbaCut::new(1), keys(0x20)).unwrap();
    let cheat = top_cheats::gba::decode_raw(top_cheats::Kind::Ram, "02000000:12345678").unwrap();
    session.set_live_cheats(session.cut(), &[cheat]).unwrap();
    assert_eq!(run(&mut session, false).0, RunOutcome::FrameDone);
    let movie = session.finish_recording().unwrap();
    assert_eq!(movie.manifest.cold.rtc.second, 37);
    assert_eq!(movie.manifest.cold.save.as_ref().unwrap()[0], 0xa7);
    let movie = GbaMovie::decode(&movie.encode().unwrap()).unwrap();
    let mut receiver = launch(2);
    receiver.start_playback(movie).unwrap();
    assert_eq!(run(&mut receiver, false).0, RunOutcome::FrameDone);
    assert!(receiver.playback_finished());
    assert_eq!(
        receiver
            .debug_peek(receiver.cut(), KEYS, Size::Word)
            .unwrap(),
        0x03df
    );
    assert_eq!(
        receiver
            .debug_peek(receiver.cut(), 0x0200_0000, Size::Long)
            .unwrap(),
        0x1234_5678
    );
}

#[test]
fn rollback_only_releases_contiguous_actual_fields_and_resyncs() {
    let mut session = launch(1);
    let peer = session.netplay_identity().unwrap();
    let mut changed = peer.clone();
    changed.initial_state ^= 1;
    assert!(matches!(
        GbaNetplay::new(launch(2), &changed, GbaNetplayPolicy::default()),
        Err(GbaNetplayError::Incompatible)
    ));
    let mut driver = GbaNetplay::new(session, &peer, GbaNetplayPolicy::default()).unwrap();
    driver.advance(&[keys(1)], false).unwrap();
    driver.advance(&[keys(2)], false).unwrap();
    assert_eq!(
        driver.receive(1, &[keys(2)]).unwrap(),
        GbaNetplayOutcome::Matched
    );
    assert!(driver.take_confirmed().is_none());
    assert_eq!(
        driver.receive(0, &[keys(4)]).unwrap(),
        GbaNetplayOutcome::RolledBack { fields: 2 }
    );
    assert_eq!(driver.take_confirmed().unwrap().cut.edge(), STARTUP);
    assert_eq!(driver.take_confirmed().unwrap().cut.edge(), STARTUP + FIELD);
    let mut receiver = GbaNetplay::new(launch(2), &peer, GbaNetplayPolicy::default()).unwrap();
    receiver.request_resync();
    receiver.install_resync(driver.resync_snapshot()).unwrap();
    assert_eq!(receiver.confirmed_frontier(), 2);
    receiver.advance(&[keys(8)], true).unwrap();
    assert_eq!(
        receiver.take_confirmed().unwrap().cut.edge(),
        STARTUP + 2 * FIELD
    );
}

#[test]
fn debugger_admits_a_write_at_a_pc_stop_and_keeps_its_prefix() {
    use top_core::gba::GbaDebugWrite;

    let mut session = launch(1);
    let debugger = session.debugger().unwrap();
    debugger.set_rules(vec![GbaDebugRule::Pc(0x0800_0000)]);
    debugger.set_trace_limit(16);
    assert!(matches!(run(&mut session, true).0, RunOutcome::Stopped(_)));
    let stop = session.cut();
    assert!(stop.edge() < STARTUP);
    let mut checkpoint = session.checkpoint().unwrap();
    session
        .debug_write(
            stop,
            GbaDebugWrite {
                address: 0x0200_0000,
                size: Size::Word,
                value: 0x4567,
            },
        )
        .unwrap();
    assert_eq!(
        session.debug_peek(stop, 0x0200_0000, Size::Word).unwrap(),
        0
    );
    session.debugger().unwrap().set_rules(vec![]);
    let (result, field) = run(&mut session, true);
    assert_eq!(result, RunOutcome::FrameDone);
    assert_eq!(field.unwrap().end.edge, STARTUP);
    assert_eq!(
        session
            .debug_peek(session.cut(), 0x0200_0000, Size::Word)
            .unwrap(),
        0x4567
    );
    session.restore_checkpoint(&mut checkpoint).unwrap();
    assert_eq!(session.cut(), stop);
    assert_eq!(
        session.debug_peek(stop, 0x0200_0000, Size::Word).unwrap(),
        0
    );
}

fn debugger_fixture(words: &[u32]) -> GbaSession {
    let (boot, bytes) =
        resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
    let rom = words
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect::<Vec<_>>();
    let pak = GbaGamePak::resolve(rom.into_boxed_slice(), Overrides::default(), None).unwrap();
    GbaSession::launch(
        GbaConsole::Agb001,
        NonZeroU64::MIN,
        GbaFirmware { boot, bytes },
        Some(pak),
        GbaCartInputs {
            save: None,
            rtc: RtcSeed::default(),
        },
    )
    .unwrap()
}

fn debug_stop(session: &mut GbaSession) -> top_host_api::StopReason {
    let RunOutcome::Stopped(stop) = run(session, false).0 else {
        panic!("expected a debugger stop");
    };
    stop
}

#[test]
fn arm_watch_matches_the_logical_range_payload_and_width() {
    use top_host_api::{
        AccessKind, CdlConfig, CdlFlags, GBA_ARM, GBA_ARM_BUS, GBA_CDL_ARM, GbaWatch, Probe, Rule,
        RuleSelector, StopDetail,
    };
    let mut session = debugger_fixture(&[
        0xe3a0_0402, // mov r0, #0x02000000
        0xe3a0_1012, // mov r1, #0x12
        0xe5c0_1004, // strb r1, [r0, #4]
        0xeaff_fffe, // b .
    ]);
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    let mut watch = GbaWatch {
        kind: AccessKind::Write,
        addresses: 0x0200_0003..=0x0200_0007,
        value: Some(0x12),
        width: Some(Size::Word),
    };
    session
        .set_rule(Rule {
            source: GBA_ARM,
            selector: RuleSelector::GbaWatch(watch.clone()),
        })
        .unwrap();
    watch.width = Some(Size::Byte);
    let id = session
        .set_rule(Rule {
            source: GBA_ARM,
            selector: RuleSelector::GbaWatch(watch),
        })
        .unwrap();
    let stop = debug_stop(&mut session);
    assert_eq!(stop.stops.len(), 1);
    assert_eq!(stop.stops[0].rule_id, id);
    assert_eq!(stop.cut.edge, stop.stops[0].at.edge + 1);
    assert!(matches!(
        stop.stops[0].detail,
        StopDetail::Access {
            address: 0x0200_0004,
            value: Some(0x12),
            ..
        }
    ));
    assert_eq!(
        session.debug_peek(session.cut(), 0x0200_0004, Size::Byte),
        Ok(0x12)
    );
    let marks = session.cdl_read(GBA_ARM_BUS, 0x0800_0008, 4).unwrap();
    assert_eq!(
        marks,
        [
            CdlFlags::CODE.union(GBA_CDL_ARM),
            CdlFlags::OPERAND.union(GBA_CDL_ARM),
            CdlFlags::OPERAND.union(GBA_CDL_ARM),
            CdlFlags::OPERAND.union(GBA_CDL_ARM)
        ]
    );
}

#[test]
fn arm_step_over_and_out_follow_committed_calls_then_switch_to_thumb() {
    use top_host_api::observe::StackFlow;
    use top_host_api::{GBA_ARM, Probe, Rule, RuleSelector, StepUnit, StopDetail};
    let rom = [
        0xeb00_0004, // bl 0x08000018
        0xeb00_0003, // bl 0x08000018
        0xe28f_2015, // add r2, pc, #0x15 -> 0x08000025
        0xe12f_ff12, // bx r2
        0xeaff_fffe,
        0xeaff_fffe,
        0xe281_1001, // add r1, r1, #1
        0xe12f_ff1e, // bx lr
        0xeaff_fffe,
        0xe7fe_2305, // movs r3, #5; b .
    ];
    let mut session = debugger_fixture(&rom);
    let pc = |pc| Rule {
        source: GBA_ARM,
        selector: RuleSelector::Instruction { pc },
    };
    let entry = session.set_rule(pc(0x0800_0000)).unwrap();
    let stop = debug_stop(&mut session);
    assert_eq!(stop.stops[0].rule_id, entry);
    let over = StepUnit::Over { master: GBA_ARM };
    session.step(over).unwrap();
    assert_eq!(
        debug_stop(&mut session).stops[0].detail,
        StopDetail::Step(over)
    );
    assert_eq!(session.location(GBA_ARM).unwrap().pc, 0x0800_0004);

    let in_call = session.set_rule(pc(0x0800_0018)).unwrap();
    assert_eq!(debug_stop(&mut session).stops[0].rule_id, in_call);
    let out = StepUnit::Out { master: GBA_ARM };
    session.step(out).unwrap();
    assert_eq!(
        debug_stop(&mut session).stops[0].detail,
        StopDetail::Step(out)
    );
    assert_eq!(session.location(GBA_ARM).unwrap().pc, 0x0800_0008);
    let history = session.call_history(GBA_ARM).unwrap();
    assert_eq!(history.events.len(), 4);
    assert!(matches!(
        history.events[2].0.flow,
        StackFlow::Call {
            return_pc: 0x0800_0008,
            ..
        }
    ));

    let run_to = StepUnit::RunTo {
        master: GBA_ARM,
        pc: 0x0800_0024,
    };
    session.step(run_to).unwrap();
    assert_eq!(
        debug_stop(&mut session).stops[0].detail,
        StopDetail::Step(run_to)
    );
    let listing = session.listing(GBA_ARM, 0x0800_0024, 2).unwrap();
    assert_eq!(listing[0].bytes, [0x05, 0x23]);
    assert!(listing[0].text.contains("r3"));
    assert_eq!(listing[1].pc, 0x0800_0026);
    let regs = session.registers(GBA_ARM).unwrap();
    assert!(
        regs.iter()
            .any(|reg| reg.name == "cpsr" && reg.value & 0x20 != 0)
    );
    assert!(regs.iter().any(|reg| reg.name == "spsr_irq"));
}

#[test]
fn open_bios_swi_records_arguments_then_the_observed_return() {
    use top_host_api::{GBA_ARM, Probe, Rule, RuleSelector, StopDetail};
    let mut session = debugger_fixture(&[
        0xe3a0_0011, // mov r0, #17
        0xe3a0_1005, // mov r1, #5
        0xef06_0000, // ARM SWI #6 (Div)
        0xeaff_fffe, // b .
    ]);
    session.set_gba_swi_tracking(true).unwrap();
    session.set_gba_exception_stops(false, true).unwrap();
    session
        .set_rule(Rule {
            source: GBA_ARM,
            selector: RuleSelector::Instruction { pc: 0x0800_000c },
        })
        .unwrap();
    assert!(matches!(
        debug_stop(&mut session).stops[0].detail,
        StopDetail::HandlerEntry { pc: 8, .. }
    ));
    let entry = session.gba_swi_log().unwrap().calls[0];
    assert_eq!(entry.number, 6);
    assert_eq!(entry.pc, 0x0800_0008);
    assert_eq!(&entry.args[..2], &[17, 5]);
    assert_eq!(entry.result, None);
    assert_eq!(
        debug_stop(&mut session).stops[0].detail,
        StopDetail::Instruction { pc: 0x0800_000c }
    );
    let log = session.gba_swi_log().unwrap();
    assert_eq!(log.calls.len(), 1);
    assert_eq!(&log.calls[0].result.unwrap()[..2], &[3, 2]);
}

#[test]
fn timer_irq_stops_at_arm_handler_entry_and_exposes_the_irq_bank() {
    use top_host_api::{GBA_ARM, Probe, StopDetail, observe::StackFlow};
    let mut session = debugger_fixture(&[
        0xe3a0_0301, // mov r0, #0x04000000
        0xe3a0_1008, // mov r1, #8 (IE.Timer0)
        0xe280_2c02, // add r2, r0, #0x200
        0xe1c2_10b0, // strh r1, [r2] (IE)
        0xe3a0_1001, // mov r1, #1
        0xe582_1008, // str r1, [r2, #8] (IME)
        0xe280_2c01, // add r2, r0, #0x100
        0xe3e0_1000, // mvn r1, #0
        0xe1c2_10b0, // strh r1, [r2] (TM0 reload)
        0xe3a0_10c0, // mov r1, #0xc0 (enable and request IRQ)
        0xe1c2_10b2, // strh r1, [r2, #2] (TM0 control)
        0xeaff_fffe, // b .
    ]);
    session.set_gba_exception_stops(true, false).unwrap();
    let stop = debug_stop(&mut session);
    assert!(matches!(
        stop.stops[0].detail,
        StopDetail::HandlerEntry { pc: 0x18, .. }
    ));
    let registers = session.registers(GBA_ARM).unwrap();
    let read = |name| registers.iter().find(|r| r.name == name).unwrap().value;
    assert_eq!(read("cpsr") & 0x3f, 0x12);
    assert_eq!(read("spsr_irq") & 0x3f, 0x1f);
    assert_eq!(read("r13"), read("sp_irq"));
    let history = session.call_history(GBA_ARM).unwrap();
    assert_eq!(history.events[0].0.flow, StackFlow::Interrupt);
}

#[test]
fn device_program_runs_in_order_and_survives_file_and_movie_round_trips() {
    use top_cheats::gba::{DeviceFormat, decode_device};

    let mut session = launch(1);
    let at = session.cut();
    session.start_recording().unwrap();
    let mut program = decode_device(DeviceFormat::RawV1, "22000020 02000010").unwrap();
    program.append(decode_device(DeviceFormat::CodeBreaker,
        "82000000 0001\n72000000 0001\n42000004 FFFF\n00010003 0002\nE2000000 0003\n22000000 0080\n62000000 0084"
    ).unwrap());
    program.append(
        decode_device(
            DeviceFormat::RawV3,
            "42200020 0001ABCD\n0A200000 00000084\n00000000 18000002\n00002100 00000000",
        )
        .unwrap(),
    );
    session.set_live_cheat_program(at, &program).unwrap();
    assert_eq!(run(&mut session, false).0, RunOutcome::FrameDone);
    let movie = session.finish_recording().unwrap();
    let file = session.save_bytes(StateContext::File).unwrap();

    let mut replay = launch(2);
    replay
        .start_playback(GbaMovie::decode(&movie.encode().unwrap()).unwrap())
        .unwrap();
    assert_eq!(run(&mut replay, false).0, RunOutcome::FrameDone);
    assert!(replay.playback_finished());

    let mut restored = launch(3);
    restored.load_bytes(StateContext::File, &file).unwrap();
    for session in [&session, &replay, &restored] {
        let at = session.cut();
        for (addr, expected) in [
            (0x0200_0000, 0x84),
            (0x0200_0004, 0xffff),
            (0x0200_0006, 0),
            (0x0200_0008, 1),
            (0x0200_0012, 0xabcd),
            (0x0800_0004, 0x2100),
            (0x0a00_0004, 0x2100),
            (0x0c00_0004, 0x2100),
        ] {
            assert_eq!(session.debug_peek(at, addr, Size::Word).unwrap(), expected);
        }
    }
}

#[test]
fn workspace_captures_hblank_and_admits_palette_edits_at_the_stopped_cut() {
    use top_host_api::{GbaGraphicsRequest, GbaRasterEventKind, Probe, WorkspaceCommand};

    let mut session = launch(1);
    WorkspaceCommand::GbaEvents(true)
        .apply(&mut session)
        .unwrap();
    assert_eq!(run(&mut session, true).0, RunOutcome::FrameDone);
    let view = session.gba_events_view().unwrap();
    assert!(
        view.fields
            .iter()
            .flat_map(|field| &field.events)
            .any(|event| {
                event.line == 0 && event.cycle == 1007 && event.kind == GbaRasterEventKind::HBlank
            })
    );
    assert!(
        WorkspaceCommand::GbaEditPalette {
            index: 512,
            value: 0
        }
        .apply(&mut session)
        .is_err()
    );
    session.pause().unwrap();
    WorkspaceCommand::GbaEditPalette {
        index: 257,
        value: 0x83e0,
    }
    .apply(&mut session)
    .unwrap();
    let patch = |session: &GbaSession| {
        session
            .gba_graphics_view(GbaGraphicsRequest::Palettes)
            .unwrap()
            .image
            .unwrap()
            .colors[257]
    };
    assert_eq!(patch(&session), Some(0));
    assert_eq!(run(&mut session, true).0, RunOutcome::FrameDone);
    assert_eq!(patch(&session), Some(0x83e0));
    WorkspaceCommand::ClearGbaEvents
        .apply(&mut session)
        .unwrap();
    assert!(session.gba_events_view().unwrap().fields.is_empty());
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth,
    };

    // "EWRAM" in the list of debugger spaces.
    const EWRAM: top_host_api::AddressSpace = top_host_api::AddressSpace(0x4742_4101);
    let mut session = launch(1);
    assert!(!session.probe().unwrap().armed());
    let request = MemorySearchRequest {
        space: EWRAM,
        address: 0x10,
        len: 32,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Little,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    session
        .probe()
        .unwrap()
        .memory_search_start(request)
        .unwrap();
    assert!(session.probe().unwrap().memory_search_page(0, 1).is_ok());
    assert!(!session.probe().unwrap().armed());

    let id = session.probe().unwrap().add_freeze(EWRAM, 0x10, 1).unwrap();
    assert!(session.probe().unwrap().armed());
    run(&mut session, true);
    assert!(session.probe().unwrap().armed());
    session.probe().unwrap().remove_freeze(id).unwrap();
    assert!(!session.probe().unwrap().armed());
}

#[test]
fn workspace_video_edits_validate_alignment_and_use_the_effect_edge() {
    use top_host_api::{DebugError, GbaVideoRegion, Probe, WorkspaceCommand};

    let mut session = launch(1);
    let command = |region, offset| WorkspaceCommand::GbaEditVideo {
        region,
        offset,
        value: 0x1234,
    };
    assert_eq!(
        command(GbaVideoRegion::Oam, 0x400).apply(&mut session),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        command(GbaVideoRegion::Vram, 1).apply(&mut session),
        Err(DebugError::InvalidTarget)
    );
    session.pause().unwrap();
    let cut = session.cut();
    command(GbaVideoRegion::Vram, 0x17ffe)
        .apply(&mut session)
        .unwrap();
    assert_eq!(session.debug_peek(cut, 0x0601_7ffe, Size::Word).unwrap(), 0);
    run(&mut session, true);
    assert_eq!(
        session
            .debug_peek(session.cut(), 0x0601_7ffe, Size::Word)
            .unwrap(),
        0x1234
    );
}

#[test]
fn gba_workspace_retains_arm_trace_writer_search_and_console() {
    use top_host_api::{
        GBA_ARM, GBA_ARM_BUS, LastWriter, MemorySearchEndian, MemorySearchFormat,
        MemorySearchInitial, MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth, Probe,
        WriterOrigin,
    };

    let mut session = debugger_fixture(&[
        0xe3a0_0402, // mov r0, #0x02000000
        0xe3a0_1041, // mov r1, #'A'
        0xe5c0_1004, // strb r1, [r0, #4]
        0xeaff_fffe, // b .
    ]);
    session
        .set_trace_logging(session.default_trace_config())
        .unwrap();
    session.set_last_writer_tracking(true).unwrap();
    session.set_profiler(true).unwrap();
    session.set_guest_console(Some(0x0200_0004)).unwrap();
    session.advance_debugger().unwrap();

    let trace = session.trace_log().unwrap();
    assert_eq!(trace.entries[2].instruction_bytes(), &[4, 0x10, 0xc0, 0xe5]);
    assert!(
        matches!(session.last_writer(GBA_ARM_BUS, 0x0200_0004).unwrap(),
        LastWriter::Covered { write, .. } if write.value == 0x41
            && matches!(write.origin, WriterOrigin::Instruction { .. }))
    );
    assert_eq!(
        session
            .evaluate_console(GBA_ARM, "eval peek8(arm, r0 + 4)")
            .unwrap(),
        0x41
    );
    assert_eq!(&*session.kdebug_console().unwrap().lines[0].text, "A");

    let (space, _) = session
        .last_writer_storage(GBA_ARM_BUS, 0x0200_0004)
        .unwrap();
    let result = session
        .memory_search_start(MemorySearchRequest {
            space,
            address: 0,
            len: 8,
            format: MemorySearchFormat {
                width: MemorySearchWidth::Byte,
                endian: MemorySearchEndian::Little,
                signedness: MemorySearchSignedness::Unsigned,
            },
            initial: MemorySearchInitial::Exact(0x41),
        })
        .unwrap();
    assert_eq!(result.total, 1);
    assert_eq!(session.memory_search_page(0, 1).unwrap().rows[0].address, 4);
    let freeze = session
        .freeze_memory_search_result(&result.revision, 4)
        .unwrap();
    assert_eq!(session.freezes()[0].bytes, [0x41]);
    session.remove_freeze(freeze).unwrap();

    assert!(
        session
            .profiler_view()
            .unwrap()
            .cpu(GBA_ARM)
            .unwrap()
            .total
            .ticks
            > 0
    );
}

mod guest_diagnostics {
    use super::*;
    use top_core::gba::GbaTimebase;
    use top_host_api::guest::{GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind};

    const TIMER_FIXTURE_CYCLES: u64 = 4096;

    fn store(code: &mut Vec<u32>, address: u32, value: u32, size: Size) {
        let opcode = match size {
            Size::Byte => 0xe5c0_1000,
            Size::Word => 0xe1c0_10b0,
            Size::Long => 0xe580_1000,
        };
        code.extend([
            0xe59f_0008,
            0xe59f_1008,
            opcode,
            0xea00_0001,
            address,
            value,
        ]);
    }

    fn copy_word(code: &mut Vec<u32>, from: u32, to: u32) {
        code.extend([
            0xe59f_000c,
            0xe590_1000,
            0xe59f_0008,
            0xe580_1000,
            0xea00_0001,
            from,
            to,
        ]);
    }

    fn dma3(code: &mut Vec<u32>, source: u32, target: u32, count: u16, words: bool) {
        store(code, 0x0400_00d4, source, Size::Long);
        store(code, 0x0400_00d8, target, Size::Long);
        let control = if words { 0x8400 } else { 0x8000 };
        store(
            code,
            0x0400_00dc,
            (control << 16) | u32::from(count),
            Size::Long,
        );
    }

    fn observed(
        mut code: Vec<u32>,
        saved: Option<top_core::gba::cart::SaveHardware>,
    ) -> (GbaSession, Vec<GuestDiagnostic>) {
        code.push(0xeaff_fffe);
        let (boot, bytes) =
            resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
        let image: Vec<u8> = code.into_iter().flat_map(u32::to_le_bytes).collect();
        let pak = GbaGamePak::resolve(
            image.into_boxed_slice(),
            Overrides {
                save: saved,
                ..Overrides::default()
            },
            None,
        )
        .unwrap();
        let mut session = GbaSession::launch(
            GbaConsole::Agb001,
            NonZeroU64::MIN,
            GbaFirmware { boot, bytes },
            Some(pak),
            GbaCartInputs {
                save: None,
                rtc: RtcSeed::default(),
            },
        )
        .unwrap();
        session.set_guest_diagnostics(true);
        assert!(matches!(run(&mut session, false).0, RunOutcome::FrameDone));
        let notices = session.take_guest_diagnostics();
        assert!(session.take_guest_diagnostics().is_empty());
        (session, notices)
    }

    fn value(session: &GbaSession, address: u32, size: Size) -> u32 {
        session.debug_peek(session.cut(), address, size).unwrap()
    }

    #[test]
    fn video_byte_notices_distinguish_ignored_and_duplicated_lanes() {
        let mut code = Vec::new();
        for address in [0x0500_0000, 0x0600_0000, 0x0601_0000, 0x0700_0000] {
            store(&mut code, address, 0x1234, Size::Word);
            store(&mut code, address + 1, 0xaa, Size::Byte);
        }
        let (session, notices) = observed(code, None);
        for (kind, address, expected) in [
            (Kind::GbaPaletteByteWrite, 0x0500_0000, 0xaaaa),
            (Kind::GbaBgVramByteWrite, 0x0600_0000, 0xaaaa),
            (Kind::GbaObjVramByteWrite, 0x0601_0000, 0x1234),
            (Kind::GbaOamByteWrite, 0x0700_0000, 0x1234),
        ] {
            assert_eq!(value(&session, address, Size::Word), expected);
            assert_eq!(
                notices
                    .iter()
                    .filter(|notice| notice.kind == kind && notice.address == address + 1)
                    .count(),
                1
            );
        }
    }

    #[test]
    fn wide_sram_uses_one_lane_and_missing_marker_reports_the_configured_chip() {
        let mut code = Vec::new();
        store(&mut code, 0x0e00_0000, 0x1122_3344, Size::Long);
        let (session, notices) = observed(code, Some(top_core::gba::cart::SaveHardware::Sram32K));
        assert_eq!(&session.system.gba_backup_bytes()[..2], &[0x44, 0xff]);
        assert!(
            notices
                .iter()
                .any(|notice| notice.kind == Kind::GbaWideSram && notice.address == 0x0e00_0000)
        );
        assert!(
            notices
                .iter()
                .any(|notice| notice.kind == Kind::GbaMissingSaveMarker)
        );
    }

    #[test]
    fn raw_wram_reads_and_misaligned_word_writes_keep_the_bus_outcomes() {
        let mut code = Vec::new();
        copy_word(&mut code, 0x0200_0004, 0x0200_0010);
        store(&mut code, 0x0200_0005, 0x1122_3344, Size::Long);
        copy_word(&mut code, 0x0200_0005, 0x0200_0014);
        let (session, notices) = observed(code, None);
        assert_eq!(value(&session, 0x0200_0010, Size::Long), 0);
        assert_eq!(value(&session, 0x0200_0014, Size::Long), 0x4411_2233);
        assert_eq!(value(&session, 0x0200_0004, Size::Long), 0x1122_3344);
        assert!(notices.iter().any(
            |notice| notice.kind == Kind::GbaUninitialisedRam && notice.address == 0x0200_0004
        ));
        assert!(
            notices
                .iter()
                .any(|notice| notice.kind == Kind::GbaMisalignedWord
                    && notice.address == 0x0200_0005)
        );
    }

    #[test]
    fn bios_reads_use_the_protection_and_dma_residue_paths() {
        // The word a direct boot leaves in the BIOS latch.
        const STOCK_HANDOFF_WORD: u32 = 0xe129_f000;
        let mut code = Vec::new();
        copy_word(&mut code, 0, 0x0200_0010);
        store(&mut code, 0x0300_0000, 0x1122_3344, Size::Long);
        dma3(&mut code, 0x0300_0000, 0x0200_0020, 1, true);
        dma3(&mut code, 0, 0x0200_0024, 1, true);
        let (session, notices) = observed(code, None);
        let protected = notices
            .iter()
            .find(|notice| notice.kind == Kind::GbaProtectedBiosRead)
            .unwrap();
        assert!(matches!(
            protected.detail,
            GuestDetail::Gba {
                value: STOCK_HANDOFF_WORD,
                pc: Some(_),
                ..
            }
        ));
        assert_eq!(value(&session, 0x0200_0010, Size::Long), STOCK_HANDOFF_WORD);
        assert_eq!(value(&session, 0x0200_0024, Size::Long), 0x1122_3344);
        assert!(
            notices
                .iter()
                .any(|notice| notice.kind == Kind::GbaDmaBiosRead
                    && notice.address == 0
                    && matches!(
                        notice.detail,
                        GuestDetail::Gba {
                            dma: Some(3),
                            value: 0x1122_3344,
                            ..
                        }
                    ))
        );
    }

    #[test]
    fn eeprom_command_burst_reaches_the_small_chip_despite_mismatched_framing() {
        let mut code = Vec::new();
        for index in 0..17 {
            store(
                &mut code,
                0x0200_0000 + 2 * index,
                u32::from(index < 2),
                Size::Word,
            );
        }
        dma3(&mut code, 0x0200_0000, 0x0d00_0000, 17, false);
        let (session, notices) =
            observed(code, Some(top_core::gba::cart::SaveHardware::Eeprom512B));
        assert_eq!(value(&session, 0x0d00_0000, Size::Word) & 1, 0);
        assert!(
            notices
                .iter()
                .any(|notice| notice.kind == Kind::GbaEepromDmaLength
                    && matches!(
                        notice.detail,
                        GuestDetail::Gba {
                            dma: Some(3),
                            width: 2,
                            value: 17,
                            ..
                        }
                    ))
        );
    }
    fn branch(from: usize, to: usize) -> u32 {
        let delta = i32::try_from(to).unwrap() - i32::try_from(from).unwrap() - 2;
        0xea00_0000 | (u32::from_le_bytes(delta.to_le_bytes()) & 0x00ff_ffff)
    }

    fn timer_program(target: u8, start_without_prefetch: bool) -> Vec<u32> {
        let mut code = vec![0];
        let mut calls = Vec::new();
        let mut start_off = 0;
        for enabled in [true, false] {
            if !enabled {
                start_off = code.len();
            }
            store(
                &mut code,
                0x0400_0204,
                if enabled { 0x4000 } else { 0 },
                Size::Word,
            );
            // Restart the timer from the same reload in both passes.
            store(&mut code, 0x0400_0102, 0, Size::Word);
            store(&mut code, 0x0400_0100, 0x0080_0000, Size::Long);
            // Load TM0CNT_L, give LR the address just past the literal and call the loop.
            code.extend([0xe59f_0004, 0xe28f_e004]);
            calls.push(code.len());
            code.extend([0, 0x0400_0100]);
            let (addr, value) = if enabled {
                (0x0200_0080, 1)
            } else {
                (0x0200_0084, 2)
            };
            store(&mut code, addr, value, Size::Long);
        }
        code.push(0xeaff_fffe);
        code.resize(64, 0);
        code[0] = branch(0, if start_without_prefetch { start_off } else { 1 });
        for index in calls {
            code[index] = branch(index, 64);
        }
        code.extend([
            0xe1d0_10b0,
            0xe351_0000 | u32::from(target),
            0x1aff_fffc,
            0xe12f_ff1e,
        ]);
        code
    }

    fn timer_reads(start_without_prefetch: bool) -> Vec<u32> {
        use top_core::gba::GbaEvent;
        use top_core::{CycleKind, ProbeEvent};

        // The large compare value lets us extract the earlier polling cadence.
        let mut session = debugger_fixture(&timer_program(255, start_without_prefetch));
        session.debugger().unwrap().set_trace_limit(65_536);
        session.run_debug(timer_fixture_cut()).unwrap();
        session
            .debugger()
            .unwrap()
            .drain_trace()
            .filter_map(|event| match event {
                GbaEvent::Arm {
                    event:
                        ProbeEvent::After {
                            addr: 0x0400_0100,
                            kind: CycleKind::Read,
                            data,
                            ..
                        },
                    ..
                } => Some(data),
                _ => None,
            })
            .take_while(|&count| count < 255)
            .collect()
    }

    fn timer_fixture_cut() -> GbaCut {
        GbaCut::new(TIMER_FIXTURE_CYCLES * GbaTimebase::MASTER_CYCLE)
    }

    #[test]
    fn timer_equality_wait_compares_actual_hit_and_skip_with_prefetch() {
        let enabled = timer_reads(false);
        let disabled = timer_reads(true);
        // Select a count the real enabled run read and the real disabled run
        // stepped over. The detector is off in these calibration runs.
        let target = enabled
            .into_iter()
            .find(|&target| {
                disabled
                    .windows(2)
                    .any(|pair| pair[0] < target && target < pair[1])
            })
            .expect("prefetch must change the observed polling cadence");

        let mut session = debugger_fixture(&timer_program(u8::try_from(target).unwrap(), false));
        session.set_guest_diagnostics(true);
        session.debugger().unwrap();
        // Check before the counter wraps and revisits the skipped target.
        session.run_debug(timer_fixture_cut()).unwrap();
        let notices = session.take_guest_diagnostics();
        assert_eq!(value(&session, 0x0200_0080, Size::Long), 1);
        assert_eq!(value(&session, 0x0200_0084, Size::Long), 0);
        assert!(
            notices
                .iter()
                .any(|notice| notice.kind == Kind::GbaPrefetchSensitiveWait
                    && matches!(
                        notice.detail,
                        GuestDetail::Gba {
                            pc: Some(0x0800_0100),
                            ..
                        }
                    ))
        );
    }
}

#[test]
fn sensor_events_reach_a_rumble_board_and_report_a_level() {
    let (boot, bytes) =
        resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
    let rom = 0xeaff_fffeu32.to_le_bytes().to_vec().into_boxed_slice();
    let record = CatalogRecord {
        sensors: Sensors {
            rumble: true,
            ..Sensors::default()
        },
        ..CatalogRecord::default()
    };
    let pak = GbaGamePak::resolve(rom, Overrides::default(), Some(record)).unwrap();
    let mut session = GbaSession::launch(
        GbaConsole::Agb001,
        NonZeroU64::new(9).unwrap(),
        GbaFirmware { boot, bytes },
        Some(pak),
        GbaCartInputs {
            save: None,
            rtc: RtcSeed::default(),
        },
    )
    .unwrap();
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::GbaSensors {
                seat: 0,
                solar: 1,
                gyro_z: 2,
                tilt_x: 3,
                tilt_y: 4,
            },
        })
        .unwrap();
    assert_eq!(run(&mut session, false).0, RunOutcome::FrameDone);
    // The idle program never drives the motor pin.
    assert_eq!(
        session.levels(),
        Some(
            &[Level::Rumble {
                at: DevicePath::port(0),
                motor: RumbleMotor::Strong,
                strength: 0,
            }][..]
        )
    );
}

fn launch_log_guest() -> GbaSession {
    let (boot, bytes) =
        resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
    // Enable the mGBA port, store "OK", send it at level 3 and spin.
    let rom: Vec<u8> = [
        0xe59f_0020u32, // ldr r0, =0x04fff780
        0xe59f_1020,    // ldr r1, =0xc0de
        0xe1c0_10b0,    // strh r1, [r0]
        0xe59f_201c,    // ldr r2, =0x04fff600
        0xe59f_301c,    // ldr r3, ="OK"
        0xe1c2_30b0,    // strh r3, [r2]
        0xe59f_4018,    // ldr r4, =0x04fff700
        0xe59f_5018,    // ldr r5, =0x103
        0xe1c4_50b0,    // strh r5, [r4]
        0xeaff_fffe,    // b .
        0x04ff_f780,
        0x0000_c0de,
        0x04ff_f600,
        0x0000_4b4f,
        0x04ff_f700,
        0x0000_0103,
    ]
    .iter()
    .flat_map(|word| word.to_le_bytes())
    .collect();
    let pak = GbaGamePak::resolve(rom.into_boxed_slice(), Overrides::default(), None).unwrap();
    GbaSession::launch_with_log_ports(
        GbaConsole::Agb001,
        NonZeroU64::MIN,
        GbaFirmware { boot, bytes },
        Some(pak),
        GbaCartInputs {
            save: None,
            rtc: RtcSeed::default(),
        },
    )
    .unwrap()
}

#[test]
fn log_ports_print_to_the_console_and_refuse_claims() {
    use top_host_api::Probe as _;

    assert_eq!(launch(1).kdebug_console(), None);

    let mut session = launch_log_guest();
    run(&mut session, false);
    let view = session.kdebug_console().unwrap();
    assert!(view.enabled);
    let lines: Vec<_> = view.lines.iter().map(|line| line.text.as_ref()).collect();
    assert_eq!(lines, ["[INFO] OK"]);

    session.clear_kdebug_console().unwrap();
    assert!(session.kdebug_console().unwrap().lines.is_empty());
    session.set_kdebug_console(false).unwrap();
    assert!(!session.kdebug_console().unwrap().enabled);

    session.admit_synthetic_boot();
    assert!(session.claim_refusal().unwrap().starts_with("Developer"));
}

#[test]
fn a_clock_event_is_admitted_recorded_and_replayed() {
    let event = |at, path, act| HostEvent {
        at,
        kind: HostEventKind::Clock { path, act },
    };
    let here = DevicePath::CONSOLE;
    let date = CivilTime::new(1_709_211_909).unwrap();
    let mut session = launch(1);
    session.start_recording().unwrap();
    run(&mut session, false);
    let before = session.system.gba_rtc().unwrap();
    session
        .push_event(event(None, here, ClockAct::Advance(3_600)))
        .unwrap();
    assert_eq!(session.system.gba_rtc(), Some(before.advanced_by(3_600)));
    session
        .push_event(event(None, here, ClockAct::Set(date)))
        .unwrap();
    assert_eq!(session.system.gba_rtc(), Some(RtcSeed::from_civil(date)));
    for (at, path, error) in [
        (0, here, EventError::Past),
        (u64::MAX - 1, here, EventError::Refused),
        (
            session.cut().edge(),
            DevicePath::port(0),
            EventError::Unsupported,
        ),
    ] {
        let at = Some(GbaCut::new(at).into());
        assert_eq!(
            session.push_event(event(at, path, ClockAct::Advance(1))),
            Err(error)
        );
    }
    run(&mut session, false);
    let movie = session.finish_recording().unwrap();
    assert_eq!(movie.events.len(), 2);
    let movie = GbaMovie::decode(&movie.encode().unwrap()).unwrap();

    let mut receiver = launch(2);
    receiver.start_playback(movie).unwrap();
    assert_eq!(
        receiver.push_event(event(None, here, ClockAct::Advance(1))),
        Err(EventError::Refused)
    );
    while !receiver.playback_finished() {
        assert_eq!(run(&mut receiver, false).0, RunOutcome::FrameDone);
    }
    assert_eq!(receiver.system.gba_rtc(), session.system.gba_rtc());
    assert_eq!(
        receiver.state_hash().unwrap(),
        session.state_hash().unwrap()
    );
}
