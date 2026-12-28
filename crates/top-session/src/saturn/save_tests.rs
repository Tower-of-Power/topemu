// SPDX-License-Identifier: MPL-2.0
//! Synthetic SH-2 programs for the internal backup memory and SMPC.

use top_core::saturn::{Area, BACKUP_RAM_BYTES, Battery, Launch, Profile};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, EventError, FrameOutputs, HostEvent, HostEventKind,
    PcmBatch, ResetKind, RunControl, RunOutcome, StateContext, StateSource, VideoOut,
};
use top_time::civil::CivilTime;

use super::*;
use crate::{WriteAck, save_set::DetachReason};

const FIRST: Battery = Battery {
    clock_set: true,
    clock: [0x20, 0x00, 0x61, 0x01, 0, 0, 0],
    memory: [0x10, 0x20, 0x30, 0x40],
};
const SETTINGS: [u8; 4] = [0x12, 0x34, 0x56, 0x78];
const DATE: [u8; 7] = [0x20, 0x04, 0x42, 0x29, 0x12, 0x34, 0x56];

/// Load IREG0, COMREG, backup and SF. Write each command's arguments to
/// successive odd addresses, issue the command, and wait for SF to clear.
fn program(ram: bool, commands: &[(u8, &[u8])]) -> Vec<u8> {
    let mut image = vec![0; 512 * 1024];
    image[..4].copy_from_slice(&0x400_u32.to_be_bytes());
    image[4..8].copy_from_slice(&0x0600_2000_u32.to_be_bytes());
    let mut code = vec![0xD13F, 0xD240, 0xD340, 0xD441];
    if ram {
        code.extend([0xE05A, 0x2300]);
    }
    for &(command, args) in commands {
        code.extend([0xE001, 0x2400, 0x6513]); // SF = 1, r5 = IREG0
        for &byte in args {
            code.extend([0xE000 | u16::from(byte), 0x2500, 0x7502]);
        }
        code.extend([0xE000 | u16::from(command), 0x2200, 0x6040, 0xC801, 0x8BFC]);
    }
    code.extend([0x001B, 0xAFFD, 0x0009]); // sleep, branch back, nop
    for (bytes, word) in image[0x400..0x500].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let addresses = [0x2010_0001_u32, 0x2010_001F, 0x2018_0001, 0x2010_0063];
    for (bytes, address) in image[0x500..].chunks_exact_mut(4).zip(addresses) {
        bytes.copy_from_slice(&address.to_be_bytes());
    }
    image
}

fn boot(image: &[u8], battery: Battery, saves: SaveSet) -> SaturnSession {
    let ram = vec![0x42; BACKUP_RAM_BYTES as usize];
    let launch = Launch {
        profile: Profile { area: Area::Japan },
        boot_rom: image,
        start: Start {
            now: CivilTime::Y2000,
            kept: Some(battery),
            away: Some(0),
        },
        backup: Some(&ram),
    };
    let system = Saturn::power_on(launch, NonZeroU64::MIN).unwrap();
    let mut session = SaturnSession::from_system(system, ClockSource::Host, saves);
    session.follow_clock(100);
    session
}

struct Sink;

impl AudioSink for Sink {
    fn push(&mut self, _: PcmBatch<'_>) {
        panic!("audio delivery was disabled");
    }
}

impl EffectSink for Sink {
    fn stage(&mut self, _: Effect) {}
}

fn run(session: &mut SaturnSession, phase: ExecutionPhase) {
    let mut out = FrameOutputs {
        audio: &mut Sink,
        effects: &mut Sink,
        video: VideoOut::None,
    };
    let ctl = RunControl {
        video: true,
        audio: false,
        audio_never_needed: true,
        phase,
    };
    assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
    assert_eq!(
        matches!(out.video, VideoOut::Software(_)),
        phase != ExecutionPhase::Speculative
    );
}

#[test]
fn a_guest_observes_pitch_modulation_across_session_restore_and_power_cycle() {
    // At OCT 3 and FNS 512 a slot advances 12 words per sample. With
    // positive square modulation it advances 13.4765625. Only the latter
    // crosses address 2000h before the first NTSC field cut (~627 samples).
    let start = |depth: u32| {
        let mut image = vec![0; 512 * 1024];
        image[..8].copy_from_slice(&[0, 0, 4, 0, 6, 0, 0x20, 0]);
        let code: [u16; 13] = [
            0xD107, 0xD208, 0xD308, 0xD409, 0xD509, // Load the five literals.
            0x1124, // mov.l r2,@(16,r1) sets pitch and LFO control.
            0xE0FF, 0x8113, // LEA = FFFFh.
            0x2151, // Key on.
            0x6030, 0x2400, 0xAFFC, 0x0009, // Copy monitor high byte to backup RAM.
        ];
        for (pair, word) in image[0x400..].chunks_exact_mut(2).zip(code) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        let literals = [
            0x25B0_0000,              // Slot zero.
            0x1A00_5500 | depth << 5, // Square pitch, 24 samples per step.
            0x25B0_0408,              // Monitor.
            0x2018_0001,              // Backup byte zero.
            0x1800,                   // KYONEX and KYONB.
        ];
        for (bytes, word) in image[0x420..].chunks_exact_mut(4).zip(literals) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        boot(&image, FIRST, SaveSet::new())
    };
    let mut plain = start(0);
    let mut live = start(7);
    run(&mut plain, ExecutionPhase::Retained);
    run(&mut live, ExecutionPhase::Retained);
    assert_eq!(plain.system.saturn_backup()[0], 0);
    assert_eq!(live.system.saturn_backup()[0], 1);
    let first = live.state_hash().unwrap();
    let saved = live.save_file().unwrap();
    run(&mut live, ExecutionPhase::Retained);
    let second = live.state_hash().unwrap();
    let mut replay = start(7);
    replay.load_file(&saved).unwrap();
    assert_eq!(replay.state_hash().unwrap(), first);
    run(&mut replay, ExecutionPhase::Replay);
    assert_eq!(replay.state_hash().unwrap(), second);
    replay.reset(ResetKind::PowerOn).unwrap();
    run(&mut replay, ExecutionPhase::Retained);
    assert_eq!(replay.state_hash().unwrap(), first);
}

#[test]
fn saturn_only_retained_fields_confirm_guest_ram_time_and_settings() {
    let image = program(true, &[(0x16, &DATE), (0x17, &SETTINGS)]);
    let mut session = boot(&image, FIRST, SaveSet::new());
    let before = session.save_file().unwrap();
    for phase in [ExecutionPhase::Speculative, ExecutionPhase::Replay] {
        run(&mut session, phase);
        assert_eq!(session.system.saturn_clock_battery().memory, SETTINGS);
        assert_eq!(session.battery(), FIRST);
        assert_eq!(session.saves().image(BACKUP).unwrap()[0], 0x42);
        assert!(session.saves().offer(BACKUP).is_none());
        session
            .load_state(StateContext::SameInstance, StateSource::Bytes(&before))
            .unwrap();
        assert_eq!(session.saves().detached(BACKUP), None);
    }
    run(&mut session, ExecutionPhase::Retained);
    session.follow_clock(200);
    let offer = session.saves().offer(BACKUP).unwrap();
    assert_eq!(offer.image.len(), 32 * 1024);
    assert_eq!(offer.image[0], 0x5A);
    assert_eq!(&*offer.sidecar, &SETTINGS);
    let (battery, stamp) = session
        .save_clock_revision(offer.revision, &offer.sidecar, 300)
        .unwrap();
    assert_eq!(battery.clock, DATE);
    assert_eq!(battery.memory, SETTINGS);
    assert_eq!(stamp, 200);
    session
        .saves()
        .acknowledge(BACKUP, offer.write, WriteAck::Complete);
    let saved = session.save_file().unwrap();
    let mut restored = boot(&image, FIRST, SaveSet::new());
    restored.load_file(&saved).unwrap();
    assert_eq!(
        restored.saves().detached(BACKUP),
        Some(DetachReason::Loaded)
    );
    assert_eq!(restored.battery(), battery);
    assert_eq!(restored.saves().image(BACKUP).unwrap(), &*offer.image);
    assert_eq!(restored.state_hash(), session.state_hash());
}

#[test]
fn saturn_ticks_update_the_close_clock_without_changing_a_waiting_revision() {
    let image = program(true, &[(0x17, &SETTINGS)]);
    let mut session = boot(&image, FIRST, SaveSet::new());
    session.run_field(0).unwrap();
    let first = session.battery();
    let revision = session.saves().revision(BACKUP).unwrap();
    let end = Time::saturn(session.ticks_per_second().get());
    assert_eq!(
        session
            .system
            .run_until(&mut top_core::Play, end, &mut session.recovery),
        top_core::RunOutcome::Reached(end)
    );
    session.run_field(1).unwrap();
    let mut later = first;
    later.clock[6] = 1;
    assert_eq!(session.battery(), later);
    let offer = session.saves().offer(BACKUP).unwrap();
    assert_eq!(offer.revision, revision);
    assert_eq!(
        session.save_clock_revision(revision, &offer.sidecar, 200),
        Some((first, 100))
    );
    session
        .saves()
        .acknowledge(BACKUP, offer.write, WriteAck::Complete);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.system.saturn_clock_battery(), later);
    assert_eq!(session.system.saturn_backup(), &*offer.image);
    session.run_field(0).unwrap();
    assert!(session.saves().offer(BACKUP).is_none());
    assert_eq!(session.save_clock(300), Some((later, 101)));
}

#[test]
fn saturn_settime_alone_is_dirty_and_a_power_cycle_preserves_the_battery() {
    let image = program(false, &[(0x16, &DATE)]);
    let mut session = boot(&image, FIRST, SaveSet::new());
    session.run_field(0).unwrap();
    let written = session.battery();
    assert_eq!(written.clock, DATE);
    assert_eq!(written.memory, FIRST.memory);
    let offer = session.saves().offer(BACKUP).unwrap();
    assert!(offer.image.iter().all(|&b| b == 0x42));
    session
        .saves()
        .acknowledge(BACKUP, offer.write, WriteAck::Complete);
    session.run_field(1).unwrap();
    assert!(session.saves().offer(BACKUP).is_none());
    assert_eq!(session.reset(ResetKind::Soft), Err(EventError::Unsupported));
    session
        .system
        .saturn_set_pad(1, top_core::saturn::switch::A)
        .unwrap();
    session.system.saturn_set_reset_button(true).unwrap();
    session
        .push_event(HostEvent {
            at: Some(session.cut()),
            kind: HostEventKind::Reset(ResetKind::PowerOn),
        })
        .unwrap();
    assert_eq!(session.cut(), Time::saturn(0));
    assert_eq!(session.system.saturn_date_writes(), 0);
    assert_eq!(session.system.saturn_clock_battery(), written);
    assert_eq!(session.system.saturn_backup(), &*offer.image);
    assert_eq!(
        session.system.machine().pad(1),
        Some(top_core::saturn::switch::A)
    );
    assert!(session.system.machine().reset_button());
    assert!(session.saves().offer(BACKUP).is_none());
    // The restarted chip can write the same date again.
    session.run_field(0).unwrap();
    assert!(session.saves().offer(BACKUP).unwrap().revision > offer.revision);
}

#[test]
fn saturn_settings_alone_detach_and_keep_with_a_pending_retry_survives_power() {
    let image = program(false, &[(0x17, &SETTINGS)]);
    let mut session = boot(&image, FIRST, SaveSet::new());
    let foreign = session.save_file().unwrap();
    session.run_field(0).unwrap();
    let old = session.saves().offer(BACKUP).unwrap();
    assert!(old.image.iter().all(|&b| b == 0x42));
    assert_eq!(&*old.sidecar, &SETTINGS);
    assert_eq!(session.battery().clock, FIRST.clock);
    session
        .saves()
        .acknowledge(BACKUP, old.write, WriteAck::Incomplete);
    assert!(session.load_file(&foreign[..foreign.len() - 1]).is_err());
    assert_eq!(session.saves().detached(BACKUP), None);
    session.load_file(&foreign).unwrap();
    session.load_file(&foreign).unwrap();
    assert_eq!(
        session.saves().take_notice().unwrap().detached,
        DetachReason::Loaded
    );
    assert!(session.saves().take_notice().is_none());
    assert_eq!(session.saves().sidecar(BACKUP).unwrap(), FIRST.memory);
    assert!(session.save_clock(200).is_none());
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.system.saturn_clock_battery(), FIRST);
    assert_eq!(session.saves().detached(BACKUP), Some(DetachReason::Loaded));
    let retry = session.saves().offer(BACKUP).unwrap();
    assert_eq!(retry, old);
    assert!(
        session
            .save_clock_revision(retry.revision, &FIRST.memory, 300)
            .is_none()
    );
    let (battery, stamp) = session
        .save_clock_revision(retry.revision, &retry.sidecar, 300)
        .unwrap();
    assert_eq!(battery.memory, SETTINGS);
    assert_eq!(stamp, 100);
    session
        .saves()
        .acknowledge(BACKUP, retry.write, WriteAck::Incomplete);
    assert!(session.keep_backup());
    let kept = session.saves().offer(BACKUP).unwrap();
    assert!(kept.keep);
    assert!(kept.revision > old.revision);
    assert_eq!(session.saves().detached(BACKUP), None);
    assert_eq!(
        session.save_clock_revision(kept.revision, &kept.sidecar, 400),
        Some((FIRST, 400))
    );
}

#[test]
fn saturn_foreign_date_only_protects_the_host_and_sealed_saves_never_escape() {
    let image = program(false, &[]);
    let other = Battery {
        clock: DATE,
        ..FIRST
    };
    let file = boot(&image, other, SaveSet::new()).save_file().unwrap();
    let mut session = boot(&image, FIRST, SaveSet::new());
    session
        .load_state(StateContext::SameBinary, StateSource::Bytes(&file))
        .unwrap();
    assert_eq!(session.saves().detached(BACKUP), Some(DetachReason::Loaded));
    assert!(session.save_clock(100).is_none());
    let mut sealed = boot(&image, FIRST, SaveSet::sealed());
    sealed.load_file(&file).unwrap();
    assert_eq!(sealed.battery(), other);
    assert!(sealed.saves().offer(BACKUP).is_none());
    assert!(!sealed.keep_backup());
}

#[test]
fn stereo_delivery_is_independent_of_video_and_follows_a_file_load() {
    #[derive(Default)]
    struct Recording(Vec<(u64, Vec<[i16; 2]>)>);
    impl AudioSink for Recording {
        fn push(&mut self, batch: PcmBatch<'_>) {
            assert_eq!(batch.rate.numerator, 48_000);
            assert_eq!(batch.rate.denominator.get(), 1);
            self.0.push((batch.first, batch.frames.to_vec()));
        }
    }

    // Program a one-word loop on slot zero, direct to the right channel.
    let mut image = vec![0; 512 * 1024];
    image[..8].copy_from_slice(&[0, 0, 4, 0, 6, 0, 0x20, 0]);
    let writes: [(u32, u32); 6] = [
        (0x25A0_0000, 0xF000),
        (0x25B0_0400, 15),
        (0x25B0_0006, 1),
        (0x25B0_000C, 0x100),
        (0x25B0_0016, 0xEF00),
        (0x25B0_0000, 0x1820),
    ];
    for (n, (address, value)) in writes.into_iter().enumerate() {
        let pc = 0x400 + 8 * n;
        let data = 0x500 + 8 * n;
        // mov.l @(disp,pc),r1 / mov.l @(disp,pc),r2 / mov.w r2,@r1 / nop
        image[pc..pc + 8].copy_from_slice(&[0xD1, 63, 0xD2, 64, 0x21, 0x21, 0, 9]);
        image[data..data + 4].copy_from_slice(&address.to_be_bytes());
        image[data + 4..data + 8].copy_from_slice(&value.to_be_bytes());
    }
    image[0x430..0x436].copy_from_slice(&[0, 0x1B, 0xAF, 0xFD, 0, 9]);

    let mut session = boot(&image, FIRST, SaveSet::new());
    let mut recording = Recording::default();
    let mut capture = |session: &mut SaturnSession, phase| {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut recording,
            effects: &mut Sink,
        };
        let ctl = RunControl {
            video: false,
            audio: true,
            audio_never_needed: false,
            phase,
        };
        assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
        assert!(matches!(out.video, VideoOut::None));
    };
    capture(&mut session, ExecutionPhase::Retained);
    let saved = session.save_file().unwrap();
    capture(&mut session, ExecutionPhase::Retained);
    let hash = session.state_hash().unwrap();
    session.load_file(&saved).unwrap();
    run(&mut session, ExecutionPhase::Replay);
    assert_eq!(session.state_hash().unwrap(), hash);
    session.load_file(&saved).unwrap();
    capture(&mut session, ExecutionPhase::Replay);
    assert_eq!(recording.0.len(), 3);
    let (first, frames) = &recording.0[0];
    assert_eq!(*first, 0);
    assert_eq!(frames[0], [0, 0]);
    assert_eq!(recording.0[1].0, frames.len() as u64);
    assert!(recording.0[1].1.iter().all(|&pair| pair == [0, -4096]));
    assert_eq!(recording.0[1], recording.0[2]);
}
