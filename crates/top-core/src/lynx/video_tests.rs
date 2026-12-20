// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_6502::{Proposal, Timing};
use top_bus::{
    Apply, Event, Flow, Observer, ProbeEvent,
    av::{AudioSink, FrameSink, PcmBatch, PixelCode, SourceId, Span},
};
use top_mikey::Mikey;
use top_state::file::Error;
use top_time::Time;

use super::{
    LYNX_HEIGHT, LYNX_PIXEL_BLANK, LYNX_PIXEL_PERIOD, LYNX_WIDTH, Lynx, LynxBoot, LynxConfig,
    LynxModel, LynxRetain, LynxVideoArena, board::MainCpu, lynx_gbr_pixel,
};
use crate::{Inspect, Rewind, RuleMatch, RunOutcome, System, TableKind};

const IDLE: &[u8] = &[0x4c, 0x00, 0xfe];

fn boot(model: LynxModel, seed: u64, code: &[u8]) -> System<Lynx> {
    let mut rom = [0xea; 512];
    rom[..code.len()].copy_from_slice(code);
    rom[0x1fc..0x1fe].copy_from_slice(&0xfe00_u16.to_le_bytes());
    System::lynx_power_on(
        LynxConfig { model, seed },
        LynxBoot::synthetic(rom),
        &vec![0; 65_536],
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn fixture(model: LynxModel, code: &[u8]) -> System<Lynx> {
    let mut system = boot(model, 0x394, code);
    system.machine.sys.bus.mikey = Mikey::power_on(model.lynx_ii(), 0);
    system
}

fn positional(system: &System<Lynx>) -> Vec<u8> {
    let mut bytes = vec![0; system.lynx_positional_len()];
    system
        .lynx_encode(&mut bytes, &mut system.state_scratch())
        .unwrap();
    bytes
}

fn until_video(system: &mut System<Lynx>, edge: u64, video: &mut impl FrameSink) {
    let mut slot = system.slot();
    assert!(matches!(
        system.run_lynx_until_video(Time::lynx(edge), &mut slot, video),
        RunOutcome::Reached(_)
    ));
}

fn set_standard_palette(system: &mut System<Lynx>) {
    let mikey = &mut system.machine.sys.bus.mikey;
    for pen in 0..16u8 {
        mikey.write(0xa0 + pen, pen, false);
        mikey.write(0xb0 + pen, (pen << 4) | pen, false);
    }
}

fn setup_display(
    system: &mut System<Lynx>,
    tim0_bkup: u8,
    pbkup: u8,
    tim2_bkup: u8,
    tim2_cnt: u8,
    dispctl: u8,
    dispadr: u16,
) {
    let [lo, hi] = dispadr.to_le_bytes();
    let mikey = &mut system.machine.sys.bus.mikey;
    mikey.write(0, tim0_bkup, false);
    mikey.write(1, 0x18, false);
    mikey.write(8, tim2_bkup, false);
    mikey.write(10, tim2_cnt, false);
    mikey.write(9, 0x1f, false);
    mikey.write(0x92, dispctl, false);
    mikey.write(0x93, pbkup, false);
    mikey.write(0x94, lo, false);
    mikey.write(0x95, hi, false);
}

#[derive(Default)]
struct Trace {
    probes: Vec<ProbeEvent>,
    cycles: Vec<Event>,
    watch: Option<(u32, bool)>,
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
        let watched = match *event {
            ProbeEvent::Before { addr, .. } => self.watch == Some((addr, false)),
            ProbeEvent::After { addr, .. } => self.watch == Some((addr, true)),
            _ => false,
        };
        if watched {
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
        (self.probes.len(), self.cycles.len())
    }

    fn rewind(&mut self, &(probes, cycles): &Self::Mark) {
        self.probes.truncate(probes);
        self.cycles.truncate(cycles);
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Pcm(Vec<(u64, [i16; 2])>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.0
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
struct VideoLog(Vec<(u16, u64, u32, PixelCode)>);

impl FrameSink for VideoLog {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        for (i, &code) in codes.iter().enumerate() {
            let offset = u64::try_from(i).unwrap() * u64::from(span.period);
            self.0
                .push((span.raster, span.start + offset, span.period, code));
        }
    }
}

impl LynxRetain for VideoLog {
    type Mark = usize;

    fn mark(&self) -> usize {
        self.0.len()
    }

    fn resume(&mut self, mark: usize) {
        self.0.truncate(mark);
    }
}

fn armed(watch: Option<(u32, bool)>) -> Inspect<Trace> {
    let mut inspect = Inspect::trace(
        Trace {
            watch,
            ..Trace::default()
        },
        TableKind::Exact,
    );
    inspect.stopping = true;
    inspect
}

fn capture_av<V: LynxRetain>(
    system: &mut System<Lynx>,
    inspect: &mut Inspect<Trace>,
    edge: u64,
    video: &mut V,
    pcm: &mut Pcm,
) -> RunOutcome<()> {
    let mut recovery = system.slot();
    let mut endpoint = system.slot();
    system.run_lynx_stoppable_with_av(
        inspect,
        Time::lynx(edge),
        &mut recovery,
        &mut endpoint,
        video,
        pcm,
    )
}

fn check_video_tie(
    make: impl Fn() -> System<Lynx>,
    tick: u64,
    check: impl Fn(&System<Lynx>, &VideoLog, bool),
) {
    let mut split = make();
    let mut restore = split.slot();
    let mut cumulative = armed(None);
    let mut video = VideoLog::default();
    let mut pcm = Pcm::default();
    for cut in [tick - 1, tick, tick + 1] {
        assert!(matches!(
            capture_av(&mut split, &mut cumulative, cut, &mut video, &mut pcm),
            RunOutcome::Reached(_)
        ));
        check(&split, &video, cut > tick);

        let mut straight = make();
        let mut straight_video = VideoLog::default();
        let mut straight_pcm = Pcm::default();
        let mut recovery = straight.slot();
        assert!(matches!(
            straight.run_lynx_with_av(
                Time::lynx(cut),
                &mut recovery,
                &mut straight_video,
                &mut straight_pcm,
            ),
            RunOutcome::Reached(_)
        ));
        assert_eq!(positional(&split), positional(&straight));
        assert_eq!(video, straight_video);
        assert_eq!(pcm, straight_pcm);

        let mut single = armed(None);
        let mut one = make();
        let mut one_video = VideoLog::default();
        assert!(matches!(
            capture_av(
                &mut one,
                &mut single,
                cut,
                &mut one_video,
                &mut Pcm::default(),
            ),
            RunOutcome::Reached(_)
        ));
        assert_eq!(cumulative.obs.cycles, single.obs.cycles);
        assert_eq!(cumulative.obs.probes, single.obs.probes);
        assert_eq!(video, one_video);

        split.save(&mut restore).unwrap();
        until_video(&mut split, cut + 1, &mut ());
        split.load(&mut restore).unwrap();
        assert_eq!(positional(&split), positional(&straight));
    }
}

fn receipt(system: &System<Lynx>) -> Option<(Proposal, u64, Timing)> {
    match &system.machine.sys.cpu {
        MainCpu::I(cpu) => cpu.in_flight(),
        MainCpu::II(cpu) => cpu.in_flight(),
    }
}

fn find_access_effect(system: &mut System<Lynx>, address: u16, limit: u64) -> Option<u64> {
    let start = system.cut().edge;
    for tick in start..limit {
        until_video(system, tick + 1, &mut ());
        if let Some(effect) = receipt(system)
            .filter(|(proposal, _, _)| proposal.pin_address == address)
            .and_then(|(_, _, timing)| timing.effect)
        {
            return Some(effect);
        }
    }
    None
}

#[test]
fn lynx_tie_lcd_pixel_and_dma_burst() {
    let make = || {
        let mut s = fixture(LynxModel::LynxII, IDLE);
        for addr in 0x2000..0x2008 {
            assert!(s.machine.sys.bus.dram.set(addr, 0x12));
        }
        for addr in 0x2008..0x2010 {
            assert!(s.machine.sys.bus.dram.set(addr, 0x34));
        }
        set_standard_palette(&mut s);
        // TIM2CNT = 103 -> VBlank 2 latches 0x2000 at tick 15, Line 0 starts at 2559,
        // Pixel 0 at 3183, Pixel 1 + regular DMA burst k=0 tie at tick 3195.
        setup_display(&mut s, 158, 41, 104, 103, 0x0d, 0x2000);
        s
    };

    check_video_tie(make, 3_195, |s, log, after| {
        let lcd = s.lynx_lcd();
        assert_eq!(lcd.raster(), 0);
        assert_eq!(lcd.pixel(), if after { 2 } else { 1 });
        assert_eq!(lcd.burst_group(), u8::from(after));
        assert_eq!(lcd.dma_address(), if after { 0x2010 } else { 0x2008 });
        if after {
            assert_eq!(log.0.len(), 2);
            assert_eq!(
                log.0[0],
                (0, 3_183, LYNX_PIXEL_PERIOD, lynx_gbr_pixel(0x111))
            );
            assert_eq!(
                log.0[1],
                (0, 3_195, LYNX_PIXEL_PERIOD, lynx_gbr_pixel(0x222))
            );
            assert_eq!(lcd.pens()[16], 3);
            assert_eq!(lcd.pens()[17], 4);
            assert_eq!(s.machine.sys.bus.board.row, None);
        } else {
            assert_eq!(log.0.len(), 1);
            assert_eq!(
                log.0[0],
                (0, 3_183, LYNX_PIXEL_PERIOD, lynx_gbr_pixel(0x111))
            );
            assert_eq!(lcd.pens()[16], 0);
        }
    });
}

#[test]
fn lynx_tie_palette_write_and_lcd_pixel() {
    let build_code = |odd: bool, nops: usize| {
        // Delay into Line 0 active scan, then write GREEN1 = $05 (from $0F).
        let mut code = vec![0xa2, 95, 0xca, 0xd0, 0xfd];
        if odd {
            code.extend_from_slice(&[0x24, 0x00]); // BIT $00 (3 cycles = 15 ticks)
        }
        code.resize(code.len() + nops, 0xea); // NOP (2 cycles = 10 ticks)
        code.extend_from_slice(&[0xa9, 0x05, 0x8d, 0xa1, 0xfd, 0x80, 0xfe]);
        code
    };

    let make_for = |odd: bool, nops: usize| {
        let code = build_code(odd, nops);
        let mut s = fixture(LynxModel::LynxII, &code);
        for addr in 0x2000..0x2050 {
            assert!(s.machine.sys.bus.dram.set(addr, 0x11));
        }
        // TIM0BKUP = 125 -> line_ticks = 2016, offset = 96; TIM2CNT = 103 -> Line 0 at 2031.
        setup_display(&mut s, 125, 32, 104, 103, 0x0d, 0x2000);
        s
    };

    // Cover all 12 residues mod 12 to land STA $FDA1 on an exact 12-tick pixel tick.
    let mut found = None;
    'search: for odd in [false, true] {
        for nops in 0..6 {
            let mut probe = make_for(odd, nops);
            let Some(t_write) = find_access_effect(&mut probe, 0xfda1, 4_000) else {
                continue;
            };
            let mut check = make_for(odd, nops);
            let mut log = VideoLog::default();
            until_video(&mut check, t_write + 24, &mut log);
            if log.0.iter().any(|&(_, start, _, _)| start == t_write)
                && log.0.iter().any(|&(_, start, _, _)| start == t_write + 12)
            {
                found = Some((odd, nops, t_write));
                break 'search;
            }
        }
    }
    let (odd, nops, t_write) = found.expect("aligned STA $FDA1 with a 12-tick LCD pixel tick");

    let make = || make_for(odd, nops);
    check_video_tie(make, t_write, |s, log, after| {
        assert_eq!(s.lynx_peek(0xfda1), if after { 0x05 } else { 0x0f });
        let at_write = log.0.iter().find(|&&(_, start, _, _)| start == t_write);
        if after {
            // Pixel at t_write emitted in Phase 2 using pre-write GREEN1 ($0F -> $FFF).
            assert_eq!(at_write.unwrap().3, lynx_gbr_pixel(0xfff));
        } else {
            assert!(at_write.is_none());
        }
    });

    // Pixel at t_write + 12 reflects the Phase-7 palette write ($05 -> $5FF).
    let mut after_run = make();
    let mut log = VideoLog::default();
    until_video(&mut after_run, t_write + 13, &mut log);
    let px_at_t = log
        .0
        .iter()
        .find(|&&(_, start, _, _)| start == t_write)
        .unwrap();
    let px_next = log
        .0
        .iter()
        .find(|&&(_, start, _, _)| start == t_write + 12)
        .unwrap();
    assert_eq!(px_at_t.3, lynx_gbr_pixel(0xfff));
    assert_eq!(px_next.3, lynx_gbr_pixel(0x5ff));
}

#[test]
fn lynx_tie_suzy_ram_write_and_lcd_dma_burst() {
    let make = || {
        let mut s = fixture(LynxModel::LynxII, IDLE);
        for addr in 0x2000..0x2008 {
            assert!(s.machine.sys.bus.dram.set(addr, 0x12));
        }
        for addr in 0x2008..0x2010 {
            assert!(s.machine.sys.bus.dram.set(addr, 0x56));
        }
        set_standard_palette(&mut s);
        setup_display(&mut s, 158, 41, 104, 103, 0x0d, 0x2000);
        // Put Suzy into sprite-busy + bus-enabled + CPUSLEEP (no IRQs enabled).
        let bus = &mut s.machine.sys.bus;
        for (reg, data) in [(0x11, 1), (0x90, 1), (0x91, 1)] {
            bus.suzy.write(reg, data, |_, _| unreachable!());
        }
        bus.mikey.write(0x90, 0, true);
        bus.mikey.write(0x91, 0, true);
        assert!(bus.mikey.sleeping());
        s
    };

    // Burst k=0 on Line 0 fires at tick 3195, reading pre-Phase-7 DRAM and queuing 28 ticks.
    check_video_tie(make, 3_195, |s, _, after| {
        let bus = &s.machine.sys.bus;
        assert!(bus.mikey.sleeping());
        assert_eq!(bus.mikey.lcd_ref().burst_group(), u8::from(after));
        if after {
            assert_eq!(bus.mikey.lcd_ref().pens()[16], 5);
            assert_eq!(bus.mikey.lcd_ref().pens()[17], 6);
            assert_eq!(bus.board.bus_until, 3_195 + 28);
        } else {
            assert_eq!(bus.mikey.lcd_ref().pens()[16], 0);
        }
    });
}

#[test]
fn lynx_vram_and_palette_writes_before_during_after_dma() {
    let mut s = fixture(LynxModel::LynxII, IDLE);
    set_standard_palette(&mut s);
    for addr in 0x2000..0x3fe0 {
        assert!(s.machine.sys.bus.dram.set(addr, 0x11));
    }
    setup_display(&mut s, 158, 41, 104, 0, 0x0d, 0x2000);
    until_video(&mut s, 15, &mut ());

    let mut log = VideoLog::default();
    // Line 0 starts at 7647 (initial fetch G0), Pixel 0 at 8271, Pixel 1 + k=0 (G1) at 8283.
    until_video(&mut s, 8_000, &mut log);
    assert!(log.0.is_empty());

    // After Line-0 initial fetch (G0) -> must NOT affect Line 0 G0.
    for addr in 0x2000..0x2008 {
        assert!(s.machine.sys.bus.dram.set(addr, 0x33));
    }
    // Before Burst k=0 (G1 at 8283) -> MUST affect Line 0 G1.
    for addr in 0x2008..0x2010 {
        assert!(s.machine.sys.bus.dram.set(addr, 0x22));
    }

    // Advance past Pixel 0 (8271) and strictly before Pixel 1 (8283): mid-byte palette write!
    until_video(&mut s, 8_275, &mut log);
    assert_eq!(log.0.len(), 1);
    assert_eq!(
        log.0[0],
        (0, 8_271, LYNX_PIXEL_PERIOD, lynx_gbr_pixel(0x111))
    );

    // Rewrite pen 1 to $A59 between nibbles of byte 0x2000 (already fetched at 7647).
    s.machine.sys.bus.mikey.write(0xa1, 0x0a, false);
    s.machine.sys.bus.mikey.write(0xb1, 0x59, false);

    // Advance past Burst k=1 (G2 at 8475), strictly before Burst k=2 (G3 at 8667).
    until_video(&mut s, 8_500, &mut log);
    for addr in 0x2010..0x2018 {
        assert!(s.machine.sys.bus.dram.set(addr, 0x44)); // G2 already fetched -> ignored
    }
    for addr in 0x2018..0x2020 {
        assert!(s.machine.sys.bus.dram.set(addr, 0x55)); // G3 not yet fetched -> visible
    }

    // Advance past Burst k=9 (10011, prefetched Line 1 G0!) and before Line 1 starts (10191).
    until_video(&mut s, 10_100, &mut log);
    for addr in 0x2050..0x2058 {
        assert!(s.machine.sys.bus.dram.set(addr, 0x66)); // Line 1 G0 already prefetched -> ignored
    }
    for addr in 0x2058..0x2060 {
        assert!(s.machine.sys.bus.dram.set(addr, 0x77)); // Line 1 G1 fetched on Line 1 k=0 -> visible
    }

    // Finish Line 0 and Line 1 completely (Line 1 ends at 15 + 5 * 2544 = 12735).
    until_video(&mut s, 12_735, &mut log);
    assert_eq!(log.0.len(), 320);

    // Verify Line 0 pixels:
    assert_eq!(log.0[0].3, lynx_gbr_pixel(0x111)); // G0 px 0 before palette write
    for px in &log.0[1..16] {
        assert_eq!(px.3, lynx_gbr_pixel(0xa59)); // G0 px 1..15 see new pen 1, ignore post-DMA 0x33
    }
    for px in &log.0[16..32] {
        assert_eq!(px.3, lynx_gbr_pixel(0x222)); // G1 written before k=0
    }
    for px in &log.0[32..48] {
        assert_eq!(px.3, lynx_gbr_pixel(0xa59)); // G2 written after k=1 -> still pen 1 ($A59)
    }
    for px in &log.0[48..64] {
        assert_eq!(px.3, lynx_gbr_pixel(0x555)); // G3 written before k=2
    }

    // Verify Line 1 pixels:
    for px in &log.0[160..176] {
        assert_eq!(px.0, 1);
        assert_eq!(px.3, lynx_gbr_pixel(0xa59)); // Line 1 G0 prefetched at Line 0 k=9
    }
    for px in &log.0[176..192] {
        assert_eq!(px.0, 1);
        assert_eq!(px.3, lynx_gbr_pixel(0x777)); // Line 1 G1 written before Line 1 k=0
    }
}

#[test]
fn lynx_dispctl_flip_dispadr_latch_and_dma_disable() {
    let mut s = fixture(LynxModel::LynxII, IDLE);
    set_standard_palette(&mut s);
    for addr in 0x2000..0x3fe0 {
        assert!(s.machine.sys.bus.dram.set(addr, 0x00));
    }
    // Four distinct asymmetric corners with distinct high/low nibbles.
    assert!(s.machine.sys.bus.dram.set(0x2000, 0x12)); // Top-left (0, 0)/(1, 0)
    assert!(s.machine.sys.bus.dram.set(0x204f, 0x34)); // Top-right (158, 0)/(159, 0)
    assert!(s.machine.sys.bus.dram.set(0x3f90, 0x56)); // Bottom-left (0, 101)/(1, 101)
    assert!(s.machine.sys.bus.dram.set(0x3fdf, 0x78)); // Bottom-right (158, 101)/(159, 101)

    // Unaligned 0x2003 must latch to 0x2000 on VBlank line 2.
    setup_display(&mut s, 158, 41, 104, 0, 0x0d, 0x2003);
    until_video(&mut s, 15, &mut ());

    // Normal frame: also change DISPADR mid-frame to verify latch takes effect next frame.
    let field = s.lynx_field();
    let mut arena = LynxVideoArena::new();
    let mut writer = arena.writer();
    until_video(&mut s, 8_000, &mut writer);
    assert_eq!(s.lynx_lcd().latched_dispadr(), 0x2000);
    s.machine.sys.bus.mikey.write(0x94, 0xdc, false);
    s.machine.sys.bus.mikey.write(0x95, 0x3f, false);
    assert_eq!(s.lynx_lcd().latched_dispadr(), 0x2000);
    until_video(&mut s, field.target.edge, &mut writer);
    let normal = s.finish_lynx_field(field, writer).unwrap();
    assert_eq!(normal.source, SourceId::LynxLcd);
    assert!(normal.info.aligned);
    assert!(normal.info.complete);
    assert_eq!(normal.lines.len(), LYNX_HEIGHT);
    assert_eq!(normal.codes.len(), LYNX_WIDTH * LYNX_HEIGHT);
    assert_eq!(normal.codes[0], lynx_gbr_pixel(0x111));
    assert_eq!(normal.codes[1], lynx_gbr_pixel(0x222));
    assert_eq!(normal.codes[158], lynx_gbr_pixel(0x333));
    assert_eq!(normal.codes[159], lynx_gbr_pixel(0x444));
    let last_row = 101 * LYNX_WIDTH;
    assert_eq!(normal.codes[last_row], lynx_gbr_pixel(0x555));
    assert_eq!(normal.codes[last_row + 1], lynx_gbr_pixel(0x666));
    assert_eq!(normal.codes[last_row + 158], lynx_gbr_pixel(0x777));
    assert_eq!(normal.codes[last_row + 159], lynx_gbr_pixel(0x888));

    let normal_digest = normal.digest();

    // Flipped frame: DISPADR = 0x3FDC already written -> latches 0x3FDC, scans down from 0x3FDF.
    s.machine.sys.bus.mikey.write(0x92, 0x0f, false);
    let flipped_field = s.lynx_field();
    let mut writer = arena.writer();
    let mut slot = s.slot();
    assert!(matches!(
        s.run_lynx_field_av(flipped_field, &mut slot, &mut writer, &mut ()),
        RunOutcome::Reached(_)
    ));
    let flipped = s.finish_lynx_field(flipped_field, writer).unwrap();
    assert_eq!(s.lynx_lcd().latched_dispadr(), 0x3fdc);
    assert_eq!(flipped.codes[0], lynx_gbr_pixel(0x888));
    assert_eq!(flipped.codes[1], lynx_gbr_pixel(0x777));
    assert_eq!(flipped.codes[158], lynx_gbr_pixel(0x666));
    assert_eq!(flipped.codes[159], lynx_gbr_pixel(0x555));
    assert_eq!(flipped.codes[last_row], lynx_gbr_pixel(0x444));
    assert_eq!(flipped.codes[last_row + 1], lynx_gbr_pixel(0x333));
    assert_eq!(flipped.codes[last_row + 158], lynx_gbr_pixel(0x222));
    assert_eq!(flipped.codes[last_row + 159], lynx_gbr_pixel(0x111));
    assert_ne!(normal_digest, flipped.digest());

    // DISPCTL.0 = 0 emits pen 0's live colour code (not SOURCE_BLANK) with no DMA advance.
    s.machine.sys.bus.mikey.write(0xa0, 0x03, false);
    s.machine.sys.bus.mikey.write(0xb0, 0x69, false);
    s.machine.sys.bus.mikey.write(0x92, 0x0c, false);
    let off_field = s.lynx_field();
    let mut writer = arena.writer();
    assert!(matches!(
        s.run_lynx_field_av(off_field, &mut slot, &mut writer, &mut ()),
        RunOutcome::Reached(_)
    ));
    let dma_off = s.finish_lynx_field(off_field, writer).unwrap();
    assert_eq!(dma_off.codes.len(), LYNX_WIDTH * LYNX_HEIGHT);
    assert!(
        dma_off
            .codes
            .iter()
            .all(|&code| code == lynx_gbr_pixel(0x369))
    );
}

#[test]
fn lynx_i_rest_blanking_vs_lynx_ii() {
    for model in [LynxModel::LynxI, LynxModel::LynxII] {
        let mut s = fixture(model, IDLE);
        // Force REST low FIRST (IODIR.3 = 1, IODAT.3 = 0) so released_rest stays false.
        s.machine.sys.bus.mikey.write(0x8a, 0x08, false);
        s.machine.sys.bus.mikey.write(0x8b, 0x00, false);
        s.machine.sys.bus.mikey.write(0xa0, 0x02, false);
        s.machine.sys.bus.mikey.write(0xb0, 0x48, false);
        for addr in 0x2000..0x3fe0 {
            assert!(s.machine.sys.bus.dram.set(addr, 0x00));
        }
        setup_display(&mut s, 158, 41, 104, 0, 0x0d, 0x2000);
        until_video(&mut s, 15, &mut ());

        let field = s.lynx_field();
        let mut arena = LynxVideoArena::new();
        let mut writer = arena.writer();
        let mut slot = s.slot();
        assert!(matches!(
            s.run_lynx_field_av(field, &mut slot, &mut writer, &mut ()),
            RunOutcome::Reached(_)
        ));
        let rendered = s.finish_lynx_field(field, writer).unwrap();
        assert_eq!(rendered.codes.len(), LYNX_WIDTH * LYNX_HEIGHT);
        if model == LynxModel::LynxI {
            assert!(s.lynx_lcd().blanked());
            assert!(rendered.codes.iter().all(|&c| c == LYNX_PIXEL_BLANK));
            assert_ne!(LYNX_PIXEL_BLANK, lynx_gbr_pixel(0x000));
        } else {
            assert!(!s.lynx_lcd().blanked());
            assert!(rendered.codes.iter().all(|&c| c == lynx_gbr_pixel(0x248)));
        }

        // Release REST on Lynx I -> next frame resumes normal colour output.
        if model == LynxModel::LynxI {
            s.machine.sys.bus.mikey.write(0x8b, 0x08, false);
            let next = s.lynx_field();
            let mut writer = arena.writer();
            assert!(matches!(
                s.run_lynx_field_av(next, &mut slot, &mut writer, &mut ()),
                RunOutcome::Reached(_)
            ));
            let recovered = s.finish_lynx_field(next, writer).unwrap();
            assert!(!s.lynx_lcd().blanked());
            assert!(recovered.codes.iter().all(|&c| c == lynx_gbr_pixel(0x248)));
        }
    }
}

#[test]
fn lynx_video_timing_groups_prefetch_pbkup_and_refresh_coalescing() {
    // Verify 50 Hz, 60 Hz, and 75 Hz full-frame cadence, PBKUP grid, and distinct VID2 digests.
    let mut digests = [0u64; 3];
    for (idx, (t0, pbkup, p4h, frame_ticks)) in [
        (189u8, 49u8, 3_008u32, 319_200u64),
        (158u8, 41u8, 2_528u32, 267_120u64),
        (126u8, 32u8, 1_988u32, 213_360u64),
    ]
    .into_iter()
    .enumerate()
    {
        let mut s = fixture(LynxModel::LynxII, IDLE);
        set_standard_palette(&mut s);
        for addr in 0x2000..0x3fe0 {
            assert!(s.machine.sys.bus.dram.set(addr, 0x12));
        }
        setup_display(&mut s, t0, pbkup, 104, 0, 0x0d, 0x2000);
        assert_eq!(s.lynx_lcd().p4h_tick(), p4h);
        until_video(&mut s, 15, &mut ());
        let field = s.lynx_field();
        assert_eq!(field.target.edge - field.start.edge, frame_ticks);
        let mut arena = LynxVideoArena::new();
        let mut writer = arena.writer();
        let mut slot = s.slot();
        assert!(matches!(
            s.run_lynx_field_av(field, &mut slot, &mut writer, &mut ()),
            RunOutcome::Reached(_)
        ));
        let rendered = s.finish_lynx_field(field, writer).unwrap();
        assert!(rendered.info.aligned);
        assert!(rendered.info.complete);
        assert_eq!(rendered.lines.len(), LYNX_HEIGHT);
        assert_eq!(rendered.spans.len(), LYNX_HEIGHT);
        assert_eq!(rendered.codes.len(), LYNX_WIDTH * LYNX_HEIGHT);
        digests[idx] = rendered.digest().unwrap();
    }
    assert_ne!(digests[0], digests[1]);
    assert_ne!(digests[1], digests[2]);
    assert_ne!(digests[0], digests[2]);

    // Verify TIM2BKUP variation: 52 -> 50 visible lines, 110 -> 102 visible lines, 2 -> 0 lines.
    for (tim2_bkup, expected_lines) in [(52u8, 50usize), (110u8, 102usize), (2u8, 0usize)] {
        let mut s = fixture(LynxModel::LynxII, IDLE);
        setup_display(&mut s, 158, 41, tim2_bkup, 0, 0x0d, 0x2000);
        until_video(&mut s, 15, &mut ());
        let field = s.lynx_field();
        let mut arena = LynxVideoArena::new();
        let mut writer = arena.writer();
        let mut slot = s.slot();
        assert!(matches!(
            s.run_lynx_field_av(field, &mut slot, &mut writer, &mut ()),
            RunOutcome::Reached(_)
        ));
        let rendered = s.finish_lynx_field(field, writer).unwrap();
        assert!(rendered.info.aligned);
        assert_eq!(rendered.lines.len(), expected_lines);
        assert_eq!(rendered.codes.len(), expected_lines * LYNX_WIDTH);
    }

    // Refresh coalescing: active visible line with DISPCTL.0 = 1 avoids 4-tick refresh at 256,
    // while VBlank or DISPCTL.0 = 0 triggers the 4-tick refresh stall at elapsed 256.
    for (tim2_cnt, dispctl, expect_refresh) in [
        (102u8, 0x0du8, false),
        (102u8, 0x0cu8, true),
        (104u8, 0x0du8, true),
    ] {
        let mut s = fixture(LynxModel::LynxII, IDLE);
        setup_display(&mut s, 158, 41, 104, tim2_cnt, dispctl, 0x2000);
        // Line starts at 15 (elapsed=0), so elapsed=256 occurs at tick 15 + 256 = 271.
        until_video(&mut s, 271, &mut ());
        let before_until = s.machine.sys.bus.board.bus_until;
        until_video(&mut s, 272, &mut ());
        let after_until = s.machine.sys.bus.board.bus_until;
        assert_eq!(after_until > before_until, expect_refresh);
    }
}

fn midline_fixture() -> System<Lynx> {
    // Guest writes $42 after a delay and loops on STA $42 so mid-line stops hit on Line 0.
    let code = [
        0xa2, 40, 0xca, 0xd0, 0xfd, 0xa9, 0x07, 0x85, 0x42, 0x80, 0xfc,
    ];
    let mut s = fixture(LynxModel::LynxII, &code);
    set_standard_palette(&mut s);
    for offset in 0..(LYNX_WIDTH * LYNX_HEIGHT / 2) {
        let lo = u8::try_from(offset & 0x0f).unwrap();
        let hi = u8::try_from((offset >> 4) & 0x0f).unwrap();
        assert!(s.machine.sys.bus.dram.set(0x2000 + offset, (hi << 4) | lo));
    }
    setup_display(&mut s, 158, 41, 104, 0, 0x0d, 0x2000);
    until_video(&mut s, 15, &mut ());
    s
}

fn verify_midline_lxlc_roundtrip(split: &mut System<Lynx>, mid_line: u64) {
    let mut mid_slot = split.slot();
    split.save(&mut mid_slot).unwrap();
    let mid_pos = positional(split);
    let mut file_tools = split.lynx_file_tools().unwrap();
    let mut file_buf = vec![0; file_tools.bound];
    let file_written = split.lynx_save_file(&mut file_buf, &mut file_tools);

    // Mutate past mid-line, restore via Slot.
    until_video(split, mid_line + 200, &mut ());
    split.load(&mut mid_slot).unwrap();
    assert_eq!(positional(split), mid_pos);

    // Mutate past mid-line, verify atomic rejection on truncated positional, then restore.
    until_video(split, mid_line + 200, &mut ());
    let mut scratch = split.state_scratch();
    assert!(
        split
            .lynx_decode(&mid_pos[..mid_pos.len() - 1], &mut scratch)
            .is_err()
    );
    split.lynx_decode(&mid_pos, &mut scratch).unwrap();
    assert_eq!(positional(split), mid_pos);

    match file_written {
        Ok(len) => {
            until_video(split, mid_line + 200, &mut ());
            split
                .lynx_load_file(&file_buf[..len], &mut file_tools)
                .unwrap();
            assert_eq!(positional(split), mid_pos);
            file_buf[len - 1] ^= 0x80;
            assert!(
                split
                    .lynx_load_file(&file_buf[..len], &mut file_tools)
                    .is_err()
            );
            assert_eq!(positional(split), mid_pos);
        }
        // Consolidated epic verification pass registers Lynx layouts in schema.lock.
        Err(Error::SchemaDrift(key)) => assert_eq!(key.tag, *b"LXBD"),
        Err(error) => panic!("unexpected File error: {error:?}"),
    }
}

#[test]
fn lynx_midline_stop_split_restore_canonical_digest_and_lxlc_roundtrip() {
    // 1. Straight Play reference over a full aligned 60 Hz field.
    let mut straight = midline_fixture();
    let field = straight.lynx_field();
    let mut straight_arena = LynxVideoArena::new();
    let mut straight_writer = straight_arena.writer();
    let mut straight_pcm = Pcm::default();
    let mut straight_slot = straight.slot();
    assert!(matches!(
        straight.run_lynx_field_av(
            field,
            &mut straight_slot,
            &mut straight_writer,
            &mut straight_pcm,
        ),
        RunOutcome::Reached(t) if t == field.target
    ));
    let straight_field = straight.finish_lynx_field(field, straight_writer).unwrap();
    let straight_digest = straight_field.digest().unwrap();
    let straight_state = positional(&straight);
    assert_eq!(straight_field.lines.len(), LYNX_HEIGHT);
    assert_eq!(straight_field.spans.len(), LYNX_HEIGHT);
    assert_eq!(straight_field.codes.len(), LYNX_WIDTH * LYNX_HEIGHT);

    // 2. Mid-line split + LXLC Slot/Positional/File roundtrip + atomic rejection + resume.
    // Line 0 starts at 7647; Pixel 53 emits at 7647 + 624 + 53 * 12 = 8907.
    let mid_line = 7_647 + 624 + 53 * 12 + 5;
    let mut split = midline_fixture();
    let mut split_arena = LynxVideoArena::new();
    let mut split_writer = split_arena.writer();
    let mut split_pcm = Pcm::default();
    let mut recovery = split.slot();
    assert!(matches!(
        split.run_lynx_with_av(
            Time::lynx(mid_line),
            &mut recovery,
            &mut split_writer,
            &mut split_pcm,
        ),
        RunOutcome::Reached(t) if t.edge == mid_line
    ));
    let lcd = split.lynx_lcd();
    assert!(lcd.visible());
    assert_eq!(lcd.raster(), 0);
    assert_eq!(lcd.pixel(), 54);
    assert_eq!(lcd.burst_group(), 4);

    verify_midline_lxlc_roundtrip(&mut split, mid_line);

    // Resume from mid-line to field.target using the retained FieldWriter prefix.
    assert!(matches!(
        split.run_lynx_field_av(field, &mut recovery, &mut split_writer, &mut split_pcm),
        RunOutcome::Reached(t) if t == field.target
    ));
    let split_field = split.finish_lynx_field(field, split_writer).unwrap();
    assert_eq!(split_field.digest(), Some(straight_digest));
    assert_eq!(split_field.lines, straight_field.lines);
    assert_eq!(split_field.spans, straight_field.spans);
    assert_eq!(split_field.codes, straight_field.codes);
    assert_eq!(split_pcm, straight_pcm);
    assert_eq!(positional(&split), straight_state);
}

#[test]
fn lynx_midline_debugger_stop_retains_canonical_video_and_digest() {
    let mut straight = midline_fixture();
    let field = straight.lynx_field();
    let mut straight_arena = LynxVideoArena::new();
    let mut straight_writer = straight_arena.writer();
    let mut straight_pcm = Pcm::default();
    let mut straight_slot = straight.slot();
    assert!(matches!(
        straight.run_lynx_field_av(
            field,
            &mut straight_slot,
            &mut straight_writer,
            &mut straight_pcm,
        ),
        RunOutcome::Reached(t) if t == field.target
    ));
    let straight_field = straight.finish_lynx_field(field, straight_writer).unwrap();
    let straight_digest = straight_field.digest().unwrap();
    let straight_state = positional(&straight);
    let mid_line = 7_647 + 624 + 53 * 12 + 5;

    for post in [false, true] {
        let mut dbg = midline_fixture();
        let mut dbg_arena = LynxVideoArena::new();
        let mut dbg_writer = dbg_arena.writer();
        let mut dbg_pcm = Pcm::default();
        let mut inspect = armed(None);
        assert!(matches!(
            capture_av(&mut dbg, &mut inspect, mid_line, &mut dbg_writer, &mut dbg_pcm),
            RunOutcome::Reached(t) if t.edge == mid_line
        ));
        // Arm the watchpoint strictly mid-line on visible Line 0 while FieldWriter holds partial spans.
        inspect.obs.watch = Some((0x42, post));
        let RunOutcome::Stopped { cut, stops } = capture_av(
            &mut dbg,
            &mut inspect,
            field.target.edge,
            &mut dbg_writer,
            &mut dbg_pcm,
        ) else {
            panic!("watchpoint did not stop");
        };
        assert_eq!(stops[0].pending, !post);
        assert!(cut.edge >= mid_line && cut.edge < field.target.edge);
        assert!(dbg.lynx_lcd().visible());
        assert_eq!(dbg.lynx_lcd().raster(), 0);
        assert!(dbg.lynx_lcd().pixel() < 160);
        inspect.resume.replace(&stops);
        inspect.obs.watch = None;
        assert!(matches!(
            capture_av(
                &mut dbg,
                &mut inspect,
                field.target.edge,
                &mut dbg_writer,
                &mut dbg_pcm,
            ),
            RunOutcome::Reached(t) if t == field.target
        ));
        let dbg_field = dbg.finish_lynx_field(field, dbg_writer).unwrap();
        assert_eq!(dbg_field.digest(), Some(straight_digest));
        assert_eq!(dbg_field.lines, straight_field.lines);
        assert_eq!(dbg_field.spans, straight_field.spans);
        assert_eq!(dbg_field.codes, straight_field.codes);
        assert_eq!(dbg_pcm, straight_pcm);
        assert_eq!(positional(&dbg), straight_state);
    }
}

#[test]
fn lynx_midframe_retime_and_short_arena_incompleteness() {
    // Mid-frame TIM0BKUP retime keeps target, sets aligned=false, preserves partial line cuts.
    let mut s = fixture(LynxModel::LynxII, &[0xa9, 189, 0x8d, 0, 0xfd, 0x80, 0xfe]);
    set_standard_palette(&mut s);
    setup_display(&mut s, 158, 41, 104, 0, 0x0d, 0x2000);
    until_video(&mut s, 15, &mut ());
    let field = s.lynx_field();
    let mut arena = LynxVideoArena::new();
    let mut writer = arena.writer();
    let mut slot = s.slot();
    assert!(matches!(
        s.run_lynx_field_av(field, &mut slot, &mut writer, &mut ()),
        RunOutcome::Reached(t) if t == field.target
    ));
    let retimed = s.finish_lynx_field(field, writer).unwrap();
    assert!(!retimed.info.aligned);
    assert!(retimed.info.complete);
    assert!(retimed.digest().is_some());

    // Short video arena cleanly marks FieldInfo::complete = false without panicking.
    let mut s2 = fixture(LynxModel::LynxII, IDLE);
    setup_display(&mut s2, 158, 41, 104, 0, 0x0d, 0x2000);
    until_video(&mut s2, 15, &mut ());
    let field2 = s2.lynx_field();
    let mut tiny = LynxVideoArena::with_capacity(16, 16, 256);
    let mut writer2 = tiny.writer();
    let mut slot2 = s2.slot();
    assert!(matches!(
        s2.run_lynx_field_av(field2, &mut slot2, &mut writer2, &mut ()),
        RunOutcome::Reached(_)
    ));
    let incomplete = s2.finish_lynx_field(field2, writer2).unwrap();
    assert!(!incomplete.info.complete);
    assert_eq!(incomplete.digest(), None);
}
