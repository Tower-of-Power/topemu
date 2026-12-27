// SPDX-License-Identifier: MPL-2.0
mod play;

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::{Apply, Event, Flow, Observer, ProbeEvent, Reservation, av};

use super::{Nes, NesConfig, NesFrameWorkspace, NesHostEvent, PowerOnRamPattern};
use super::{prelude::*, tests::tamper};
use crate::{Inspect, Play, Rewind, RuleMatch, RunOutcome, StopSite, System, TableKind, Time};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

// Start DMC reloads before arming OAM DMA, then poll the controller and
// the read-side-effect PPU and APU registers repeatedly.
const PROGRAM: &[u8] = &[
    0x58, // CLI
    0xa9, 0x0f, 0x8d, 0x10, 0x40, // Fastest DMC period
    0xa9, 0x03, 0x8d, 0x13, 0x40, // Multi-byte DMC sample
    0xa9, 0x10, 0x8d, 0x15, 0x40, // DMC enable
    0xa9, 0x01, 0x8d, 0x16, 0x40, // Assert OUT0
    0x4a, 0x8d, 0x16, 0x40, // Release OUT0
    0xad, 0x16, 0x40, 0x85, 0x00, // Read pad bit
    0xa9, 0x02, 0x8d, 0x14, 0x40, // OAM DMA
    0xad, 0x02, 0x20, // PPUSTATUS
    0xad, 0x07, 0x20, // PPUDATA
    0xad, 0x15, 0x40, // APUSTATUS
    0x4c, 0x19, 0xc0, // Repeat at the pad read
];

fn rom(code: &[u8]) -> Vec<u8> {
    let mut image = vec![0xea; 16 + 0x4000];
    image[..16].fill(0);
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = 1;
    image[16..16 + code.len()].copy_from_slice(code);
    image[16 + 0x100..16 + 0x104].copy_from_slice(&[0x4c, 0x00, 0xc1, 0xea]);
    image[16 + 0x3ffa..].copy_from_slice(&[0x00, 0xc1, 0x00, 0xc0, 0x00, 0xc1]);
    image
}

fn boot(config: NesConfig) -> System<Nes> {
    System::nes_power_on(config, &rom(PROGRAM), INSTANCE).unwrap()
}

fn run(machine: &mut System<Nes>, target: Time) {
    assert_eq!(
        machine.nes_run_until_video(&mut Play, target, &mut ()),
        RunOutcome::Reached(target)
    );
}

fn save(machine: &System<Nes>) -> Vec<u8> {
    let mut tools = machine.nes_file_tools().unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let len = machine.nes_save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(len);
    bytes
}

#[test]
fn famicom_shutter_commits_out1_and_latches_at_picture_start() {
    use top_io::ShutterEye::{Left, Right};

    // Single-source OUT1 polarity per S-NES-FAMIBASIC §6 and U-1179.
    let image = rom(&[
        0xa9, 0x05, 0x8d, 0x16, 0x40, // OUT0 and OUT2 high, OUT1 low.
        0xa9, 0x06, 0x8d, 0x16, 0x40, // OUT0 falls and OUT1 rises.
        0x2c, 0x02, 0x20, 0x10, 0xfb, // Wait for VBlank.
        0xa9, 0x01, 0x8d, 0x16, 0x40, // OUT1 falls, OUT0 rises.
        0x4c, 0x14, 0xc0, // Idle.
    ]);
    let config = NesConfig::new(super::NesConsoleProfile::FamicomRf);
    let boot = || System::nes_power_on(config, &image, INSTANCE).unwrap();
    let mut source = boot();
    assert_eq!(source.nes_shutter_eye(), None);
    assert_eq!(source.nes_picture_shutter(), (None, 0));

    for edge in 1..=600 {
        run(&mut source, Time::nes(edge));
        if source.machine().shutter.write_pending {
            break;
        }
    }
    assert!(source.machine().shutter.write_pending);
    assert_eq!(source.nes_shutter_eye(), None);

    let mut restored = boot();
    let mut tools = restored.nes_file_tools().unwrap();
    restored.nes_load_file(&save(&source), &mut tools).unwrap();
    assert!(restored.machine().shutter.write_pending);
    assert_eq!(restored.nes_shutter_eye(), None);
    let after_commit = Time::nes(source.cut().edge + 2 * config.profile.timebase().cpu_ticks());
    for machine in [&mut source, &mut restored] {
        run(machine, after_commit);
        assert_eq!(machine.nes_shutter_eye(), Some(Left));
        let next = machine.next_frame_cut();
        run(machine, next);
        assert_eq!(machine.nes_shutter_eye(), Some(Right));
        assert_eq!(machine.nes_picture_shutter(), (None, 0));
        let next = machine.next_frame_cut();
        run(machine, next);
        assert_eq!(machine.nes_shutter_eye(), Some(Left));
        assert_eq!(machine.nes_picture_shutter(), (Some(Left), 0));
    }
    let mut finished = boot();
    finished
        .nes_load_file(&save(&restored), &mut tools)
        .unwrap();
    assert_eq!(finished.nes_shutter_eye(), Some(Left));
    assert_eq!(finished.nes_picture_shutter(), (Some(Left), 0));
    assert_eq!(save(&source), save(&finished));
}

#[test]
fn famicom_shutter_portable_v5_migration_keeps_board_state() {
    use super::shutter::Shutter;
    use top_state::{file, xxh64};

    fn payload_end(bytes: &[u8], frame: usize) -> usize {
        let len = u32::from_be_bytes(bytes[frame + 19..frame + 23].try_into().unwrap());
        frame + 23 + usize::try_from(len).unwrap()
    }

    fn update_checksum(bytes: &mut [u8], frame: usize, end: usize) {
        let checksum = xxh64(0, &bytes[frame..end]);
        bytes[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
    }

    let config = NesConfig::new(super::NesConsoleProfile::FamicomRf);
    let mut source = boot(config);
    let cut = Time::nes(12_345);
    run(&mut source, cut);
    assert!(source.nes_shutter_eye().is_some());

    // Rewrite the epoch, fingerprint, and board chunk. The File reader uses
    // per-chunk layouts and permits a different writer Positional digest.
    let mut prior = save(&source);
    let epoch = 17u32.to_be_bytes();
    prior[6..10].copy_from_slice(&epoch);
    let id = 22;
    assert_eq!(&prior[id..id + 4], b"IDEN");
    let end = payload_end(&prior, id);
    let body = id + 23;
    prior[body..body + 4].copy_from_slice(&epoch);
    prior[body + 14..body + 18].copy_from_slice(&epoch);
    let fingerprint = file::FileMachine::prior_file_fingerprint(source.machine(), 17).unwrap();
    prior[end - 25..end - 9].copy_from_slice(&fingerprint);
    update_checksum(&mut prior, id, end);

    let board = end + 8;
    assert_eq!(&prior[board..board + 4], b"NESB");
    let end = payload_end(&prior, board);
    let v5_payload = source.machine().encode_nesb_v5_payload();
    prior.splice(board + 23..end, v5_payload.iter().copied());
    let new_end = board + 23 + v5_payload.len();
    prior[board + 9..board + 11].copy_from_slice(&5u16.to_be_bytes());
    prior[board + 11..board + 19].copy_from_slice(&0xe52d_8a6a_691b_9b53u64.to_be_bytes());
    let len = u32::try_from(v5_payload.len()).unwrap();
    prior[board + 19..board + 23].copy_from_slice(&len.to_be_bytes());
    update_checksum(&mut prior, board, new_end);

    let mut loaded = boot(config);
    let mut tools = loaded.nes_file_tools().unwrap();
    let report = loaded.nes_load_file(&prior, &mut tools).unwrap();
    assert_eq!(report.compatibility, file::Compatibility::Migrated);
    assert_eq!(loaded.cut(), cut);
    assert_eq!(loaded.nes_picture_shutter(), (None, 0));
    tamper(&mut source, |m| m.shutter = Shutter::cold());
    assert_eq!(save(&loaded), save(&source));
}

#[test]
fn portable_file_of_epoch_19_loads_as_migrated() {
    use top_state::{file, xxh64};

    let config = NesConfig::new(super::NesConsoleProfile::FamicomRf);
    let mut source = boot(config);
    let cut = Time::nes(12_345);
    run(&mut source, cut);
    let mut prior = save(&source);
    let epoch = 19u32.to_be_bytes();
    prior[6..10].copy_from_slice(&epoch);
    let id = 22;
    assert_eq!(&prior[id..id + 4], b"IDEN");
    let len = u32::from_be_bytes(prior[id + 19..id + 23].try_into().unwrap());
    let body = id + 23;
    let end = body + usize::try_from(len).unwrap();
    prior[body..body + 4].copy_from_slice(&epoch);
    prior[body + 14..body + 18].copy_from_slice(&epoch);
    let fingerprint = file::FileMachine::prior_file_fingerprint(source.machine(), 19).unwrap();
    prior[end - 25..end - 9].copy_from_slice(&fingerprint);
    let checksum = xxh64(0, &prior[id..end]);
    prior[end..end + 8].copy_from_slice(&checksum.to_be_bytes());

    let mut loaded = boot(config);
    let mut tools = loaded.nes_file_tools().unwrap();
    let report = loaded.nes_load_file(&prior, &mut tools).unwrap();
    assert_eq!(report.compatibility, file::Compatibility::Migrated);
    assert_eq!(loaded.cut(), cut);
    assert_eq!(save(&loaded), save(&source));
}

#[test]
fn nes_peripherals_portable_v6_migration_preserves_board_zapper_and_shutter() {
    use super::{NesExpansionDevice, ZapperTrigger};
    use top_state::{file, xxh64};

    fn payload_end(bytes: &[u8], frame: usize) -> usize {
        let len = u32::from_be_bytes(bytes[frame + 19..frame + 23].try_into().unwrap());
        frame + 23 + usize::try_from(len).unwrap()
    }

    fn update_checksum(bytes: &mut [u8], frame: usize, end: usize) {
        let checksum = xxh64(0, &bytes[frame..end]);
        bytes[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
    }

    let config = NesConfig::new(super::NesConsoleProfile::FamicomRf);
    let mut source = boot(config);
    source
        .nes_push_event(
            Time::nes(0),
            NesHostEvent::AttachExpansion(NesExpansionDevice::Zapper),
        )
        .unwrap();
    source
        .nes_push_event(
            Time::nes(0),
            NesHostEvent::Zapper {
                port: 1,
                x: 64,
                y: 80,
                offscreen: false,
                trigger: ZapperTrigger::Half,
            },
        )
        .unwrap();
    source.set_pad2_mic_level(true);
    let cut = Time::nes(12_345);
    run(&mut source, cut);
    assert!(source.nes_shutter_eye().is_some());
    assert_eq!(source.nes_expansion_device(), NesExpansionDevice::Zapper);

    let mut prior = save(&source);
    let epoch = 18u32.to_be_bytes();
    prior[6..10].copy_from_slice(&epoch);
    let id = 22;
    assert_eq!(&prior[id..id + 4], b"IDEN");
    let end = payload_end(&prior, id);
    let body = id + 23;
    prior[body..body + 4].copy_from_slice(&epoch);
    prior[body + 14..body + 18].copy_from_slice(&epoch);
    let fingerprint = file::FileMachine::prior_file_fingerprint(source.machine(), 18).unwrap();
    prior[end - 25..end - 9].copy_from_slice(&fingerprint);
    update_checksum(&mut prior, id, end);

    let board = end + 8;
    assert_eq!(&prior[board..board + 4], b"NESB");
    let end = payload_end(&prior, board);
    let v6_payload = source.machine().encode_nesb_v6_payload();
    prior.splice(board + 23..end, v6_payload.iter().copied());
    let new_end = board + 23 + v6_payload.len();
    prior[board + 9..board + 11].copy_from_slice(&6u16.to_be_bytes());
    prior[board + 11..board + 19].copy_from_slice(&0x9c65_1622_59a9_e4f6u64.to_be_bytes());
    let len = u32::try_from(v6_payload.len()).unwrap();
    prior[board + 19..board + 23].copy_from_slice(&len.to_be_bytes());
    update_checksum(&mut prior, board, new_end);

    let mut loaded = boot(config);
    let mut tools = loaded.nes_file_tools().unwrap();
    let report = loaded.nes_load_file(&prior, &mut tools).unwrap();
    assert_eq!(report.compatibility, file::Compatibility::Migrated);
    assert_eq!(loaded.cut(), cut);
    assert_eq!(loaded.nes_expansion_device(), NesExpansionDevice::Zapper);
    assert_eq!(loaded.nes_zapper_state(1), source.nes_zapper_state(1));
    assert_eq!(loaded.nes_shutter_eye(), source.nes_shutter_eye());
    assert_eq!(loaded.nes_mic_mode(), super::MicInputMode::DirectHigh);
    assert_eq!(save(&loaded), save(&source));
}

#[test]
fn public_file_restores_cpu_ppu_apu_and_oam_tie_edges() {
    for mut config in [NesConfig::ntsc(), NesConfig::pal(), NesConfig::dendy()] {
        for initial_put_phase in [false, true] {
            config.initial_put_phase = initial_put_phase;
            let tb = config.profile.timebase();
            let mut witness = boot(config);
            witness.set_pad(0, 1);
            // Capture the board's first OAM transfer and locate the first
            // actual read of each register in the synthetic program.
            let mut observe = Inspect::trace(Journal::default(), TableKind::Exact);
            let mut recovery = witness.slot();
            let end = Time::nes(2 * tb.full_frame_ticks());
            assert_eq!(
                witness.run_until(&mut observe, end, &mut recovery),
                RunOutcome::Reached(end)
            );
            let event = |address| {
                observe
                    .obs
                    .effects
                    .iter()
                    .find(|(addr, _, _)| *addr == address)
                    .unwrap()
                    .1
            };
            let dmc = observe
                .obs
                .effects
                .iter()
                .find(|(_, _, source)| {
                    *source == top_bus::SourceId::Master(super::NES_MASTER_DMC_DMA)
                })
                .unwrap()
                .1;
            let mut cuts = [
                event(0x4016),
                event(0x4014),
                event(0x2002),
                event(0x2007),
                event(0x4015),
                event(0x2004),
                dmc,
                boot(config).next_frame_cut().edge,
                tb.audio_48k_period().0 / tb.audio_48k_period().1,
            ];
            cuts.sort_unstable();
            let expected = save(&witness);
            for edge in cuts {
                for cut in [edge - 1, edge, edge + 1] {
                    let mut source = boot(config);
                    source.set_pad(0, 1);
                    run(&mut source, Time::nes(cut));
                    let mut restored = boot(config);
                    let mut tools = restored.nes_file_tools().unwrap();
                    restored.nes_load_file(&save(&source), &mut tools).unwrap();
                    assert_eq!(restored.cut(), source.cut());
                    run(&mut restored, end);
                    assert_eq!(save(&restored), expected, "{config:?} at {cut}");
                }
            }
        }
    }
}

#[test]
fn mid_strobe_keeps_pending_inputs_and_serial_progress() {
    let config = NesConfig::ntsc();
    let tb = config.profile.timebase();
    let mut source = boot(config);
    let when = Time::nes(8 * tb.cpu_ticks());
    source
        .nes_push_event(
            when,
            NesHostEvent::Pad {
                port: 0,
                buttons: 0x55,
            },
        )
        .unwrap();
    let mut exec = Inspect::trace(Journal::default(), TableKind::Exact);
    let mut recovery = source.slot();
    let end = Time::nes(3000);
    assert_eq!(
        source.run_until(&mut exec, end, &mut recovery),
        RunOutcome::Reached(end)
    );
    let strobe = exec
        .obs
        .effects
        .iter()
        .find(|(addr, _, _)| *addr == 0x4016)
        .unwrap()
        .1;
    let mut split = boot(config);
    for (at, buttons) in [(when, 0x55), (Time::nes(strobe + 2), 0xaa)] {
        split
            .nes_push_event(at, NesHostEvent::Pad { port: 0, buttons })
            .unwrap();
    }
    run(&mut split, Time::nes(strobe + 1));
    let mut restored = boot(config);
    let mut tools = restored.nes_file_tools().unwrap();
    restored.nes_load_file(&save(&split), &mut tools).unwrap();
    assert_eq!(restored.peek_cpu(0x4016), split.peek_cpu(0x4016));
    run(&mut split, end);
    run(&mut restored, end);
    assert_eq!(save(&restored), save(&split));
}

#[test]
fn incompatible_or_corrupt_file_leaves_state_unchanged() {
    let mut source = boot(NesConfig::ntsc());
    run(&mut source, Time::nes(499));
    let mut config = NesConfig::ntsc();
    config.ram_pattern = PowerOnRamPattern::DeterministicPattern(0x1234_5678_9abc_def0);
    let image = save(&source);
    let mut other = boot(config);
    let before = save(&other);
    let mut tools = other.nes_file_tools().unwrap();
    assert!(other.nes_load_file(&image, &mut tools).is_err());
    assert_eq!(save(&other), before);
    let mut corrupt = image;
    let len = corrupt.len();
    corrupt[len - 1] ^= 0x80;
    let before = save(&source);
    let mut tools = source.nes_file_tools().unwrap();
    assert!(source.nes_load_file(&corrupt, &mut tools).is_err());
    assert_eq!(save(&source), before);
}

#[derive(Default)]
pub(super) struct Journal {
    pub(super) ppu_reads: Vec<(u16, u8)>,
    effects: Vec<(u32, u64, top_bus::SourceId)>,
    stop_irq: bool,
}

impl Rewind for Journal {
    type Mark = (usize, usize);
    fn mark(&mut self) -> Self::Mark {
        (self.effects.len(), self.ppu_reads.len())
    }
    fn rewind(&mut self, &(effects, reads): &Self::Mark) {
        self.effects.truncate(effects);
        self.ppu_reads.truncate(reads);
    }
}

impl Observer for Journal {
    type Reason = Vec<RuleMatch<&'static str>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, effect: &Apply) {
        self.effects
            .push((effect.addr, effect.at.edge, effect.source));
    }
    fn reserve(&mut self, _: u16, _: &Reservation) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if matches!(*event, ProbeEvent::Accept { at, .. } if self.stop_irq && at > 240) {
            return Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: "mapper IRQ",
            }]);
        }
        Flow::Continue
    }
}

#[derive(Default)]
pub(super) struct AvJournal {
    dots: Vec<av::PixelCode>,
    pcm: Vec<[i16; 2]>,
}

impl av::FrameSink for AvJournal {
    fn span(&mut self, _: av::Span, codes: &[av::PixelCode]) {
        self.dots.extend_from_slice(codes);
    }
    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        self.pcm.extend_from_slice(batch.frames);
    }
}

impl Rewind for AvJournal {
    type Mark = (usize, usize);
    fn mark(&mut self) -> Self::Mark {
        (self.dots.len(), self.pcm.len())
    }
    fn rewind(&mut self, &(dots, pcm): &Self::Mark) {
        self.dots.truncate(dots);
        self.pcm.truncate(pcm);
    }
}

#[test]
fn recovery_and_journal_marks_preserve_irq_and_field_end_prefix() {
    let config = NesConfig::ntsc();
    let mut straight = boot(config);
    let mut split = boot(config);
    // Drive the mapper IRQ input at a fixed M2 edge. The production board
    // at this commit is NROM, which leaves this pin inactive.
    tamper(&mut straight, |m| m.mapper_irq_at_m2 = Some(21));
    tamper(&mut split, |m| m.mapper_irq_at_m2 = Some(21));
    let mut straight_exec = Inspect::trace(Journal::default(), TableKind::Exact);
    let mut split_exec = Inspect::trace(
        Journal {
            stop_irq: true,
            ..Journal::default()
        },
        TableKind::Exact,
    );
    straight_exec.stopping = true;
    split_exec.stopping = true;
    let mut straight_av = AvJournal::default();
    let mut split_av = AvJournal::default();
    let mut straight_recovery = straight.slot();
    let mut straight_ceiling = straight.slot();
    let mut recovery = split.slot();
    let mut at_ceiling = split.slot();
    let mut workspace = NesFrameWorkspace {
        recovery: &mut recovery,
        equality: &mut at_ceiling,
    };
    let horizon = Time::nes(config.profile.timebase().full_frame_ticks() * 2);
    let first = split.nes_run_frame_stoppable_av(
        &mut split_exec,
        horizon,
        &mut workspace,
        (None, None),
        &mut split_av,
    );
    assert!(!first.frame_cut);
    assert!(
        matches!(first.outcome, RunOutcome::Stopped { stops, .. } if stops.iter().any(|s| s.rule_id == 1))
    );
    assert!(!split_av.dots.is_empty());
    let prefix = split_av.dots.clone();
    let second = split.nes_run_frame_stoppable_av(
        &mut split_exec,
        horizon,
        &mut workspace,
        (
            None,
            Some(RuleMatch {
                rule_id: 2,
                reason: "field end",
            }),
        ),
        &mut split_av,
    );
    assert!(second.frame_cut);
    assert!(
        matches!(second.outcome, RunOutcome::Stopped { stops, .. } if stops.iter().any(|s| s.site == StopSite::FieldEnd))
    );
    assert!(split_av.dots.starts_with(&prefix));
    let mut reference = NesFrameWorkspace {
        recovery: &mut straight_recovery,
        equality: &mut straight_ceiling,
    };
    let continuous = straight.nes_run_frame_stoppable_av(
        &mut straight_exec,
        horizon,
        &mut reference,
        (None, None),
        &mut straight_av,
    );
    assert!(continuous.frame_cut);
    assert_eq!(split_exec.obs.effects, straight_exec.obs.effects);
    assert_eq!(split_av.dots, straight_av.dots);
    assert_eq!(split_av.pcm, straight_av.pcm);
    assert_eq!(save(&split), save(&straight));
    let next = Time::nes(split.cut().edge + 1);
    let resumed = split.nes_run_frame_stoppable_av(
        &mut split_exec,
        next,
        &mut workspace,
        (None, None),
        &mut split_av,
    );
    assert_eq!(resumed.outcome, RunOutcome::Reached(next));
}

#[test]
fn invalid_receipt_frontier_is_refused_before_any_file_commit() {
    let mut invalid = boot(NesConfig::ntsc());
    run(&mut invalid, Time::nes(333));
    tamper(&mut invalid, |m| m.board.next_cpu_cycle_at += 1);
    let bytes = save(&invalid);
    let mut target = boot(NesConfig::ntsc());
    run(&mut target, Time::nes(259));
    let before = save(&target);
    let mut tools = target.nes_file_tools().unwrap();
    assert!(matches!(
        target.nes_load_file(&bytes, &mut tools),
        Err(top_state::file::Error::Scalar(
            top_state::StateError::InvalidScalar
        ))
    ));
    assert_eq!(save(&target), before);
}

fn cassette_program() -> Vec<u8> {
    let mut code = vec![0xa9, 1, 0x8d, 0x16, 0x40]; // OUT0 high, OUT2 clear.
    code.extend_from_slice(&[0xea; 42]);
    code.extend_from_slice(&[0xa9, 0, 0x8d, 0x16, 0x40]); // OUT0 low.
    code.extend_from_slice(&[0xea; 42]);
    code.extend_from_slice(&[0xa9, 1, 0x8d, 0x16, 0x40]); // Hold OUT0 high through Stop.
    code.extend_from_slice(&[0xea; 80]);
    code.extend_from_slice(&[0xa9, 5, 0x8d, 0x16, 0x40]); // Enable playback and reset row 0.
    let [lo, hi] = (0xc000 + u16::try_from(code.len()).unwrap()).to_le_bytes();
    code.extend_from_slice(&[
        0xad, 0x16, 0x40, 0x85, 0, // Read tape, pad 1 and microphone into WRAM.
        0xad, 0x17, 0x40, 0x85, 1, // Read keyboard and pad 2 into WRAM.
        0x4c, lo, hi,
    ]);
    code
}

const CASSETTE_CPU: u64 = 24;
const CASSETTE_PLAY: u64 = 390 * CASSETTE_CPU;

fn queue_cassette_recording(split: &mut System<Nes>) {
    use super::{CassetteKey as Key, FamilyBasicKey};
    split.set_pad(0, 1);
    split.set_pad(1, 1);
    split.set_pad2_mic(true);
    split
        .nes_push_event(
            Time::nes(0),
            NesHostEvent::FamilyBasicKey {
                contact: FamilyBasicKey::F8 as u8,
                pressed: true,
            },
        )
        .unwrap();
    for (at, key) in [
        (0, Key::Record),
        (290 * CASSETTE_CPU, Key::Stop),
        (306 * CASSETTE_CPU, Key::Rewind),
        (306 * CASSETTE_CPU, Key::Play),
        (CASSETTE_PLAY, Key::Rewind),
        (CASSETTE_PLAY, Key::Play),
    ] {
        split
            .nes_push_event(Time::nes(at), NesHostEvent::FamilyBasicTape(key))
            .unwrap();
    }
}

#[test]
fn family_basic_record_play_and_resume_from_every_state_form() {
    use super::{CassetteRate, NesConsoleProfile, NesTapeImage};
    use core::num::NonZeroU32;

    const MIDDLE: u64 = 100 * CASSETTE_CPU;
    let mut config = NesConfig::new(NesConsoleProfile::FamicomRf);
    config.family_basic = true;
    let program = rom(&cassette_program());
    let boot = || System::<Nes>::nes_power_on(config, &program, INSTANCE).unwrap();
    let mut split = boot();
    queue_cassette_recording(&mut split);

    let initial = save(&split);
    run(&mut split, Time::nes(MIDDLE));
    let rate = CassetteRate::Hertz(NonZeroU32::new(44_100).unwrap());
    assert_eq!(
        split.nes_tape_image().unwrap().packed(),
        (rate, 2, &[0x03][..])
    );

    let image = save(&split);
    assert!(
        image
            .windows(9)
            .any(|header| header == b"NESK\x07\x00\x00\x00\x01")
    );
    let mut tools = split.nes_file_tools().unwrap();
    let mut restored = boot();
    restored.nes_load_file(&image, &mut tools).unwrap();
    let (mut scratch, mut cache) = split.hash_tools();
    let mut positional = vec![0; split.nes_positional_len()];
    split.nes_encode(&mut positional, &mut scratch).unwrap();
    let mut decoded = boot();
    decoded.nes_decode(&positional, &mut scratch).unwrap();
    let mut slot = split.slot();
    split.save(&mut slot).unwrap();

    let mut straight = boot();
    straight.nes_load_file(&initial, &mut tools).unwrap();
    run(&mut straight, Time::nes(310 * CASSETTE_CPU));
    let tape = straight.nes_tape_image().unwrap();
    assert_eq!(tape.packed(), (rate, 7, &[0x73][..]));
    assert_eq!(
        NesTapeImage::from_wav(&tape.to_wav().unwrap()).unwrap(),
        tape
    );
    assert_eq!(straight.peek_cpu(0x4016) & 2, 0); // Sample 0 is high, OUT2 still clear.

    for machine in [&mut split, &mut restored, &mut decoded] {
        run(machine, Time::nes(310 * CASSETTE_CPU));
        assert_eq!(machine.nes_tape_image().unwrap(), tape);
    }
    split.load(&mut slot).unwrap();
    run(&mut split, Time::nes(310 * CASSETTE_CPU));
    assert_eq!(split.nes_tape_image().unwrap(), tape);

    for (sample, high) in [true, true, false, false, true, true, true, false]
        .into_iter()
        .enumerate()
    {
        let sample = u64::try_from(sample).unwrap();
        let delta = (sample * 472_500_000).div_ceil(44_100 * 11);
        let at = Time::nes(CASSETTE_PLAY + delta + 1);
        for machine in [&mut straight, &mut split, &mut restored, &mut decoded] {
            run(machine, at);
            assert_eq!(machine.peek_cpu(0x4016) & 7, 5 | (u8::from(high) << 1));
            assert_eq!(machine.peek_cpu(0x4017) & 0x1f, 0x1d);
        }
        let hash = straight.state_hash(&mut scratch, &mut cache).unwrap();
        for machine in [&mut split, &mut restored, &mut decoded] {
            let (mut scratch, mut cache) = machine.hash_tools();
            assert_eq!(machine.state_hash(&mut scratch, &mut cache).unwrap(), hash);
        }
        if sample == 0 {
            for machine in [&mut straight, &mut split, &mut restored, &mut decoded] {
                run(machine, Time::nes(CASSETTE_PLAY + 30 * CASSETTE_CPU));
                assert_eq!(machine.peek_cpu(0) & 7, 7);
                assert_eq!(machine.peek_cpu(1) & 0x1f, 0x1d);
            }
        }
    }
}

#[test]
fn family_basic_profile_attachment_and_tape_identity() {
    use super::{NesBootMedia, NesConsoleProfile, NesHostEventError, NesTapeImage, NromCart};

    let mut config = NesConfig::new(NesConsoleProfile::AvFamicom);
    let mut image = rom(&[0xa9, 4, 0x8d, 0x16, 0x40, 0x4c, 5, 0xc0]);
    image[7] = 8; // NES 2.0
    image[11] = 7; // 8 KiB CHR RAM.
    image[15] = 0x23;
    let mut unreserved = System::<Nes>::nes_power_on(config, &image, INSTANCE).unwrap();
    let zapper = super::NesExpansionDevice::Zapper;
    let attach_zapper = NesHostEvent::AttachExpansion(zapper);
    unreserved
        .nes_push_event(Time::nes(0), attach_zapper)
        .unwrap();
    run(&mut unreserved, Time::nes(1));
    assert_eq!(unreserved.nes_expansion_device(), zapper);

    let mut auto = System::<Nes>::nes_power_on_ines(config, &image, INSTANCE).unwrap();
    assert!(auto.nes_config().family_basic);
    assert_eq!(
        auto.nes_push_event(Time::nes(0), attach_zapper),
        Err(NesHostEventError::Unsupported)
    );
    run(&mut auto, Time::nes(700));
    assert_eq!(auto.peek_cpu(0x4017) & 0x1e, 0x1e);
    auto.nes_push_event(Time::nes(700), NesHostEvent::FamilyBasicAttach(false))
        .unwrap();
    run(&mut auto, Time::nes(701));
    assert_eq!(auto.peek_cpu(0x4017) & 0x1e, 0);
    auto.nes_push_event(Time::nes(701), NesHostEvent::FamilyBasicAttach(true))
        .unwrap();
    run(&mut auto, Time::nes(702));
    assert_eq!(auto.peek_cpu(0x4017) & 0x1e, 0x1e);

    let mut stock = System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &image, INSTANCE).unwrap();
    assert_eq!(
        stock.nes_push_event(Time::nes(0), NesHostEvent::FamilyBasicAttach(true)),
        Err(NesHostEventError::Unsupported)
    );
    let mut dendy = NesConfig::dendy();
    dendy.family_basic = true;
    assert!(!dendy.valid());
    config.family_basic = true;
    let boot = |tape: &NesTapeImage| {
        let nrom = NromCart::from_ines(&image, config.nrom_prg_ram).unwrap();
        System::<Nes>::nes_power_on_media(
            config,
            nrom,
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: Some(tape),
            },
            INSTANCE,
        )
        .unwrap()
    };
    let a = NesTapeImage::from_fbt(&[0x01]).unwrap();
    let b = NesTapeImage::from_fbt(&[0x02]).unwrap();
    let a = boot(&a);
    let mut b = boot(&b);
    assert_ne!(a.nes_state_identity(), b.nes_state_identity());
    let mut tools = b.nes_file_tools().unwrap();
    let before = b.nes_tape_image();
    assert!(b.nes_load_file(&save(&a), &mut tools).is_err());
    assert_eq!(b.nes_tape_image(), before);
}
