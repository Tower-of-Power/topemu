// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::{Apply, Event, Flow, Observer, ProbeEvent, Reservation, av};

use super::{Nes, NesConfig, NesFrameWorkspace, NesHostEvent, PowerOnRamPattern};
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
    use crate::sms::ShutterEye::{Left, Right};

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
        if source.machine.sys.shutter.write_pending {
            break;
        }
    }
    assert!(source.machine.sys.shutter.write_pending);
    assert_eq!(source.nes_shutter_eye(), None);

    let mut restored = boot();
    let mut tools = restored.nes_file_tools().unwrap();
    restored.nes_load_file(&save(&source), &mut tools).unwrap();
    assert!(restored.machine.sys.shutter.write_pending);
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
    use top_state::{Pod, file, xxh64};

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
    let fingerprint = file::FileMachine::prior_file_fingerprint(&source.machine.sys, 17).unwrap();
    prior[end - 25..end - 9].copy_from_slice(&fingerprint);
    update_checksum(&mut prior, id, end);

    let board = end + 8;
    assert_eq!(&prior[board..board + 4], b"NESB");
    let end = payload_end(&prior, board);
    let previous_end = end - 7 - Shutter::FILE_LEN;
    drop(prior.drain(previous_end..end));
    prior[board + 9..board + 11].copy_from_slice(&5u16.to_be_bytes());
    prior[board + 11..board + 19].copy_from_slice(&0xe52d_8a6a_691b_9b53u64.to_be_bytes());
    let len = u32::try_from(previous_end - (board + 23)).unwrap();
    prior[board + 19..board + 23].copy_from_slice(&len.to_be_bytes());
    update_checksum(&mut prior, board, previous_end);

    let mut loaded = boot(config);
    let mut tools = loaded.nes_file_tools().unwrap();
    let report = loaded.nes_load_file(&prior, &mut tools).unwrap();
    assert_eq!(report.compatibility, file::Compatibility::Migrated);
    assert_eq!(loaded.cut(), cut);
    assert_eq!(loaded.nes_picture_shutter(), (None, 0));
    source.machine.sys.shutter = Shutter::cold();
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
struct Journal {
    effects: Vec<(u32, u64, top_bus::SourceId)>,
    stop_irq: bool,
}

impl Rewind for Journal {
    type Mark = usize;
    fn mark(&mut self) -> usize {
        self.effects.len()
    }
    fn rewind(&mut self, mark: &usize) {
        self.effects.truncate(*mark);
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
struct AvJournal {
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
    straight.machine.sys.mapper_irq_at_m2 = Some(21);
    split.machine.sys.mapper_irq_at_m2 = Some(21);
    let mut straight_exec = Inspect::trace(Journal::default(), TableKind::Exact);
    let mut split_exec = Inspect::trace(
        Journal {
            effects: Vec::new(),
            stop_irq: true,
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
    invalid.machine.sys.board.next_cpu_cycle_at += 1;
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
