// SPDX-License-Identifier: MPL-2.0

use alloc::vec;
use core::{num::NonZeroU8, num::NonZeroU64};
use top_core::gba::{
    CartInput, GbaConsole, GbaCut, GbaEntry, GbaFirmwareSource, GbaInput, KeyMask, SensorSample,
    Size,
    cart::{Overrides, RtcSeed, SaveHardware},
    resolve_gba_firmware,
};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, StateContext, VideoOut,
};

use super::*;

const STARTUP: u64 = 74_928_750;
const FIELD: u64 = 105_336_000;
const KEYS: u32 = 0x0400_0130;

pub(super) fn launch(instance: u64) -> GbaSession {
    let (boot, bytes) =
        resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
    // ARM B . executes forever without guests, hardware media, or a stock BIOS.
    let mut rom = 0xeaff_fffeu32.to_le_bytes().to_vec();
    rom.extend([0; 4]);
    let rom = rom.into_boxed_slice();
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
    session.rewind(1).unwrap();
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
    let session = launch(1);
    let peer = session.movie_manifest();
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
