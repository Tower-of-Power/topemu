// SPDX-License-Identifier: MPL-2.0
//! End-to-end 3DO DSPP, CLIO host/IRQ, MADAM audio DMA, `TAUD` 44.1->48 kHz
//! (`147/160`) resampler, ADR-0026 `t-1`/`t`/`t+1` tie, savestate continuity,
//! and ignored Milestone B FZ-1 USA BIOS boot-sound tests.

use alloc::vec::Vec;
use core::convert::Infallible;
use core::num::NonZeroU64;

use top_bus::{
    Apply, Class, CycleKind, Event, Flow, Observer, ProbeEvent, SourceId as BusSourceId,
    av::{AudioSink, PcmBatch, audio_digest},
};
use top_madam::{AUDIO_INTER_BURST_B_TICKS, COLD_PBUS_LEN, mctl};
use top_state::{StateError, xxh64};
use top_time::Time;

use super::{
    AUDIO_DMA_MASTER_ID, AUDIO_RATE, RESAMPLER_DEN, ROM_LEN, Tdo, TdoConfig, TdoFirmware,
    TdoMachine, TdoProfile,
    prelude::*,
    tests::{boot_synthetic, file_bytes, positional_bytes, run_to, tamper},
};
use top_core::{Inspect, Play, Rewind, RunOutcome, System, TableKind};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const IDLE_ROM: &[(u32, u32)] = &[(0, 0xEAFF_FFFE)];

// Assembled via `python3 tools/dspp_asm.py`:
// movd 0x100; addr 0x0f0; movd 0x3fe; addr 0x100; movd 0x3ff; addr 0x100;
// movd 0x300; addr 0x100; sleep
const DSPP_EI_POP_DAC: &[u16] = &[
    0x9900, 0x80F0, 0x9BFE, 0x8100, 0x9BFF, 0x8100, 0x9B00, 0x8100, 0x8380,
];
// movd 0x3f0; imm 0x0123; sleep
const DSPP_EO_PUSH: &[u16] = &[0x9BF0, 0xC123, 0x8380];
// movd 0x3f0; imm 0x0333; movd 0x3f0; imm 0x0444; movd 0x3fd; imm 1; sleep
const DSPP_EO_FLUSH: &[u16] = &[0x9BF0, 0xC333, 0x9BF0, 0xC444, 0x9BFD, 0xC001, 0x8380];
// loop: nop; jump loop
const DSPP_OVERRUN: &[u16] = &[0x8000, 0x8400];
// movd 0x3fe; imm_hi 512; movd 0x3ff; imm_hi -512; sleep
pub(super) const DSPP_CONST_DAC: &[u16] = &[0x9BFE, 0xE200, 0x9BFF, 0xFE00, 0x8380];

// Big-endian ARMv3 ROM assembled with `/usr/bin/llvm-mc --triple=armeb-none-eabi`.
// Uploads a 13-word DSPP program plus sleep padding (14 words total) (assembled via `tools/dspp_asm.py`) to DSPPN32,
// primes DRAM 0x0400 with 12 PCM samples, arms looping EI0 + EOD EO0 DMA, enables
// 44.1 kHz AUDOUT (0xC005_0F0F), and starts DSPP via DSPPGW.
const ROM_END_TO_END_AUDIO: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE),
    (0x0008, 0xEAFF_FFFE),
    (0x000C, 0xEAFF_FFFE),
    (0x0010, 0xEAFF_FFFE),
    (0x0014, 0xEAFF_FFFE),
    (0x0018, 0xEAFF_FFFE),
    (0x001C, 0xEAFF_FFFE),
    (0x0020, 0x0300_0040),
    (0x0040, 0xE59F_1084), // ldr r1, [pc, #132] ; MADAM
    (0x0044, 0xE59F_2084), // ldr r2, [pc, #132] ; CLIO
    (0x0048, 0xE59F_3084), // ldr r3, [pc, #132] ; 0x0000_0400
    (0x004C, 0xE59F_0084), // ldr r0, [pc, #132] ; 0x2000_2000
    (0x0050, 0xE583_0000), // str r0, [r3]
    (0x0054, 0xE583_0004), // str r0, [r3, #4]
    (0x0058, 0xE583_0008), // str r0, [r3, #8]
    (0x005C, 0xE59F_0078), // ldr r0, [pc, #120] ; 0x4000_4000
    (0x0060, 0xE583_000C), // str r0, [r3, #12]
    (0x0064, 0xE583_0010), // str r0, [r3, #16]
    (0x0068, 0xE583_0014), // str r0, [r3, #20]
    (0x006C, 0xE282_4B06), // add r4, r2, #0x1800 ; DSPPN32
    (0x0070, 0xE59F_5068), // ldr r5, [pc, #104]  ; 0x0300_0100
    (0x0074, 0xE3A0_6007), // mov r6, #7
    (0x0078, 0xE495_0004), // ldr r0, [r5], #4
    (0x007C, 0xE484_0004), // str r0, [r4], #4
    (0x0080, 0xE256_6001), // subs r6, r6, #1
    (0x0084, 0x1AFF_FFFB), // bne #-20
    (0x0088, 0xE581_3400), // str r3, [r1, #0x400] ; EI0 CurAddr
    (0x008C, 0xE3A0_0014), // mov r0, #20
    (0x0090, 0xE581_0404), // str r0, [r1, #0x404] ; EI0 CurLen
    (0x0094, 0xE581_3408), // str r3, [r1, #0x408] ; EI0 NextAddr
    (0x0098, 0xE581_040C), // str r0, [r1, #0x40C] ; EI0 NextLen
    (0x009C, 0xE283_7C02), // add r7, r3, #0x200   ; 0x0600
    (0x00A0, 0xE581_7500), // str r7, [r1, #0x500] ; EO0 CurAddr
    (0x00A4, 0xE3A0_0008), // mov r0, #8
    (0x00A8, 0xE581_0504), // str r0, [r1, #0x504] ; EO0 CurLen (3 words)
    (0x00AC, 0xE59F_0030), // ldr r0, [pc, #48]    ; 0x0001_0001
    (0x00B0, 0xE582_0304), // str r0, [r2, #0x304] ; DMAREQEN (EI0 | EO0)
    (0x00B4, 0xE59F_002C), // ldr r0, [pc, #44]    ; 0xC005_0F0F
    (0x00B8, 0xE582_0024), // str r0, [r2, #0x24]  ; AUDOUT 44.1 kHz
    (0x00BC, 0xE282_4C17), // add r4, r2, #0x1700
    (0x00C0, 0xE3A0_0001), // mov r0, #1
    (0x00C4, 0xE584_00FC), // str r0, [r4, #0xFC]  ; DSPPGW = 1
    (0x00C8, 0xEAFF_FFFE), // b .
    (0x00CC, 0x0330_0000),
    (0x00D0, 0x0340_0000),
    (0x00D4, 0x0000_0400),
    (0x00D8, 0x2000_2000),
    (0x00DC, 0x4000_4000),
    (0x00E0, 0x0300_0100),
    (0x00E4, 0x0001_0001),
    (0x00E8, 0xC005_0F0F),
    // Packed DSPP program at 0x0300_0100:
    // EI0 -> I[0x100] -> DAC L/R + quick-out 0x300 + EO0 + DSPPINT(0x055A) + SLEEP
    (0x0100, 0x9900_80F0),
    (0x0104, 0x9BFE_8100),
    (0x0108, 0x9BFF_8100),
    (0x010C, 0x9B00_8100),
    (0x0110, 0x9BF0_8100),
    (0x0114, 0x9BEE_C55A),
    (0x0118, 0x8380_8380),
];

#[derive(Default)]
pub(super) struct PcmCollector {
    pub(super) first: Option<u64>,
    next: u64,
    pub(super) frames: Vec<[i16; 2]>,
}

impl AudioSink for PcmCollector {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, AUDIO_RATE);
        if self.first.is_none() {
            self.first = Some(batch.first);
            self.next = batch.first;
        }
        assert_eq!(batch.first, self.next, "non-contiguous AUD1 PCM batch");
        self.frames.extend_from_slice(batch.frames);
        self.next += batch.frames.len() as u64;
    }
}

impl PcmCollector {
    pub(super) fn aud1(&self) -> u64 {
        audio_digest(self.first.unwrap_or(0), &self.frames).unwrap()
    }
}

#[derive(Default)]
pub(super) struct AudioDmaTrace {
    reads: usize,
    writes: usize,
    probe_writes: Vec<(u32, u32)>,
}

impl Observer for AudioDmaTrace {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, _: u16, event: &Apply) {
        if event.source == BusSourceId::Master(AUDIO_DMA_MASTER_ID) {
            if event.class == Class::Change {
                self.writes += 1;
            } else {
                self.reads += 1;
            }
        }
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::After {
            master: AUDIO_DMA_MASTER_ID,
            addr,
            kind: CycleKind::Write,
            data,
            ..
        } = *event
        {
            self.probe_writes.push((addr, data));
        }
        Flow::Continue
    }
}

impl Rewind for AudioDmaTrace {
    type Mark = (usize, usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.reads, self.writes, self.probe_writes.len())
    }

    fn rewind(&mut self, &(reads, writes, probes): &Self::Mark) {
        self.reads = reads;
        self.writes = writes;
        self.probe_writes.truncate(probes);
    }
}

fn run_audio_to(sys: &mut System<Tdo>, edge: u64, sink: &mut PcmCollector) {
    let mut slot = sys.slot();
    let target = Time::tdo(edge);
    assert_eq!(
        sys.tdo_run_until_audio(&mut Play, target, &mut slot, sink),
        RunOutcome::Reached(target)
    );
}

pub(super) fn load_dspp_program(sys: &mut System<Tdo>, words: &[u16]) {
    for (idx, &word) in words.iter().enumerate() {
        let addr = u16::try_from(idx).unwrap();
        tamper(sys, |m| m.bus.dspp.write_n(addr, word));
    }
    tamper(sys, |m| m.bus.sync_dspp_to_clio());
}

fn write_dram_word(sys: &mut System<Tdo>, addr: u32, word: u32) {
    assert!(tamper(sys, |m| m
        .bus
        .dram
        .write(addr as usize, &word.to_be_bytes())));
}

fn read_dram_word(sys: &System<Tdo>, addr: u32) -> u32 {
    let off = addr as usize;
    u32::from_be_bytes(sys.tdo_dram()[off..off + 4].try_into().unwrap())
}

#[test]
fn digital_output_enable_gates_dac_samples() {
    // Digital output enable gating: AUDOUT=0 emits digital silence; enabling AUDOUT emits tone.
    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, IDLE_ROM);
    load_dspp_program(&mut sys, DSPP_CONST_DAC);
    tamper(&mut sys, |m| {
        m.bus.dspp.set_running(true);
        m.bus.sync_dspp_to_clio();
    });
    let dac_p = u64::from(sys.tdo_timebase().cdda_pair());
    let mut silent = PcmCollector::default();
    run_audio_to(&mut sys, 12 * dac_p, &mut silent);
    assert!(!silent.frames.is_empty());
    assert!(silent.frames.iter().all(|&f| f == [0, 0]));
    assert_eq!(sys.tdo_dspp().peek_pcm(), [0x1000, -0x1000]);

    let _ = tamper(&mut sys, |m| m.bus.clio.write_word(0x0024, 0xC005_0F0F));
    let mut active = PcmCollector::default();
    run_audio_to(&mut sys, 28 * dac_p, &mut active);
    assert_eq!(active.frames.last(), Some(&[0x1000, -0x1000]));
    assert_eq!(sys.tdo_peek_word(0x0340_0024), 0xC005_0F0F);
    assert!(sys.tdo_clio().audout_enabled());
}

#[test]
fn sleeping_dspp_attributes_audio_dma_and_dac_without_awake_clocks() {
    use core::cell::Cell;
    use top_core::{
        ProfiledPlay,
        profile::{Hooks, Stage},
    };

    #[derive(Clone, Copy)]
    struct Audio<'a>(&'a Cell<u64>);

    impl Hooks for Audio<'_> {
        type Guard = ();
        fn scope(self, stage: Stage) {
            if stage == Stage::TdoDspp {
                self.0.set(self.0.get() + 1);
            }
        }
        fn work(self, stage: Stage, count: u64) {
            if stage == Stage::TdoDspp {
                assert_eq!(count, 0);
            }
        }
    }

    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, IDLE_ROM);
    load_dspp_program(&mut sys, DSPP_CONST_DAC);
    tamper(&mut sys, |m| {
        let _ = m.bus.clio.write_word(0x0024, 0xC005_0F0F);
        m.bus.dspp.set_audlock(true);
        m.bus.dspp.set_running(true);
        m.bus.sync_dspp_to_clio();
    });
    let clock = u64::from(sys.tdo_timebase().dspp());
    let dac = u64::from(sys.tdo_timebase().cdda_pair());
    run_to(&mut sys, 8 * clock);
    assert!(sys.tdo_dspp().peek_pipeline().sleeping());
    write_dram_word(&mut sys, 0x0400, 0x4321_8765);
    tamper(&mut sys, |m| {
        m.bus.madam.write_word(0x0400, 0x0400);
        m.bus.madam.write_word(0x0404, 0);
        assert!(m.bus.madam.grant_audio_dma(0, 1, dac - 1));
    });

    // The first cut includes just the DMA beat. The next includes the DAC
    // edge that wakes the DSPP, before its next instruction.
    let mut slot = sys.slot();
    for edge in [dac, dac + 1] {
        let visits = Cell::new(0);
        let target = Time::tdo(edge);
        assert_eq!(
            sys.run_until(&mut ProfiledPlay(Audio(&visits)), target, &mut slot),
            RunOutcome::Reached(target)
        );
        assert_eq!(visits.get(), 1, "cut {edge}");
    }
    assert_eq!(sys.tdo_dspp().peek_ei_head(0), Some(0x4321));
    assert!(!sys.tdo_dspp().peek_pipeline().sleeping());
}

/// The boot word of the retail ROMs runs 44,100 DSPP frames per second.
#[test]
fn the_retail_boot_word_runs_the_dspp_at_44100_frames_per_second() {
    const COUNT_FRAMES: &[u16] = &[
        0x9BEB, 0xF000, // audlock on
        0x4620, 0x8900, 0xC001, // i[0] += 1
        0x8380, 0x8000, // sleep
    ];
    for profile in [TdoProfile::Fz1Usa, TdoProfile::Fz10EuropeAnvil] {
        let mut sys = boot_synthetic(profile, IDLE_ROM);
        load_dspp_program(&mut sys, COUNT_FRAMES);
        tamper(&mut sys, |m| {
            let _ = m.bus.clio.write_word(0x0024, 0xC005_0F0F);
            m.bus.dspp.set_running(true);
            m.bus.sync_dspp_to_clio();
        });
        let mut pcm = PcmCollector::default();
        let period = u64::from(sys.tdo_timebase().cdda_pair());
        let hundredth = sys.tdo_timebase().ticks_per_second() / 100;
        let start = 4 * period + period / 2;
        run_audio_to(&mut sys, start, &mut pcm);
        let before = sys.tdo_dspp().peek_i(0).unwrap();
        run_audio_to(&mut sys, start + hundredth, &mut pcm);
        let after = sys.tdo_dspp().peek_i(0).unwrap();
        assert_eq!(after - before, 441, "{profile:?}");
    }
}

#[test]
fn looping_stereo_dma_reuses_gain_and_delivers_contiguous_pcm_in_both_profiles() {
    use super::{TdoAudioState, TdoExecutionProfile, video_tests::build_rom};

    // One big-endian stereo pair per AUDWS. Multiply the first EI0 word
    // by 0.5 and reuse MULT1 for the second word, writing both DACs.
    const STEREO: &[u16] = &[
        0x8280, 0x7c00, 0xe800, 0x80f0, 0x83fe, 0x8290, 0x5c00, 0x80f0, 0x83ff, 0x8380,
    ];
    // Two opposite, unequal triangles. The loop crosses zero, the FIFO
    // wraps every four pairs and the last DMA burst crosses the loop end.
    fn pair(index: u64) -> [i16; 2] {
        let step = i16::try_from(index % 32).unwrap();
        let level = (8 - (step - 16).abs()) * 1024;
        [level, -level / 2]
    }

    for execution in [TdoExecutionProfile::Exact, TdoExecutionProfile::Play] {
        let config = TdoConfig {
            execution,
            ..TdoConfig::stock(TdoProfile::Fz1Usa)
        };
        let firmware = TdoFirmware::synthetic(build_rom(IDLE_ROM), None).unwrap();
        let mut sys = System::<Tdo>::tdo_power_on(config, firmware, INSTANCE).unwrap();
        let tb = sys.tdo_timebase();
        let dac = u64::from(tb.cdda_pair());
        let output = u64::from(tb.output_pair());
        load_dspp_program(&mut sys, STEREO);
        for i in 0..32_u32 {
            let [left, right] = pair(u64::from(i));
            let [a, b] = (left * 2).to_be_bytes();
            let [c, d] = (right * 2).to_be_bytes();
            write_dram_word(&mut sys, 0x400 + 4 * i, u32::from_be_bytes([a, b, c, d]));
        }
        tamper(&mut sys, |m| {
            for base in [0x0400, 0x0408] {
                m.bus.madam.write_word(base, 0x400);
                m.bus.madam.write_word(base + 4, 32 * 4 - 4);
            }
            let _ = m.bus.clio.write_word(0x0304, 1);
            let _ = m.bus.clio.write_word(0x0024, 0xC005_0F0F);
            m.bus.dspp.set_audlock(true);
            m.bus.sync_dspp_to_clio();
        });
        let mut pcm = PcmCollector::default();
        // Let DMA prime the FIFO before starting the instrument.
        run_audio_to(&mut sys, 128 * u64::from(tb.dspp()), &mut pcm);
        assert_eq!(sys.tdo_dspp().peek_ei_status(0), Some(6));
        tamper(&mut sys, |m| {
            m.bus.dspp.set_running(true);
            m.bus.sync_dspp_to_clio();
        });
        // Split across a common edge, then run through two field ends
        // to a turn boundary exactly 40 ms from power-on.
        let edge = 147 * dac;
        for cut in [edge - 1, edge, edge + 1, tb.ticks_per_second() / 25] {
            run_audio_to(&mut sys, cut, &mut pcm);
        }
        assert_eq!(sys.tdo_dspp().fifo_errors(), 0);
        assert_eq!(sys.tdo_clio().dspp_gw() & (1 << 4), 0);
        assert_eq!(pcm.first, Some(0));
        assert_eq!(pcm.frames.len(), 1920);
        // Feed the ideal DAC sequence directly to the filter. At ties
        // shift first, independently of the scheduler's output-first order.
        let mut reference = TdoAudioState::power_on(tb);
        for (index, &actual) in (0_u64..).zip(&pcm.frames) {
            let at = index * output;
            while reference.next_dac_tick <= at {
                let tick = reference.next_dac_tick;
                reference.push_dac_sample(tick, dac, pair(tick / dac - 1));
            }
            assert_eq!(
                actual,
                reference.emit_sample(at),
                "{execution:?} PCM {index}"
            );
        }
    }
}

#[test]
fn end_to_end_arm_dspp_ei_eo_dma_and_48khz_aud1_pcm() {
    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, ROM_END_TO_END_AUDIO);
    let dac_p = u64::from(sys.tdo_timebase().cdda_pair());
    let end = 22 * dac_p;
    let mut pcm = PcmCollector::default();
    run_audio_to(&mut sys, end, &mut pcm);

    assert_ne!(sys.tdo_clio().int0_pending_effective() & (1 << 11), 0);
    assert_ne!(sys.tdo_clio().int0_pending_effective() & (1 << 12), 0);
    assert_eq!(sys.tdo_peek_word(0x0340_3FB8), 0x055A);
    assert_ne!(sys.tdo_peek_word(0x0340_3C00), 0);
    assert_eq!(read_dram_word(&sys, 0x0600), 0x2000_2000);
    assert_eq!(read_dram_word(&sys, 0x0604), 0x2000_2000);
    assert_eq!(read_dram_word(&sys, 0x0608), 0x2000_2000);
    assert_eq!(sys.tdo_madam().peek_word(0x0504), COLD_PBUS_LEN);

    let expected_len =
        usize::try_from(end.div_ceil(u64::from(sys.tdo_timebase().output_pair()))).unwrap();
    assert_eq!(pcm.frames.len(), expected_len);
    assert!(pcm.frames.iter().any(|&[l, r]| l > 0x1800 && r > 0x1800));
    assert!(pcm.frames.iter().any(|&[l, r]| l > 0x3000 && r > 0x3000));

    let mut obs_sys = boot_synthetic(TdoProfile::Fz1Usa, ROM_END_TO_END_AUDIO);
    let mut trace = Inspect::trace(AudioDmaTrace::default(), TableKind::Exact);
    let mut obs_pcm = PcmCollector::default();
    let mut slot = obs_sys.slot();
    assert_eq!(
        obs_sys.tdo_run_until_audio(&mut trace, Time::tdo(end), &mut slot, &mut obs_pcm),
        RunOutcome::Reached(Time::tdo(end))
    );
    assert!(trace.obs.reads >= 6);
    assert_eq!(trace.obs.writes, 3);
    assert_eq!(
        trace.obs.probe_writes,
        [
            (0x0600, 0x2000_2000),
            (0x0604, 0x2000_2000),
            (0x0608, 0x2000_2000)
        ]
    );
    assert_eq!(obs_pcm.aud1(), pcm.aud1());
    assert_eq!(
        xxh64(0, &positional_bytes(&obs_sys)),
        xxh64(0, &positional_bytes(&sys))
    );
}

#[test]
fn a_debugger_sees_every_audio_dma_write_to_ram() {
    use super::debug::{RamWriter, checked_ram_writes};

    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, ROM_END_TO_END_AUDIO);
    let end = 22 * u64::from(sys.tdo_timebase().cdda_pair());
    let writes = checked_ram_writes(&mut sys, Time::tdo(end));
    let audio: Vec<_> = writes
        .iter()
        .filter(|write| write.writer == RamWriter::AudioDma)
        .map(|write| (write.offset, u32::from_be_bytes(write.bytes)))
        .collect();
    assert_eq!(
        audio,
        [
            (0x0600, 0x2000_2000),
            (0x0604, 0x2000_2000),
            (0x0608, 0x2000_2000)
        ]
    );
}

#[test]
fn dspp_underflow_overflow_overrun_flush_dmanfw_and_ei_modes() {
    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, IDLE_ROM);
    load_dspp_program(&mut sys, DSPP_EI_POP_DAC);
    tamper(&mut sys, |m| {
        m.bus.dspp.write_ei(0x70, 0x1357);
        m.bus.dspp.set_running(true);
        m.bus.sync_dspp_to_clio();
    });
    let dspp_p = u64::from(sys.tdo_timebase().dspp());
    run_to(&mut sys, 12 * dspp_p);
    assert_eq!(sys.tdo_peek_word(0x0340_3C00), 0x1357);
    assert_ne!(sys.tdo_clio().badbits() & 1, 0);
    assert_ne!(sys.tdo_clio().int1_pending_effective() & (1 << 9), 0);
    assert_eq!(sys.tdo_peek_word(0x0340_0380) & 0x10, 0x10);
    tamper(&mut sys, |m| {
        let _ = m.bus.clio.write_word(0x0300, 1);
        m.bus.dspp.reset_ei(0);
        m.bus.sync_dspp_to_clio();
    });
    assert_eq!(sys.tdo_clio().badbits() & 1, 0);

    // EO FLUSH (0x3FD) drains 2 samples (< 6 watermark) and raises DDRINT0.
    let mut eo_sys = boot_synthetic(TdoProfile::Fz1Usa, IDLE_ROM);
    load_dspp_program(&mut eo_sys, DSPP_EO_FLUSH);
    write_dram_word(&mut eo_sys, 0x0700, 0);
    tamper(&mut eo_sys, |m| {
        m.bus.madam.write_word(0x0500, 0x0700);
        m.bus.madam.write_word(0x0504, 0);
        let _ = m.bus.clio.write_word(0x0304, 1 << 16);
        m.bus.dspp.set_running(true);
        m.bus.sync_dspp_to_clio();
    });
    run_to(&mut eo_sys, 40 * dspp_p);
    assert_eq!(read_dram_word(&eo_sys, 0x0700), 0x0333_0444);
    assert_ne!(eo_sys.tdo_clio().int0_pending_effective() & (1 << 12), 0);

    // Frame overrun sets DSPPGW bit 4 (Error) and hard-restarts PC to 0.
    let mut ovr = boot_synthetic(TdoProfile::Fz1Usa, IDLE_ROM);
    load_dspp_program(&mut ovr, DSPP_OVERRUN);
    tamper(&mut ovr, |m| {
        m.bus.dspp.set_reload(6);
        m.bus.dspp.reset(false);
        m.bus.dspp.set_running(true);
        m.bus.sync_dspp_to_clio();
    });
    run_to(&mut ovr, 12 * dspp_p);
    assert_ne!(ovr.tdo_clio().dspp_gw() & (1 << 4), 0);

    // DMANFW: enabling EI 1 with negative CurLen latches BADBITS[21], ch=1, disables EI 1.
    let mut nfw = boot_synthetic(TdoProfile::Fz1Usa, IDLE_ROM);
    tamper(&mut nfw, |m| {
        m.bus.madam.write_word(0x0414, COLD_PBUS_LEN);
        let _ = m.bus.clio.write_word(0x0304, 1 << 1);
    });
    run_to(&mut nfw, 60 * dspp_p);
    let bad = nfw.tdo_clio().badbits();
    assert_ne!(bad & (1 << 21), 0);
    assert_eq!((bad >> 22) & 0x1F, 1);
    assert_eq!((bad >> 27) & 1, 0);
    assert_eq!(nfw.tdo_clio().audio_dma_enables() & (1 << 1), 0);
    assert_ne!(nfw.tdo_clio().int1_pending_effective() & (1 << 8), 0);

    // EI mode=0 (EOD + empty FIFO): DRDINT0 holds off until DSPP drains the last sample.
    let mut m0 = boot_synthetic(TdoProfile::Fz1Usa, IDLE_ROM);
    load_dspp_program(&mut m0, DSPP_EI_POP_DAC);
    write_dram_word(&mut m0, 0x0500, 0x1111_2222);
    tamper(&mut m0, |m| {
        m.bus.madam.write_word(0x0400, 0x0500);
        m.bus.madam.write_word(0x0404, 0);
        let _ = m.bus.clio.write_word(0x0304, 1);
    });
    run_to(&mut m0, 50 * dspp_p);
    assert_eq!(m0.tdo_clio().int0_pending_effective() & (1 << 16), 0);
    assert_eq!(m0.tdo_dspp().peek_ei_status(0).unwrap() & 0x2F, 0x22);
    tamper(&mut m0, |m| {
        m.bus.dspp.set_reload(12);
        m.bus.dspp.reset(false);
        m.bus.dspp.set_running(true);
        m.bus.sync_dspp_to_clio();
    });
    run_to(&mut m0, 90 * dspp_p);
    assert_ne!(m0.tdo_clio().int0_pending_effective() & (1 << 16), 0);
}

#[test]
fn adr0026_ei_dma_beat_vs_dspp_pop_and_head_promotion_ties() {
    for delta in [-1i64, 0, 1] {
        let mut sys = boot_synthetic(TdoProfile::Fz1Usa, IDLE_ROM);
        let dspp_p = u64::from(sys.tdo_timebase().dspp());
        let tie = 2 * dspp_p;
        load_dspp_program(&mut sys, DSPP_EI_POP_DAC);
        write_dram_word(&mut sys, 0x0400, 0x3456_789A);
        tamper(&mut sys, |m| {
            m.bus.dspp.write_ei(0x70, 0x0AAA);
            m.bus.dspp.set_running(true);
            m.bus.madam.write_word(0x0400, 0x0400);
            m.bus.madam.write_word(0x0404, 0);
        });
        let effect = tie.checked_add_signed(delta).unwrap();
        tamper(&mut sys, |m| {
            assert!(m.bus.madam.grant_audio_dma(0, 1, effect));
            m.bus.sync_dspp_to_clio();
        });

        run_to(&mut sys, tie + 1);
        let status = sys.tdo_dspp().peek_ei_status(0).unwrap();
        match delta.cmp(&0) {
            core::cmp::Ordering::Less => {
                assert_eq!(status & 0x1F, 1);
                assert_eq!(sys.tdo_dspp().peek_ei_head(0), Some(0x3456));
                run_to(&mut sys, 3 * dspp_p + 1);
                assert_eq!(sys.tdo_dspp().peek_ei_head(0), Some(0x789A));
            }
            core::cmp::Ordering::Equal => {
                assert_eq!(status & 0x1F, 0x12);
                assert_eq!(sys.tdo_dspp().peek_ei_head(0), Some(0x3456));
                run_to(&mut sys, 10 * dspp_p);
                assert_eq!(sys.tdo_peek_word(0x0340_3C00), 0x0AAA);
            }
            core::cmp::Ordering::Greater => {
                assert_eq!(status & 0x1F, 0x10);
                run_to(&mut sys, tie + 2);
                assert_eq!(sys.tdo_dspp().peek_ei_status(0).unwrap() & 0x1F, 0x12);
                assert_eq!(
                    sys.tdo_madam().state().audio_gap_until(),
                    effect + AUDIO_INTER_BURST_B_TICKS * dspp_p
                );
            }
        }
    }
}

#[test]
fn adr0026_eo_dma_beat_vs_full_fifo_push_and_restart_ties() {
    for delta in [-1i64, 0, 1] {
        let mut sys = boot_synthetic(TdoProfile::Fz1Usa, IDLE_ROM);
        let dspp_p = u64::from(sys.tdo_timebase().dspp());
        let tie = 3 * dspp_p;
        for i in 0u16..8 {
            tamper(&mut sys, |m| {
                m.bus.dspp.write_n(0, 0x9BF0);
                m.bus.dspp.write_n(1, 0xC000 | (i + 1));
                m.bus.dspp.write_n(2, 0x8380);
                m.bus.dspp.reset(false);
                m.bus.dspp.set_running(true);
            });
            for _ in 0..4 {
                let _ = tamper(&mut sys, |m| m.bus.dspp.tick(false));
            }
        }
        assert_eq!(sys.tdo_dspp().peek_eo_status(0).unwrap() & 0x1F, 8);
        load_dspp_program(&mut sys, DSPP_EO_PUSH);
        tamper(&mut sys, |m| {
            m.bus.dspp.reset(false);
            m.bus.dspp.set_running(true);
            m.bus.madam.write_word(0x0500, 0x0600);
            m.bus.madam.write_word(0x0504, 0);
        });
        let effect = tie.checked_add_signed(delta).unwrap();
        tamper(&mut sys, |m| {
            assert!(m.bus.madam.grant_audio_dma(16, 1, effect));
            m.bus.sync_dspp_to_clio();
        });

        run_to(&mut sys, tie + 1);
        let status = sys.tdo_dspp().peek_eo_status(0).unwrap();
        match delta.cmp(&0) {
            core::cmp::Ordering::Less => {
                assert_eq!(status & 0x1F, 7);
                assert_eq!(read_dram_word(&sys, 0x0600), 0x0001_0002);
            }
            core::cmp::Ordering::Equal => {
                assert_eq!(status & 0x1F, 0x16);
                assert_eq!(read_dram_word(&sys, 0x0600), 0x0001_0002);
            }
            core::cmp::Ordering::Greater => {
                assert_eq!(status & 0x1F, 0x18);
                run_to(&mut sys, tie + 2);
                assert_eq!(sys.tdo_dspp().peek_eo_status(0).unwrap() & 0x1F, 0x16);
            }
        }
    }

    for audlock in [true, false] {
        for delta in [-1i64, 0, 1] {
            let mut sys = boot_synthetic(TdoProfile::Fz1Usa, IDLE_ROM);
            let dspp_p = u64::from(sys.tdo_timebase().dspp());
            let dac_p = u64::from(sys.tdo_timebase().cdda_pair());
            load_dspp_program(&mut sys, DSPP_CONST_DAC);
            tamper(&mut sys, |m| {
                let _ = m.bus.clio.write_word(0x0024, 0xC005_0F0F);
                m.bus.dspp.set_audlock(audlock);
            });
            if !audlock {
                tamper(&mut sys, |m| {
                    m.bus.dspp.set_reload(40);
                    m.bus.dspp.reset(false);
                });
            }
            tamper(&mut sys, |m| {
                m.bus.dspp.set_running(true);
                m.bus.sync_dspp_to_clio();
            });

            let restart_tick = if audlock { dac_p } else { 44 * dspp_p };
            run_to(&mut sys, 8 * dspp_p);
            assert!(sys.tdo_dspp().peek_pipeline().sleeping());
            write_dram_word(&mut sys, 0x0400, 0x4321_8765);
            tamper(&mut sys, |m| {
                m.bus.madam.write_word(0x0400, 0x0400);
                m.bus.madam.write_word(0x0404, 0);
            });
            let effect = restart_tick.checked_add_signed(delta).unwrap();
            assert!(tamper(&mut sys, |m| m
                .bus
                .madam
                .grant_audio_dma(0, 1, effect)));

            run_to(&mut sys, restart_tick + 1);
            assert_eq!(sys.tdo_dspp().peek_pcm(), [0x1000, -0x1000]);
            assert!(!sys.tdo_dspp().peek_pipeline().sleeping());
            let expected_count = if delta <= 0 { 2 } else { 0 };
            assert_eq!(
                sys.tdo_dspp().peek_ei_status(0).unwrap() & 0x0F,
                expected_count
            );
            if delta > 0 {
                run_to(&mut sys, restart_tick + 2);
                assert_eq!(sys.tdo_dspp().peek_ei_status(0).unwrap() & 0x0F, 2);
            }
        }
    }
}

#[test]
fn madam_arbitration_pbus_beats_audio_and_ascending_channel_gap() {
    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, IDLE_ROM);
    let bus_p = u64::from(sys.tdo_timebase().dspp());
    run_to(&mut sys, 1);
    let slot_at = sys.machine().bus.board.in_flight_end;

    tamper(&mut sys, |m| {
        m.bus.madam.write_word(0x0570, 0x0100);
        m.bus.madam.write_word(0x0574, 0);
        m.bus.madam.write_word(0x0578, 0x0200);
        m.bus.madam.write_word(0x0008, mctl::PBUS_DMA);
        m.bus.madam.write_word(0x0400, 0x0400);
        m.bus.madam.write_word(0x0404, 0);
        m.bus.madam.write_word(0x0420, 0x0500);
        m.bus.madam.write_word(0x0424, 0);
        let _ = m.bus.clio.write_word(0x0304, (1 << 2) | 1);
    });

    run_to(&mut sys, slot_at + 1);
    assert_eq!(
        sys.tdo_madam().state().pbus_effect(),
        Some(slot_at + 2 * bus_p)
    );
    assert_eq!(sys.tdo_madam().state().audio_effect(), None);

    let audio0_grant = slot_at + 2 * bus_p;
    run_to(&mut sys, audio0_grant + 1);
    assert_eq!(sys.tdo_madam().state().audio_channel(), 0);
    assert_eq!(
        sys.tdo_madam().state().audio_effect(),
        Some(audio0_grant + 2 * bus_p)
    );

    let audio0_end = audio0_grant + 2 * bus_p;
    let gap_end = audio0_end + AUDIO_INTER_BURST_B_TICKS * bus_p;
    run_to(&mut sys, gap_end);
    assert_eq!(sys.tdo_dspp().peek_ei_status(2).unwrap() & 0x0F, 0);
    assert_eq!(sys.tdo_madam().state().audio_effect(), None);
    run_to(&mut sys, gap_end + 60 * bus_p);
    assert_eq!(sys.tdo_dspp().peek_ei_status(2).unwrap() & 0x0F, 2);
}

#[test]
fn mid_frame_and_mid_dma_round_trips_preserve_aud1_digest() {
    let mut straight = boot_synthetic(TdoProfile::Fz1Usa, ROM_END_TO_END_AUDIO);
    let tb = straight.tdo_timebase();
    let dac_p = u64::from(tb.cdda_pair());
    let dspp_p = u64::from(tb.dspp());
    let end = 18 * dac_p + 123_456;
    let mut straight_pcm = PcmCollector::default();
    run_audio_to(&mut straight, end, &mut straight_pcm);
    let expected_aud1 = straight_pcm.aud1();
    let expected_pos = xxh64(0, &positional_bytes(&straight));

    let mut probe = boot_synthetic(TdoProfile::Fz1Usa, ROM_END_TO_END_AUDIO);
    let mid_dma_cut = (1..=4000u64)
        .find_map(|step| {
            let at = step * dspp_p;
            run_to(&mut probe, at);
            probe.tdo_madam().state().audio_effect().map(|_| at)
        })
        .expect("observed active MADAM audio DMA grant during end-to-end run");
    let mid_frame_cut = 11 * dac_p + 37 * dspp_p + 19;

    for cut in [mid_dma_cut, mid_frame_cut] {
        let mut split = boot_synthetic(TdoProfile::Fz1Usa, ROM_END_TO_END_AUDIO);
        let mut prefix_pcm = PcmCollector::default();
        run_audio_to(&mut split, cut, &mut prefix_pcm);

        let mut slot = split.slot();
        split.save(&mut slot).unwrap();
        let pos_wire = positional_bytes(&split);
        let file_wire = file_bytes(&split);

        let mut slot_pcm = PcmCollector {
            first: prefix_pcm.first,
            next: prefix_pcm.next,
            frames: prefix_pcm.frames.clone(),
        };
        run_audio_to(&mut split, cut + 200_000, &mut PcmCollector::default());
        split.load(&mut slot).unwrap();
        run_audio_to(&mut split, end, &mut slot_pcm);
        assert_eq!(slot_pcm.aud1(), expected_aud1);
        assert_eq!(xxh64(0, &positional_bytes(&split)), expected_pos);

        let mut from_pos = boot_synthetic(TdoProfile::Fz1Usa, ROM_END_TO_END_AUDIO);
        let mut scratch = from_pos.state_scratch();
        from_pos
            .tdo_load_positional(&pos_wire, &mut scratch)
            .unwrap();
        let mut pos_pcm = PcmCollector {
            first: prefix_pcm.first,
            next: prefix_pcm.next,
            frames: prefix_pcm.frames.clone(),
        };
        run_audio_to(&mut from_pos, end, &mut pos_pcm);
        assert_eq!(pos_pcm.aud1(), expected_aud1);
        assert_eq!(xxh64(0, &positional_bytes(&from_pos)), expected_pos);

        let mut from_file = boot_synthetic(TdoProfile::Fz1Usa, ROM_END_TO_END_AUDIO);
        let mut tools = from_file.tdo_file_tools().unwrap();
        from_file.tdo_load_file(&file_wire, &mut tools).unwrap();
        let mut file_pcm = PcmCollector {
            first: prefix_pcm.first,
            next: prefix_pcm.next,
            frames: prefix_pcm.frames,
        };
        run_audio_to(&mut from_file, end, &mut file_pcm);
        assert_eq!(file_pcm.aud1(), expected_aud1);
        assert_eq!(xxh64(0, &positional_bytes(&from_file)), expected_pos);
    }
}

#[test]
fn malformed_audio_state_rejected_without_mutating_live_machine() {
    let mut live = boot_synthetic(TdoProfile::Fz1Usa, ROM_END_TO_END_AUDIO);
    let tb = live.tdo_timebase();
    let mid_cut = 11 * u64::from(tb.cdda_pair()) + 37 * u64::from(tb.dspp()) + 19;
    run_to(&mut live, mid_cut);
    let before = xxh64(0, &positional_bytes(&live));

    let mutations: [fn(&mut TdoMachine); 5] = [
        |m| m.bus.audio.phase_num = RESAMPLER_DEN,
        |m| m.bus.audio.held = [1, 2],
        |m| m.bus.audio.last_dac_tick = m.bus.audio.next_dac_tick,
        |m| m.bus.audio.output_index = 0,
        |m| m.bus.audio.dspp_next_tick = u64::MAX,
    ];
    for mutate in mutations {
        let mut broken = boot_synthetic(TdoProfile::Fz1Usa, ROM_END_TO_END_AUDIO);
        run_to(&mut broken, mid_cut);
        tamper(&mut broken, mutate);
        let mut slot = broken.slot();
        broken.save(&mut slot).unwrap();
        let pos = positional_bytes(&broken);
        let file = file_bytes(&broken);

        assert_eq!(live.load(&mut slot), Err(StateError::InvalidScalar));
        let mut scratch = live.state_scratch();
        assert_eq!(
            live.tdo_load_positional(&pos, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        let mut tools = live.tdo_file_tools().unwrap();
        assert!(live.tdo_load_file(&file, &mut tools).is_err());
        assert_eq!(xxh64(0, &positional_bytes(&live)), before);
    }
}

#[test]
#[ignore = "needs local panafz1.bin via TOP_3DO_FZ1_BIOS"]
fn fz1_usa_stock_bios_boot_sound_aud1_smoke() {
    extern crate std;
    use sha1::{Digest as _, Sha1};
    use sha2::Sha256;

    const EXPECTED_SHA1: &str = "34bf189111295f74d7b7dfc1f304d98b8d36325a";
    const EXPECTED_SHA256: &str =
        "41b5b8e7c44e55eaf5cfd4f2a58df42f4a1bbc776723368fb25bf118dd631b1b";

    let path =
        std::env::var("TOP_3DO_FZ1_BIOS").expect("set TOP_3DO_FZ1_BIOS to local panafz1.bin path");
    let raw = std::fs::read(&path).expect("read local panafz1.bin");
    assert_eq!(raw.len(), ROM_LEN);
    assert_eq!(hex_lower(&Sha1::digest(&raw)), EXPECTED_SHA1);
    assert_eq!(hex_lower(&Sha256::digest(&raw)), EXPECTED_SHA256);

    let firmware =
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, raw.clone().into_boxed_slice(), None)
            .expect("stock FZ-1 USA firmware admission");
    let mut sys =
        System::<Tdo>::tdo_power_on(TdoConfig::stock(TdoProfile::Fz1Usa), firmware, INSTANCE)
            .expect("power on FZ-1 USA");

    let ticks_per_sec = sys.tdo_timebase().ticks_per_second();
    let slice = ticks_per_sec / 20;
    let budget = 5 * ticks_per_sec;
    let mut now = 0u64;
    let mut pcm = PcmCollector::default();
    while now < budget {
        now += slice;
        run_audio_to(&mut sys, now, &mut pcm);
    }
    let expected_frames =
        usize::try_from(budget / u64::from(sys.tdo_timebase().output_pair())).unwrap();
    assert_eq!(pcm.frames.len(), expected_frames);
    let digest = pcm.aud1();
    std::eprintln!(
        "Milestone B FZ-1 USA BIOS boot sound AUD1 digest (5.0 s, {} frames @ 48 kHz): 0x{digest:016x}",
        pcm.frames.len()
    );

    let saved = file_bytes(&sys);
    let mut restored = System::<Tdo>::tdo_power_on(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, raw.into_boxed_slice(), None).unwrap(),
        INSTANCE,
    )
    .unwrap();
    let mut tools = restored.tdo_file_tools().unwrap();
    restored.tdo_load_file(&saved, &mut tools).unwrap();

    let next_target = now + slice;
    let mut tail_a = PcmCollector::default();
    let mut tail_b = PcmCollector::default();
    run_audio_to(&mut sys, next_target, &mut tail_a);
    run_audio_to(&mut restored, next_target, &mut tail_b);
    assert_eq!(tail_a.aud1(), tail_b.aud1());
}

fn hex_lower(bytes: &[u8]) -> alloc::string::String {
    use core::fmt::Write as _;
    let mut out = alloc::string::String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[test]
fn post_msysbits_write_and_audio_dma_commit_ties() {
    // ldr r1, [pc, #8]; mov r0, #0x22; str r0, [r1]; b .
    const BIOS: &[(u32, u32)] = &[
        (0, 0xE59F_1008),
        (4, 0xE3A0_0022),
        (8, 0xE581_0000),
        (12, 0xEAFF_FFFE),
        (16, 0x0330_0004),
    ];
    for delta in [-1, 0, 1] {
        let mut sys = boot_synthetic(TdoProfile::Fz1Usa, BIOS);
        let period = u64::from(sys.tdo_timebase().dspp());
        let effect = (1..=300)
            .find_map(|step| {
                run_to(&mut sys, step * period);
                let board = &sys.machine().bus.board;
                (board.in_flight_active && board.in_flight_addr == 0x0330_0004)
                    .then_some(board.in_flight_effect)
            })
            .expect("granted MSYSBits store");

        tamper(&mut sys, |m| {
            let bus = &mut m.bus;
            assert!(bus.dram.write(0x0010_0100, &0x1111_2222_u32.to_be_bytes()));
            assert!(bus.vram.write(0x0100, &0x3333_4444_u32.to_be_bytes()));
            bus.madam.write_word(0x0400, 0x0010_0100);
            bus.madam.write_word(0x0404, 0);
        });
        let transfer = effect.checked_add_signed(delta).unwrap();
        assert!(transfer >= sys.cut().edge);
        assert!(tamper(&mut sys, |m| m
            .bus
            .madam
            .grant_audio_dma(0, 1, transfer)));
        run_to(&mut sys, effect + 2);

        // At the tie the DMA reads the old DRAM target, before the CPU strobe
        // changes the same address to a VRAM target. The overlay stays active.
        assert_eq!(
            sys.tdo_dspp().peek_ei_head(0),
            Some(if delta <= 0 { 0x1111 } else { 0x3333 })
        );
        assert_eq!(sys.tdo_madam().peek_word(4), 0x22);
        assert!(sys.tdo_overlay_active());
    }
}
