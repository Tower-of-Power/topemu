// SPDX-License-Identifier: MPL-2.0
//! Wave 4 `#599` synthetic goldens, ADR-0026 SPORT/VDL/PCSC tie tests,
//! mid-line partial-line `Slot`/`Positional`/`File` round-trips, malformed
//! state rejection, and zero-cost DMA writer attribution tests for `System<Tdo>`.
//!
//! All inline `ARMv3` big-endian instruction words below were assembled with
//! `/usr/bin/llvm-mc --triple=armeb-none-eabi --show-encoding`.

use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use core::convert::Infallible;
use core::num::NonZeroU64;

use top_bus::{
    Apply, CycleKind, CycleStatus, Event, Flow, Observer, ProbeEvent,
    av::{
        Aperture, Field, FieldCut, FieldInfo, FrameSink, Parity, PixelCode, SourceId, Span,
        VideoStandard,
    },
};
use top_clio::{
    Clio, VdlDmaControl,
    present::{PRESENTATION_LUT_VERSION, PRESENTATION_RGB8_LUT_V1, pixel_to_rgb8},
};
use top_madam::{Madam, PRIV_SPORT_RANGE, abort, mctl};
use top_state::xxh64;
use top_time::Time;

use super::{
    ARM_MASTER_ID, MADAM_SPORT_MASTER_ID, MADAM_VDL_MASTER_ID, ROM_LEN, Tdo, TdoConfig, TdoField,
    TdoFirmware, TdoProfile, TdoVideoArena, prelude::*, tests::tamper,
};
use crate::{Inspect, Play, Rewind, RunOutcome, System, TableKind};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

// Minimal big-endian ARMv3 idle ROM (branches to self at 0x0300_0040).
const ROM_IDLE: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // undef: b .
    (0x0008, 0xEAFF_FFFE), // swi: b .
    (0x000C, 0xEAFF_FFFE), // pabort: b .
    (0x0010, 0xEAFF_FFFE), // dabort: b .
    (0x0014, 0xEAFF_FFFE), // addrexc: b .
    (0x0018, 0xEAFF_FFFE), // irq: b .
    (0x001C, 0xEAFF_FFFE), // fiq: b .
    (0x0020, 0x0300_0040), // reset target
    (0x0040, 0xEAFF_FFFE), // b .
];

// Big-endian ARMv3 ROM (assembled via llvm-mc): configures MCTL (HCNT_WR | VIDEO_DMA | CLUT_DMA),
// writes MADAM HCNT = 0x0123, sets SPORT flash color to 0x0842_0842 (green pen 2), waits 80 loop
// iterations, then executes SPORT FlashFill on VRAM page 0 (0x0320_4000).
const ROM_SPORT_TIE: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // undef: b .
    (0x0008, 0xEAFF_FFFE), // swi: b .
    (0x000C, 0xEAFF_FFFE), // pabort: b .
    (0x0010, 0xE59F_F018), // dabort: ldr pc, [pc, #24]
    (0x0014, 0xEAFF_FFFE), // addrexc: b .
    (0x0018, 0xEAFF_FFFE), // irq: b .
    (0x001C, 0xEAFF_FFFE), // fiq: b .
    (0x0020, 0x0300_0040), // reset target
    (0x0030, 0x0300_00C0), // dabort target
    (0x0040, 0xE59F_1040), // ldr r1, [pc, #64]  ; =0x0330_0000 MADAM
    (0x0044, 0xE59F_0040), // ldr r0, [pc, #64]  ; =0x0020_6000 MCTL
    (0x0048, 0xE581_0008), // str r0, [r1, #8]   ; MCTL
    (0x004C, 0xE59F_003C), // ldr r0, [pc, #60]  ; =0x0000_0123
    (0x0050, 0xE581_0040), // str r0, [r1, #0x40]; MADAM HCNT = 0x123
    (0x0054, 0xE59F_2038), // ldr r2, [pc, #56]  ; =0x0320_2000 SPORT SetColor
    (0x0058, 0xE59F_0038), // ldr r0, [pc, #56]  ; =0x0842_0842
    (0x005C, 0xE582_0000), // str r0, [r2]       ; SPORT SetColor
    (0x0060, 0xE59F_3034), // ldr r3, [pc, #52]  ; =0x0320_4000 SPORT FlashFill page 0
    (0x0064, 0xE3A0_4050), // mov r4, #80
    (0x0068, 0xE254_4001), // subs r4, r4, #1
    (0x006C, 0x1AFF_FFFD), // bne 0x0068
    (0x0070, 0xE3E0_0000), // mvn r0, #0
    (0x0074, 0xE583_0000), // str r0, [r3]       ; SPORT FlashFill page 0
    (0x0078, 0xEAFF_FFFE), // b .
    (0x0088, 0x0330_0000), // MADAM base
    (0x008C, 0x0020_6000), // MCTL: HCNT_WRITE_EN | VIDEO_DMA | CLUT_DMA
    (0x0090, 0x0000_0123), // initial HCNT
    (0x0094, 0x0320_2000), // SPORT Function 1 SetColor
    (0x0098, 0x0842_0842), // flash color (pen 2 in both halves)
    (0x009C, 0x0320_4000), // SPORT Function 2 FlashFill page 0
    (0x00C0, 0xE59F_C004), // dabort: ldr r12, [pc, #4] ; =0x0330_0000
    (0x00C4, 0xE59C_8020), // ldr r8, [r12, #0x20]      ; MADAM ABORT
    (0x00C8, 0xEAFF_FFFE), // b .
    (0x00CC, 0x0330_0000), // MADAM base
];

fn build_rom(words: &[(u32, u32)]) -> Box<[u8]> {
    let mut rom = vec![0u8; ROM_LEN];
    for &(offset, word) in words {
        let start = offset as usize;
        rom[start..start + 4].copy_from_slice(&word.to_be_bytes());
    }
    rom.into_boxed_slice()
}

fn boot_synthetic(profile: TdoProfile, words: &[(u32, u32)]) -> System<Tdo> {
    let firmware = TdoFirmware::synthetic(build_rom(words), None).unwrap();
    System::<Tdo>::tdo_power_on(TdoConfig::stock(profile), firmware, INSTANCE).unwrap()
}

fn write_vram_word(sys: &mut System<Tdo>, offset: usize, word: u32) {
    assert!(tamper(sys, |m| m
        .bus
        .vram
        .write(offset, &word.to_be_bytes())));
}

fn positional_bytes(sys: &System<Tdo>) -> Vec<u8> {
    let mut out = vec![0u8; sys.tdo_positional_len()];
    let mut scratch = sys.state_scratch();
    sys.tdo_save_positional(&mut out, &mut scratch).unwrap();
    out
}

fn file_bytes(sys: &System<Tdo>) -> Vec<u8> {
    let mut tools = sys.tdo_file_tools().unwrap();
    let mut out = vec![0u8; tools.bound];
    let len = sys.tdo_save_file(&mut out, &mut tools).unwrap();
    out.truncate(len);
    out
}

/// Installs a multi-feature VDL + LRFORM framebuffer in VRAM covering CLUT,
/// background, bypass with MSB replication, H/V interpolation, and a
/// persistence-driven line-boundary VDL change.
fn install_rich_vdl_fixture(sys: &mut System<Tdo>, pal_select: bool) {
    let width: usize = if pal_select { 384 } else { 320 };
    for x in 0..width {
        let word = match x {
            0 => 0x0421_0842,
            1 => 0x0842_0C63,
            2 => 0x0000_0421,
            3 => 0xFE01_FE01,
            _ => 0x0421_0421,
        };
        write_vram_word(sys, x * 4, word);
    }

    let display_cmd = 0xC000_0000
        | (1 << 25)
        | (1 << 11)
        | (2 << 15)
        | (2 << 4)
        | (1 << 3)
        | (1 << 2)
        | if pal_select { 1 << 27 } else { 0 };
    let modulo_bits = if pal_select { 1 << 23 } else { 0 };

    // VDL #1 at 0x0021_0000 (persistence = 2, relative link +20 -> 0x0021_0024).
    let vdl1_off = 0x0001_0000usize;
    let vdl1: [u32; 9] = [
        modulo_bits
            | VdlDmaControl::BITMAP
            | VdlDmaControl::RELATIVE_LINK
            | VdlDmaControl::LOAD_CURRENT
            | VdlDmaControl::LOAD_PREVIOUS
            | (5 << 9)
            | 2,
        0x0020_0000,
        0x0020_0000,
        20,
        0x0160_6000,
        0x02C0_C000,
        0x0330_3000,
        0xE010_2030,
        display_cmd,
    ];
    for (i, &w) in vdl1.iter().enumerate() {
        write_vram_word(sys, vdl1_off + i * 4, w);
    }

    // VDL #2 at 0x0021_0024 (persistence = 0 hold, BITMAP = 0, bg = 0x11_2233).
    let vdl2_off = 0x0001_0024usize;
    let vdl2: [u32; 6] = [
        modulo_bits | (2 << 9),
        0x0020_0000,
        0x0020_0000,
        0,
        0xE011_2233,
        0xC000_0000 | if pal_select { 1 << 27 } else { 0 },
    ];
    for (i, &w) in vdl2.iter().enumerate() {
        write_vram_word(sys, vdl2_off + i * 4, w);
    }

    tamper(sys, |m| {
        m.bus.madam.write_word(0x0580, 0x0021_0000);
        m.bus
            .madam
            .write_word(0x0008, mctl::CLUT_DMA | mctl::VIDEO_DMA);
    });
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

struct GoldenProfile {
    profile: TdoProfile,
    pal_select: bool,
    h_start: u16,
    active_dots: u16,
    vdl_start: u16,
    even_lines: u16,
    odd_lines: u16,
    standard: VideoStandard,
}

fn assert_rich_field_pixels(field0: &Field<'_>, cfg: &GoldenProfile) {
    let h = cfg.h_start;
    let v = cfg.vdl_start;
    let blank = PixelCode::rgb888(SourceId::TdoClio, None);
    let rgb = |r, g, b| PixelCode::rgb888(SourceId::TdoClio, Some([r, g, b]));
    assert_eq!(dot_code_at(field0, 0, 0), blank);
    assert_eq!(dot_code_at(field0, v, h - 1), blank);

    let col0 = dot_code_at(field0, v, h);
    assert_eq!(col0, rgb(0x60, 0x60, 0x00));
    assert_eq!(
        pixel_to_rgb8(SourceId::TdoClio, col0),
        Some([0x60, 0x60, 0x00])
    );
    assert_eq!(pixel_to_rgb8(SourceId::GbPpu, col0), None);
    assert_eq!(dot_code_at(field0, v, h + 2), rgb(0xC0, 0xC0, 0x00));
    assert_eq!(dot_code_at(field0, v, h + 3), rgb(0x68, 0x70, 0x18));
    assert_eq!(dot_code_at(field0, v, h + 4), rgb(0x10, 0x20, 0x30));

    let bypass = dot_code_at(field0, v, h + 6);
    assert_eq!(bypass, rgb(0xFF, 0x84, 0x08));
    assert_eq!(
        pixel_to_rgb8(SourceId::TdoClio, bypass),
        Some([0xFF, 0x84, 0x08])
    );
    assert_eq!(dot_code_at(field0, v, h + cfg.active_dots), blank);
    assert_eq!(dot_code_at(field0, v + 1, h), rgb(0xC0, 0xC0, 0x00));
    assert_eq!(dot_code_at(field0, v + 2, h), rgb(0x11, 0x22, 0x33));
}

#[test]
fn ntsc_and_pal_vdl_framebuffer_goldens_clut_bypass_bg_interp_parity_and_vdl_change() {
    assert_eq!(PRESENTATION_LUT_VERSION, 1);
    assert_eq!(PRESENTATION_RGB8_LUT_V1[0xC0], 0xC0);

    let profiles = [
        GoldenProfile {
            profile: TdoProfile::Fz1Usa,
            pal_select: false,
            h_start: 120,
            active_dots: 640,
            vdl_start: 5,
            even_lines: 263,
            odd_lines: 262,
            standard: VideoStandard::Ntsc,
        },
        GoldenProfile {
            profile: TdoProfile::Fz10EuropeAnvil,
            pal_select: true,
            h_start: 144,
            active_dots: 768,
            vdl_start: 8,
            even_lines: 312,
            odd_lines: 313,
            standard: VideoStandard::Pal,
        },
    ];

    for cfg in &profiles {
        let mut sys = boot_synthetic(cfg.profile, ROM_IDLE);
        install_rich_vdl_fixture(&mut sys, cfg.pal_select);
        let mut arena = TdoVideoArena::new();
        let mut slot = sys.slot();

        let f0 = sys.tdo_field();
        assert_eq!((f0.parity(), f0.start_cut()), (Parity::Even, None));
        let mut w0 = arena.writer();
        assert_eq!(
            sys.run_tdo_field(f0, &mut slot, &mut w0),
            RunOutcome::Reached(f0.target)
        );
        let field0 = sys.finish_tdo_field(f0, w0).unwrap();
        assert_eq!(field0.source, SourceId::TdoClio);
        assert_eq!(field0.info.standard, cfg.standard);
        assert_eq!(field0.info.parity, Parity::Even);
        assert_eq!(field0.info.aperture, Aperture::FullRaster);
        assert!(field0.info.complete && field0.info.aligned);
        assert_eq!(field0.lines.len(), usize::from(cfg.even_lines));
        assert_rich_field_pixels(&field0, cfg);
        let d0 = field0.digest().unwrap();

        let f1 = sys.tdo_field();
        assert_eq!((f1.parity(), f1.start_cut()), (Parity::Odd, None));
        let mut w1 = arena.writer();
        assert_eq!(
            sys.run_tdo_field(f1, &mut slot, &mut w1),
            RunOutcome::Reached(f1.target)
        );
        let field1 = sys.finish_tdo_field(f1, w1).unwrap();
        assert_eq!(field1.info.parity, Parity::Odd);
        assert!(field1.info.complete && field1.info.aligned);
        assert_eq!(field1.lines.len(), usize::from(cfg.odd_lines));
        assert_eq!(
            dot_code_at(&field1, cfg.vdl_start + 1, cfg.h_start),
            PixelCode::rgb888(SourceId::TdoClio, Some([0x90, 0x90, 0x00]))
        );
        let d1 = field1.digest().unwrap();
        assert_ne!(d0, d1, "even and odd interlaced VID2 digests must differ");
    }
}

#[derive(Default)]
struct DmaTrace {
    cycles: Vec<(u8, Event)>,
    probes: Vec<ProbeEvent>,
}

impl Observer for DmaTrace {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        self.cycles.push((master, *event));
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        self.probes.push(*event);
        Flow::Continue
    }
}

impl Rewind for DmaTrace {
    type Mark = (usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.cycles.len(), self.probes.len())
    }

    fn rewind(&mut self, &(cycles, probes): &Self::Mark) {
        self.cycles.truncate(cycles);
        self.probes.truncate(probes);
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

const SPORT_FLASH: u32 = 0x0320_4000;

fn setup_sport_tie_machine(addr: u32, kind: CycleKind) -> System<Tdo> {
    let mut rom = ROM_SPORT_TIE.to_vec();
    for (offset, word) in &mut rom {
        match *offset {
            0x0074 if kind == CycleKind::Read => *word = 0xE593_0000, // ldr r0, [r3]
            0x009C => *word = addr,
            _ => {}
        }
    }
    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, &rom);
    for word in 0..512usize {
        write_vram_word(&mut sys, word * 4, 0x0421_0421);
    }
    let vdl: [u32; 7] = [
        VdlDmaControl::BITMAP
            | VdlDmaControl::LOAD_CURRENT
            | VdlDmaControl::LOAD_PREVIOUS
            | (3 << 9),
        0x0020_0000,
        0x0020_0000,
        0,
        0x01FF_0000,
        0x0200_FF00,
        0xC000_0020,
    ];
    for (i, &w) in vdl.iter().enumerate() {
        write_vram_word(&mut sys, 0x0001_0000 + i * 4, w);
    }
    tamper(&mut sys, |m| m.bus.madam.write_word(0x0580, 0x0021_0000));
    sys
}

fn align_to_line4_end(sys: &mut System<Tdo>, t_capture: u64) {
    let dot = u64::from(sys.tdo_timebase().dot());
    let t_align = t_capture - dot;
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_tdo_until_video(Time::tdo(t_align), &mut slot, &mut ()),
        RunOutcome::Reached(Time::tdo(t_align))
    );
    // The natural raster may already have crossed a PCSC edge. Seed the
    // counter alongside the synthetic pre-capture raster.
    tamper(sys, |m| {
        m.bus.madam.write_word(0x0040, 0x0123);
        m.bus.clio.set_vcnt(4);
        m.bus.clio.set_hcnt(779);
        let _ = m.bus.clio.render_blank_dot();
        m.bus.board.dot_epoch = t_align;
    });
}

fn discover_sport_effect(addr: u32, kind: CycleKind) -> u64 {
    let mut probe = setup_sport_tie_machine(addr, kind);
    let line = u64::from(probe.tdo_timebase().line());
    let mut inspect = Inspect::trace(DmaTrace::default(), TableKind::Exact);
    let mut slot = probe.slot();
    let target = Time::tdo(12 * line);
    assert_eq!(
        probe.run_until(&mut inspect, target, &mut slot),
        RunOutcome::Reached(target)
    );
    inspect
        .obs
        .cycles
        .iter()
        .find_map(|&(master, event)| {
            if let Event::Cycle {
                addr: cycle_addr,
                kind: cycle_kind,
                effect,
                ..
            } = event
            {
                (master == ARM_MASTER_ID && cycle_addr == addr && cycle_kind == kind)
                    .then_some(effect)
            } else {
                None
            }
        })
        .expect("ARM60 SPORT cycle recorded")
}

#[test]
fn a_debugger_gives_a_filled_page_to_the_store_that_started_it() {
    use super::debug::{RamBlock, RamWriter, checked_ram_writes};

    let mut sys = setup_sport_tie_machine(SPORT_FLASH, CycleKind::Write);
    let target = Time::tdo(12 * u64::from(sys.tdo_timebase().line()));
    let writes = checked_ram_writes(&mut sys, target);
    let page: Vec<_> = writes
        .iter()
        .filter(|write| write.block == RamBlock::Vram)
        .collect();
    assert_eq!(page.len(), 512);
    for (write, offset) in page.iter().zip((0..).step_by(4)) {
        assert_eq!(
            (write.writer, write.pc),
            (RamWriter::Arm, Some(0x0300_0074))
        );
        assert_eq!((write.offset, write.lanes), (offset, 0xf));
        assert_eq!(write.bytes, 0x0842_0842_u32.to_be_bytes());
    }
}

#[test]
fn sport_effect_vs_vdl_sam_capture_and_pcsc_tie_witnesses() {
    let t_sport = discover_sport_effect(SPORT_FLASH, CycleKind::Write);
    let tb = boot_synthetic(TdoProfile::Fz1Usa, ROM_SPORT_TIE).tdo_timebase();
    let dot = u64::from(tb.dot());
    let line = u64::from(tb.line());

    let red = PixelCode::rgb888(SourceId::TdoClio, Some([0xFF, 0x00, 0x00]));
    let green = PixelCode::rgb888(SourceId::TdoClio, Some([0x00, 0xFF, 0x00]));
    for (delta, expect_line5, expect_line6) in [
        (-1i64, green, green),
        (0i64, red, green),
        (1i64, red, green),
    ] {
        let mut sys = setup_sport_tie_machine(SPORT_FLASH, CycleKind::Write);
        let t_capture = if delta < 0 {
            t_sport + 1
        } else {
            t_sport - u64::try_from(delta).unwrap()
        };
        align_to_line4_end(&mut sys, t_capture);
        assert_eq!(sys.tdo_madam().hcnt(), 0x0123);

        let mut log = DotLog::default();
        let mut slot = sys.slot();
        let end = Time::tdo(t_capture + 2 * line);
        assert_eq!(
            sys.run_tdo_until_video(end, &mut slot, &mut log),
            RunOutcome::Reached(end)
        );
        assert_eq!(sys.tdo_madam().hcnt(), 1);
        assert_eq!(sys.tdo_peek_sport_flash_color(), 0x0842_0842);
        assert_eq!(sys.tdo_peek_vdl_state().row_pixels, 320);

        let line5 = log
            .0
            .iter()
            .find(|&&(r, t, _)| r == 5 && t == t_capture + 120 * dot)
            .expect("line 5 first active dot");
        let line6 = log
            .0
            .iter()
            .find(|&&(r, t, _)| r == 6 && t == t_capture + line + 120 * dot)
            .expect("line 6 first active dot");
        assert_eq!(line5.2, expect_line5, "tie delta={delta} line 5");
        assert_eq!(line6.2, expect_line6, "tie delta={delta} line 6");
    }
}

#[test]
fn arm_sport_function_gates_at_first_active_serial_dot() {
    const SPORT: u32 = 0x0320_0000;
    for (addr, kind) in [
        (SPORT, CycleKind::Read),
        (SPORT, CycleKind::Write),
        (SPORT | 0x2800, CycleKind::Write),
        (SPORT_FLASH, CycleKind::Write),
        (SPORT | 0x6800, CycleKind::Read),
        (SPORT | 0x6800, CycleKind::Write),
    ] {
        let effect = discover_sport_effect(addr, kind);
        for delta in [-1, 0, 1] {
            let mut sys = setup_sport_tie_machine(addr, kind);
            let dot = u64::from(sys.tdo_timebase().dot());
            let first_active = effect.checked_add_signed(-delta).unwrap();
            align_to_line4_end(&mut sys, first_active - 120 * dot);
            let aborts = addr == SPORT && delta >= 0;
            let (status, data) = observe_sport_cycle(&mut sys, addr, kind, effect);
            assert_eq!(
                status,
                if aborts {
                    CycleStatus::BusError
                } else {
                    CycleStatus::Ok
                }
            );
            assert_eq!(
                sys.tdo_madam().abort(),
                if aborts { abort::SPORT_SERIAL } else { 0 }
            );
            assert_eq!(
                sys.tdo_registers().cpsr & 0x1F,
                if aborts { 0x17 } else { 0x13 }
            );
            assert_eq!(sys.tdo_madam().peek_word(0x24), 0);
            match (addr, kind) {
                (SPORT, CycleKind::Read) => {
                    assert_eq!(sys.tdo_madam().peek_sport_sam_valid(), !aborts);
                    assert_eq!(data, 0);
                }
                (SPORT, CycleKind::Write) => {
                    let pixel = if aborts { 0x0421_0421u32 } else { 0 };
                    assert_eq!(sys.tdo_vram()[..4], pixel.to_be_bytes());
                }
                (0x0320_2800, _) => assert_eq!(sys.tdo_peek_sport_flash_color(), u32::MAX),
                (SPORT_FLASH, _) => {
                    assert_eq!(sys.tdo_vram()[..4], 0x0842_0842u32.to_be_bytes());
                }
                (0x0320_6800, _) => assert_eq!(sys.tdo_peek_sport_flash_color(), 0),
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn arm_sport_priv_routes_to_fiq_and_serial_abort_has_precedence() {
    for (addr, kind, active) in [
        (0x0320_0800, CycleKind::Read, false),
        (0x0320_0800, CycleKind::Write, false),
        (0x0320_4800, CycleKind::Write, true),
        (0x0320_0800, CycleKind::Read, true),
        (0x0320_0800, CycleKind::Write, true),
    ] {
        let effect = discover_sport_effect(addr, kind);
        let mut sys = setup_sport_tie_machine(addr, kind);
        let dot = u64::from(sys.tdo_timebase().dot());
        let first_active = effect + u64::from(!active);
        align_to_line4_end(&mut sys, first_active - 120 * dot);
        let _ = tamper(&mut sys, |m| m.bus.clio.write_word(0x0068, 1 << 8));
        let (status, data) = observe_sport_cycle(&mut sys, addr, kind, effect);
        let aborts = active && addr == 0x0320_0800;
        assert_eq!(
            status,
            if aborts {
                CycleStatus::BusError
            } else {
                CycleStatus::Ok
            }
        );
        assert_eq!(
            sys.tdo_registers().cpsr & 0x1F,
            if aborts { 0x17 } else { 0x13 }
        );
        assert_eq!(
            sys.tdo_madam().abort(),
            if aborts { abort::SPORT_SERIAL } else { 0 }
        );
        assert_eq!(
            sys.tdo_madam().peek_word(0x24),
            if aborts { 0 } else { PRIV_SPORT_RANGE }
        );
        assert_eq!(sys.tdo_clio().badbits(), if aborts { 0 } else { 1 << 20 });
        assert_eq!(
            sys.tdo_clio().int1_pending_effective() & (1 << 8),
            u32::from(!aborts) << 8
        );
        assert_eq!(sys.tdo_clio().fiq_asserted(), !aborts);
        assert_eq!(sys.machine().bus.board.fiq_line, !aborts);
        assert!(!sys.tdo_madam().peek_sport_sam_valid());
        assert_eq!(sys.tdo_vram()[..4], 0x0421_0421u32.to_be_bytes());
        if kind == CycleKind::Read && !aborts {
            assert_eq!(data, 0);
            assert_eq!(sys.tdo_registers().r[0], 0);
        }
    }
}

fn observe_sport_cycle(
    sys: &mut System<Tdo>,
    addr: u32,
    kind: CycleKind,
    effect: u64,
) -> (CycleStatus, u32) {
    let mut inspect = Inspect::trace(DmaTrace::default(), TableKind::Exact);
    let mut slot = sys.slot();
    let sport_state = |sys: &System<Tdo>| {
        (
            sys.tdo_madam().abort(),
            sys.tdo_madam().peek_word(0x24),
            sys.tdo_clio().badbits(),
            sys.tdo_peek_sport_flash_color(),
            sys.tdo_madam().peek_sport_sam_valid(),
            <[u8; 4]>::try_from(&sys.tdo_vram()[..4]).unwrap(),
        )
    };
    for at in [effect - 1, effect, effect + 1] {
        let target = Time::tdo(at);
        assert_eq!(
            sys.run_until(&mut inspect, target, &mut slot),
            RunOutcome::Reached(target)
        );
        if at <= effect {
            assert_eq!(
                sport_state(sys),
                (0, 0, 0, 0x0842_0842, false, 0x0421_0421u32.to_be_bytes())
            );
        }
    }
    let at_effect = sport_state(sys);
    // CPU cycle observations and register retirement can follow the effect.
    let target = Time::tdo(effect + u64::from(sys.tdo_timebase().line()));
    assert_eq!(
        sys.run_until(&mut inspect, target, &mut slot),
        RunOutcome::Reached(target)
    );
    assert_eq!(sport_state(sys), at_effect);
    inspect
        .obs
        .cycles
        .iter()
        .find_map(|&(master, event)| match event {
            Event::Cycle {
                addr: a,
                kind: k,
                effect: t,
                status,
                data,
                ..
            } if master == ARM_MASTER_ID && (a, k, t) == (addr, kind, effect) => {
                Some((status, data))
            }
            _ => None,
        })
        .expect("ARM60 SPORT cycle recorded")
}

fn verify_slot_mid_line(
    make: &impl Fn() -> System<Tdo>,
    mid: u64,
    field_spec: TdoField,
    straight_digest: u64,
    straight_pos: u64,
) {
    let mut split = make();
    let dot = u64::from(split.tdo_timebase().dot());
    let mut arena = TdoVideoArena::new();
    let mut slot = split.slot();
    let mut writer = arena.writer();
    assert_eq!(
        split.run_tdo_until_video(Time::tdo(mid), &mut slot, &mut writer),
        RunOutcome::Reached(Time::tdo(mid))
    );
    assert!(split.tdo_clio().vdlp_line_active());

    let mut save_slot = split.slot();
    split.save(&mut save_slot).unwrap();
    assert_eq!(
        split.run_tdo_until_video(Time::tdo(mid + 10 * dot), &mut slot, &mut ()),
        RunOutcome::Reached(Time::tdo(mid + 10 * dot))
    );
    split.load(&mut save_slot).unwrap();
    assert_eq!(
        split.run_tdo_field(field_spec, &mut slot, &mut writer),
        RunOutcome::Reached(field_spec.target)
    );
    let field = split.finish_tdo_field(field_spec, writer).unwrap();
    assert_eq!(field.digest(), Some(straight_digest));
    assert_eq!(xxh64(0, &positional_bytes(&split)), straight_pos);
}

fn verify_positional_and_file_mid_line(
    make: &impl Fn() -> System<Tdo>,
    mid: u64,
    field_spec: TdoField,
    straight_digest: u64,
    straight_pos: u64,
) {
    // Positional round-trip into a fresh machine with retained FieldWriter prefix.
    let mut src_pos = make();
    let mut arena_pos = TdoVideoArena::new();
    let mut slot_pos = src_pos.slot();
    let mut w_pos = arena_pos.writer();
    assert_eq!(
        src_pos.run_tdo_until_video(Time::tdo(mid), &mut slot_pos, &mut w_pos),
        RunOutcome::Reached(Time::tdo(mid))
    );
    let pos_wire = positional_bytes(&src_pos);
    let mut from_pos = make();
    let mut scratch = from_pos.state_scratch();
    from_pos
        .tdo_load_positional(&pos_wire, &mut scratch)
        .unwrap();
    let mut pos_slot = from_pos.slot();
    assert_eq!(
        from_pos.run_tdo_field(field_spec, &mut pos_slot, &mut w_pos),
        RunOutcome::Reached(field_spec.target)
    );
    assert_eq!(
        from_pos
            .finish_tdo_field(field_spec, w_pos)
            .unwrap()
            .digest(),
        Some(straight_digest)
    );
    assert_eq!(xxh64(0, &positional_bytes(&from_pos)), straight_pos);

    // File round-trip into a fresh machine with retained FieldWriter prefix.
    let mut src_file = make();
    let mut arena_file = TdoVideoArena::new();
    let mut slot_file = src_file.slot();
    let mut w_file = arena_file.writer();
    assert_eq!(
        src_file.run_tdo_until_video(Time::tdo(mid), &mut slot_file, &mut w_file),
        RunOutcome::Reached(Time::tdo(mid))
    );
    let file_wire = file_bytes(&src_file);
    let mut from_file = make();
    let mut tools = from_file.tdo_file_tools().unwrap();
    from_file.tdo_load_file(&file_wire, &mut tools).unwrap();
    let mut file_slot = from_file.slot();
    assert_eq!(
        from_file.run_tdo_field(field_spec, &mut file_slot, &mut w_file),
        RunOutcome::Reached(field_spec.target)
    );
    assert_eq!(
        from_file
            .finish_tdo_field(field_spec, w_file)
            .unwrap()
            .digest(),
        Some(straight_digest)
    );
    assert_eq!(xxh64(0, &positional_bytes(&from_file)), straight_pos);
}

#[test]
fn mid_line_partial_line_slot_positional_and_file_round_trips_match_vid2() {
    for (profile, pal_select, cut_line, cut_dot, sub_tick) in [
        (TdoProfile::Fz1Usa, false, 6u64, 150u64, 123u64),
        (TdoProfile::Fz10EuropeAnvil, true, 9u64, 180u64, 77u64),
    ] {
        let make = || {
            let mut sys = boot_synthetic(profile, ROM_IDLE);
            install_rich_vdl_fixture(&mut sys, pal_select);
            sys
        };

        let mut straight = make();
        let tb = straight.tdo_timebase();
        let line = u64::from(tb.line());
        let dot = u64::from(tb.dot());
        let mid = cut_line * line + cut_dot * dot + sub_tick;
        let field_spec = straight.tdo_field();
        let mut arena = TdoVideoArena::new();
        let mut slot = straight.slot();
        let mut writer = arena.writer();
        assert_eq!(
            straight.run_tdo_field(field_spec, &mut slot, &mut writer),
            RunOutcome::Reached(field_spec.target)
        );
        let straight_digest = straight
            .finish_tdo_field(field_spec, writer)
            .unwrap()
            .digest()
            .unwrap();
        let straight_pos = xxh64(0, &positional_bytes(&straight));

        // Verify standalone partial-line suffix Field (`start_cut`, shifted span start).
        let mut suffix_sys = make();
        let mut suffix_slot = suffix_sys.slot();
        assert_eq!(
            suffix_sys.run_tdo_until_video(Time::tdo(mid), &mut suffix_slot, &mut ()),
            RunOutcome::Reached(Time::tdo(mid))
        );
        let partial_spec = suffix_sys.tdo_field();
        assert_eq!(
            partial_spec.start_cut(),
            Some(FieldCut {
                raster: u16::try_from(cut_line).unwrap(),
                offset: cut_dot * dot + sub_tick,
                line_ticks: line,
            })
        );
        let mut suffix_arena = TdoVideoArena::new();
        let mut suffix_w = suffix_arena.writer();
        assert_eq!(
            suffix_sys.run_tdo_field(partial_spec, &mut suffix_slot, &mut suffix_w),
            RunOutcome::Reached(partial_spec.target)
        );
        let suffix_field = suffix_sys.finish_tdo_field(partial_spec, suffix_w).unwrap();
        assert!(suffix_field.info.complete && !suffix_field.info.aligned);
        assert_eq!(suffix_field.info.start_cut, partial_spec.start_cut());
        assert_eq!(
            suffix_field.lines[0].raster,
            u16::try_from(cut_line).unwrap()
        );
        assert_eq!(suffix_field.lines[0].origin, cut_line * line);
        assert_eq!(suffix_field.spans[0].start, (cut_dot + 1) * dot);

        verify_slot_mid_line(&make, mid, field_spec, straight_digest, straight_pos);
        verify_positional_and_file_mid_line(&make, mid, field_spec, straight_digest, straight_pos);
    }
}

#[test]
fn malformed_video_state_is_rejected_without_panic_or_mutation() {
    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, ROM_IDLE);
    install_rich_vdl_fixture(&mut sys, false);
    let tb = sys.tdo_timebase();
    let mid = 6 * u64::from(tb.line()) + 150 * u64::from(tb.dot()) + 17;
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_tdo_until_video(Time::tdo(mid), &mut slot, &mut ()),
        RunOutcome::Reached(Time::tdo(mid))
    );

    let snapshot_pos = positional_bytes(&sys);
    let snapshot_file = file_bytes(&sys);
    let mut scratch = sys.state_scratch();
    let mut tools = sys.tdo_file_tools().unwrap();

    assert!(
        sys.tdo_load_positional(&snapshot_pos[..16], &mut scratch)
            .is_err()
    );
    assert!(sys.tdo_load_file(&snapshot_file[..16], &mut tools).is_err());

    // Corrupt a Positional header/scalar byte and a File payload byte.
    let mut bad_pos = snapshot_pos.clone();
    bad_pos[40] ^= 0xFF;
    assert!(sys.tdo_load_positional(&bad_pos, &mut scratch).is_err());

    let mut bad_file = snapshot_file;
    let last_idx = bad_file.len().saturating_sub(24);
    bad_file[last_idx] ^= 0xFF;
    assert!(sys.tdo_load_file(&bad_file, &mut tools).is_err());
    assert_eq!(positional_bytes(&sys), snapshot_pos);

    assert!(Madam::from_state(*sys.tdo_madam().state()).is_ok());
    assert!(Clio::from_state(*sys.tdo_clio().state()).is_ok());
}

fn finish_window_field(
    writer: top_bus::av::FieldWriter<'_>,
    start: u64,
    end: u64,
    origin: u64,
) -> Field<'_> {
    writer.finish_source(
        FieldInfo {
            index: 0,
            complete: true,
            aperture: Aperture::FullRaster,
            standard: VideoStandard::Ntsc,
            start,
            end,
            parity: Parity::Even,
            aligned: false,
            start_cut: None,
        },
        SourceId::TdoClio,
        origin,
    )
}

#[test]
fn dma_writer_attribution_and_zero_cost_play_inspect_parity() {
    let t_sport = discover_sport_effect(SPORT_FLASH, CycleKind::Write);
    let tb = boot_synthetic(TdoProfile::Fz1Usa, ROM_SPORT_TIE).tdo_timebase();
    let dot = u64::from(tb.dot());
    let line = u64::from(tb.line());
    let t_capture = t_sport + 1;
    let t_align = t_capture - dot;
    let end = Time::tdo(t_capture + line);

    let mut obs_sys = setup_sport_tie_machine(SPORT_FLASH, CycleKind::Write);
    align_to_line4_end(&mut obs_sys, t_capture);
    let mut inspect = Inspect::trace(DmaTrace::default(), TableKind::Exact);
    let mut obs_arena = TdoVideoArena::new();
    let mut obs_slot = obs_sys.slot();
    let mut obs_w = obs_arena.writer();
    assert_eq!(
        obs_sys.run_tdo_observed_with_video(&mut inspect, end, &mut obs_slot, &mut obs_w),
        RunOutcome::Reached(end)
    );
    let obs_field = finish_window_field(obs_w, t_align, end.edge, t_capture);

    assert!(inspect.obs.cycles.iter().any(|&(master, ev)| matches!(
        ev,
        Event::Cycle {
            kind: CycleKind::Write,
            addr: 0x0020_0000,
            data: 0x0842_0842,
            ..
        } if master == MADAM_SPORT_MASTER_ID
    )));
    assert!(inspect.obs.probes.iter().any(|&p| matches!(
        p,
        ProbeEvent::After {
            master: MADAM_SPORT_MASTER_ID,
            addr: 0x0020_07FC,
            kind: CycleKind::Write,
            data: 0x0842_0842,
            ..
        }
    )));
    assert!(inspect.obs.cycles.iter().any(|&(master, ev)| matches!(
        ev,
        Event::Cycle {
            kind: CycleKind::Read,
            addr: 0x0021_0000,
            ..
        } if master == MADAM_VDL_MASTER_ID
    )));
    assert!(inspect.obs.probes.iter().any(|&p| matches!(
        p,
        ProbeEvent::After {
            master: MADAM_VDL_MASTER_ID,
            addr: 0x0020_0000,
            kind: CycleKind::Read,
            data: 0x0842,
            ..
        }
    )));

    let mut play_sys = setup_sport_tie_machine(SPORT_FLASH, CycleKind::Write);
    align_to_line4_end(&mut play_sys, t_capture);
    let mut play_arena = TdoVideoArena::new();
    let mut play_slot = play_sys.slot();
    let mut play_w = play_arena.writer();
    assert_eq!(
        play_sys.run_tdo_until_video(end, &mut play_slot, &mut play_w),
        RunOutcome::Reached(end)
    );
    let play_field = finish_window_field(play_w, t_align, end.edge, t_capture);

    assert_eq!(obs_field.digest(), play_field.digest());
    assert_eq!(positional_bytes(&obs_sys), positional_bytes(&play_sys));
    assert_eq!(obs_sys.tdo_peek_sport_sam(), play_sys.tdo_peek_sport_sam());
    assert_eq!(
        obs_sys.tdo_peek_vdl_current_row(),
        play_sys.tdo_peek_vdl_current_row()
    );
    assert_eq!(
        obs_sys.tdo_peek_vdl_previous_row(),
        play_sys.tdo_peek_vdl_previous_row()
    );
}

#[test]
fn guest_faults_distinguish_sport_serial_and_declared_range() {
    use top_bus::guest::GuestDiagnosticKind as Kind;

    use CycleKind::{Read, Write};

    for (address, access, active, expected) in [
        (0x0320_0000, Read, true, Some(Kind::TdoSportSerial)),
        (0x0320_0000, Read, false, None),
        (0x0320_0800, Read, false, Some(Kind::TdoSportRange)),
        (0x0320_0800, Read, true, Some(Kind::TdoSportSerial)),
        (0x0320_2800, Write, true, None), // Function 1 (set color)
        (0x0320_4000, Write, true, None), // Function 2 (flash fill)
        (0x0320_6800, Write, true, None), // Function 3 (CBR reset)
        (0x0320_4800, Write, true, Some(Kind::TdoSportRange)),
    ] {
        let effect = discover_sport_effect(address, access);
        let mut sys = setup_sport_tie_machine(address, access);
        let dot = u64::from(sys.tdo_timebase().dot());
        align_to_line4_end(&mut sys, effect + u64::from(!active) - 120 * dot);
        let mut faults = super::TdoFaultProbe::default();
        super::tests::run_faults_to(&mut sys, effect + 1, &mut faults);
        let mut found = faults.found().iter().map(|d| d.kind);
        assert_eq!(found.next(), expected, "{access:?} {address:08X}");
        assert_eq!(found.next(), None, "{access:?} {address:08X}");
    }
}

#[test]
fn play_and_observed_agree_at_cuts_one_tick_after_raster_dots() {
    let timebase = boot_synthetic(TdoProfile::Fz1Usa, ROM_IDLE).tdo_timebase();
    let line = u64::from(timebase.line());
    let dot = u64::from(timebase.dot());
    for h in [5, 119, 120, 400, 759, 778, 779] {
        let target = Time::tdo(5 * line + h * dot + 1);
        let mut play = boot_synthetic(TdoProfile::Fz1Usa, ROM_IDLE);
        let mut observed = boot_synthetic(TdoProfile::Fz1Usa, ROM_IDLE);
        install_rich_vdl_fixture(&mut play, false);
        install_rich_vdl_fixture(&mut observed, false);
        let mut play_slot = play.slot();
        let mut obs_slot = observed.slot();
        let mut inspect = Inspect::trace(DmaTrace::default(), TableKind::Exact);
        assert_eq!(
            play.run_tdo_until_video(target, &mut play_slot, &mut ()),
            RunOutcome::Reached(target)
        );
        assert_eq!(
            observed.run_tdo_observed_with_video(&mut inspect, target, &mut obs_slot, &mut ()),
            RunOutcome::Reached(target)
        );
        assert_eq!(
            positional_bytes(&play),
            positional_bytes(&observed),
            "dot {h}"
        );
    }
}

#[test]
fn play_and_observed_field_av_agree_across_mid_scanline_restores() {
    use super::audio_tests::{DSPP_CONST_DAC, PcmCollector, load_dspp_program};

    let make = || {
        let mut sys = boot_synthetic(TdoProfile::Fz1Usa, ROM_IDLE);
        install_rich_vdl_fixture(&mut sys, false);
        load_dspp_program(&mut sys, DSPP_CONST_DAC);
        tamper(&mut sys, |m| {
            let bus = &mut m.bus;
            bus.dspp.set_running(true);
            bus.sync_dspp_to_clio();
            let _ = bus.clio.write_word(0x0024, 0xC005_0F0F);
        });
        sys
    };

    for offset in [-1, 0, 1] {
        let mut play = make();
        let mut observed = make();
        let spec = play.tdo_field();
        let timebase = play.tdo_timebase();
        let dot = u64::from(timebase.dot());
        let edge = 5 * u64::from(timebase.line()) + 400 * dot;
        let cut = Time::tdo(edge.checked_add_signed(offset).unwrap());
        let later = Time::tdo(cut.edge + 10 * dot);
        let mut play_arena = TdoVideoArena::new();
        let mut obs_arena = TdoVideoArena::new();
        let mut play_writer = play_arena.writer();
        let mut obs_writer = obs_arena.writer();
        let mut play_slot = play.slot();
        let mut obs_slot = observed.slot();
        let mut inspect = Inspect::trace(DmaTrace::default(), TableKind::Exact);
        let mut play_pcm = PcmCollector::default();
        let mut obs_pcm = PcmCollector::default();
        for target in [cut, spec.target] {
            assert_eq!(
                play.run_tdo_until_av(
                    &mut Play,
                    target,
                    &mut play_slot,
                    &mut play_writer,
                    &mut play_pcm
                ),
                RunOutcome::Reached(target)
            );
            tamper(&mut observed, |m| {
                let bus = &mut m.bus;
                bus.pcm.arm(bus.audio.output_index);
            });
            assert_eq!(
                observed.run_tdo_observed_with_video(
                    &mut inspect,
                    target,
                    &mut obs_slot,
                    &mut obs_writer
                ),
                RunOutcome::Reached(target)
            );
            tamper(&mut observed, |m| m.bus.pcm.finish(true, &mut obs_pcm));
            assert_eq!(positional_bytes(&play), positional_bytes(&observed));
            if target == cut {
                assert!(play.tdo_clio().vdlp_line_active());
                let expected = positional_bytes(&play);
                let mut saved_slot = play.slot();
                play.save(&mut saved_slot).unwrap();
                let saved_file = file_bytes(&play);
                let mut tools = play.tdo_file_tools().unwrap();

                assert_eq!(
                    play.run_tdo_until_video(later, &mut play_slot, &mut ()),
                    RunOutcome::Reached(later)
                );
                play.load(&mut saved_slot).unwrap();
                assert_eq!(positional_bytes(&play), expected);
                assert_eq!(
                    play.run_tdo_until_video(later, &mut play_slot, &mut ()),
                    RunOutcome::Reached(later)
                );
                play.tdo_load_file(&saved_file, &mut tools).unwrap();
                assert_eq!(positional_bytes(&play), expected);
            }
        }
        let play_field = play.finish_tdo_field(spec, play_writer).unwrap();
        let obs_field = observed.finish_tdo_field(spec, obs_writer).unwrap();
        assert!(play_field.info.complete && obs_field.info.complete);
        assert_eq!(play_field.codes, obs_field.codes);
        assert_eq!(play_field.digest(), obs_field.digest());
        assert!(play_pcm.frames.iter().any(|&frame| frame != [0, 0]));
        assert_eq!(play_pcm.first, obs_pcm.first);
        assert_eq!(play_pcm.frames, obs_pcm.frames);
    }
}

// Clears the reset overlay with one RAM write, then enters the DRAM loop.
const ROM_ENTER_DRAM: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // undef: b .
    (0x0008, 0xEAFF_FFFE), // swi: b .
    (0x000C, 0xEAFF_FFFE), // pabort: b .
    (0x0010, 0xEAFF_FFFE), // dabort: b .
    (0x0014, 0xEAFF_FFFE), // addrexc: b .
    (0x0018, 0xEAFF_FFFE), // irq: b .
    (0x001C, 0xEAFF_FFFE), // fiq: b .
    (0x0020, 0x0300_0040), // reset target
    (0x0040, 0xE59F_2008), // ldr r2, [pc, #8]   ; =0x0000_2000
    (0x0044, 0xE582_0000), // str r0, [r2]       ; clear the overlay
    (0x0048, 0xE59F_F004), // ldr pc, [pc, #4]   ; =0x0000_1000
    (0x0050, 0x0000_2000),
    (0x0054, 0x0000_1000),
];

// Reads and moves the raster and rewrites displayed RAM several times a line.
const DRAM_RASTER_LOOP: [u32; 24] = [
    0xE59F_1048, // ldr r1, [pc, #72]     ; CLIO
    0xE59F_2048, // ldr r2, [pc, #72]     ; framebuffer
    0xE59F_3048, // ldr r3, [pc, #72]     ; first palette command of the VDL
    0xE59F_4048, // ldr r4, [pc, #72]     ; its value
    0xE3A0_5000, // mov r5, #0
    0xE591_6030, // loop: ldr r6, [r1, #0x30] ; HCNT
    0xE582_6010, // str r6, [r2, #16]     ; displayed pixels
    0xE591_7034, // ldr r7, [r1, #0x34]   ; VCNT
    0xE582_7014, // str r7, [r2, #20]
    0xE224_40FF, // eor r4, r4, #0xff
    0xE583_4000, // str r4, [r3]          ; palette entry
    0xE285_5007, // add r5, r5, #7
    0xE205_503F, // and r5, r5, #0x3f
    0xE581_5080, // str r5, [r1, #0x80]   ; HDELAY
    0xE286_6018, // add r6, r6, #24
    0xE581_6030, // str r6, [r1, #0x30]   ; HCNT, moves the raster
    0xEAFF_FFF3, // b loop
    0xE1A0_0000, // nop
    0xE1A0_0000, // nop
    0xE1A0_0000, // nop
    0x0340_0000,
    0x0020_0000,
    0x0021_0010,
    0x0160_6000,
];

/// Word index of the HCNT write in [`DRAM_RASTER_LOOP`].
const RASTER_LOOP_HCNT_WRITE: usize = 15;

fn boot_raster_loop(move_raster: bool) -> System<Tdo> {
    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, ROM_ENTER_DRAM);
    install_rich_vdl_fixture(&mut sys, false);
    // Transfer VDL #1 again on every line, so palette writes keep mattering.
    write_vram_word(
        &mut sys,
        0x0001_0000,
        VdlDmaControl::BITMAP
            | VdlDmaControl::LOAD_CURRENT
            | VdlDmaControl::LOAD_PREVIOUS
            | (5 << 9)
            | 1,
    );
    write_vram_word(&mut sys, 0x0001_000C, 0x0021_0000);
    let mut program = DRAM_RASTER_LOOP;
    if !move_raster {
        program[RASTER_LOOP_HCNT_WRITE] = 0xE1A0_0000;
    }
    for (i, word) in program.iter().enumerate() {
        assert!(tamper(&mut sys, |m| m
            .bus
            .dram
            .write(0x1000 + i * 4, &word.to_be_bytes())));
    }
    sys
}

/// Asserts equal scalars and RAM, except the ARM60's `request_edge`. A granted
/// cycle keeps the edge of its last posted request there, which nothing reads
/// again and which differs between Play and observed runs at a cut inside
/// the cycle (#2167).
fn assert_same_machine(play: &mut System<Tdo>, observed: &mut System<Tdo>, context: &str) {
    let [play, observed] = [play, observed].map(|sys| {
        tamper(sys, |m| {
            let ram = (m.bus.dram.bytes().to_vec(), m.bus.vram.bytes().to_vec());
            (m.scalars(), ram)
        })
    });
    // The field is private to the CPU, so compare its other fields as text.
    let [play_arm, observed_arm] = [&play, &observed].map(|(scalars, _)| {
        let text = format!("{:#?}", scalars.arm);
        let edges = text.matches("request_edge:").count();
        assert_eq!(edges, 1, "only one field may be left out");
        let kept = text.lines().filter(|line| !line.contains("request_edge:"));
        kept.map(String::from).collect::<Vec<_>>()
    });
    assert_eq!(play_arm, observed_arm, "{context}: ARM60");
    let mut scalars = observed.0;
    scalars.arm = play.0.arm;
    assert!(play.0 == scalars, "{context}: device state differs");
    assert!(play.1 == observed.1, "{context}: RAM differs");
}

#[test]
fn mid_line_palette_and_clio_writes_match_observed_at_every_cut() {
    for move_raster in [false, true] {
        let mut play = boot_raster_loop(move_raster);
        let mut observed = boot_raster_loop(move_raster);
        let timebase = play.tdo_timebase();
        let line = u64::from(timebase.line());
        let dot = u64::from(timebase.dot());
        let mut play_log = DotLog::default();
        let mut obs_log = DotLog::default();
        let mut play_slot = play.slot();
        let mut obs_slot = observed.slot();
        let mut inspect = Inspect::trace(DmaTrace::default(), TableKind::Exact);
        // Public cuts fall at a different place in each line. The first
        // is long, to pass the start of the first active line.
        let mut edge = 25 * line;
        for cut in 0..40 {
            edge += line + 37 * dot + cut % 3;
            let target = Time::tdo(edge);
            assert_eq!(
                play.run_tdo_until_video(target, &mut play_slot, &mut play_log),
                RunOutcome::Reached(target)
            );
            assert_eq!(
                observed.run_tdo_observed_with_video(
                    &mut inspect,
                    target,
                    &mut obs_slot,
                    &mut obs_log
                ),
                RunOutcome::Reached(target)
            );
            let context = format!("move_raster {move_raster}, cut {cut}");
            assert_same_machine(&mut play, &mut observed, &context);
            assert!(
                play_log.0 == obs_log.0,
                "move_raster {move_raster}, cut {cut}: dots differ"
            );
        }
        let mut colors: Vec<_> = play_log.0.iter().map(|&(_, _, code)| code).collect();
        colors.sort_unstable_by_key(|code| code.0);
        colors.dedup();
        assert!(colors.len() > 4, "the fixture must display changing pixels");
        assert!(play.tdo_clio().raster_retime() > 0 || !move_raster);
    }
}
