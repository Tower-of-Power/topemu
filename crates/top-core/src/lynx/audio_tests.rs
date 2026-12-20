// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_6502::{Proposal, Timing};
use top_bus::{
    Apply, Event, Flow, Observer, ProbeEvent,
    av::{AudioSink, PcmBatch, audio_digest},
};
use top_mikey::{Audio, Mikey};
use top_state::{StateError, file::Error};
use top_time::Time;

use super::{
    FIELD_MAX, Lynx, LynxBoot, LynxConfig, LynxModel, MIXER_REV,
    audio::{LynxMixer, boundary, expected_phase_rem},
    board::MainCpu,
};
use crate::{Inspect, Play, Rewind, RuleMatch, RunOutcome, System, TableKind};

const IDLE: &[u8] = &[0x4c, 0x00, 0xfe];

const AUDIO_PROGRAM: &[u8] = &[
    0xa9, 0x20, 0x8d, 0x20, 0xfd, // LDA #$20 ; STA $FD20 (AUD0VOL = 32)
    0xa9, 0x03, 0x8d, 0x21, 0xfd, // LDA #$03 ; STA $FD21 (AUD0SHFTFB)
    0xa9, 0x05, 0x8d, 0x23, 0xfd, // LDA #$05 ; STA $FD23 (AUD0L8SHFT)
    0xa9, 0x0c, 0x8d, 0x24, 0xfd, // LDA #$0C ; STA $FD24 (AUD0TBACK = 12)
    0xa9, 0x18, 0x8d, 0x25, 0xfd, // LDA #$18 ; STA $FD25 (AUD0CTL = RELOAD|COUNT)
    0xa9, 0x28, 0x8d, 0x2a, 0xfd, // LDA #$28 ; STA $FD2A (AUD1OUTVAL = 40)
    0xa9, 0xc4, 0x8d, 0x40, 0xfd, // LDA #$C4 ; STA $FD40 (ATTEN_A: L=12, R=4)
    0xa9, 0x11, 0x8d, 0x44, 0xfd, // LDA #$11 ; STA $FD44 (MPAN: CH0 L&R atten)
    0xa9, 0x02, 0x8d, 0x50, 0xfd, // LDA #$02 ; STA $FD50 (MSTEREO: CH1 R off)
    0x80, 0xfe, // BRA *
];

fn boot(model: LynxModel, seed: u64, code: &[u8]) -> System<Lynx> {
    let mut rom = [0xea; 512];
    rom[..code.len()].copy_from_slice(code);
    rom[0x1fc..0x1fe].copy_from_slice(&0xfe00_u16.to_le_bytes());
    System::lynx_power_on(
        LynxConfig {
            model,
            seed,
            ..LynxConfig::default()
        },
        LynxBoot::synthetic(rom),
        &vec![0; 65536],
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn fixture(model: LynxModel, code: &[u8]) -> System<Lynx> {
    let mut system = boot(model, 0x400, code);
    system.machine.sys.bus.mikey = Mikey::power_on(model.lynx_ii(), 0);
    system
}

fn until(system: &mut System<Lynx>, edge: u64) {
    let mut slot = system.slot();
    assert!(matches!(
        system.run_until(&mut Play, Time::lynx(edge), &mut slot),
        RunOutcome::Reached(_)
    ));
}

fn positional(system: &System<Lynx>) -> Vec<u8> {
    let mut bytes = vec![0; system.lynx_positional_len()];
    system
        .lynx_encode(&mut bytes, &mut system.state_scratch())
        .unwrap();
    bytes
}

#[derive(Default)]
struct Trace {
    probes: Vec<ProbeEvent>,
    cycles: Vec<Event>,
}

impl Observer for Trace {
    const ENABLED: bool = true;
    type Reason = Vec<RuleMatch<()>>;

    fn event(&mut self, _: u8, event: &Event) {
        self.cycles.push(*event);
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        self.probes.push(*event);
        Flow::Continue
    }
}

impl Rewind for Trace {
    type Mark = (usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.probes.len(), self.cycles.len())
    }

    fn rewind(&mut self, &(probes, cycles): &Self::Mark) {
        self.probes.truncate(probes);
        self.cycles.truncate(cycles);
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Pcm(Vec<(u64, [i16; 2])>);

impl Pcm {
    fn frames(&self) -> Vec<[i16; 2]> {
        self.0.iter().map(|&(_, frame)| frame).collect()
    }
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.0
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

fn capture(
    system: &mut System<Lynx>,
    inspect: &mut Inspect<Trace>,
    edge: u64,
    pcm: &mut Pcm,
) -> RunOutcome<()> {
    let mut recovery = system.slot();
    let mut endpoint = system.slot();
    system.run_lynx_stoppable_with_audio(
        inspect,
        Time::lynx(edge),
        &mut recovery,
        &mut endpoint,
        pcm,
    )
}

fn armed() -> Inspect<Trace> {
    let mut inspect = Inspect::trace(Trace::default(), TableKind::Exact);
    inspect.stopping = true;
    inspect
}

fn receipt(system: &System<Lynx>) -> Option<(Proposal, u64, Timing)> {
    match &system.machine.sys.cpu {
        MainCpu::I(cpu) => cpu.in_flight(),
        MainCpu::II(cpu) => cpu.in_flight(),
    }
}

fn check_tie(
    make: impl Fn() -> System<Lynx>,
    tick: u64,
    check: impl Fn(&System<Lynx>, &Pcm, bool),
) {
    let mut split = make();
    let mut restore = split.slot();
    let mut cumulative = armed();
    let mut pcm = Pcm::default();
    for cut in [tick - 1, tick, tick + 1] {
        assert!(matches!(
            capture(&mut split, &mut cumulative, cut, &mut pcm),
            RunOutcome::Reached(_)
        ));
        check(&split, &pcm, cut > tick);

        let mut straight = make();
        let mut straight_pcm = Pcm::default();
        let mut recovery = straight.slot();
        assert!(matches!(
            straight.run_lynx_with_audio(Time::lynx(cut), &mut recovery, &mut straight_pcm),
            RunOutcome::Reached(_)
        ));
        assert_eq!(positional(&split), positional(&straight));
        assert_eq!(pcm, straight_pcm);

        let mut single = armed();
        let mut one = make();
        let mut one_pcm = Pcm::default();
        assert!(matches!(
            capture(&mut one, &mut single, cut, &mut one_pcm),
            RunOutcome::Reached(_)
        ));
        assert_eq!(cumulative.obs.cycles, single.obs.cycles);
        assert_eq!(cumulative.obs.probes, single.obs.probes);
        assert_eq!(pcm, one_pcm);

        split.save(&mut restore).unwrap();
        until(&mut split, cut + 1);
        split.load(&mut restore).unwrap();
        assert_eq!(positional(&split), positional(&straight));
    }
}

#[test]
fn lynx_audio_exact_rational_48khz_long_run() {
    assert_eq!(MIXER_REV, 1);

    for n in [0u64, 1, 2, 3, 4, 1_199, 1_200, 47_999, 48_000, 48_001] {
        assert_eq!(boundary(n), top_audio::grid_tick(n, 16_000_000));
    }
    assert_eq!(boundary(0), 0);
    assert_eq!(boundary(1), 333);
    assert_eq!(boundary(2), 666);
    assert_eq!(boundary(3), 1_000);
    assert_eq!(boundary(4), 1_333);
    assert_eq!(boundary(48_000), 16_000_000);

    let weights = [[15, 0, 0, 0], [15, 0, 0, 0]];
    let stems = [10i8, 0, 0, 0];
    let mut mixer = LynxMixer::power_on(weights);
    mixer.set_state(stems, weights);
    let mut next_edge = mixer.next_edge();
    let mut prev_edge = 0u64;
    let mut emitted = 0u64;

    for i in 0u64..48_000 {
        let edge = next_edge;
        let width = edge - prev_edge;
        let expected_width = if i % 3 == 2 { 334 } else { 333 };
        assert_eq!(width, expected_width);
        if i == 47_999 {
            assert_eq!(edge, 16_000_000);
            assert_eq!(mixer.phase_rem(), 0);
        }
        let frame = mixer
            .close_due(edge, &mut next_edge, true)
            .expect("exact sample closure at B(i + 1)");
        assert_eq!(frame, [600, 600]);
        prev_edge = edge;
        emitted += 1;
    }
    assert_eq!(emitted, 48_000);
    assert_eq!(prev_edge, 16_000_000);
    assert_eq!(mixer.index(), 48_000);
    assert_eq!(mixer.at(), 16_000_000);
    assert_eq!(mixer.phase_rem(), expected_phase_rem(48_000));
    assert_eq!(mixer.partial_area(), [0, 0]);
    assert!(mixer.valid(stems, weights));

    // Verify full System<Lynx> rational alignment over 10,000 ticks ([1, 10_001) = 30 samples).
    let mut s = fixture(LynxModel::LynxII, IDLE);
    s.machine.sys.bus.audio.write(0x22, 20, None);
    let bus = &mut s.machine.sys.bus;
    bus.mixer
        .set_state(bus.audio.stems(), bus.audio.active_weights());
    let mut slot = s.slot();
    let mut first_tick = Pcm::default();
    assert!(matches!(
        s.run_lynx_with_audio(Time::lynx(1), &mut slot, &mut first_tick),
        RunOutcome::Reached(_)
    ));
    assert!(first_tick.0.is_empty());

    let mut pcm = Pcm::default();
    assert!(matches!(
        s.run_lynx_with_audio(Time::lynx(10_000), &mut slot, &mut pcm),
        RunOutcome::Reached(_)
    ));
    assert_eq!(pcm.0.len(), 29);
    assert_eq!(s.machine.sys.bus.mixer.phase_rem(), 0);
    assert!(matches!(
        s.run_lynx_with_audio(Time::lynx(10_001), &mut slot, &mut pcm),
        RunOutcome::Reached(_)
    ));
    assert_eq!(pcm.0.len(), 30);
    for (expected_idx, &(sample_idx, frame)) in (0u64..).zip(&pcm.0) {
        assert_eq!(sample_idx, expected_idx);
        assert_eq!(frame, [1_200, 1_200]);
    }
}

#[test]
fn lynx_audio_split_restore_partial_sample_invariance() {
    let mut straight = fixture(LynxModel::LynxII, AUDIO_PROGRAM);
    let mut straight_pcm = Pcm::default();
    let mut recovery = straight.slot();
    assert!(matches!(
        straight.run_lynx_with_audio(Time::lynx(3_000), &mut recovery, &mut straight_pcm),
        RunOutcome::Reached(_)
    ));
    assert_eq!(straight_pcm.0.len(), 8);
    let settled = straight_pcm.0[7].1;
    assert_ne!(settled, [0, 0]);
    assert_ne!(settled[0], settled[1]);
    let expected_digest = audio_digest(0, &straight_pcm.frames()).unwrap();

    // Split and restore mid-sample and at exact sample boundaries B(i + 1).
    let cuts = [
        100u64, 332, 333, 334, 500, 665, 666, 667, 999, 1_000, 1_001, 1_500, 2_666, 3_000,
    ];
    let mut split = fixture(LynxModel::LynxII, AUDIO_PROGRAM);
    let mut split_pcm = Pcm::default();
    let mut slot = split.slot();
    let mut save_slot = split.slot();
    let mut scratch = split.state_scratch();
    for (step, &cut) in cuts.iter().enumerate() {
        assert!(matches!(
            split.run_lynx_with_audio(Time::lynx(cut), &mut slot, &mut split_pcm),
            RunOutcome::Reached(_)
        ));
        if step & 1 == 0 {
            split.save(&mut save_slot).unwrap();
            until(&mut split, cut + 17);
            split.load(&mut save_slot).unwrap();
        } else {
            let bytes = positional(&split);
            until(&mut split, cut + 17);
            split.lynx_decode(&bytes, &mut scratch).unwrap();
        }
    }

    assert_eq!(split_pcm, straight_pcm);
    assert_eq!(
        audio_digest(0, &split_pcm.frames()).unwrap(),
        expected_digest
    );
    assert_eq!(positional(&split), positional(&straight));
    assert_eq!(split.machine.sys.bus.mixer, straight.machine.sys.bus.mixer);
}

fn run_audio_fixture(model: LynxModel, code: &[u8], edge: u64) -> (System<Lynx>, Pcm) {
    let mut system = fixture(model, code);
    let mut pcm = Pcm::default();
    let mut slot = system.slot();
    assert!(matches!(
        system.run_lynx_with_audio(Time::lynx(edge), &mut slot, &mut pcm),
        RunOutcome::Reached(_)
    ));
    (system, pcm)
}

#[test]
fn lynx_audio_lfsr_integrate_dac_and_stereo_matrix() {
    // 1. Direct DAC mono gain parity on Lynx I vs Lynx II, plus Lynx I ignoring $FD40-$FD50.
    let dac_and_stereo = [
        0xa9, 0x32, 0x8d, 0x22, 0xfd, // LDA #50  ; STA $FD22 (AUD0OUTVAL)
        0xa9, 0xa4, 0x8d, 0x40, 0xfd, // LDA #$A4 ; STA $FD40 (ATTEN_A: L=10, R=4)
        0xa9, 0x11, 0x8d, 0x44, 0xfd, // LDA #$11 ; STA $FD44 (MPAN: CH0 L&R atten)
        0x80, 0xfe, // BRA *
    ];
    let (l1, l1_pcm) = run_audio_fixture(LynxModel::LynxI, &dac_and_stereo, 1_001);
    assert_eq!(l1.lynx_peek(0xfd40), 0xfd);
    assert_eq!(l1.lynx_peek(0xfd44), 0xfd);
    assert_eq!(l1.lynx_peek(0xfd50), 0xfd);
    assert_eq!(l1_pcm.0[1].1, [3_000, 3_000]);
    assert_eq!(l1_pcm.0[2].1, [3_000, 3_000]);

    let (l2, l2_pcm) = run_audio_fixture(LynxModel::LynxII, &dac_and_stereo, 1_001);
    assert_eq!(l2.lynx_peek(0xfd40), 0xa4);
    assert_eq!(l2.lynx_peek(0xfd44), 0x11);
    assert_eq!(l2.lynx_peek(0xfd50), 0x00);
    // Settled sample 1 and 2: Left = 4 * 50 * 10 = 2000, Right = 4 * 50 * 4 = 800.
    assert_eq!(l2_pcm.0[1].1, [2_000, 800]);
    assert_eq!(l2_pcm.0[2].1, [2_000, 800]);

    // Lynx II full-scale parity with Lynx I when MPAN = 0 and MSTEREO = 0.
    let dac_only = [0xa9, 0x32, 0x8d, 0x22, 0xfd, 0x80, 0xfe];
    let (_, l2_full_pcm) = run_audio_fixture(LynxModel::LynxII, &dac_only, 1_001);
    assert_eq!(l2_full_pcm.0[1].1, [3_000, 3_000]);

    // Lynx II MSTEREO overrides MPAN to disable Left on CH0.
    let mstereo_prog = [
        0xa9, 0x32, 0x8d, 0x22, 0xfd, // AUD0OUTVAL = 50
        0xa9, 0xa4, 0x8d, 0x40, 0xfd, // ATTEN_A = $A4
        0xa9, 0x11, 0x8d, 0x44, 0xfd, // MPAN = $11
        0xa9, 0x10, 0x8d, 0x50, 0xfd, // MSTEREO = $10 (CH0 Left disabled)
        0x80, 0xfe,
    ];
    let (_, l2_mute_pcm) = run_audio_fixture(LynxModel::LynxII, &mstereo_prog, 1_001);
    assert_eq!(l2_mute_pcm.0[1].1, [0, 800]);

    // 2. Direct -$80 clamp to +$7F and saturating integrate mode via CPU writes.
    let lfsr_prog = [
        0xa9, 0x80, 0x8d, 0x20, 0xfd, // AUD0VOL = $80 (-128)
        0xa9, 0x01, 0x8d, 0x21, 0xfd, // AUD0SHFTFB = $01
        0xa9, 0x01, 0x8d, 0x23, 0xfd, // AUD0L8SHFT = $01
        0xa9, 0x10, 0x8d, 0x25, 0xfd, // AUD0CTL = RELOAD
        0xa9, 0x02, 0x8d, 0x27, 0xfd, // AUD0MISC = BORROW_IN -> OUTVAL = $7F (+127)
        0xa9, 0x64, 0x8d, 0x28, 0xfd, // AUD1VOL = 100
        0xa9, 0x01, 0x8d, 0x29, 0xfd, // AUD1SHFTFB = $01
        0xa9, 0x30, 0x8d, 0x2d, 0xfd, // AUD1CTL = INTEGRATE | RELOAD
        0xa9, 0x01, 0x8d, 0x2b, 0xfd, // AUD1L8SHFT = $01
        0xa9, 0x02, 0x8d, 0x2f, 0xfd, // AUD1MISC = BORROW_IN -> -100
        0xa9, 0x01, 0x8d, 0x2b, 0xfd, // AUD1L8SHFT = $01
        0xa9, 0x02, 0x8d, 0x2f, 0xfd, // AUD1MISC = BORROW_IN -> -128 ($80)
        0x80, 0xfe,
    ];
    let mut lfsr = fixture(LynxModel::LynxII, &lfsr_prog);
    until(&mut lfsr, 1_000);
    assert_eq!(lfsr.lynx_peek(0xfd22), 0x7f);
    assert_eq!(lfsr.lynx_peek(0xfd2a), 0x80);

    // 3. Ultrasonic mute (< 32-tick period with COUNT_EN = 1): silent PCM while LFSR runs.
    let ultrasonic_prog = [
        0xa9, 0x7f, 0x8d, 0x20, 0xfd, // AUD0VOL = +127
        0xa9, 0x18, 0x8d, 0x25, 0xfd, // AUD0CTL = RELOAD | COUNT, 1 us, backup = 0 (16 ticks)
        0x80, 0xfe,
    ];
    let (ultra, ultra_pcm) = run_audio_fixture(LynxModel::LynxII, &ultrasonic_prog, 1_001);
    assert_eq!(ultra.machine.sys.bus.audio.ultrasonic_mute(), 1);
    assert_ne!(ultra.lynx_peek(0xfd23), 0);
    assert_eq!(ultra.lynx_peek(0xfd22), 0x7f);
    assert_eq!(ultra_pcm.0[1].1, [0, 0]);
    assert_eq!(ultra_pcm.0[2].1, [0, 0]);
}

#[test]
fn lynx_tie_audio_borrow_and_pcm_closure() {
    // Subtest A: Audio 0 LFSR terminal borrow at exact t == B(1) == 333.
    let make_borrow = || {
        let mut s = fixture(LynxModel::LynxII, IDLE);
        // Initial phase = 3 -> (at + 4) & 15 == 1 fires at 13, 29, ..., 317 (20 decs), 333 (borrow).
        s.machine.sys.bus.mikey = Mikey::power_on(true, 2);
        let audio = &mut s.machine.sys.bus.audio;
        audio.write(0x20, 50, None); // AUD0VOL = 50
        audio.write(0x21, 0x00, None); // taps = 0 -> XNOR data_in = 1 -> +50
        audio.write(0x22, 10, None); // old AUD0OUTVAL = 10 -> level 600
        audio.write(0x24, 20, None); // backup = 20
        audio.write(0x26, 20, None); // count = 20
        audio.write(0x25, 0x18, None); // RELOAD | COUNT, 1 us
        let stems = audio.stems();
        let weights = audio.active_weights();
        s.machine.sys.bus.mixer.set_state(stems, weights);
        s
    };
    check_tie(make_borrow, 333, |s, pcm, after| {
        assert_eq!(s.lynx_peek(0xfd22), if after { 50 } else { 10 });
        if after {
            assert_eq!(pcm.0, [(0, [600, 600])]);
            assert_eq!(s.machine.sys.bus.mixer.index(), 1);
            assert_eq!(s.machine.sys.bus.mixer.partial_area(), [3_000, 3_000]);
        } else {
            assert!(pcm.0.is_empty());
            assert_eq!(s.machine.sys.bus.mixer.index(), 0);
        }
    });
    let mut after_borrow = make_borrow();
    let mut pcm = Pcm::default();
    let mut slot = after_borrow.slot();
    assert!(matches!(
        after_borrow.run_lynx_with_audio(Time::lynx(667), &mut slot, &mut pcm),
        RunOutcome::Reached(_)
    ));
    assert_eq!(pcm.0, [(0, [600, 600]), (1, [3_000, 3_000])]);

    // Subtest B: CPU STA $FD22 (AUD0OUTVAL) write with effect == t == B(1) == 333.
    let mut code = vec![0xea; 26]; // 26 NOPs place STA $FD22 grant inside [314, 329]
    code.extend_from_slice(&[0xa9, 50, 0x8d, 0x22, 0xfd, 0x80, 0xfe]);
    let make_cpu_write = || {
        let mut s = fixture(LynxModel::LynxII, &code);
        // Advance initial phase to 14 so slot-8 arbitration aligns STA $FD22 effect to tick 333.
        let mut m = Mikey::power_on(true, 0);
        for _ in 0..13 {
            m.tick_timers();
        }
        s.machine.sys.bus.mikey = m;
        s.machine.sys.bus.audio.write(0x22, 10, None);
        let bus = &mut s.machine.sys.bus;
        bus.mixer
            .set_state(bus.audio.stems(), bus.audio.active_weights());
        s
    };
    let mut probe = make_cpu_write();
    let mut found_effect = None;
    for tick in 0..340 {
        until(&mut probe, tick + 1);
        if let Some((proposal, _, timing)) = receipt(&probe)
            && proposal.pin_address == 0xfd22
        {
            found_effect = timing.effect;
            break;
        }
    }
    assert_eq!(found_effect, Some(333));

    check_tie(make_cpu_write, 333, |s, pcm, after| {
        assert_eq!(s.lynx_peek(0xfd22), if after { 50 } else { 10 });
        if after {
            assert_eq!(pcm.0, [(0, [600, 600])]);
            assert_eq!(s.machine.sys.bus.mixer.index(), 1);
            assert_eq!(s.machine.sys.bus.mixer.partial_area(), [3_000, 3_000]);
        } else {
            assert!(pcm.0.is_empty());
            assert_eq!(s.machine.sys.bus.mixer.index(), 0);
        }
    });
    let mut after_write = make_cpu_write();
    let mut write_pcm = Pcm::default();
    let mut slot = after_write.slot();
    assert!(matches!(
        after_write.run_lynx_with_audio(Time::lynx(667), &mut slot, &mut write_pcm),
        RunOutcome::Reached(_)
    ));
    assert_eq!(write_pcm.0, [(0, [600, 600]), (1, [3_000, 3_000])]);
}

#[test]
fn lynx_audio_odd_timer_ring_wrap() {
    // Full closed odd ring: T7 -> Aud0 -> Aud1 -> Aud2 -> Aud3 -> T1 -> T3 -> T5.
    let mut s = fixture(LynxModel::LynxII, IDLE);
    {
        let bus = &mut s.machine.sys.bus;
        // Timer 7 driven by 1 us prescaler (RELOAD | COUNT).
        bus.mikey.write(0x1d, 0x18, false);
        // Audio 0..=3 linked in chain (RELOAD | COUNT | LINK).
        let t7 = bus.mikey.timer7_period();
        for ch in 0u8..4 {
            bus.audio.write(0x25 + ch * 8, 0x1f, t7);
        }
        // Timers 1, 3, 5 linked with IRQ enabled (IRQ | RELOAD | COUNT | LINK).
        bus.mikey.write(0x05, 0x9f, false);
        bus.mikey.write(0x0d, 0x9f, false);
        bus.mikey.write(0x15, 0x9f, false);
        bus.mixer
            .set_state(bus.audio.stems(), bus.audio.active_weights());
    }
    until(&mut s, 128);
    // Bits 1 (T1), 3 (T3), 5 (T5) must all be latched in INTRST ($FD80).
    assert_eq!(s.lynx_peek(0xfd80) & 0x2a, 0x2a);
    // All four audio LFSRs shifted from 0 to non-zero (taps == 0 shifts in 1s).
    for ch in 0u16..4 {
        assert_ne!(s.lynx_peek(0xfd23 + ch * 8), 0);
    }

    // Software AUD3MISC.1 borrow-in also wraps to Timer 1 via the odd ring.
    let sw_wrap = [
        0xa9, 0x9f, 0x8d, 0x05, 0xfd, // TIM1CTLA = IRQ | RELOAD | COUNT | LINK
        0xa9, 0x10, 0x8d, 0x3d, 0xfd, // AUD3CTL = RELOAD
        0xa9, 0x02, 0x8d, 0x3f, 0xfd, // AUD3MISC = BORROW_IN (software clock)
        0x80, 0xfe,
    ];
    let mut sw = fixture(LynxModel::LynxII, &sw_wrap);
    until(&mut sw, 250);
    assert_ne!(sw.lynx_peek(0xfd80) & 2, 0);
}

#[test]
fn lynx_audio_stalled_timers_cap_contiguous_pcm() {
    // Timers 0 and 2 stopped -> fields cap at FIELD_MAX = 400_000 while PCM stays contiguous.
    let mut capped = fixture(LynxModel::LynxII, AUDIO_PROGRAM);
    let mut capped_pcm = Pcm::default();
    let mut slot = capped.slot();

    let field1 = capped.lynx_field();
    assert_eq!(field1.target.edge, FIELD_MAX);
    assert!(matches!(
        capped.run_lynx_field(field1, &mut slot, &mut capped_pcm),
        RunOutcome::Reached(t) if t.edge == FIELD_MAX
    ));
    assert!(!capped.lynx_field_info(field1).unwrap().aligned);
    assert_eq!(capped_pcm.0.len(), 1_199);

    let field2 = capped.lynx_field();
    assert_eq!(field2.target.edge, 2 * FIELD_MAX);
    assert!(matches!(
        capped.run_lynx_field(field2, &mut slot, &mut capped_pcm),
        RunOutcome::Reached(t) if t.edge == 2 * FIELD_MAX
    ));
    assert!(!capped.lynx_field_info(field2).unwrap().aligned);
    assert_eq!(capped_pcm.0.len(), 2_399);
    for (expected_idx, &(sample_idx, _)) in (0u64..).zip(&capped_pcm.0) {
        assert_eq!(sample_idx, expected_idx);
    }
    assert_ne!(capped_pcm.0[2_398].1, [0, 0]);

    let mut straight = fixture(LynxModel::LynxII, AUDIO_PROGRAM);
    let mut straight_pcm = Pcm::default();
    let mut straight_slot = straight.slot();
    assert!(matches!(
        straight.run_lynx_with_audio(
            Time::lynx(2 * FIELD_MAX),
            &mut straight_slot,
            &mut straight_pcm
        ),
        RunOutcome::Reached(_)
    ));
    assert_eq!(capped_pcm, straight_pcm);
    assert_eq!(
        audio_digest(0, &capped_pcm.frames()),
        audio_digest(0, &straight_pcm.frames())
    );
}

#[test]
fn lynx_audio_state_roundtrip_and_atomic_rejection() {
    let mut s = fixture(LynxModel::LynxII, AUDIO_PROGRAM);
    until(&mut s, 1_500);
    // Mid-sample cut: B(4) = 1333 < 1500 < B(5) = 1666 -> non-zero partial_area.
    assert_eq!(s.machine.sys.bus.mixer.index(), 4);
    assert_eq!(s.machine.sys.bus.mixer.at(), 1_500);
    assert_ne!(s.machine.sys.bus.mixer.partial_area(), [0, 0]);

    let expected_pos = positional(&s);
    let expected_audio = s.machine.sys.bus.audio;
    let expected_mixer = s.machine.sys.bus.mixer;

    // Straight continuation [1500, 3000).
    let mut slot = s.slot();
    s.save(&mut slot).unwrap();
    let mut straight_pcm = Pcm::default();
    let mut run_slot = s.slot();
    assert!(matches!(
        s.run_lynx_with_audio(Time::lynx(3_000), &mut run_slot, &mut straight_pcm),
        RunOutcome::Reached(_)
    ));

    // Slot restore and continuation matches bit-for-bit.
    s.load(&mut slot).unwrap();
    assert_eq!(positional(&s), expected_pos);
    let mut slot_pcm = Pcm::default();
    assert!(matches!(
        s.run_lynx_with_audio(Time::lynx(3_000), &mut run_slot, &mut slot_pcm),
        RunOutcome::Reached(_)
    ));
    assert_eq!(slot_pcm, straight_pcm);

    // Positional restore and continuation matches bit-for-bit.
    let mut scratch = s.state_scratch();
    s.lynx_decode(&expected_pos, &mut scratch).unwrap();
    assert_eq!(s.machine.sys.bus.audio, expected_audio);
    assert_eq!(s.machine.sys.bus.mixer, expected_mixer);

    // File roundtrip (SchemaDrift-tolerant until consolidated schemas/lynx.lock pass).
    let mut file_tools = s.lynx_file_tools().unwrap();
    let mut file_buf = vec![0; file_tools.bound];
    match s.lynx_save_file(&mut file_buf, &mut file_tools) {
        Ok(len) => {
            until(&mut s, 1_800);
            s.lynx_load_file(&file_buf[..len], &mut file_tools).unwrap();
            assert_eq!(positional(&s), expected_pos);
            file_buf[len - 1] ^= 0x80;
            assert!(s.lynx_load_file(&file_buf[..len], &mut file_tools).is_err());
            assert_eq!(positional(&s), expected_pos);
        }
        Err(Error::SchemaDrift(key)) => assert_eq!(key.tag, *b"LXBD"),
        Err(error) => panic!("unexpected File error: {error:?}"),
    }

    // Atomic rejection on corrupt/truncated Positional and File leaves live state intact.
    assert!(
        s.lynx_decode(&expected_pos[..expected_pos.len() - 1], &mut scratch)
            .is_err()
    );
    let mut wrong_model = fixture(LynxModel::LynxI, AUDIO_PROGRAM);
    until(&mut wrong_model, 1_500);
    assert!(matches!(
        s.lynx_decode(&positional(&wrong_model), &mut scratch),
        Err(StateError::Identity)
    ));
    assert!(s.lynx_load_file(&[0; 128], &mut file_tools).is_err());
    assert_eq!(positional(&s), expected_pos);
    assert_eq!(s.machine.sys.bus.audio, expected_audio);
    assert_eq!(s.machine.sys.bus.mixer, expected_mixer);

    // Direct structural validation checks on LXAU and LMXR.
    assert_eq!(expected_mixer.stems(), expected_audio.stems());
    let bad_weights = [[16, 0, 0, 0], [0; 4]];
    let bad_mixer = LynxMixer::power_on(bad_weights);
    assert!(!bad_mixer.valid([0; 4], bad_weights));
    assert!(!expected_mixer.valid([1, 0, 0, 0], expected_mixer.weights()));
    assert!(!expected_mixer.valid_cut(1_499));
    assert!(expected_mixer.valid_cut(1_500));

    let l1_audio = Audio::power_on(false);
    assert!(l1_audio.valid(false, None));
    assert!(!l1_audio.valid(true, None));
    let mut ultra_audio = Audio::power_on(true);
    ultra_audio.write(0x25, 0x18, None);
    assert!(ultra_audio.valid(true, None));
    assert!(!ultra_audio.valid(false, None));
}
