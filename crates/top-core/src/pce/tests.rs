// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{
    Apply, Event, Flow, Observer, ProbeEvent,
    av::{FieldWriter, FrameSink, PcmBatch, PixelCode, SourceId, SourceLine, SourceSpan, Span},
    pce_observe::{AccessRole, Address, PceFact, TransferPhase},
};
use top_huc6280::Read;
use top_state::{StateError, StateHash};
use top_time::{PceTimebase as Grid, Time};

use super::{
    PCE_BLANK, Pce, PceBase, PceButtons, PceError, PceHostInput, PceProfile, PceRegion,
    PceRevision,
    board::{Devices, owner},
    prelude::*,
};
use crate::{Inspect, Play, Rewind, RuleMatch, RunOutcome, System, TableKind};

mod input;
mod mapper;
mod memory_base;
mod ownership;
mod video;

const END: Time = Time::pce(4096 * Grid::MASTER);

/// Synthetic block-transfer fixture. Set up MPR1/MPR2, poll the controller, use a
/// block transfer to exercise on-chip and video reads, then loop in ROM.
fn fixture() -> [u8; 8192] {
    let asm = [
        0xa9, 0xf8, 0x53, 0x02, // LDA #$F8, TAM #2
        0xa9, 0xff, 0x53, 0x04, // LDA #$FF, TAM #4
        0xa9, 0x01, 0x8d, 0x00, 0x50, // LDA #1, STA $5000
        0x73, 0x00, 0x50, 0x00, 0x20, 0x01, 0x00, // TII $5000,$2000,1
        0x73, 0x04, 0x44, 0x01, 0x20, 0x02, 0x00, // TII $4404,$2001,2
        0x03, 0x05, // ST0 #5
        0xad, 0x03, 0x54, 0x8d, 0x03, 0x20, // LDA $5403, STA $2003
        0x4c, 0x23, 0xe0, // JMP $E023
    ];
    let mut rom = [0; 8192];
    rom[..asm.len()].copy_from_slice(&asm);
    rom[8190..].copy_from_slice(&0xe000u16.to_le_bytes());
    rom
}

fn machine(profile: PceProfile) -> System<Pce> {
    System::new_pce_core1(profile, &fixture(), NonZeroU64::MIN).unwrap()
}

fn seeded() -> System<Pce> {
    let mut sys = machine(PceProfile::default());
    sys.pce_input(None, PceHostInput::Pad(PceButtons(PceButtons::UP)))
        .unwrap();
    sys
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Capture {
    spans: Vec<(Span, PixelCode)>,
    pcm: Vec<(u64, [i16; 2])>,
}

/// Work the devices behind the CPU at the current cut.
pub(super) fn tamper<T>(sys: &mut System<Pce>, op: impl FnOnce(&mut Devices) -> T) -> T {
    let cut = sys.cut();
    let mut access = sys.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let result = op(&mut pass.machine_mut().devices);
    pass.commit(cut);
    result
}

/// One entry for each dot, however the run batched them.
pub(super) fn dots(span: Span, codes: &[PixelCode]) -> impl Iterator<Item = (Span, PixelCode)> {
    (0..).zip(codes).map(move |(i, &code)| {
        let start = span.start + i * span.period;
        (Span { start, ..span }, code)
    })
}

impl FrameSink for Capture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.spans.extend(dots(span, codes));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.pcm
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

#[derive(Default)]
struct Trace {
    facts: Vec<Event>,
    probes: Vec<ProbeEvent>,
    watch: Option<(u32, bool)>,
}

impl Observer for Trace {
    const ENABLED: bool = true;
    type Reason = Vec<RuleMatch<()>>;

    fn event(&mut self, _: u8, event: &Event) {
        self.facts.push(*event);
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        let site = match *event {
            ProbeEvent::Before { addr, .. } => Some((addr, false)),
            ProbeEvent::AfterWithStatus { addr, .. } => Some((addr, true)),
            _ => None,
        };
        self.probes.push(*event);
        if site.is_some() && self.watch == site {
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }])
        } else {
            Flow::Continue
        }
    }
}

impl Rewind for Trace {
    type Mark = (usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.facts.len(), self.probes.len())
    }

    fn rewind(&mut self, &(facts, probes): &Self::Mark) {
        self.facts.truncate(facts);
        self.probes.truncate(probes);
    }
}

fn root(sys: &mut System<Pce>) -> StateHash {
    let (mut scratch, mut cache) = sys.hash_tools();
    sys.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn split_before_block_read_and_after_block_write() {
    let mut straight = seeded();
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut expected = Capture::default();
    assert_eq!(
        straight.run_pce(&mut exact, END, &mut expected),
        RunOutcome::Reached(END)
    );
    // CORE1 has no video chips, so its fields stay blank.
    assert!(expected.spans.iter().all(|&(_, code)| code == PCE_BLANK));
    let expected_root = root(&mut straight);
    let mut play = seeded();
    assert_eq!(
        play.run_pce(&mut Play, END, &mut ()),
        RunOutcome::Reached(END)
    );
    assert_eq!(root(&mut play), expected_root);
    assert_eq!(straight.pce_cpu().registers.mpr[1..3], [0xf8, 0xff]);
    assert_eq!(
        straight.pce_peek_physical(0x1f_0000).value,
        Read::Driven(0xfe)
    );
    assert_eq!(straight.pce_peek_physical(0x1f_2001).value, Read::Driven(0));
    assert_eq!(
        straight.pce_peek_physical(0x1f_4002).value,
        Read::Driven(0xfe)
    );
    // The IRQ read keeps bits 7–3 of the controller value in the CPU latch.
    assert_eq!(
        straight.pce_peek_physical(0x1f_6003).value,
        Read::Driven(0xf8)
    );

    for watch in [(0x1f_e404, false), (0x1f_0001, true), (0x1f_e000, true)] {
        let mut split = seeded();
        let mut inspect = Inspect::trace(
            Trace {
                watch: Some(watch),
                ..Trace::default()
            },
            TableKind::Exact,
        );
        inspect.stopping = true;
        let mut anchor = split.slot();
        let mut endpoint = split.slot();
        let mut output = Capture::default();
        let RunOutcome::Stopped { cut, stops } =
            split.run_pce_stoppable(&mut inspect, END, &mut anchor, &mut endpoint, &mut output)
        else {
            panic!("expected a block-transfer breakpoint");
        };
        assert_eq!(stops[0].pending, !watch.1);
        assert_eq!(cut.edge, stops[0].at.edge + u64::from(watch.1));
        assert_eq!(split.pce_peek_physical(0x1f_0000).value, Read::Driven(0xfe));
        if watch == (0x1f_e000, true) {
            assert_eq!(split.pce_cpu().phase, top_huc6280::Phase::WriteWait);
            assert!(split.pce_cpu().pending.is_none());
        }
        let at_stop = root(&mut split);
        let mut checkpoint = split.slot();
        split.save(&mut checkpoint).unwrap();
        let mut tools = split.pce_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let len = split.pce_save_file(&mut file, &mut tools).unwrap();
        let mut restored = seeded();
        restored.pce_load_file(&file[..len], &mut tools).unwrap();
        assert_eq!(root(&mut restored), at_stop);
        let mut scratch = split.state_scratch();
        let mut image = vec![0; split.pce_positional_len()];
        split.pce_encode(&mut image, &mut scratch).unwrap();
        restored.pce_decode(&image, &mut scratch).unwrap();
        assert_eq!(root(&mut restored), at_stop);
        split.load(&mut checkpoint).unwrap();
        assert_eq!(root(&mut split), at_stop);

        inspect.obs.watch = None;
        let (mut anchor, mut endpoint) = (restored.slot(), restored.slot());
        assert_eq!(
            restored.run_pce_stoppable(&mut inspect, END, &mut anchor, &mut endpoint, &mut output),
            RunOutcome::Reached(END)
        );
        assert_eq!(root(&mut restored), expected_root);
        assert_eq!(output, expected);
        assert_eq!(inspect.obs.facts, exact.obs.facts);
        assert_eq!(inspect.obs.probes, exact.obs.probes);
    }
}

#[test]
fn pce_breakpoint_resume_is_local_to_occurrence() {
    let mut sys = seeded();
    let mut inspect = Inspect::trace(
        Trace {
            watch: Some((0x1f_e404, false)),
            ..Trace::default()
        },
        TableKind::Exact,
    );
    inspect.stopping = true;
    let (mut anchor, mut endpoint) = (sys.slot(), sys.slot());
    let RunOutcome::Stopped { cut, stops } =
        sys.run_pce_stoppable(&mut inspect, END, &mut anchor, &mut endpoint, &mut ())
    else {
        panic!("expected unissued block read")
    };
    assert_eq!(
        sys.pce_cpu().pending.unwrap().kind,
        top_huc6280::AccessKind::BlockRead
    );
    inspect.resume.replace(&stops);
    assert_eq!(
        sys.run_pce_stoppable(&mut inspect, END, &mut anchor, &mut endpoint, &mut ()),
        RunOutcome::Reached(END)
    );
    let effects = inspect.obs.facts.iter().filter(|event| {
        matches!(event,
        Event::Pce(observation) if matches!(observation.fact,
            PceFact::Transfer { address: Address::Mapped { physical: 0x1f_e404, .. },
                role: AccessRole::BlockRead, phase: TransferPhase::Strobe { .. }, .. }))
    });
    assert_eq!(effects.count(), 1);
    assert!(cut.edge < END.edge);
}

#[test]
fn pce_ingress_pad_reset_and_field() {
    let mut sys = machine(PceProfile {
        base: PceBase::TurboGrafx16,
        region: PceRegion::UnitedStates,
        revision: PceRevision::Huc6280A,
        ..PceProfile::default()
    });
    let cold = root(&mut sys);
    assert!(matches!(
        sys.pce_input(Some(Time::nes(1)), PceHostInput::Reset),
        Err(PceError::Time(_))
    ));
    assert!(matches!(
        sys.pce_input(Some(Time::pce(Grid::HORIZON)), PceHostInput::Reset),
        Err(PceError::Time(_))
    ));
    assert_eq!(
        sys.run_pce(&mut Play, Time::pce(Grid::HORIZON), &mut ()),
        RunOutcome::InvalidTarget
    );
    assert_eq!(root(&mut sys), cold);
    assert_eq!(sys.pce_peek_physical(0x1f_f001).value, Read::Driven(0xbf));
    assert_eq!(sys.pce_peek_physical(0x1e_e000).value, Read::OpenBus(0xff));
    assert_eq!(
        sys.run_pce(&mut Play, Time::pce(1), &mut ()),
        RunOutcome::Reached(Time::pce(1))
    );
    assert_eq!(sys.pce_cpu().registers.pc, 0xe000);
    assert_eq!(
        sys.pce_input(Some(Time::pce(0)), PceHostInput::Reset),
        Err(PceError::Past)
    );
    assert_eq!(sys.pce_input(None, PceHostInput::Reset), Ok(0));
    assert_eq!(
        sys.pce_input(None, PceHostInput::Pad(PceButtons(PceButtons::I))),
        Ok(1)
    );
    assert_eq!(
        sys.run_pce(&mut Play, Time::pce(Grid::MASTER), &mut ()),
        RunOutcome::Reached(Time::pce(Grid::MASTER))
    );
    assert_eq!(sys.pce_peek_physical(0x1f_f000).value, Read::Driven(0xbe));

    let mut foreign = seeded();
    let mut scratch = sys.state_scratch();
    let mut image = vec![0; sys.pce_positional_len()];
    sys.pce_encode(&mut image, &mut scratch).unwrap();
    let own = root(&mut foreign);
    assert_eq!(
        foreign.pce_decode(&image, &mut scratch),
        Err(StateError::Identity)
    );
    assert_eq!(root(&mut foreign), own);

    let mut sys = seeded();
    let (mut lines, mut spans) = (
        vec![SourceLine::default(); 262],
        vec![SourceSpan::default(); 262],
    );
    let mut codes = vec![PCE_BLANK; 262 * 341];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let end = sys.pce_field_end().unwrap();
    assert_eq!(
        sys.run_pce(&mut Play, end, &mut writer),
        RunOutcome::Reached(end)
    );
    let info = sys.pce_field_info(Time::pce(0)).unwrap();
    let field = writer.finish_source(info, SourceId::PceVce, 0);
    assert_eq!(field.lines.len(), 262);
    assert!(field.digest().is_some());
    assert!(
        sys.pce_field_info(Time::pce(1))
            .is_some_and(|info| !info.complete)
    );
}

#[test]
fn tool0_mailbox_split_and_restored_digest() {
    // Wire bytes of testroms/pce/mailbox.s assembled using hucard.cfg.
    // SHA-1 1f8ae9e8e2d0c7e182aa5bedd3cefba34f8f598f.
    let mut rom = [0xff; 8192];
    let code = [
        b'T', b'O', b'P', 1, 0x42, // mailbox_result
        0x78, 0xd8, 0xa9, 0xf8, 0x53, 0x02, 0xa2, 0xff, 0x9a, // reset
        0x9c, 0x00, 0x22, 0xa2, 4, // clear signature, count down
        0xbd, 0x00, 0xe0, 0x9d, 0x00, 0x22, 0xca, 0x10, 0xf7, // copy
        0x80, 0xfe, // idle
    ];
    rom[..code.len()].copy_from_slice(&code);
    rom[0x1ff6..].copy_from_slice(&[0x1c, 0xe0, 0x1c, 0xe0, 0x1c, 0xe0, 0x1c, 0xe0, 0x05, 0xe0]);
    let create = || System::new_pce_core1(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    // The oracle publishes the leading byte at master 1152, with no reset
    // cycle charge. The CPU's last write edge belongs to the retained prefix.
    let end = Time::pce(1152 * Grid::MASTER + 1);
    let mut straight = create();
    assert_eq!(
        straight.run_pce(&mut Play, end, &mut ()),
        RunOutcome::Reached(end)
    );
    let bytes = core::array::from_fn::<_, 5, _>(|offset| {
        straight
            .pce_peek_physical(0x1f_0200 + u32::try_from(offset).unwrap())
            .value
    });
    assert_eq!(bytes, [0x54, 0x4f, 0x50, 0x01, 0x42].map(Read::Driven));
    let digest = root(&mut straight);

    let mut split = create();
    let mut inspect = Inspect::trace(
        Trace {
            watch: Some((0x1f_0204, false)),
            ..Trace::default()
        },
        TableKind::Exact,
    );
    inspect.stopping = true;
    let (mut anchor, mut endpoint) = (split.slot(), split.slot());
    let RunOutcome::Stopped { cut, .. } =
        split.run_pce_stoppable(&mut inspect, end, &mut anchor, &mut endpoint, &mut ())
    else {
        panic!("expected a stop before the first payload write");
    };
    assert_eq!(cut, Time::pce(384 * Grid::MASTER));
    assert_eq!(split.pce_peek_physical(0x1f_0204).value, Read::Driven(0));
    let mut checkpoint = split.slot();
    split.save(&mut checkpoint).unwrap();
    assert_eq!(
        split.run_pce(&mut Play, end, &mut ()),
        RunOutcome::Reached(end)
    );
    assert_eq!(root(&mut split), digest);
    split.load(&mut checkpoint).unwrap();
    assert_eq!(
        split.run_pce(&mut Play, end, &mut ()),
        RunOutcome::Reached(end)
    );
    assert_eq!(root(&mut split), digest);
}

/// Loads a square wave into channel 0, starts it, then loops.
fn tone_fixture() -> [u8; 8192] {
    // STA to $4800 + register, with the I/O page in MPR2.
    fn store(asm: &mut Vec<u8>, register: u8, value: u8) {
        asm.extend([0xa9, value, 0x8d, register, 0x48]);
    }
    let mut asm = vec![0xa9, 0xff, 0x53, 0x04];
    for (register, value) in [(0, 0), (1, 0xff), (5, 0xff), (4, 0)] {
        store(&mut asm, register, value);
    }
    for entry in 0..32 {
        store(&mut asm, 6, if entry < 16 { 31 } else { 0 });
    }
    for (register, value) in [(2, 0x10), (3, 0), (4, 0x9f)] {
        store(&mut asm, register, value);
    }
    let here = 0xe000 + u16::try_from(asm.len()).unwrap();
    asm.push(0x4c);
    asm.extend(here.to_le_bytes());
    let mut rom = [0xff; 8192];
    rom[..asm.len()].copy_from_slice(&asm);
    rom[8190..].copy_from_slice(&0xe000u16.to_le_bytes());
    rom
}

#[test]
fn pce_psg_output_survives_splits_and_state_files() {
    let create =
        || System::new_pce(PceProfile::default(), &tone_fixture(), NonZeroU64::MIN).unwrap();
    let end = Time::pce(40 * Grid::PCM);
    let mut straight = create();
    let mut expected = Capture::default();
    assert_eq!(
        straight.run_pce(&mut Play, end, &mut expected),
        RunOutcome::Reached(end)
    );
    assert!(expected.pcm.iter().any(|&(_, frame)| frame != [0; 2]));
    let view = straight.pce_psg();
    assert!(view.channels[0].enabled);
    assert_eq!(view.waves[0][0], 31);
    assert_eq!(view.outputs[1], [0; 2]);
    let expected_root = root(&mut straight);

    // Cuts off the PSG and PCM lattices, at a boundary and just after it.
    for cut in [Grid::PCM * 20, Grid::PCM * 20 + 1, 7 * Grid::PSG * 100 + 5] {
        let mut split = create();
        let mut output = Capture::default();
        split.run_pce(&mut Play, Time::pce(cut), &mut output);
        let mut tools = split.pce_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let len = split.pce_save_file(&mut file, &mut tools).unwrap();
        let mut restored = create();
        restored.pce_load_file(&file[..len], &mut tools).unwrap();
        assert_eq!(root(&mut restored), root(&mut split));
        assert_eq!(restored.pce_psg(), split.pce_psg());
        restored.run_pce(&mut Play, end, &mut output);
        assert_eq!(output.pcm, expected.pcm);
        assert_eq!(root(&mut restored), expected_root);
    }
}

#[test]
fn pce_timer_irq_mask_and_acknowledgement_are_cpu_owned() {
    let asm = [
        0xa9, 0xf8, 0x53, 0x02, // WRAM in MPR1
        0xa9, 0xff, 0x53, 0x04, // I/O in MPR2
        0xa9, 0xf9, 0x8d, 0x02, 0x54, // IRQ mask bit 0, upper bits in the latch
        0xad, 0x06, 0x54, 0x8d, 0x00, 0x20, // read the mirrored mask
        0x9c, 0x00, 0x4c, 0xa9, 0x01, 0x8d, 0x01, 0x4c, // reload=0, enable=1
        0xad, 0x03, 0x54, 0x29, 0x04, 0xf0, 0xf9, // wait for the raw timer bit
        0x8d, 0x01, 0x20, // record raw IRQ
        0x9c, 0x07, 0x54, // clear timer through the IRQ mirror
        0xad, 0x03, 0x54, 0x8d, 0x02, 0x20, // record post-acknowledge request
        0x80, 0xfe,
    ];
    let mut rom = [0xff; 8192];
    rom[..asm.len()].copy_from_slice(&asm);
    rom[8190..].copy_from_slice(&0xe000u16.to_le_bytes());
    let mut sys = System::new_pce_core1(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    assert_eq!(
        sys.run_pce(&mut Play, END, &mut ()),
        RunOutcome::Reached(END)
    );
    assert_eq!(sys.pce_peek_physical(0x1f_0000).value, Read::Driven(0xf9));
    assert_eq!(sys.pce_peek_physical(0x1f_0001).value, Read::Driven(4));
    assert_eq!(sys.pce_peek_physical(0x1f_0002).value, Read::Driven(0));
    let cpu = sys.pce_cpu();
    assert_eq!(
        (cpu.raw_requests, cpu.mask, cpu.timer_enabled),
        (0, 1, true)
    );
}

/// Straight-line code that writes pseudo-random values to the video chips,
/// the PSG and the timer, with interrupts on. A `calm` one also waits long
/// enough for whole lines to pass and moves blocks through RAM and VRAM.
fn device_noise(mut seed: u32, calm: bool) -> [u8; 8192] {
    let mut next = |bound: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) % bound
    };
    // I/O page in MPR0, work RAM in MPR1, fast clock, interrupts on.
    let mut asm = vec![0xa9, 0xff, 0x53, 0x01, 0xa9, 0xf8, 0x53, 0x02, 0xd4, 0x58];
    while asm.len() < 8000 {
        let mut byte = |bound| next(bound).to_le_bytes()[0];
        match byte(if calm { 24 } else { 8 }) {
            0..=3 => {
                let register = byte(20);
                asm.extend([0x03, register, 0x13, byte(255)]);
                // Keep the display on most of the time.
                let high = byte(if register == 5 { 32 } else { 4 });
                asm.extend([0x23, high]);
            }
            4 => asm.extend([0xa9, byte(255), 0x8d, byte(6), 0x04]),
            5 => asm.extend([0xa9, byte(255), 0x8d, byte(10), 0x08]),
            6 => asm.extend([0xa9, byte(4), 0x8d, byte(2), 0x0c]),
            // Keep the display on, with and without the video interrupts.
            8..=10 => asm.extend([0x03, 5, 0x13, 0xc0 | byte(32), 0x23, 0]),
            // Copy work RAM, or feed it to VRAM.
            11 => asm.extend([0x73, 0, 0x20, byte(255), 0x21, byte(64), 0]),
            12 => asm.extend([0x03, 2, 0xe3, 0, 0x20, 2, 0, byte(64) & !1 | 2, 0]),
            // LDX #n; DEX; BNE.
            13.. => asm.extend([0xa2, byte(255), 0xca, 0xd0, 0xfd]),
            // Acknowledge the video interrupt and slow or speed the CPU.
            _ => asm.extend([0xad, 0, 0, if byte(2) == 0 { 0x54 } else { 0xd4 }]),
        }
    }
    asm.extend([0x4c, 0x00, 0xe0]);
    let mut rom = [0xea; 8192];
    rom[..asm.len()].copy_from_slice(&asm);
    // Handler: read VDC status, acknowledge the timer, return.
    rom[8100..8108].copy_from_slice(&[0xad, 0x00, 0x00, 0x8d, 0x03, 0x14, 0x40, 0xea]);
    for vector in (8182..8190).step_by(2) {
        rom[vector..vector + 2].copy_from_slice(&(0xe000u16 + 8100).to_le_bytes());
    }
    rom[8190..].copy_from_slice(&0xe000u16.to_le_bytes());
    rom
}

#[test]
fn an_unobserved_run_matches_an_observed_one() {
    for (seed, calm, profile) in [
        (0x1234_5678, false, PceProfile::default()),
        (0x9e37_79b9, false, PceProfile::default()),
        (0x0bad_cafe, false, PceProfile::supergrafx()),
        (0x2545_f491, true, PceProfile::default()),
        (0x6c07_8965, true, PceProfile::default()),
        (0x1b87_3593, true, PceProfile::supergrafx()),
    ] {
        let rom = device_noise(seed, calm);
        let create = || System::new_pce(profile, &rom, NonZeroU64::MIN).unwrap();
        let (mut observed, mut play) = (create(), create());
        let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
        let (mut expected, mut output) = (Capture::default(), Capture::default());
        let mut cut = 0;
        for step in 1..=60u64 {
            // Cuts fall anywhere between edges, in long and short runs.
            cut += (step * 7919) % 97 * 9 * Grid::MASTER + step * 311 % Grid::MASTER;
            if calm {
                cut += step % 4 * 9_001 * Grid::MASTER;
            }
            let end = Time::pce(cut);
            if step == 40 {
                for system in [&mut observed, &mut play] {
                    system.pce_input(None, PceHostInput::Reset).unwrap();
                }
            }
            observed.run_pce(&mut exact, end, &mut expected);
            exact.obs.facts.clear();
            exact.obs.probes.clear();
            play.run_pce(&mut Play, end, &mut output);
            assert_eq!(root(&mut play), root(&mut observed), "{seed:#x} {step}");
        }
        assert!(!output.pcm.is_empty());
        assert_eq!(output.pcm, expected.pcm);
        assert!(output.spans == expected.spans, "{seed:#x} picture");
    }
}
