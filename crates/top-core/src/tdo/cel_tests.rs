// SPDX-License-Identifier: MPL-2.0
//! Wave `#614` (`I-MADAM-CEL1`, Milestone A) integration tests for `System<Tdo>`:
//! synthetic pixel-exact CCB list goldens rendered through `VID2`, mid-draw CPU
//! VRAM reads, `t-1`/`t`/`t+1` tie witnesses (CEL vs VDL SAM, CEL vs CPU read,
//! CEL `SPR` IRQ vs ARM60 FIQ), Play vs Exact mode switching, `Slot`/`Positional`/
//! `File` mid-CCB and mid-pixel round-trips, `MADAM_CEL_MASTER_ID` observation,
//! and the ignored Milestone A FZ-1 USA BIOS no-disc boot-screen smoke test.
//!
//! All inline ARMv3 big-endian instruction words below were assembled with
//! `/usr/bin/llvm-mc --triple=armeb-none-eabi --show-encoding`.

use alloc::{boxed::Box, vec, vec::Vec};
use core::convert::Infallible;
use core::num::NonZeroU64;

use top_bus::{
    Apply, Class, CycleKind, Event, Flow, Observer, ProbeEvent, SourceId as BusSourceId,
    av::{Field, FrameSink, PixelCode, SourceId, Span},
};
use top_clio::VdlDmaControl;
use top_madam::{CelPacketMode, CelPhase, ccb_flags, cel_status, mctl};
use top_state::xxh64;
use top_time::Time;

use super::{
    ARM_MASTER_ID, MADAM_CEL_MASTER_ID, ROM_LEN, Tdo, TdoConfig, TdoFirmware, TdoProfile,
    TdoVideoArena,
    tests::{file_bytes, positional_bytes, run_to},
};
use crate::{Inspect, Rewind, RunOutcome, System, TableKind};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

// Drops reset overlay, configures MADAM, launches 64x2 CCB at DRAM 0x0200,
// immediately reads tail pixel VRAM 0x0020_00FC mid-draw into r5, counts busy
// polls in r6, then reads post-draw col 0 (r7), col 63 (r8), and Status (r9).
const ROM_CEL_MID_DRAW_READ: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018),
    (0x0004, 0xEAFF_FFFE),
    (0x0008, 0xEAFF_FFFE),
    (0x000C, 0xEAFF_FFFE),
    (0x0010, 0xEAFF_FFFE),
    (0x0014, 0xEAFF_FFFE),
    (0x0018, 0xEAFF_FFFE),
    (0x001C, 0xEAFF_FFFE),
    (0x0020, 0x0300_0040),
    (0x0040, 0xE3A0_0000), // mov r0, #0
    (0x0044, 0xE580_0100), // str r0, [r0, #0x100] ; drop reset overlay
    (0x0048, 0xE59F_1058), // ldr r1, [pc, #88]    ; MADAM
    (0x004C, 0xE59F_0058), // ldr r0, [pc, #88]    ; REGCTL0
    (0x0050, 0xE581_0130), // str r0, [r1, #0x130]
    (0x0054, 0xE59F_0054), // ldr r0, [pc, #84]    ; REGCTL1
    (0x0058, 0xE581_0134), // str r0, [r1, #0x134]
    (0x005C, 0xE59F_3050), // ldr r3, [pc, #80]    ; VRAM
    (0x0060, 0xE581_313C), // str r3, [r1, #0x13C] ; REGCTL3
    (0x0064, 0xE59F_004C), // ldr r0, [pc, #76]    ; CCOBCTL0
    (0x0068, 0xE581_0110), // str r0, [r1, #0x110]
    (0x006C, 0xE3A0_0C02), // mov r0, #0x200
    (0x0070, 0xE581_05A4), // str r0, [r1, #0x5A4] ; NEXTCCB
    (0x0074, 0xE3A0_5000), // mov r5, #0
    (0x0078, 0xE3A0_6000), // mov r6, #0
    (0x007C, 0xE3A0_0001), // mov r0, #1
    (0x0080, 0xE581_0100), // str r0, [r1, #0x100] ; SPRSTRT
    (0x0084, 0xE593_50FC), // ldr r5, [r3, #0xFC]  ; mid-draw tail pixel read
    (0x0088, 0xE591_0028), // ldr r0, [r1, #0x28]  ; poll Status
    (0x008C, 0xE310_0010), // tst r0, #0x10        ; SPRON?
    (0x0090, 0x1286_6001), // addne r6, r6, #1
    (0x0094, 0x1AFF_FFFB), // bne 0x0088
    (0x0098, 0xE593_7000), // ldr r7, [r3]         ; post-draw col 0
    (0x009C, 0xE593_80FC), // ldr r8, [r3, #0xFC]  ; post-draw col 63
    (0x00A0, 0xE591_9028), // ldr r9, [r1, #0x28]  ; post-draw Status
    (0x00A4, 0xEAFF_FFFE), // b .
    (0x00A8, 0x0330_0000), // MADAM base
    (0x00AC, 0x0000_1414), // REGCTL0 (320px)
    (0x00B0, 0x00EF_013F), // REGCTL1 (319, 239)
    (0x00B4, 0x0020_0000), // VRAM base
    (0x00B8, 0x2000_0000), // CCOBCTL0 (bit0=math)
];

// Enables CLIO INT0 bit 9 (SPR), unmasks FIQ, starts CCB at 0x0200, spins.
// FIQ handler at 0x00C0 records INT0 into r6, W1C acks, and increments r5.
const ROM_CEL_SPR_FIQ: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018),
    (0x0004, 0xEAFF_FFFE),
    (0x0008, 0xEAFF_FFFE),
    (0x000C, 0xEAFF_FFFE),
    (0x0010, 0xEAFF_FFFE),
    (0x0014, 0xEAFF_FFFE),
    (0x0018, 0xEAFF_FFFE),
    (0x001C, 0xE59F_F018), // fiq: ldr pc, [pc, #24]
    (0x0020, 0x0300_0040),
    (0x003C, 0x0300_00C0), // fiq target
    (0x0040, 0xE59F_1048), // ldr r1, [pc, #72] ; MADAM
    (0x0044, 0xE59F_2048), // ldr r2, [pc, #72] ; CLIO
    (0x0048, 0xE59F_0048), // ldr r0, [pc, #72] ; REGCTL0
    (0x004C, 0xE581_0130), // str r0, [r1, #0x130]
    (0x0050, 0xE59F_0044), // ldr r0, [pc, #68] ; REGCTL1
    (0x0054, 0xE581_0134), // str r0, [r1, #0x134]
    (0x0058, 0xE59F_3040), // ldr r3, [pc, #64] ; VRAM
    (0x005C, 0xE581_313C), // str r3, [r1, #0x13C]
    (0x0060, 0xE59F_003C), // ldr r0, [pc, #60] ; CCOBCTL0
    (0x0064, 0xE581_0110), // str r0, [r1, #0x110]
    (0x0068, 0xE3A0_0C02), // mov r0, #0x200
    (0x006C, 0xE582_0048), // str r0, [r2, #0x48]  ; SetInt0En = SPR (1<<9)
    (0x0070, 0xE581_05A4), // str r0, [r1, #0x5A4] ; NEXTCCB = 0x200
    (0x0074, 0xE3A0_5000), // mov r5, #0
    (0x0078, 0xE3A0_6000), // mov r6, #0
    (0x007C, 0xE321_F093), // msr cpsr_c, #0x93    ; unmask FIQ in Svc32
    (0x0080, 0xE3A0_0001), // mov r0, #1
    (0x0084, 0xE581_0100), // str r0, [r1, #0x100] ; SPRSTRT
    (0x0088, 0xEAFF_FFFE), // b .
    (0x0090, 0x0330_0000), // MADAM base
    (0x0094, 0x0340_0000), // CLIO base
    (0x0098, 0x0000_1414), // REGCTL0 (320px)
    (0x009C, 0x00EF_013F), // REGCTL1 (319, 239)
    (0x00A0, 0x0020_0000), // VRAM base
    (0x00A4, 0x6000_0000), // CCOBCTL0 (bit15=1 bypass, bit0=math)
    (0x00C0, 0xE59F_8010), // fiq: ldr r8, [pc, #16]
    (0x00C4, 0xE598_9040), // ldr r9, [r8, #0x40]
    (0x00C8, 0xE186_6009), // orr r6, r6, r9
    (0x00CC, 0xE588_9044), // str r9, [r8, #0x44]
    (0x00D0, 0xE285_5001), // add r5, r5, #1
    (0x00D4, 0xE25E_F004), // subs pc, lr, #4
    (0x00D8, 0x0340_0000), // CLIO base
];

// Drops reset overlay, configures MADAM, primes NEXTCCB = 0x0200, sets r0 = 1,
// and branches to DRAM 0x0000_0400 where the test installs SPRSTRT + N*NOP + LDR VRAM.
const ROM_CEL_DRAM_LAUNCH: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018),
    (0x0004, 0xEAFF_FFFE),
    (0x0008, 0xEAFF_FFFE),
    (0x000C, 0xEAFF_FFFE),
    (0x0010, 0xEAFF_FFFE),
    (0x0014, 0xEAFF_FFFE),
    (0x0018, 0xEAFF_FFFE),
    (0x001C, 0xEAFF_FFFE),
    (0x0020, 0x0300_0040),
    (0x0040, 0xE3A0_0000), // mov r0, #0
    (0x0044, 0xE580_0100), // str r0, [r0, #0x100] ; drop reset overlay
    (0x0048, 0xE59F_1030), // ldr r1, [pc, #48]    ; MADAM (0x0080)
    (0x004C, 0xE59F_0030), // ldr r0, [pc, #48]    ; REGCTL0 (0x0084)
    (0x0050, 0xE581_0130), // str r0, [r1, #0x130]
    (0x0054, 0xE59F_002C), // ldr r0, [pc, #44]    ; REGCTL1 (0x0088)
    (0x0058, 0xE581_0134), // str r0, [r1, #0x134]
    (0x005C, 0xE59F_3028), // ldr r3, [pc, #40]    ; VRAM (0x008C)
    (0x0060, 0xE581_313C), // str r3, [r1, #0x13C]
    (0x0064, 0xE59F_0024), // ldr r0, [pc, #36]    ; CCOBCTL0 (0x0090)
    (0x0068, 0xE581_0110), // str r0, [r1, #0x110]
    (0x006C, 0xE3A0_0C02), // mov r0, #0x200
    (0x0070, 0xE581_05A4), // str r0, [r1, #0x5A4] ; NEXTCCB
    (0x0074, 0xE3A0_0001), // mov r0, #1
    (0x0078, 0xE3A0_FB01), // mov pc, #0x400       ; jump to DRAM routine
    (0x0080, 0x0330_0000), // MADAM base
    (0x0084, 0x0000_1414), // REGCTL0 (320px)
    (0x0088, 0x00EF_013F), // REGCTL1 (319, 239)
    (0x008C, 0x0020_0000), // VRAM base
    (0x0090, 0x2000_0000), // CCOBCTL0 (bit0=math)
];

fn build_rom(words: &[(u32, u32)]) -> Box<[u8]> {
    let mut rom = vec![0u8; ROM_LEN];
    for &(offset, word) in words {
        let start = offset as usize;
        rom[start..start + 4].copy_from_slice(&word.to_be_bytes());
    }
    rom.into_boxed_slice()
}

fn boot_cel_rom(words: &[(u32, u32)]) -> System<Tdo> {
    let firmware = TdoFirmware::synthetic(build_rom(words), None).unwrap();
    System::<Tdo>::tdo_power_on(TdoConfig::stock(TdoProfile::Fz1Usa), firmware, INSTANCE).unwrap()
}

fn write_dram_words(sys: &mut System<Tdo>, offset: usize, words: &[u32]) {
    for (idx, &w) in words.iter().enumerate() {
        assert!(
            sys.machine
                .sys
                .bus
                .dram
                .write(offset + idx * 4, &w.to_be_bytes())
        );
    }
}

fn write_vram_words(sys: &mut System<Tdo>, offset: usize, words: &[u32]) {
    for (idx, &w) in words.iter().enumerate() {
        assert!(
            sys.machine
                .sys
                .bus
                .vram
                .write(offset + idx * 4, &w.to_be_bytes())
        );
    }
}

fn install_bypass_vdl(sys: &mut System<Tdo>, bg_rgb: u32, reload_row0_each_line: bool) {
    // Bypass enabled (bit 25), no replicate (bit 11=0), no dither (bit 12=0),
    // blue LSB = bit 0 (2<<15 | 2<<4), H/V interp off.
    let display_cmd = 0xC000_0000 | (1 << 25) | (2 << 15) | (2 << 4);
    let persistence = u32::from(reload_row0_each_line);
    let next_vdl = if reload_row0_each_line {
        0x0021_0000
    } else {
        0
    };
    let vdl: [u32; 6] = [
        VdlDmaControl::BITMAP
            | VdlDmaControl::LOAD_CURRENT
            | VdlDmaControl::LOAD_PREVIOUS
            | (2 << 9)
            | persistence,
        0x0020_0000,
        0x0020_0000,
        next_vdl,
        0xE000_0000 | (bg_rgb & 0x00FF_FFFF),
        display_cmd,
    ];
    write_vram_words(sys, 0x0001_0000, &vdl);
    sys.machine.sys.bus.madam.write_word(0x0580, 0x0021_0000);
    sys.machine
        .sys
        .bus
        .madam
        .write_word(0x0008, mctl::CLUT_DMA | mctl::VIDEO_DMA);
}

fn dot_code_at(field: &Field<'_>, raster: u16, dot: u16) -> PixelCode {
    let line = field
        .lines
        .iter()
        .find(|line| line.raster == raster)
        .expect("requested raster present in field");
    let first = line.first_span as usize;
    let end = first + line.span_count as usize;
    for span in &field.spans[first..end] {
        let start_dot = span.start / span.period;
        let end_dot = start_dot + u64::from(span.count);
        if (start_dot..end_dot).contains(&u64::from(dot)) {
            let idx = (span.first as usize)
                + usize::try_from(u64::from(dot) - start_dot).expect("dot index fits usize");
            return field.codes[idx];
        }
    }
    panic!("dot {dot} missing on raster {raster}");
}

#[derive(Default)]
struct CelTrace {
    cycles: Vec<(u8, Event)>,
    applies: Vec<Apply>,
    probes: Vec<ProbeEvent>,
}

impl Observer for CelTrace {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        self.cycles.push((master, *event));
    }

    fn apply(&mut self, _: u16, event: &Apply) {
        self.applies.push(*event);
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        self.probes.push(*event);
        Flow::Continue
    }
}

impl Rewind for CelTrace {
    type Mark = (usize, usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.cycles.len(), self.applies.len(), self.probes.len())
    }

    fn rewind(&mut self, &(c, a, p): &Self::Mark) {
        self.cycles.truncate(c);
        self.applies.truncate(a);
        self.probes.truncate(p);
    }
}

#[derive(Default)]
struct DotLog(Vec<(u16, u64, PixelCode)>);

impl FrameSink for DotLog {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        for (i, &code) in codes.iter().enumerate() {
            let offset = u64::try_from(i).unwrap() * span.period;
            self.0.push((span.raster, span.start + offset, code));
        }
    }
}

/// Installs a two-CCB list at DRAM `0x0200`:
/// - CCB #1 (`0x0200`): 2x2 unpacked uncoded 16bpp sprite at `(0, 0)` with
///   transparent `(1, 0)` and `BGND=0`.
/// - CCB #2 (`0x0240`, linked relatively): 2x1 unpacked uncoded 8bpp `REP8=1`
///   sprite at `(2, 0)` with `BGND=1, NOBLK=0` (second pixel black -> `0x0400`).
fn install_vid2_golden_ccb_list(sys: &mut System<Tdo>) {
    // 16bpp source at DRAM 0x1000: row0=[0x7C00 (R=31), 0x0000 (transp)],
    // row1=[0x03E0 (G=31), 0x001F (B=31)].
    write_dram_words(sys, 0x1000, &[0x7C00_0000, 0x0000_0000, 0x03E0_001F, 0]);
    // 8bpp source at DRAM 0x1200: [0xE3 (R=7,G=0,B=3), 0x00 (black)].
    write_dram_words(sys, 0x1200, &[0xE300_0000, 0]);

    // CCB #1 at 0x0200, relative NEXTPTR -> 0x0240 (0x0208 + 0x38).
    let ccb1: [u32; 12] = [
        ccb_flags::SPABS | ccb_flags::LDSIZE | ccb_flags::CCBPRE | ccb_flags::YOXY | ccb_flags::ACW,
        0x0000_0038,
        0x0000_1000,
        0,
        0,
        0,
        1 << 20, // HDX = 1.0
        0,
        0,
        1 << 16,                 // VDY = 1.0
        (1 << 6) | (1 << 4) | 6, // VCNT=1 (2 rows), LINEAR, 16bpp
        (1 << 12) | 1,           // TLLSB=01, TLHPCNT=1 (2 px)
    ];
    write_dram_words(sys, 0x0200, &ccb1);

    // CCB #2 at 0x0240: LAST, 8bpp REP8=1, BGND=1, NOBLK=0 at (2, 0).
    let ccb2: [u32; 8] = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | ccb_flags::BGND,
        0,
        0x0000_1200,
        0,
        2 << 16,
        0,
        (1 << 4) | (1 << 3) | 5, // VCNT=0, LINEAR, REP8=1, 8bpp
        1,                       // TLHPCNT=1 (2 px)
    ];
    write_dram_words(sys, 0x0240, &ccb2);
}

#[test]
fn synthetic_ccb_list_golden_renders_pixel_exact_through_vid2() {
    let mut sys = boot_cel_rom(ROM_CEL_SPR_FIQ);
    install_vid2_golden_ccb_list(&mut sys);
    install_bypass_vdl(&mut sys, 0x10_2030, false);

    // Run one full NTSC field; CEL completes on line 0 before line 5 VDL capture.
    let f0 = sys.tdo_field();
    let mut arena = TdoVideoArena::new();
    let mut slot = sys.slot();
    let mut writer = arena.writer();
    assert_eq!(
        sys.run_tdo_field(f0, &mut slot, &mut writer),
        RunOutcome::Reached(f0.target)
    );
    let field = sys.finish_tdo_field(f0, writer).unwrap();

    // Verify SPR FIQ fired once and was acknowledged.
    assert_eq!(sys.tdo_registers().r[5], 1);
    assert_eq!(sys.tdo_registers().r[6], 1 << 9);
    assert!(!sys.tdo_cel_busy());

    // NTSC active display starts at line 5, dot 120 (2 dots per 320px source col).
    // Row 0 (raster 5):
    //   col 0 (dot 120): 0x7C00 (R=31,G=0,B=0)   -> 0x00F8_0000
    //   col 1 (dot 122): transparent (VRAM 0)    -> background 0x0010_2030
    //   col 2 (dot 124): 8bpp 0xE3 REP8 (31,0,31) -> 0x00F8_00F8
    //   col 3 (dot 126): BGND black promoted 0x0400 (R=1) -> 0x0008_0000
    // Row 1 (raster 6):
    //   col 0 (dot 120): 0x03E0 (R=0,G=31,B=0)   -> 0x0000_F800
    //   col 1 (dot 122): 0x001F (R=0,G=0,B=31)   -> 0x0000_00F8
    let rgb = |r, g, b| PixelCode::rgb888(SourceId::TdoClio, Some([r, g, b]));
    assert_eq!(field.source, SourceId::TdoClio);
    assert_eq!(dot_code_at(&field, 5, 120), rgb(0xF8, 0x00, 0x00));
    assert_eq!(dot_code_at(&field, 5, 122), rgb(0x10, 0x20, 0x30));
    assert_eq!(dot_code_at(&field, 5, 124), rgb(0xF8, 0x00, 0xF8));
    assert_eq!(dot_code_at(&field, 5, 126), rgb(0x08, 0x00, 0x00));
    assert_eq!(dot_code_at(&field, 6, 120), rgb(0x00, 0xF8, 0x00));
    assert_eq!(dot_code_at(&field, 6, 122), rgb(0x00, 0x00, 0xF8));
    assert!(field.digest().is_some());
}

fn install_64x2_ccb(sys: &mut System<Tdo>) {
    // 64x2 unpacked uncoded 16bpp CEL at DRAM 0x1000:
    // Row 0 = 64 pixels of 0x7C00 (col 0 = 0x7C01), Row 1 = 64 pixels of 0x03E0.
    // WOFFSET10 = 30 -> stride = (30 + 2) * 4 = 128 bytes = 64 halfwords/row.
    let mut row0 = [0x7C00_7C00_u32; 32];
    let row1 = [0x03E0_03E0_u32; 32];
    row0[0] = 0x7C01_7C00;
    write_dram_words(sys, 0x1000, &row0);
    write_dram_words(sys, 0x1080, &row1);

    let ccb: [u32; 12] = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW,
        0,
        0x0000_1000,
        0,
        0,
        0,
        1 << 20, // HDX = 1.0
        0,
        0,
        1 << 16,                     // VDY = 1.0
        (1 << 6) | (1 << 4) | 6,     // VCNT=1 (2 rows), LINEAR, 16bpp
        (30 << 16) | (1 << 12) | 63, // WOFFSET10=30, TLLSB=01, TLHPCNT=63 (64px)
    ];
    write_dram_words(sys, 0x0200, &ccb);
}

#[test]
fn mid_draw_cpu_vram_read_and_cel_observation_hooks() {
    let mut sys = boot_cel_rom(ROM_CEL_MID_DRAW_READ);
    install_64x2_ccb(&mut sys);

    let budget = 2 * u64::from(sys.tdo_timebase().line());
    let mut inspect = Inspect::trace(CelTrace::default(), TableKind::Exact);
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_until(&mut inspect, Time::tdo(budget), &mut slot),
        RunOutcome::Reached(Time::tdo(budget))
    );

    // Mid-draw read of col 63 saw 0 (unwritten), polling saw SPRON active (>= 1),
    // post-draw col 0 & col 63 saw both rendered LRFORM rows, and SPREND is set.
    assert_eq!(sys.tdo_registers().r[5], 0x0000_0000);
    assert!(sys.tdo_registers().r[6] >= 1);
    assert_eq!(sys.tdo_registers().r[7], 0x7C01_03E0);
    assert_eq!(sys.tdo_registers().r[8], 0x7C00_03E0);
    assert_eq!(
        sys.tdo_registers().r[9] & (cel_status::SPRON | cel_status::SPREND),
        cel_status::SPREND
    );

    // Verify CCB start/end hooks and MADAM_CEL_MASTER_ID Cycle + Before/After probes.
    assert!(inspect.obs.applies.iter().any(|a| {
        a.source == BusSourceId::Master(MADAM_CEL_MASTER_ID)
            && a.class == Class::Start
            && a.addr == 0x0000_0200
    }));
    assert!(inspect.obs.applies.iter().any(|a| {
        a.source == BusSourceId::Master(MADAM_CEL_MASTER_ID)
            && a.class == Class::Sample
            && a.addr == 0x0000_0200
    }));
    assert!(inspect.obs.cycles.iter().any(|&(m, ev)| matches!(
        ev,
        Event::Cycle {
            kind: CycleKind::Read,
            addr: 0x0000_0200,
            ..
        } if m == MADAM_CEL_MASTER_ID
    )));
    assert!(inspect.obs.probes.iter().any(|&p| matches!(
        p,
        ProbeEvent::Before {
            master: MADAM_CEL_MASTER_ID,
            addr: 0x0020_0000,
            kind: CycleKind::Write,
            ..
        }
    )));
    assert!(inspect.obs.probes.iter().any(|&p| matches!(
        p,
        ProbeEvent::After {
            master: MADAM_CEL_MASTER_ID,
            addr: 0x0020_0000,
            kind: CycleKind::Write,
            data: 0x7C01,
            ..
        }
    )));
}

fn setup_single_pixel_cel(sys: &mut System<Tdo>, color: u16) {
    write_dram_words(sys, 0x1000, &[u32::from(color) << 16, 0]);
    let ccb: [u32; 12] = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW,
        0,
        0x0000_1000,
        0,
        0,
        0,
        1 << 20,
        0,
        0,
        1 << 16,
        (1 << 4) | 6, // 1x1, LINEAR, 16bpp
        1 << 12,      // TLLSB=01, TLHPCNT=0
    ];
    write_dram_words(sys, 0x0200, &ccb);
}

#[test]
fn tie_witness_a_cel_vram_write_vs_vdl_sam_capture() {
    // Discover the exact VRAM write commit edge `t_cel` of our 1-pixel CEL.
    let mut probe = boot_cel_rom(ROM_CEL_SPR_FIQ);
    setup_single_pixel_cel(&mut probe, 0x03E0); // green
    let line = u64::from(probe.tdo_timebase().line());
    let dot = u64::from(probe.tdo_timebase().dot());
    let mut inspect = Inspect::trace(CelTrace::default(), TableKind::Exact);
    let mut slot = probe.slot();
    let probe_end = Time::tdo(2 * line);
    assert_eq!(
        probe.run_until(&mut inspect, probe_end, &mut slot),
        RunOutcome::Reached(probe_end)
    );
    let t_cel = inspect
        .obs
        .cycles
        .iter()
        .find_map(|&(m, ev)| match ev {
            Event::Cycle {
                addr: 0x0020_0000,
                kind: CycleKind::Write,
                effect,
                ..
            } if m == MADAM_CEL_MASTER_ID => Some(effect),
            _ => None,
        })
        .expect("CEL pixel write recorded");

    // Pre-seed VRAM row 0 (0x0020_0000) with red (0xFC00 -> 0x00F8_0000).
    // Self-linked persistence=1 VDL reloads row 0 on both line 5 and line 6.
    // CEL overwrites row 0 col 0 with green (0x83E0 -> 0x0000_F800).
    // delta = -1: CEL commits at t_cap - 1 -> line 5 sees NEW green.
    // delta =  0: CEL commits at t_cap     -> Step 2 SAM capture beats Step 4 CEL -> line 5 sees OLD red, line 6 sees NEW green.
    // delta = +1: CEL commits at t_cap + 1 -> line 5 sees OLD red, line 6 sees NEW green.
    let red = PixelCode::rgb888(SourceId::TdoClio, Some([0xF8, 0x00, 0x00]));
    let green = PixelCode::rgb888(SourceId::TdoClio, Some([0x00, 0xF8, 0x00]));
    for (delta, expect_line5, expect_line6) in [
        (-1i64, green, green),
        (0i64, red, green),
        (1i64, red, green),
    ] {
        let mut sys = boot_cel_rom(ROM_CEL_SPR_FIQ);
        setup_single_pixel_cel(&mut sys, 0x03E0);
        write_vram_words(&mut sys, 0x0000, &[0xFC00_FC00]);
        install_bypass_vdl(&mut sys, 0x0000_0000, true);

        let t_capture = if delta < 0 {
            t_cel + 1
        } else {
            t_cel - u64::try_from(delta).unwrap()
        };
        let t_align = t_capture - dot;
        let mut s = sys.slot();
        assert_eq!(
            sys.run_tdo_until_video(Time::tdo(t_align), &mut s, &mut ()),
            RunOutcome::Reached(Time::tdo(t_align))
        );
        // Align CLIO raster to end of line 4 so line 5 VDL capture lands at `t_capture`.
        sys.machine.sys.bus.clio.set_vcnt(4);
        sys.machine.sys.bus.clio.set_hcnt(779);
        let _ = sys.machine.sys.bus.clio.render_blank_dot();
        sys.machine.sys.bus.board.dot_epoch = t_align;

        let mut log = DotLog::default();
        let end = Time::tdo(t_capture + 2 * line);
        assert_eq!(
            sys.run_tdo_until_video(end, &mut s, &mut log),
            RunOutcome::Reached(end)
        );
        let line5 = log
            .0
            .iter()
            .find(|&&(r, t, _)| r == 5 && t == t_capture + 120 * dot)
            .expect("line 5 col 0");
        let line6 = log
            .0
            .iter()
            .find(|&&(r, t, _)| r == 6 && t == t_capture + line + 120 * dot)
            .expect("line 6 col 0");
        assert_eq!(line5.2, expect_line5, "delta={delta} line 5");
        assert_eq!(line6.2, expect_line6, "delta={delta} line 6");
    }
}

#[test]
fn tie_witness_b_cel_vram_write_vs_cpu_read() {
    // Pre-seed VRAM 0x0020_0000 with 0x1111_2222; CEL writes high halfword 0x7C00 -> 0x7C00_2222.
    // Sweep 0..=25 DRAM NOPs (2 B-ticks each) between SPRSTRT and `ldr r7, [r3]` to witness
    // all three ADR-0026 single-RAM-port regimes across the 44-B-tick CCB setup boundary:
    //   - `t+1`: CPU read commits before CEL write (`t_cpu_effect < t_cel_effect`) -> r7 == OLD.
    //   - `t`  : CEL wins the free RAM slot ahead of CPU (`t_cel_effect == t_cpu_grant`) -> r7 == NEW.
    //   - `t-1`: CEL already committed before CPU read (`t_cel_effect < t_cpu_grant`) -> r7 == NEW.
    let mut saw_before = false;
    let mut saw_tie = false;
    let mut saw_after = false;

    for nops in 0..=25usize {
        let mut sys = boot_cel_rom(ROM_CEL_DRAM_LAUNCH);
        setup_single_pixel_cel(&mut sys, 0x7C00);
        write_vram_words(&mut sys, 0x0000, &[0x1111_2222]);

        let mut code = Vec::with_capacity(nops + 3);
        code.push(0xE581_0100); // str r0, [r1, #0x100] ; SPRSTRT
        for _ in 0..nops {
            code.push(0xE1A0_0000); // mov r0, r0 (NOP, 2 B-ticks in DRAM)
        }
        code.push(0xE593_7000); // ldr r7, [r3] ; read VRAM 0x0020_0000
        code.push(0xEAFF_FFFE); // b .
        write_dram_words(&mut sys, 0x0400, &code);

        let line = u64::from(sys.tdo_timebase().line());
        let mut inspect = Inspect::trace(CelTrace::default(), TableKind::Exact);
        let mut slot = sys.slot();
        assert_eq!(
            sys.run_until(&mut inspect, Time::tdo(line), &mut slot),
            RunOutcome::Reached(Time::tdo(line))
        );

        let t_cel_effect = inspect
            .obs
            .cycles
            .iter()
            .find_map(|&(m, ev)| match ev {
                Event::Cycle {
                    addr: 0x0020_0000,
                    kind: CycleKind::Write,
                    effect,
                    ..
                } if m == MADAM_CEL_MASTER_ID => Some(effect),
                _ => None,
            })
            .expect("CEL write edge");
        let (t_cpu_grant, t_cpu_effect) = inspect
            .obs
            .cycles
            .iter()
            .find_map(|&(m, ev)| match ev {
                Event::Cycle {
                    addr: 0x0020_0000,
                    kind: CycleKind::Read,
                    grant,
                    effect,
                    ..
                } if m == ARM_MASTER_ID => Some((grant, effect)),
                _ => None,
            })
            .expect("CPU VRAM read edge");

        let r7 = sys.tdo_registers().r[7];
        assert_eq!(sys.tdo_peek_word(0x0020_0000), 0x7C00_2222);

        if t_cpu_effect < t_cel_effect {
            assert_eq!(r7, 0x1111_2222, "nops={nops} CPU before CEL");
            saw_before = true;
        } else if t_cel_effect == t_cpu_grant {
            assert_eq!(r7, 0x7C00_2222, "nops={nops} exact free-slot tie");
            saw_tie = true;
        } else {
            assert!(t_cel_effect < t_cpu_grant);
            assert_eq!(r7, 0x7C00_2222, "nops={nops} CPU after CEL");
            saw_after = true;
        }
    }

    assert!(saw_before, "expected CPU-before-CEL (t+1) witness");
    assert!(saw_tie, "expected exact free-slot tie (t) witness");
    assert!(saw_after, "expected CPU-after-CEL (t-1) witness");
}

#[test]
fn tie_witness_c_cel_spr_irq_vs_arm60_fiq_sample() {
    // Discover exact tick `t_irq` where the 1-pixel CEL completes and raises CLIO INT0 bit 9.
    let mut probe = boot_cel_rom(ROM_CEL_SPR_FIQ);
    setup_single_pixel_cel(&mut probe, 0x7C00);
    let line = u64::from(probe.tdo_timebase().line());
    let mut inspect = Inspect::trace(CelTrace::default(), TableKind::Exact);
    let mut slot = probe.slot();
    assert_eq!(
        probe.run_until(&mut inspect, Time::tdo(line), &mut slot),
        RunOutcome::Reached(Time::tdo(line))
    );
    let t_irq = inspect
        .obs
        .applies
        .iter()
        .find_map(|a| {
            (a.source == BusSourceId::Master(MADAM_CEL_MASTER_ID) && a.class == Class::Sample)
                .then_some(a.at.edge)
        })
        .expect("CEL CCB-end hook recorded");

    // t-1 (cut at t_irq): before Step 4 raises SPR IRQ -> FIQ not asserted, r5 == 0.
    let mut sys = boot_cel_rom(ROM_CEL_SPR_FIQ);
    setup_single_pixel_cel(&mut sys, 0x7C00);
    run_to(&mut sys, t_irq);
    assert!(!sys.tdo_clio().fiq_asserted());
    assert_eq!(sys.tdo_registers().r[5], 0);

    // t (half-open [t_irq, t_irq + 1)): Step 4 raises INT0 bit 9 (SPR), Step 5
    // samples pre-t_irq nFIQ (still 0), Step 6 settles fiq_line = true with fiq_since = t_irq + 1.
    run_to(&mut sys, t_irq + 1);
    assert!(sys.tdo_clio().fiq_asserted());
    assert!(sys.machine.sys.bus.board.fiq_line);
    assert_eq!(sys.machine.sys.bus.board.fiq_since, t_irq + 1);
    assert_eq!(sys.tdo_registers().r[5], 0);

    // t+1 and onward: next legal ARM60 sample edge accepts FIQ and runs W1C ack.
    run_to(&mut sys, line);
    assert_eq!(sys.tdo_registers().r[5], 1);
    assert_eq!(sys.tdo_registers().r[6], 1 << 9);
    assert_eq!(sys.tdo_clio().int0_pending_effective() & (1 << 9), 0);
}

fn verify_cel_cut_round_trips(
    make: &impl Fn() -> System<Tdo>,
    label: &str,
    cut: u64,
    end: u64,
    bus_p: u64,
    expected_phase: CelPhase,
    expected_digests: (u64, u64),
) {
    let (straight_pos, straight_file) = expected_digests;
    let mut split = make();
    run_to(&mut split, cut);
    assert_eq!(
        split.tdo_peek_cel_state().phase,
        expected_phase,
        "{label} cut phase"
    );

    // 1. Slot save/restore + Exact resume.
    let mut save_slot = split.slot();
    split.save(&mut save_slot).unwrap();
    run_to(&mut split, cut + 4 * bus_p);
    split.load(&mut save_slot).unwrap();
    let mut exact = Inspect::trace(CelTrace::default(), TableKind::Exact);
    let mut run_slot = split.slot();
    assert_eq!(
        split.run_until(&mut exact, Time::tdo(end), &mut run_slot),
        RunOutcome::Reached(Time::tdo(end))
    );
    assert_eq!(
        xxh64(0, &positional_bytes(&split)),
        straight_pos,
        "{label} Slot+Exact"
    );

    // 2. Positional round-trip into a fresh machine, resumed in Play.
    let mut pos_src = make();
    run_to(&mut pos_src, cut);
    let pos_wire = positional_bytes(&pos_src);
    let mut from_pos = make();
    let mut scratch = from_pos.state_scratch();
    from_pos
        .tdo_load_positional(&pos_wire, &mut scratch)
        .unwrap();
    run_to(&mut from_pos, end);
    assert_eq!(
        xxh64(0, &positional_bytes(&from_pos)),
        straight_pos,
        "{label} Positional"
    );
    assert_eq!(
        xxh64(0, &file_bytes(&from_pos)),
        straight_file,
        "{label} Positional File"
    );

    // 3. File round-trip into a fresh machine, resumed in Play.
    let file_wire = file_bytes(&pos_src);
    let mut from_file = make();
    let mut tools = from_file.tdo_file_tools().unwrap();
    from_file.tdo_load_file(&file_wire, &mut tools).unwrap();
    run_to(&mut from_file, end);
    assert_eq!(
        xxh64(0, &positional_bytes(&from_file)),
        straight_pos,
        "{label} File"
    );
    assert_eq!(
        xxh64(0, &file_bytes(&from_file)),
        straight_file,
        "{label} File digest"
    );
}

#[test]
fn play_exact_mode_switch_and_mid_ccb_mid_pixel_slot_positional_file_round_trips() {
    let make = || {
        let mut sys = boot_cel_rom(ROM_CEL_MID_DRAW_READ);
        install_64x2_ccb(&mut sys);
        sys
    };

    // Discover a mid-CCB (`SetupWait`) tick and a mid-pixel (`ScanPixel`) tick.
    let mut probe = make();
    let line = u64::from(probe.tdo_timebase().line());
    let end = 2 * line;
    let mut trace = Inspect::trace(CelTrace::default(), TableKind::Exact);
    let mut p_slot = probe.slot();
    assert_eq!(
        probe.run_until(&mut trace, Time::tdo(end), &mut p_slot),
        RunOutcome::Reached(Time::tdo(end))
    );
    let fetch_at = trace
        .obs
        .cycles
        .iter()
        .find_map(|&(m, ev)| match ev {
            Event::Cycle {
                kind: CycleKind::Read,
                effect,
                ..
            } if m == MADAM_CEL_MASTER_ID => Some(effect),
            _ => None,
        })
        .expect("CCB fetch edge");
    let mid_pixel_at = trace
        .obs
        .cycles
        .iter()
        .filter_map(|&(m, ev)| match ev {
            Event::Cycle {
                kind: CycleKind::Write,
                effect,
                ..
            } if m == MADAM_CEL_MASTER_ID => Some(effect),
            _ => None,
        })
        .nth(30)
        .expect("30th pixel commit edge");

    let bus_p = u64::from(probe.tdo_timebase().dspp());
    let mid_ccb_cut = fetch_at + 5 * bus_p + 17;
    let mid_pixel_cut = mid_pixel_at + 13;

    // Uninterrupted Play baseline.
    let mut straight = make();
    run_to(&mut straight, end);
    let straight_pos = xxh64(0, &positional_bytes(&straight));
    let straight_file = xxh64(0, &file_bytes(&straight));

    // Exact run must match Play bit-for-bit.
    assert_eq!(xxh64(0, &positional_bytes(&probe)), straight_pos);
    assert_eq!(xxh64(0, &file_bytes(&probe)), straight_file);

    for (label, cut, expected_phase) in [
        ("mid-CCB SetupWait", mid_ccb_cut, CelPhase::SetupWait),
        ("mid-pixel ScanPixel", mid_pixel_cut, CelPhase::ScanPixel),
    ] {
        verify_cel_cut_round_trips(
            &make,
            label,
            cut,
            end,
            bus_p,
            expected_phase,
            (straight_pos, straight_file),
        );
    }
}

#[test]
#[ignore = "needs local panafz1.bin via TOP_3DO_FZ1_BIOS"]
fn fz1_usa_stock_bios_no_disc_boot_screen_milestone_a_smoke() {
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

    let boot = || {
        let firmware =
            TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, raw.clone().into_boxed_slice(), None)
                .expect("stock FZ-1 USA firmware admission");
        System::<Tdo>::tdo_power_on(TdoConfig::stock(TdoProfile::Fz1Usa), firmware, INSTANCE)
            .expect("power on FZ-1 USA")
    };

    let mut sys = boot();
    let mut arena = TdoVideoArena::new();
    let mut slot = sys.slot();
    let mut prev_file = file_bytes(&sys);
    let mut captured_digest: Option<u64> = None;
    let mut captured_field_idx = 0usize;
    let mut captured_non_blank = 0usize;

    // Run up to 300 NTSC fields (~5.0 emulated seconds) until video setup is
    // reached and active scanout emits a non-blank boot screen field.
    for field_idx in 0..300usize {
        prev_file = file_bytes(&sys);
        let spec = sys.tdo_field();
        let mut writer = arena.writer();
        assert_eq!(
            sys.run_tdo_field(spec, &mut slot, &mut writer),
            RunOutcome::Reached(spec.target)
        );
        let field = sys.finish_tdo_field(spec, writer).unwrap();
        let non_blank = field.codes.iter().filter(|code| code.0 != 0).count();
        if sys.tdo_video_setup_reached() && non_blank > 0 {
            captured_digest = field.digest();
            captured_field_idx = field_idx;
            captured_non_blank = non_blank;
            break;
        }
    }

    assert!(
        sys.tdo_video_setup_reached(),
        "FZ-1 USA stock BIOS did not reach video setup within 300 fields"
    );
    let digest = captured_digest.expect("FZ-1 USA no-disc BIOS boot screen remained blank");
    assert!(captured_non_blank > 0);
    std::eprintln!(
        "Milestone A FZ-1 USA BIOS no-disc boot screen (field {captured_field_idx}, \
         {captured_non_blank} non-blank dots): VID2 digest = 0x{digest:016x}"
    );

    // Deterministic replay check via File savestate from the start of the captured field.
    let mut replay = boot();
    let mut tools = replay.tdo_file_tools().unwrap();
    replay.tdo_load_file(&prev_file, &mut tools).unwrap();
    let replay_spec = replay.tdo_field();
    let mut replay_arena = TdoVideoArena::new();
    let mut replay_slot = replay.slot();
    let mut replay_writer = replay_arena.writer();
    assert_eq!(
        replay.run_tdo_field(replay_spec, &mut replay_slot, &mut replay_writer),
        RunOutcome::Reached(replay_spec.target)
    );
    let replay_field = replay.finish_tdo_field(replay_spec, replay_writer).unwrap();
    assert_eq!(replay_field.digest(), Some(digest));
    assert_eq!(xxh64(0, &file_bytes(&replay)), xxh64(0, &file_bytes(&sys)));
}

fn hex_lower(bytes: &[u8]) -> alloc::string::String {
    use core::fmt::Write as _;
    let mut out = alloc::string::String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

struct BitPack {
    bytes: Vec<u8>,
    bit_pos: usize,
}

impl BitPack {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            bit_pos: 0,
        }
    }

    fn push(&mut self, value: u32, width: u8) {
        for shift in (0..width).rev() {
            let bit = ((value >> shift) & 1) != 0;
            let byte_idx = self.bit_pos >> 3;
            let bit_in_byte = 7 - (self.bit_pos & 7);
            if byte_idx >= self.bytes.len() {
                self.bytes.push(0);
            }
            if bit {
                self.bytes[byte_idx] |= 1 << bit_in_byte;
            }
            self.bit_pos += 1;
        }
    }

    fn finish_words(mut self, min_words: usize) -> Vec<u32> {
        let target_bytes = self.bytes.len().div_ceil(4).max(min_words) * 4;
        self.bytes.resize(target_bytes, 0);
        self.bytes
            .chunks_exact(4)
            .map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }
}

fn boot_cel_rom_with_override(
    words: &[(u32, u32)],
    patch_off: u32,
    patch_word: u32,
) -> System<Tdo> {
    let mut rom = build_rom(words);
    let idx = usize::try_from(patch_off).unwrap();
    rom[idx..idx + 4].copy_from_slice(&patch_word.to_be_bytes());
    let firmware = TdoFirmware::synthetic(rom, None).unwrap();
    System::<Tdo>::tdo_power_on(TdoConfig::stock(TdoProfile::Fz1Usa), firmware, INSTANCE).unwrap()
}

fn install_cel2_vid2_ccb_list(sys: &mut System<Tdo>) {
    install_cel2_vid2_unpacked_ccbs(sys);
    install_cel2_vid2_packed_ccbs(sys);
}

fn install_cel2_vid2_unpacked_ccbs(sys: &mut System<Tdo>) {
    // 32-entry PLUT at DRAM 0x0800.
    let mut plut = [0u16; 32];
    plut[1] = 0x7C00; // red
    plut[2] = 0x03E0; // green
    plut[3] = 0x001F; // blue
    plut[4] = 0x7FE0; // yellow
    plut[5] = 0x7C1F; // magenta
    plut[17] = 0x03FF; // cyan (4bpp PLUTA=0x08 + 1)
    plut[18] = 0x7FFF; // white (4bpp PLUTA=0x08 + 2)
    let mut plut_words = [0u32; 16];
    for i in 0..16usize {
        plut_words[i] = (u32::from(plut[i * 2]) << 16) | u32::from(plut[i * 2 + 1]);
    }
    write_dram_words(sys, 0x0800, &plut_words);

    // CCB #1 (0x0200): 6bpp coded unpacked LRFORM (1 pair = 2 rows, 2 px/row) + LDPLUT.
    // Even row: [1, 2] -> 0x0420; Odd row: [3, 4] -> 0x0C40.
    write_dram_words(sys, 0x1000, &[0x0420_0C40, 0]);
    let ccb_lr6: [u32; 12] = [
        ccb_flags::NPABS
            | ccb_flags::SPABS
            | ccb_flags::PPABS
            | ccb_flags::LDSIZE
            | ccb_flags::LDPLUT
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW,
        0x0000_0240,
        0x0000_1000,
        0x0000_0800,
        0,
        0,
        1 << 20,
        0,
        0,
        1 << 16,
        4,             // VCNT=0 (1 pair = 2 rows), coded 6bpp
        (1 << 11) | 1, // LRFORM=1, TLHPCNT=1 (2 px)
    ];
    write_dram_words(sys, 0x0200, &ccb_lr6);

    // CCB #2 (0x0240): 4bpp coded unpacked with PLUTA=0x08, SKIPX=1 at (2, 0).
    write_dram_words(sys, 0x1040, &[0x0120_0000, 0]);
    let ccb_4p: [u32; 8] = [
        ccb_flags::NPABS
            | ccb_flags::SPABS
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | 0x08,
        0x0000_0280,
        0x0000_1040,
        0,
        2 << 16,
        0,
        (1 << 24) | 3, // SKIPX=1, coded 4bpp
        2,             // TLHPCNT=2 (3 total -> 2 retained)
    ];
    write_dram_words(sys, 0x0240, &ccb_4p);
}

fn install_cel2_vid2_packed_ccbs(sys: &mut System<Tdo>) {
    // CCB #3 (0x0280): 1bpp coded packed (`WOFFSET8`, PLUTA=0x02 -> 4/5), BGND=1 at (0, 2).
    // lit(1): [0] (yellow), transp(1) (leaves background), rep(2): 1 (magenta), EOL.
    let mut p1 = BitPack::new();
    p1.push(0, 8);
    p1.push(1, 2);
    p1.push(0, 6);
    p1.push(0, 1);
    p1.push(2, 2);
    p1.push(0, 6);
    p1.push(3, 2);
    p1.push(1, 6);
    p1.push(1, 1);
    p1.push(0, 2);
    write_dram_words(sys, 0x1080, &p1.finish_words(2));
    let ccb_1p: [u32; 7] = [
        ccb_flags::NPABS
            | ccb_flags::SPABS
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | ccb_flags::PACKED
            | ccb_flags::BGND
            | 0x02,
        0x0000_02C0,
        0x0000_1080,
        0,
        0,
        2 << 16,
        1, // VCNT=0, coded 1bpp
    ];
    write_dram_words(sys, 0x0280, &ccb_1p);

    // CCB #4 (0x02C0, LAST): 8bpp uncoded packed (`WOFFSET10`), REP8=1, BGND=1 at (0, 3).
    let mut p8 = BitPack::new();
    p8.push(0, 16);
    p8.push(1, 2);
    p8.push(1, 6);
    p8.push(0xE3, 8);
    p8.push(0x00, 8);
    p8.push(0, 2);
    write_dram_words(sys, 0x10C0, &p8.finish_words(2));
    let ccb_8p: [u32; 7] = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | ccb_flags::PACKED
            | ccb_flags::BGND,
        0,
        0x0000_10C0,
        0,
        0,
        3 << 16,
        (1 << 4) | (1 << 3) | 5, // LINEAR, REP8=1, 8bpp
    ];
    write_dram_words(sys, 0x02C0, &ccb_8p);
}

#[test]
fn synthetic_cel2_coded_packed_plut_lrform_golden_through_vid2() {
    // Patch ROM_CEL_SPR_FIQ literal CCOBCTL0 at 0x00A4 to 0x6010_0000 (BIT15=1, BIT0=math, IPNLSB=bit0).
    let mut sys = boot_cel_rom_with_override(ROM_CEL_SPR_FIQ, 0x00A4, 0x6010_0000);
    install_cel2_vid2_ccb_list(&mut sys);
    install_bypass_vdl(&mut sys, 0x10_2030, false);

    let f0 = sys.tdo_field();
    let mut arena = TdoVideoArena::new();
    let mut slot = sys.slot();
    let mut writer = arena.writer();
    assert_eq!(
        sys.run_tdo_field(f0, &mut slot, &mut writer),
        RunOutcome::Reached(f0.target)
    );
    let field = sys.finish_tdo_field(f0, writer).unwrap();

    assert_eq!(sys.tdo_registers().r[5], 1);
    assert_eq!(sys.tdo_registers().r[6], 1 << 9);
    assert!(!sys.tdo_cel_busy());

    let rgb = |r, g, b| PixelCode::rgb888(SourceId::TdoClio, Some([r, g, b]));
    assert_eq!(dot_code_at(&field, 5, 120), rgb(0xF8, 0x00, 0x00)); // 6bpp LRFORM red
    assert_eq!(dot_code_at(&field, 5, 122), rgb(0x00, 0xF8, 0x00)); // 6bpp LRFORM green
    assert_eq!(dot_code_at(&field, 5, 124), rgb(0x00, 0xF8, 0xF8)); // 4bpp PLUTA cyan
    assert_eq!(dot_code_at(&field, 5, 126), rgb(0xF8, 0xF8, 0xF8)); // 4bpp PLUTA white
    assert_eq!(dot_code_at(&field, 6, 120), rgb(0x00, 0x00, 0xF8)); // 6bpp LRFORM blue
    assert_eq!(dot_code_at(&field, 6, 122), rgb(0xF8, 0xF8, 0x00)); // 6bpp LRFORM yellow
    assert_eq!(dot_code_at(&field, 7, 120), rgb(0xF8, 0xF8, 0x00)); // 1bpp packed yellow
    assert_eq!(dot_code_at(&field, 7, 122), rgb(0x10, 0x20, 0x30)); // packed transparent -> bg
    assert_eq!(dot_code_at(&field, 7, 124), rgb(0xF8, 0x00, 0xF8)); // 1bpp packed repeat magenta
    assert_eq!(dot_code_at(&field, 7, 126), rgb(0xF8, 0x00, 0xF8)); // 1bpp packed repeat magenta
    assert_eq!(dot_code_at(&field, 8, 120), rgb(0xF8, 0x00, 0xF8)); // 8bpp packed REP8 magenta
    assert_eq!(dot_code_at(&field, 8, 122), rgb(0x08, 0x00, 0x00)); // 8bpp packed BGND black->0x0400
}

fn setup_packed_transp_plus_pixel_cel(sys: &mut System<Tdo>, color: u16) {
    // 1-row packed uncoded 16bpp (`WOFFSET10 = 0`): transp(2) + lit(1): [color] + EOL.
    // Writes `color` to col 2 (VRAM 0x0020_0008).
    let mut pk = BitPack::new();
    pk.push(0, 16);
    pk.push(2, 2);
    pk.push(1, 6); // transp count=2 -> advances X from 0 to 2
    pk.push(1, 2);
    pk.push(0, 6); // lit count=1
    pk.push(u32::from(color), 16);
    pk.push(0, 2);
    write_dram_words(sys, 0x1000, &pk.finish_words(2));

    let ccb: [u32; 11] = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | ccb_flags::PACKED,
        0,
        0x0000_1000,
        0,
        0,
        0,
        1 << 20,
        0,
        0,
        1 << 16,
        (1 << 4) | 6, // LINEAR, 16bpp
    ];
    write_dram_words(sys, 0x0200, &ccb);
}

#[test]
fn tie_witness_packed_row_transparent_cost_vs_vdl_sam_capture() {
    let mut probe = boot_cel_rom_with_override(ROM_CEL_SPR_FIQ, 0x00A4, 0x6010_0000);
    setup_packed_transp_plus_pixel_cel(&mut probe, 0x03E0);
    let line = u64::from(probe.tdo_timebase().line());
    let dot = u64::from(probe.tdo_timebase().dot());
    let mut inspect = Inspect::trace(CelTrace::default(), TableKind::Exact);
    let mut slot = probe.slot();
    assert_eq!(
        probe.run_until(&mut inspect, Time::tdo(2 * line), &mut slot),
        RunOutcome::Reached(Time::tdo(2 * line))
    );
    let t_cel = inspect
        .obs
        .cycles
        .iter()
        .find_map(|&(m, ev)| match ev {
            Event::Cycle {
                addr: 0x0020_0008,
                kind: CycleKind::Write,
                effect,
                ..
            } if m == MADAM_CEL_MASTER_ID => Some(effect),
            _ => None,
        })
        .expect("packed CEL pixel write to col 2");

    let red = PixelCode::rgb888(SourceId::TdoClio, Some([0xF8, 0x00, 0x00]));
    let green = PixelCode::rgb888(SourceId::TdoClio, Some([0x00, 0xF8, 0x00]));
    for (delta, expect_line5, expect_line6) in [
        (-1i64, green, green),
        (0i64, red, green),
        (1i64, red, green),
    ] {
        let mut sys = boot_cel_rom_with_override(ROM_CEL_SPR_FIQ, 0x00A4, 0x6010_0000);
        setup_packed_transp_plus_pixel_cel(&mut sys, 0x03E0);
        write_vram_words(&mut sys, 0x0008, &[0xFC00_FC00]);
        install_bypass_vdl(&mut sys, 0x0000_0000, true);

        let t_capture = if delta < 0 {
            t_cel + 1
        } else {
            t_cel - u64::try_from(delta).unwrap()
        };
        let t_align = t_capture - dot;
        let mut s = sys.slot();
        assert_eq!(
            sys.run_tdo_until_video(Time::tdo(t_align), &mut s, &mut ()),
            RunOutcome::Reached(Time::tdo(t_align))
        );
        sys.machine.sys.bus.clio.set_vcnt(4);
        sys.machine.sys.bus.clio.set_hcnt(779);
        let _ = sys.machine.sys.bus.clio.render_blank_dot();
        sys.machine.sys.bus.board.dot_epoch = t_align;

        let mut log = DotLog::default();
        let end = Time::tdo(t_capture + 2 * line);
        assert_eq!(
            sys.run_tdo_until_video(end, &mut s, &mut log),
            RunOutcome::Reached(end)
        );
        let line5 = log
            .0
            .iter()
            .find(|&&(r, t, _)| r == 5 && t == t_capture + 124 * dot)
            .expect("line 5 col 2");
        let line6 = log
            .0
            .iter()
            .find(|&&(r, t, _)| r == 6 && t == t_capture + line + 124 * dot)
            .expect("line 6 col 2");
        assert_eq!(line5.2, expect_line5, "packed delta={delta} line 5");
        assert_eq!(line6.2, expect_line6, "packed delta={delta} line 6");
    }
}

#[test]
fn tie_witness_packed_row_transparent_cost_vs_cpu_vram_read() {
    let mut saw_before = false;
    let mut saw_tie = false;
    let mut saw_after = false;

    for nops in 0..=30usize {
        let mut sys = boot_cel_rom_with_override(ROM_CEL_DRAM_LAUNCH, 0x0090, 0x2010_0000);
        setup_packed_transp_plus_pixel_cel(&mut sys, 0x03E0);
        write_vram_words(&mut sys, 0x0008, &[0x1111_2222]);

        let mut code = Vec::with_capacity(nops + 3);
        code.push(0xE581_0100); // str r0, [r1, #0x100] ; SPRSTRT
        for _ in 0..nops {
            code.push(0xE1A0_0000); // nop
        }
        code.push(0xE593_7008); // ldr r7, [r3, #8] ; read VRAM 0x0020_0008 (col 2)
        code.push(0xEAFF_FFFE); // b .
        write_dram_words(&mut sys, 0x0400, &code);

        let line = u64::from(sys.tdo_timebase().line());
        let mut inspect = Inspect::trace(CelTrace::default(), TableKind::Exact);
        let mut slot = sys.slot();
        assert_eq!(
            sys.run_until(&mut inspect, Time::tdo(line), &mut slot),
            RunOutcome::Reached(Time::tdo(line))
        );

        let t_cel_effect = inspect
            .obs
            .cycles
            .iter()
            .find_map(|&(m, ev)| match ev {
                Event::Cycle {
                    addr: 0x0020_0008,
                    kind: CycleKind::Write,
                    effect,
                    ..
                } if m == MADAM_CEL_MASTER_ID => Some(effect),
                _ => None,
            })
            .expect("packed CEL write edge");
        let (t_cpu_grant, t_cpu_effect) = inspect
            .obs
            .cycles
            .iter()
            .find_map(|&(m, ev)| match ev {
                Event::Cycle {
                    addr: 0x0020_0008,
                    kind: CycleKind::Read,
                    grant,
                    effect,
                    ..
                } if m == ARM_MASTER_ID => Some((grant, effect)),
                _ => None,
            })
            .expect("CPU VRAM read edge");

        let r7 = sys.tdo_registers().r[7];
        assert_eq!(sys.tdo_peek_word(0x0020_0008), 0x03E0_2222);

        if t_cpu_effect < t_cel_effect {
            assert_eq!(r7, 0x1111_2222, "packed nops={nops} CPU before CEL");
            saw_before = true;
        } else if t_cel_effect == t_cpu_grant {
            assert_eq!(r7, 0x03E0_2222, "packed nops={nops} exact free-slot tie");
            saw_tie = true;
        } else {
            assert!(t_cel_effect < t_cpu_grant);
            assert_eq!(r7, 0x03E0_2222, "packed nops={nops} CPU after CEL");
            saw_after = true;
        }
    }

    assert!(saw_before, "expected packed CPU-before-CEL (t+1) witness");
    assert!(saw_tie, "expected packed exact free-slot tie (t) witness");
    assert!(saw_after, "expected packed CPU-after-CEL (t-1) witness");
}

fn install_2row_packed_4bpp_ccb(sys: &mut System<Tdo>) {
    // 16-entry PLUT at DRAM 0x0800 (non-zero distinct RGB555 entries 1..=15).
    let mut plut = [0u32; 8];
    for i in 0..8usize {
        let a = u16::try_from(i * 2).unwrap();
        let b = u16::try_from(i * 2 + 1).unwrap();
        let pa = if a == 0 { 0 } else { (a << 10) | (a << 5) | a };
        let pb = (b << 10) | (b << 5) | b;
        plut[i] = (u32::from(pa) << 16) | u32::from(pb);
    }
    write_dram_words(sys, 0x0800, &plut);

    // Row 0 (`WOFFSET8 = 2` -> 16B): lit(16) + transp(4) + rep(16) + EOL.
    let mut r0 = BitPack::new();
    r0.push(2, 8);
    r0.push(1, 2);
    r0.push(15, 6);
    for i in 0..16u32 {
        r0.push((i % 15) + 1, 4);
    }
    r0.push(2, 2);
    r0.push(3, 6);
    r0.push(3, 2);
    r0.push(15, 6);
    r0.push(7, 4);
    r0.push(0, 2);
    write_dram_words(sys, 0x1000, &r0.finish_words(4));

    // Row 1 (`WOFFSET8 = 2` -> 16B at 0x1010): lit(8) + rep(8) + EOL.
    let mut r1 = BitPack::new();
    r1.push(2, 8);
    r1.push(1, 2);
    r1.push(7, 6);
    for i in 1..=8u32 {
        r1.push(i, 4);
    }
    r1.push(3, 2);
    r1.push(7, 6);
    r1.push(12, 4);
    r1.push(0, 2);
    write_dram_words(sys, 0x1010, &r1.finish_words(4));

    let ccb: [u32; 11] = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::PPABS
            | ccb_flags::LDSIZE
            | ccb_flags::LDPLUT
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | ccb_flags::PACKED,
        0,
        0x0000_1000,
        0x0000_0800,
        0,
        0,
        1 << 20,
        0,
        0,
        1 << 16,
        (1 << 6) | 3, // VCNT=1 (2 rows), coded 4bpp
    ];
    write_dram_words(sys, 0x0200, &ccb);
}

#[test]
fn packed_mid_packet_and_mid_row_slot_positional_file_round_trips() {
    let make = || {
        let mut sys = boot_cel_rom_with_override(ROM_CEL_SPR_FIQ, 0x00A4, 0x6010_0000);
        install_2row_packed_4bpp_ccb(&mut sys);
        sys
    };

    let mut probe = make();
    let line = u64::from(probe.tdo_timebase().line());
    let end = 2 * line;
    let mut trace = Inspect::trace(CelTrace::default(), TableKind::Exact);
    let mut p_slot = probe.slot();
    assert_eq!(
        probe.run_until(&mut trace, Time::tdo(end), &mut p_slot),
        RunOutcome::Reached(Time::tdo(end))
    );
    let pixel_commits: Vec<u64> = trace
        .obs
        .cycles
        .iter()
        .filter_map(|&(m, ev)| match ev {
            Event::Cycle {
                kind: CycleKind::Write,
                effect,
                ..
            } if m == MADAM_CEL_MASTER_ID => Some(effect),
            _ => None,
        })
        .collect();
    assert_eq!(pixel_commits.len(), 48); // Row 0: 16 lit + 16 rep; Row 1: 8 lit + 8 rep

    let bus_p = u64::from(probe.tdo_timebase().dspp());
    let find_cut = |start: u64, stop: u64, want: CelPacketMode| -> u64 {
        let mut finder = make();
        let mut t = start;
        while t < stop {
            run_to(&mut finder, t);
            let s = finder.machine.sys.bus.madam.state();
            if s.cel_phase() == CelPhase::ScanPixel
                && s.cel_pkt_mode() == want
                && (want == CelPacketMode::NeedRowHeader || s.cel_pkt_rem() > 0)
            {
                return t;
            }
            t += bus_p / 2;
        }
        panic!("could not locate cut for {want:?} in [{start}, {stop})");
    };
    let mid_lit_cut = find_cut(
        pixel_commits[4] + 13,
        pixel_commits[10],
        CelPacketMode::Literal,
    );
    let mid_rep_cut = find_cut(
        pixel_commits[20] + 13,
        pixel_commits[26],
        CelPacketMode::Repeat,
    );
    let mid_row_cut = find_cut(
        pixel_commits[31] + 13,
        pixel_commits[32],
        CelPacketMode::NeedRowHeader,
    );

    let mut straight = make();
    run_to(&mut straight, end);
    let straight_pos = xxh64(0, &positional_bytes(&straight));
    let straight_file = xxh64(0, &file_bytes(&straight));
    assert_eq!(xxh64(0, &positional_bytes(&probe)), straight_pos);
    assert_eq!(xxh64(0, &file_bytes(&probe)), straight_file);

    for (label, cut, want_mode) in [
        ("mid-literal packet", mid_lit_cut, CelPacketMode::Literal),
        ("mid-repeat packet", mid_rep_cut, CelPacketMode::Repeat),
        ("mid-row header", mid_row_cut, CelPacketMode::NeedRowHeader),
    ] {
        let mut check = make();
        run_to(&mut check, cut);
        let madam = check.machine.sys.bus.madam.state();
        assert_eq!(madam.cel_pkt_mode(), want_mode, "{label} pkt_mode");
        if matches!(want_mode, CelPacketMode::Literal | CelPacketMode::Repeat) {
            assert!(madam.cel_pkt_rem() > 0, "{label} pkt_rem > 0");
        }
        verify_cel_cut_round_trips(
            &make,
            label,
            cut,
            end,
            bus_p,
            CelPhase::ScanPixel,
            (straight_pos, straight_file),
        );
    }
}
