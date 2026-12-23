// SPDX-License-Identifier: MPL-2.0
//! PAL (`RP2A07` / `RP2C07`) and Dendy (`UA6527P` ÷15 / `UA6538`) profile
//! timing, APU table selection, RP2A07 DMA arbitration, and savestate
//! determinism tests (`I-NES-PAL1`, `#734`).

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_apu::{NesApu, NesApuRevision};
use top_bus::{
    Apply, Event, Flow, Observer, ProbeEvent, Reservation,
    av::{
        Aperture, AudioSink, FieldInfo, FieldWriter, Parity, PcmBatch, PixelCode, SourceId,
        SourceLine, SourceSpan, audio_digest,
    },
};
use top_ppu::{DotClass, NesVideoEvidence, PpuRevision, encode_pixel_code, nesv_digest};
use top_time::{NesTimebase, Time};

use super::{
    Core1Snapshot, DmcTransfer, JoyButton, NES_MASTER_CPU, NES_MASTER_DMC_DMA, NES_MASTER_OAM_DMA,
    Nes, NesConfig, NesConsoleProfile, NesFrameWorkspace, ScriptedDmcEvent, ScriptedDmcRequester,
    dma,
};
use super::{prelude::*, tests::tamper};
use crate::{Inspect, Play, Rewind, RunOutcome, System, TableKind};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const PAL_CPU: u64 = NesTimebase::PAL_CPU_TICKS;
const DENDY_CPU: u64 = NesTimebase::DENDY_CPU_TICKS;
const PAL_DOT: u64 = NesTimebase::PAL_PPU_DOT_TICKS;
const PAL_FRAME: u64 = NesTimebase::PAL_FRAME_TICKS;

/// Build an authored 16 KiB NROM-128 iNES 1.0 image placed at `$C000` with
/// optional `$C000..=$FFFF` byte patches and explicit interrupt vectors.
fn make_nrom128(
    code_at_c000: &[u8],
    patches: &[(u16, u8)],
    nmi_vector: u16,
    reset_vector: u16,
    irq_vector: u16,
) -> Vec<u8> {
    let mut prg = vec![0xea_u8; 16_384];
    prg[..code_at_c000.len()].copy_from_slice(code_at_c000);
    for &(addr, byte) in patches {
        if addr >= 0xc000 {
            prg[usize::from(addr - 0xc000)] = byte;
        }
    }
    let write_vec = |buf: &mut [u8], addr: u16, target: u16| {
        let off = usize::from(addr - 0xc000);
        let [lo, hi] = target.to_le_bytes();
        buf[off] = lo;
        buf[off + 1] = hi;
    };
    write_vec(&mut prg, 0xfffa, nmi_vector);
    write_vec(&mut prg, 0xfffc, reset_vector);
    write_vec(&mut prg, 0xfffe, irq_vector);

    let mut header = [0u8; 16];
    header[..4].copy_from_slice(b"NES\x1a");
    header[4] = 1; // 16 KiB PRG-ROM
    header[5] = 0; // 8 KiB CHR-RAM

    let mut image = Vec::with_capacity(16 + prg.len());
    image.extend_from_slice(&header);
    image.extend_from_slice(&prg);
    image
}

fn run_to(sys: &mut System<Nes>, target: u64) {
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_until(&mut Play, Time::nes(target), &mut slot),
        RunOutcome::Reached(Time::nes(target))
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RecordedCycle {
    master: u8,
    addr: u32,
    grant: u64,
}

#[derive(Clone, Default)]
struct BusTraceObserver {
    grants: Vec<Reservation>,
    cycles: Vec<RecordedCycle>,
}

impl Rewind for BusTraceObserver {
    type Mark = (usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.grants.len(), self.cycles.len())
    }

    fn rewind(&mut self, &(grants, cycles): &Self::Mark) {
        self.grants.truncate(grants);
        self.cycles.truncate(cycles);
    }
}

impl Observer for BusTraceObserver {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        if let Event::Cycle { addr, grant, .. } = *event {
            self.cycles.push(RecordedCycle {
                master,
                addr,
                grant,
            });
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn reserve(&mut self, _: u16, reservation: &Reservation) {
        self.grants.push(*reservation);
    }

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

fn run_traced(sys: &mut System<Nes>, target: u64) -> BusTraceObserver {
    let mut exec = Inspect::trace(BusTraceObserver::default(), TableKind::Exact);
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_until(&mut exec, Time::nes(target), &mut slot),
        RunOutcome::Reached(Time::nes(target))
    );
    exec.obs
}

fn capture_one_frame(
    sys: &mut System<Nes>,
    frame_index: u64,
) -> (NesVideoEvidence, Vec<PixelCode>, Time) {
    let start = sys.cut();
    let horizon = Time::nes(start.edge + PAL_FRAME + 1_000);
    let mut lines = vec![SourceLine::default(); 320];
    let mut spans = vec![SourceSpan::default(); 640];
    let mut codes = vec![PixelCode(0); 341 * 320];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);

    let mut rec = sys.slot();
    let mut eq = sys.slot();
    let mut ws = NesFrameWorkspace {
        recovery: &mut rec,
        equality: &mut eq,
    };
    let run = sys.nes_run_frame_video(&mut Play, horizon, &mut ws, &mut writer);
    assert!(run.frame_cut, "expected VBlank frame cut");
    let end = match run.outcome {
        RunOutcome::Reached(end) => end,
        ref other => panic!("unexpected frame run outcome: {other:?}"),
    };

    let meta = sys.nes_video_metadata();
    let rev = PpuRevision::from_timing(meta.timing);
    let parity = if (sys.raster_position().frame & 1) == 0 {
        Parity::Even
    } else {
        Parity::Odd
    };
    let info = FieldInfo {
        index: frame_index,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: rev.video_standard(),
        start: start.edge,
        end: end.edge,
        parity,
        aligned: true,
        start_cut: None,
    };
    let field = writer.finish_source(info, SourceId::NesPpu, start.edge);
    let evidence = NesVideoEvidence::from_field(&field, meta).expect("valid NESV v1 evidence");
    (evidence, field.codes.to_vec(), end)
}

#[derive(Default)]
struct PcmCapture {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for PcmCapture {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if self.frames.is_empty() {
            self.first = batch.first;
        }
        assert_eq!(batch.rate, 48_000);
        assert_eq!(
            batch.first,
            self.first + u64::try_from(self.frames.len()).unwrap()
        );
        self.frames.extend_from_slice(batch.frames);
    }
}

fn fill_wram_page(sys: &mut System<Nes>, page: u8) {
    let base = usize::from(page) << 8;
    let mut buf = [0u8; 256];
    for (idx, slot) in buf.iter_mut().enumerate() {
        let low = u8::try_from(idx).unwrap_or(0);
        *slot = low ^ 0xa5;
    }
    assert!(tamper(sys, |m| m.wram.write(base, &buf)));
}

fn assert_oam_matches_pattern(sys: &System<Nes>) {
    for idx in 0..=255u8 {
        let raw = idx ^ 0xa5;
        let expected = if (idx & 3) == 2 { raw & 0xe3 } else { raw };
        assert_eq!(sys.peek_oam(idx), expected, "OAM mismatch at index {idx}");
    }
}

fn save_file(sys: &System<Nes>) -> Vec<u8> {
    let mut tools = sys.nes_file_tools().unwrap();
    let mut bytes = vec![0u8; tools.size_bound()];
    let len = sys.nes_save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(len);
    bytes
}

fn active_media_rom() -> Vec<u8> {
    let code: &[u8] = &[
        0xa9, 0x0f, 0x8d, 0x10, 0x40, // DMC rate 15
        0xa9, 0x10, 0x8d, 0x12, 0x40, // DMC sample $C400
        0xa9, 0x02, 0x8d, 0x13, 0x40, // 33 bytes
        0xa9, 0x11, 0x8d, 0x15, 0x40, // enable Pulse 1 + DMC
        0xa9, 0xbf, 0x8d, 0x00, 0x40, // Pulse 1 50% duty, const vol 15
        0xa9, 0x20, 0x8d, 0x02, 0x40, // Pulse 1 period low
        0xa9, 0x08, 0x8d, 0x03, 0x40, // Pulse 1 length reload
        0xa9, 0x02, 0x8d, 0x14, 0x40, // OAM DMA page $02 (offset $23)
        0xad, 0x02, 0x20, // PPUSTATUS
        0x4c, 0x23, 0xc0, // repeat OAM DMA + PPUSTATUS
    ];
    make_nrom128(
        code,
        &[(0xc400, 0xaa), (0xc401, 0x55)],
        0xc023,
        0xc000,
        0xc023,
    )
}

#[test]
fn pal_timing_no_odd_skip_vblank_241_emphasis_swap_and_reset() {
    let mut code = vec![0xea_u8; 0x110];
    code[..3].copy_from_slice(&[0x4c, 0x00, 0xc0]); // $C000: JMP $C000
    code[0x100..0x103].copy_from_slice(&[0xe6, 0x10, 0x40]); // $C100: INC $10; RTI
    let rom = make_nrom128(&code, &[], 0xc100, 0xc000, 0xc100);

    let cfg = NesConfig::pal();
    let tb = cfg.profile.timebase();
    assert_eq!(
        (
            tb.cpu_ticks(),
            tb.ppu_dot_ticks(),
            tb.apu_ticks(),
            tb.phi2_edge(),
            tb.m2_window(),
            tb.lines_per_frame(),
            tb.vblank_start_line(),
            tb.pre_render_line(),
            tb.full_frame_ticks(),
            tb.short_frame_ticks(),
        ),
        (
            32,
            10,
            64,
            16,
            Some((13, 32)),
            312,
            241,
            311,
            1_063_920,
            None
        )
    );

    let mut sys = System::<Nes>::nes_power_on(cfg, &rom, INSTANCE).unwrap();

    // Frame 0 stops exclusively at VBlank (241, 1) while warm-up is still active.
    let (ev0, _, cut0) = capture_one_frame(&mut sys, 0);
    assert_eq!(cut0, Time::nes((241 * 341 + 1) * PAL_DOT));
    assert_eq!(ev0.lines, 242);
    assert!(!sys.raster_position().vblank);
    assert!(sys.machine().ppu.state.in_warm_up());

    // Frame 1 passes pre-render (311, 0) clearing warm-up and reaches next (241, 1).
    let (ev1, _, cut1) = capture_one_frame(&mut sys, 1);
    assert_eq!(cut1.edge - cut0.edge, PAL_FRAME);
    assert_eq!(ev1.dots, 106_392);
    assert!(!ev1.metadata.short_frame);
    assert!(!sys.machine().ppu.state.in_warm_up());

    // Enable rendering + NMI + PAL Red emphasis (PPUMASK bit 6 = Red on RP2C07).
    assert!(tamper(&mut sys, |m| m.ppu.palette.set(0, 0x16)));
    tamper(&mut sys, |m| m.ppu.state.ctrl = 0x80);
    tamper(&mut sys, |m| m.ppu.state.mask = 0x5e);

    // Even and odd rendering frames both take 106,392 dots (no odd-frame skip).
    let (ev2, codes2, cut2) = capture_one_frame(&mut sys, 2);
    assert_eq!(cut2.edge - cut1.edge, PAL_FRAME);
    assert_eq!(ev2.dots, 106_392);
    assert!(!ev2.metadata.short_frame);
    assert!(
        codes2
            .iter()
            .any(|&c| c == encode_pixel_code(0x16, 0b001, DotClass::ActiveDriven))
    );

    let (ev3, _, cut3) = capture_one_frame(&mut sys, 3);
    assert_eq!(cut3.edge - cut2.edge, PAL_FRAME);
    assert_eq!(ev3.dots, 106_392);
    assert!(!ev3.metadata.short_frame);
    assert_eq!(
        ev3.metadata.phase_origin_mod12,
        ev2.metadata.phase_origin_mod12
    );
    assert_eq!(ev3.metadata.pal_v_polarity, ev2.metadata.pal_v_polarity);
    assert_eq!(sys.peek_cpu(0x0010), 2);

    // PalNes warm reset resets CPU, APU, AND PPU while preserving WRAM, v, and palette.
    assert!(tamper(&mut sys, |m| m.wram.set(0x20, 0x5a)));
    tamper(&mut sys, |m| m.ppu.state.v = 0x2345);
    assert!(tamper(&mut sys, |m| m.ppu.palette.set(0, 0x27)));
    sys.nes_reset();
    let after = sys.raster_position();
    assert_eq!(
        (after.line, after.dot, after.frame, after.vblank),
        (0, 0, 0, false)
    );
    assert!(sys.machine().ppu.state.in_warm_up());
    assert_eq!(sys.machine().ppu.state.ctrl, 0);
    assert_eq!(sys.machine().ppu.state.mask, 0);
    assert_eq!(sys.machine().ppu.state.v, 0x2345);
    assert_eq!(sys.peek_palette(0), 0x27);
    assert_eq!(sys.peek_cpu(0x0020), 0x5a);
}

#[test]
fn pal_forced_oam_refresh_blocks_cpu_oam_dma_while_dendy_allows_it() {
    let code: &[u8] = &[
        0xa5, 0x00, // $C000: LDA $00
        0xf0, 0xfc, // $C002: BEQ $C000
        0xa9, 0x00, // $C004: LDA #$00
        0x8d, 0x03, 0x20, // $C006: STA $2003 (OAMADDR = 0)
        0xa9, 0x02, // $C009: LDA #$02
        0x8d, 0x14, 0x40, // $C00B: STA $4014 (OAM DMA page $02)
        0xad, 0x04, 0x20, // $C00E: LDA $2004
        0x85, 0x01, // $C011: STA $01
        0x4c, 0x13, 0xc0, // $C013: JMP $C013
    ];
    let rom = make_nrom128(code, &[], 0xc013, 0xc000, 0xc013);

    // 1. PAL early VBlank (line 242, inside clean 241..=264 window): OAM DMA succeeds.
    let mut pal_early = System::<Nes>::nes_power_on(NesConfig::pal(), &rom, INSTANCE).unwrap();
    let early_start = 242 * 341 * PAL_DOT;
    run_to(&mut pal_early, early_start);
    fill_wram_page(&mut pal_early, 0x02);
    assert!(tamper(&mut pal_early, |m| m.wram.set(0x00, 0x01)));
    run_to(&mut pal_early, early_start + 600 * PAL_CPU);
    assert_oam_matches_pattern(&pal_early);
    assert_eq!(pal_early.peek_cpu(0x0001), 0xa5);

    // 2. PAL forced OAM refresh window (line 270, PPUMASK == 0): OAM DMA writes are
    //    ignored and $2004 reads return $FF.
    let mut pal_refresh = System::<Nes>::nes_power_on(NesConfig::pal(), &rom, INSTANCE).unwrap();
    let refresh_start = 270 * 341 * PAL_DOT;
    run_to(&mut pal_refresh, refresh_start);
    assert_eq!(pal_refresh.machine().ppu.state.mask, 0);
    assert!(tamper(&mut pal_refresh, |m| m
        .ppu
        .oam
        .write(0, &[0x33u8; 256])));
    fill_wram_page(&mut pal_refresh, 0x02);
    assert!(tamper(&mut pal_refresh, |m| m.wram.set(0x00, 0x01)));
    run_to(&mut pal_refresh, refresh_start + 600 * PAL_CPU);
    for idx in 0..=255u8 {
        let expected = if (idx & 3) == 2 { 0x23 } else { 0x33 };
        assert_eq!(pal_refresh.peek_oam(idx), expected, "OAM index {idx}");
    }
    assert_eq!(pal_refresh.peek_cpu(0x0001), 0xff);

    // 3. Dendy at scanline 270 (post-render, PPUMASK == 0): NO forced OAM refresh.
    let mut dendy = System::<Nes>::nes_power_on(NesConfig::dendy(), &rom, INSTANCE).unwrap();
    run_to(&mut dendy, refresh_start);
    assert!(tamper(&mut dendy, |m| m.ppu.oam.write(0, &[0x33u8; 256])));
    fill_wram_page(&mut dendy, 0x02);
    assert!(tamper(&mut dendy, |m| m.wram.set(0x00, 0x01)));
    run_to(&mut dendy, refresh_start + 600 * DENDY_CPU);
    assert_oam_matches_pattern(&dendy);
    assert_eq!(dendy.peek_cpu(0x0001), 0xa5);
}

#[test]
fn dendy_timing_50_post_render_lines_vblank_291_no_skip_and_reset_keeps_ppu() {
    let mut code = vec![0xea_u8; 0x110];
    code[..3].copy_from_slice(&[0x4c, 0x00, 0xc0]); // $C000: JMP $C000
    code[0x100..0x103].copy_from_slice(&[0xe6, 0x10, 0x40]); // $C100: INC $10; RTI
    let rom = make_nrom128(&code, &[], 0xc100, 0xc000, 0xc100);

    let cfg = NesConfig::dendy();
    let tb = cfg.profile.timebase();
    assert_eq!(
        (
            tb.cpu_ticks(),
            tb.ppu_dot_ticks(),
            tb.apu_ticks(),
            tb.phi2_edge(),
            tb.m2_window(),
            tb.lines_per_frame(),
            tb.vblank_start_line(),
            tb.pre_render_line(),
            tb.full_frame_ticks(),
            tb.short_frame_ticks(),
        ),
        (30, 10, 60, 15, None, 312, 291, 311, 1_063_920, None)
    );

    let mut sys = System::<Nes>::nes_power_on(cfg, &rom, INSTANCE).unwrap();

    // Post-render lines 240..=290 do NOT assert VBlank.
    run_to(&mut sys, (241 * 341 + 10) * PAL_DOT);
    assert!(!sys.raster_position().vblank);
    run_to(&mut sys, (290 * 341 + 340) * PAL_DOT);
    assert!(!sys.raster_position().vblank);

    // Frame 0 cuts at Dendy VBlank (291, 1); Frame 1 clears warm-up at (311, 0).
    let (_, _, cut0) = capture_one_frame(&mut sys, 0);
    assert_eq!(cut0, Time::nes((291 * 341 + 1) * PAL_DOT));
    assert!(!sys.raster_position().vblank);

    let (ev1, _, cut1) = capture_one_frame(&mut sys, 1);
    assert_eq!(cut1.edge - cut0.edge, PAL_FRAME);
    assert_eq!(ev1.dots, 106_392);
    assert!(!ev1.metadata.short_frame);
    assert!(!sys.machine().ppu.state.in_warm_up());

    // Enable rendering + NMI + Dendy Green emphasis (PPUMASK bit 5 = Green on UA6538).
    assert!(tamper(&mut sys, |m| m.ppu.palette.set(0, 0x21)));
    tamper(&mut sys, |m| m.ppu.state.ctrl = 0x80);
    tamper(&mut sys, |m| m.ppu.state.mask = 0x3e);

    let (ev2, codes2, cut2) = capture_one_frame(&mut sys, 2);
    assert_eq!(cut2.edge - cut1.edge, PAL_FRAME);
    assert_eq!(ev2.dots, 106_392);
    assert!(!ev2.metadata.short_frame);
    assert!(
        codes2
            .iter()
            .any(|&c| c == encode_pixel_code(0x21, 0b010, DotClass::ActiveDriven))
    );

    let (ev3, _, cut3) = capture_one_frame(&mut sys, 3);
    assert_eq!(cut3.edge - cut2.edge, PAL_FRAME);
    assert_eq!(ev3.dots, 106_392);
    assert!(!ev3.metadata.short_frame);
    assert_eq!(
        ev3.metadata.phase_origin_mod12,
        ev2.metadata.phase_origin_mod12
    );
    assert_eq!(ev3.metadata.pal_v_polarity, ev2.metadata.pal_v_polarity);
    assert_eq!(sys.peek_cpu(0x0010), 2);

    // Dendy warm reset keeps the PPU running (U-1103) while preserving WRAM.
    let before = sys.raster_position();
    assert!(tamper(&mut sys, |m| m.wram.set(0x20, 0x7c)));
    sys.nes_reset();
    assert_eq!(sys.raster_position(), before);
    assert!(!sys.machine().ppu.state.in_warm_up());
    assert_eq!(sys.machine().ppu.state.ctrl, 0x80);
    assert_eq!(sys.machine().ppu.state.mask, 0x3e);
    assert_eq!(sys.peek_cpu(0x0020), 0x7c);
}

#[test]
fn pal_vs_dendy_apu_frame_counter_tables_through_machine() {
    // 1. 4-step Frame Counter IRQ: PAL step 3 at 33,252 (+3 cold = 33,255) vs
    //    Dendy NTSC step 3 at 29,828 (+3 cold = 29,831).
    let spin_rom = make_nrom128(&[0x4c, 0x00, 0xc0], &[], 0xc000, 0xc000, 0xc000);

    let mut dendy_fc =
        System::<Nes>::nes_power_on(NesConfig::dendy(), &spin_rom, INSTANCE).unwrap();
    run_to(&mut dendy_fc, (3 + 29_828) * DENDY_CPU);
    assert_eq!(dendy_fc.peek_cpu(0x4015) & 0x40, 0);
    run_to(&mut dendy_fc, (3 + 29_828) * DENDY_CPU + 1);
    assert_eq!(dendy_fc.peek_cpu(0x4015) & 0x40, 0x40);
    assert!(dendy_fc.machine().sample_lines().irq_low);

    let mut pal_fc = System::<Nes>::nes_power_on(NesConfig::pal(), &spin_rom, INSTANCE).unwrap();
    run_to(&mut pal_fc, (3 + 29_828) * PAL_CPU + 1);
    assert_eq!(
        pal_fc.peek_cpu(0x4015) & 0x40,
        0,
        "PAL must not assert Frame IRQ at NTSC/Dendy step 3"
    );
    run_to(&mut pal_fc, (3 + 33_252) * PAL_CPU);
    assert_eq!(pal_fc.peek_cpu(0x4015) & 0x40, 0);
    run_to(&mut pal_fc, (3 + 33_252) * PAL_CPU + 1);
    assert_eq!(pal_fc.peek_cpu(0x4015) & 0x40, 0x40);
    assert!(pal_fc.machine().sample_lines().irq_low);

    // 2. 5-step Frame Counter half-frame step 1: PAL 16,627 vs Dendy 14,913 CPU cycles.
    let step5_code: &[u8] = &[
        0xa9, 0x01, 0x8d, 0x15, 0x40, // enable Pulse 1 (write at cyc 12)
        0xa9, 0x18, 0x8d, 0x03, 0x40, // length index 3 = 2 (write at cyc 18)
        0xa9, 0x80, 0x8d, 0x17, 0x40, // 5-step mode (GET write cyc 24 -> +3 ends cyc 26)
        0x4c, 0x0f, 0xc0, // JMP $C00F
    ];
    let step5_rom = make_nrom128(step5_code, &[], 0xc00f, 0xc000, 0xc00f);

    let mut dendy_five =
        System::<Nes>::nes_power_on(NesConfig::dendy(), &step5_rom, INSTANCE).unwrap();
    run_to(&mut dendy_five, (27 + 14_913) * DENDY_CPU);
    assert_eq!(dendy_five.peek_cpu(0x4015) & 0x01, 0x01);
    run_to(&mut dendy_five, (27 + 14_913) * DENDY_CPU + 1);
    assert_eq!(dendy_five.peek_cpu(0x4015) & 0x01, 0x00);

    let mut pal_five = System::<Nes>::nes_power_on(NesConfig::pal(), &step5_rom, INSTANCE).unwrap();
    run_to(&mut pal_five, (27 + 14_913) * PAL_CPU + 1);
    assert_eq!(pal_five.peek_cpu(0x4015) & 0x01, 0x01);
    run_to(&mut pal_five, (27 + 16_627) * PAL_CPU);
    assert_eq!(pal_five.peek_cpu(0x4015) & 0x01, 0x01);
    run_to(&mut pal_five, (27 + 16_627) * PAL_CPU + 1);
    assert_eq!(pal_five.peek_cpu(0x4015) & 0x01, 0x00);
}

#[test]
fn pal_vs_dendy_apu_dmc_and_noise_tables_and_swapped_duty_check() {
    // 1. DMC rate table ($4010 index 0 initial 398/428 and index 15 period 50/54 CPU cycles ->
    //    8-bit reload spacing 400 PAL vs 432 Dendy).
    let dmc_code: &[u8] = &[
        0xa9, 0x0f, 0x8d, 0x10, 0x40, // rate index 15 (50 PAL / 54 Dendy)
        0xa9, 0x10, 0x8d, 0x12, 0x40, // sample at $C400
        0xa9, 0x01, 0x8d, 0x13, 0x40, // 17 bytes
        0xa9, 0x10, 0x8d, 0x15, 0x40, // enable DMC (GET write at M2 30; followed by NOP fill)
    ];
    let dmc_rom = make_nrom128(
        dmc_code,
        &[(0xc400, 0xff), (0xc401, 0xff), (0xc402, 0xff)],
        0xc014,
        0xc000,
        0xc014,
    );

    let mut pal_dmc = System::<Nes>::nes_power_on(NesConfig::pal(), &dmc_rom, INSTANCE).unwrap();
    let pal_trace = run_traced(&mut pal_dmc, 1_200 * PAL_CPU);
    let pal_dmc_gets: Vec<u64> = pal_trace
        .cycles
        .iter()
        .filter(|c| c.master == NES_MASTER_DMC_DMA && c.addr >= 0xc400)
        .map(|c| c.grant / PAL_CPU)
        .collect();
    assert_eq!(pal_dmc_gets, vec![38, 750, 1_150]);
    assert_eq!(pal_dmc_gets[2] - pal_dmc_gets[1], 8 * 50);

    let mut dendy_dmc =
        System::<Nes>::nes_power_on(NesConfig::dendy(), &dmc_rom, INSTANCE).unwrap();
    let dendy_trace = run_traced(&mut dendy_dmc, 1_300 * DENDY_CPU);
    let dendy_dmc_gets: Vec<u64> = dendy_trace
        .cycles
        .iter()
        .filter(|c| c.master == NES_MASTER_DMC_DMA && c.addr >= 0xc400)
        .map(|c| c.grant / DENDY_CPU)
        .collect();
    assert_eq!(dendy_dmc_gets, vec![36, 808, 1_240]);
    assert_eq!(dendy_dmc_gets[2] - dendy_dmc_gets[1], 8 * 54);

    // 2. Noise period table ($400E index 2: 14 CPU cyc PAL vs 16 CPU cyc Dendy).
    let noise_code: &[u8] = &[
        0xa9, 0x08, 0x8d, 0x15, 0x40, // enable Noise (cyc 12)
        0xa9, 0x3f, 0x8d, 0x0c, 0x40, // halt, constant volume 15 (cyc 18)
        0xa9, 0x02, 0x8d, 0x0e, 0x40, // mode 0, period index 2 (cyc 24)
        0xa9, 0x08, 0x8d, 0x0f, 0x40, // length reload (cyc 30)
        0x4c, 0x14, 0xc0, // JMP $C014
    ];
    let noise_rom = make_nrom128(noise_code, &[], 0xc014, 0xc000, 0xc014);

    let mut pal_noise =
        System::<Nes>::nes_power_on(NesConfig::pal(), &noise_rom, INSTANCE).unwrap();
    run_to(&mut pal_noise, 139 * PAL_CPU);
    assert_eq!(pal_noise.machine().apu.stems().noise, 15);
    run_to(&mut pal_noise, 139 * PAL_CPU + 1);
    assert_eq!(pal_noise.machine().apu.stems().noise, 0);

    let mut dendy_noise =
        System::<Nes>::nes_power_on(NesConfig::dendy(), &noise_rom, INSTANCE).unwrap();
    run_to(&mut dendy_noise, 139 * DENDY_CPU + 1);
    assert_eq!(dendy_noise.machine().apu.stems().noise, 15);
    run_to(&mut dendy_noise, 155 * DENDY_CPU);
    assert_eq!(dendy_noise.machine().apu.stems().noise, 15);
    run_to(&mut dendy_noise, 155 * DENDY_CPU + 1);
    assert_eq!(dendy_noise.machine().apu.stems().noise, 0);

    // 3. Verify baseline Ua6527p keeps 25% duty (2 high steps) while DendySwappedDuty
    //    swaps 25% (01) and 50% (10) pulse duties (4 high steps).
    let count_high_steps = |rev: NesApuRevision| -> u8 {
        let mut apu = NesApu::new(rev);
        apu.write_reg(0x4015, 0x01, false);
        apu.write_reg(0x4000, 0x7f, false);
        apu.write_reg(0x4002, 0x08, false);
        apu.write_reg(0x4003, 0x08, false);
        let _ = apu.clock(true);
        let mut highs = 0u8;
        for step in 0..8u8 {
            if apu.stems().pulse1 > 0 {
                highs += 1;
            }
            if step < 7 {
                for _ in 0..9 {
                    let _ = apu.clock(false);
                }
            }
        }
        highs
    };
    assert_eq!(count_high_steps(NesApuRevision::Ua6527p), 2);
    assert_eq!(count_high_steps(NesApuRevision::DendySwappedDuty), 4);
}

#[test]
fn pal_rp2a07_oam_dma_alignment_and_4000_halt_opcode_readback() {
    // 1. OAM DMA PUT vs GET halt alignment on RP2A07: 513 vs 514 cycles.
    let align_code: &[u8] = &[
        0xa9, 0x02, // LDA #$02
        0x8d, 0x14, 0x40, // STA $4014 (write at M2 12)
        0xa9, 0x42, // LDA #$42
        0x85, 0x00, // STA $00
        0x4c, 0x09, 0xc0, // JMP $C009
    ];
    let align_rom = make_nrom128(align_code, &[], 0xc009, 0xc000, 0xc009);

    for (initial_put_phase, expected_cycles) in [(false, 513usize), (true, 514usize)] {
        let mut cfg = NesConfig::pal();
        cfg.initial_put_phase = initial_put_phase;
        let mut sys = System::<Nes>::nes_power_on(cfg, &align_rom, INSTANCE).unwrap();
        fill_wram_page(&mut sys, 0x02);
        let trace = run_traced(&mut sys, 560 * PAL_CPU);
        let oam_grants: Vec<&Reservation> = trace
            .grants
            .iter()
            .filter(|r| r.master == NES_MASTER_OAM_DMA)
            .collect();
        assert_eq!(oam_grants.len(), expected_cycles);
        assert_eq!(oam_grants[0].grant, Time::nes(13 * PAL_CPU));
        assert_eq!(sys.peek_cpu(0x0000), 0x42);
        assert_oam_matches_pattern(&sys);
    }

    // 2. Measured RP2A07 OAM DMA from $4000 (S-NES-SYS §5):
    //    Halt reads next opcode ($4C at $C005), which appears across undriven
    //    $4000..=$401F without acknowledging Frame IRQ or clocking joypads.
    let oam_40_code: &[u8] = &[
        0xa9, 0x40, // LDA #$40
        0x8d, 0x14, 0x40, // STA $4014
        0x4c, 0x05, 0xc0, // $C005: JMP $C005 (opcode $4C)
    ];
    let oam_40_rom = make_nrom128(oam_40_code, &[], 0xc005, 0xc000, 0xc005);
    let mut sys_40 = System::<Nes>::nes_power_on(NesConfig::pal(), &oam_40_rom, INSTANCE).unwrap();
    run_to(&mut sys_40, 12 * PAL_CPU);
    tamper(&mut sys_40, |m| m.apu.flags |= 0x0c); // assert Frame IRQ
    tamper(&mut sys_40, |m| m.joy.shift = [0x01, 0x01]);
    tamper(&mut sys_40, |m| m.joy.shifts_done = [0, 0]);
    run_to(&mut sys_40, 540 * PAL_CPU);

    assert!(sys_40.machine().apu.irq_asserted());
    assert_eq!(sys_40.machine().joy.shifts_done, [0, 0]);
    for idx in [0x00u8, 0x15, 0x16, 0x17, 0x1f] {
        assert_eq!(sys_40.machine().ppu.oam.get(usize::from(idx)), Some(0x4c));
        let expected_peek = if (idx & 3) == 2 { 0x4c & 0xe3 } else { 0x4c };
        assert_eq!(sys_40.peek_oam(idx), expected_peek);
    }
}

#[test]
fn pal_rp2a07_dmc_sync_gating_avoids_io_repeats() {
    // 1. $2002: DMC Reload at DataRead (cyc 10) waits for STA $00 opcode (cyc 11) ->
    //    VBlank stays set and trace shows repeated $C003 fetch addresses.
    let code_2002: &[u8] = &[
        0xad, 0x02, 0x20, // $C000: LDA $2002 (7=F, 8=Lo, 9=Hi, 10=DataRead)
        0x85, 0x00, // $C003: STA $00 (11=F [logical_sync=true])
        0x4c, 0x05, 0xc0, // $C005: JMP $C005
    ];
    let rom_2002 = make_nrom128(code_2002, &[(0xc080, 0x11)], 0xc005, 0xc000, 0xc005);
    let mut sys_2002 = System::<Nes>::nes_power_on(NesConfig::pal(), &rom_2002, INSTANCE).unwrap();
    sys_2002.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc080),
    ]));
    run_to(&mut sys_2002, 9 * PAL_CPU);
    tamper(&mut sys_2002, |m| m.ppu.state.flags = 0x03); // VBlank + w
    let trace_2002 = run_traced(&mut sys_2002, 25 * PAL_CPU);
    assert_eq!(sys_2002.peek_cpu(0x0000) & 0x80, 0x80);
    let dmc_addrs: Vec<(u64, u32)> = trace_2002
        .cycles
        .iter()
        .filter(|c| c.master == NES_MASTER_DMC_DMA)
        .map(|c| (c.grant / PAL_CPU, c.addr))
        .collect();
    assert_eq!(
        dmc_addrs,
        vec![(11, 0xc003), (12, 0xc003), (13, 0xc003), (14, 0xc080)]
    );

    // 2. $2007: no extra PPUDATA strobe; CPU reads $10 and v advances by 1 ($2000 -> $2001).
    let code_2007: &[u8] = &[0xad, 0x07, 0x20, 0x85, 0x00, 0x4c, 0x05, 0xc0];
    let rom_2007 = make_nrom128(code_2007, &[(0xc080, 0x22)], 0xc005, 0xc000, 0xc005);
    let mut sys_2007 = System::<Nes>::nes_power_on(NesConfig::pal(), &rom_2007, INSTANCE).unwrap();
    sys_2007.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc080),
    ]));
    run_to(&mut sys_2007, 9 * PAL_CPU);
    tamper(&mut sys_2007, |m| m.ppu.state.flags = 0);
    tamper(&mut sys_2007, |m| m.ppu.state.v = 0x2000);
    tamper(&mut sys_2007, |m| m.ppu.state.read_buffer = 0x10);
    assert!(tamper(&mut sys_2007, |m| m
        .ppu
        .ciram
        .write(0, &[0x11, 0x22, 0x33, 0x44])));
    run_to(&mut sys_2007, 25 * PAL_CPU);
    assert_eq!(sys_2007.peek_cpu(0x0000), 0x10);
    assert_eq!(sys_2007.machine().ppu.state.read_buffer, 0x11);
    assert_eq!(sys_2007.machine().ppu.state.v, 0x2001);

    // 3. $4015: Frame IRQ stays set for the CPU read.
    let code_4015: &[u8] = &[0xad, 0x15, 0x40, 0x85, 0x00, 0x4c, 0x05, 0xc0];
    let rom_4015 = make_nrom128(code_4015, &[(0xc080, 0x33)], 0xc005, 0xc000, 0xc005);
    let mut sys_4015 = System::<Nes>::nes_power_on(NesConfig::pal(), &rom_4015, INSTANCE).unwrap();
    sys_4015.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc080),
    ]));
    run_to(&mut sys_4015, 9 * PAL_CPU);
    tamper(&mut sys_4015, |m| m.apu.flags |= 0x0c);
    run_to(&mut sys_4015, 25 * PAL_CPU);
    assert_eq!(sys_4015.peek_cpu(0x0000) & 0x40, 0x40);

    // 4. $4016 & $4017: zero extra controller shifts on either port.
    for (addr_lo, port) in [(0x16u8, 0usize), (0x17u8, 1usize)] {
        let code_joy: &[u8] = &[0xad, addr_lo, 0x40, 0x85, 0x00, 0x4c, 0x05, 0xc0];
        let rom_joy = make_nrom128(code_joy, &[(0xc080, 0x44)], 0xc005, 0xc000, 0xc005);
        let mut sys_joy =
            System::<Nes>::nes_power_on(NesConfig::pal(), &rom_joy, INSTANCE).unwrap();
        sys_joy.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
            ScriptedDmcEvent::reload(10, 0xc080),
        ]));
        run_to(&mut sys_joy, 9 * PAL_CPU);
        tamper(&mut sys_joy, |m| {
            m.joy.shift = [JoyButton::A as u8, JoyButton::A as u8];
        });
        tamper(&mut sys_joy, |m| m.joy.shifts_done = [0, 0]);
        run_to(&mut sys_joy, 25 * PAL_CPU);
        assert_eq!(sys_joy.peek_cpu(0x0000) & 0x01, 1);
        assert_eq!(sys_joy.machine().joy.shifts_done[port], 1);
    }
}

#[test]
fn pal_rp2a07_shx_dummy_not_held_vs_dendy_held() {
    // SHX $02F5,Y: IndexDummy at cyc 14 (logical_sync == false), Store at cyc 15,
    // JMP opcode at cyc 16. PAL does not hold IndexDummy -> masked $03;
    // Dendy (2A03 ref arbiter) holds IndexDummy -> unmasked $0F.
    let shx_code: &[u8] = &[
        0xa2, 0x0f, // LDX #$0F
        0xa0, 0x10, // LDY #$10
        0x9e, 0xf5, 0x02, // SHX $02F5,Y -> effective $0305
        0x4c, 0x07, 0xc0, // JMP $C007
    ];
    let shx_rom = make_nrom128(shx_code, &[(0xc080, 0x55)], 0xc007, 0xc000, 0xc007);

    let mut pal_shx = System::<Nes>::nes_power_on(NesConfig::pal(), &shx_rom, INSTANCE).unwrap();
    pal_shx.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(14, 0xc080),
    ]));
    let pal_trace = run_traced(&mut pal_shx, 30 * PAL_CPU);
    assert_eq!(pal_shx.peek_cpu(0x0305), 0x03);
    let pal_dmc: Vec<u64> = pal_trace
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / PAL_CPU)
        .collect();
    assert_eq!(pal_dmc, vec![16, 17, 18]);

    let mut dendy_shx =
        System::<Nes>::nes_power_on(NesConfig::dendy(), &shx_rom, INSTANCE).unwrap();
    dendy_shx.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(14, 0xc080),
    ]));
    run_to(&mut dendy_shx, 30 * DENDY_CPU);
    assert_eq!(dendy_shx.peek_cpu(0x0305), 0x0f);
}

#[test]
fn pal_rp2a07_discarded_opcode_halt_vs_vector_skip() {
    // 1. BRK entry: writes on 9..=11, Vector reads on 12..=13, handler opcode on 14.
    //    Dendy halts on VectorLow (12); PAL skips Vector reads and halts on handler opcode (14).
    let mut brk_code = vec![0xea_u8; 0x30];
    brk_code[0] = 0x00; // $C000: BRK
    brk_code[1] = 0x00;
    brk_code[0x20..0x23].copy_from_slice(&[0x4c, 0x20, 0xc0]); // $C020: JMP $C020
    let brk_rom = make_nrom128(&brk_code, &[(0xc080, 0x5c)], 0xc000, 0xc000, 0xc020);

    let mut pal_brk = System::<Nes>::nes_power_on(NesConfig::pal(), &brk_rom, INSTANCE).unwrap();
    pal_brk.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(9, 0xc080),
    ]));
    let pal_brk_trace = run_traced(&mut pal_brk, 30 * PAL_CPU);
    let pal_brk_dmc: Vec<u64> = pal_brk_trace
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / PAL_CPU)
        .collect();
    assert_eq!(pal_brk_dmc, vec![14, 15, 16]);

    let mut dendy_brk =
        System::<Nes>::nes_power_on(NesConfig::dendy(), &brk_rom, INSTANCE).unwrap();
    dendy_brk.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(9, 0xc080),
    ]));
    let dendy_brk_trace = run_traced(&mut dendy_brk, 30 * DENDY_CPU);
    let dendy_brk_dmc: Vec<u64> = dendy_brk_trace
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / DENDY_CPU)
        .collect();
    assert_eq!(dendy_brk_dmc, vec![12, 13, 14]);

    // 2. IRQ DiscardedOpcode (cyc 11, logical_sync == true) IS halt-eligible on PAL,
    //    whereas EntryDummy (12) and Vector reads (16..=17) are NOT.
    let mut irq_code = vec![0xea_u8; 0x30];
    irq_code[0] = 0x58; // $C000: CLI (7, 8)
    irq_code[1] = 0xea; // $C001: NOP (9=Fetch polls IRQ, 10=Implied)
    irq_code[2..5].copy_from_slice(&[0x4c, 0x02, 0xc0]); // $C002: JMP $C002
    irq_code[0x20] = 0x40; // $C020: RTI
    let irq_rom = make_nrom128(&irq_code, &[(0xc080, 0x6d)], 0xc020, 0xc000, 0xc020);

    let mut pal_disc = System::<Nes>::nes_power_on(NesConfig::pal(), &irq_rom, INSTANCE).unwrap();
    tamper(&mut pal_disc, |m| m.mapper_irq_at_m2 = Some(9));
    pal_disc.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(11, 0xc080),
    ]));
    let disc_trace = run_traced(&mut pal_disc, 30 * PAL_CPU);
    let disc_cycles: Vec<(u64, u32)> = disc_trace
        .cycles
        .iter()
        .filter(|c| c.master == NES_MASTER_DMC_DMA)
        .map(|c| (c.grant / PAL_CPU, c.addr))
        .collect();
    assert_eq!(
        disc_cycles,
        vec![(11, 0xc002), (12, 0xc002), (13, 0xc002), (14, 0xc080)]
    );

    let mut pal_skip = System::<Nes>::nes_power_on(NesConfig::pal(), &irq_rom, INSTANCE).unwrap();
    tamper(&mut pal_skip, |m| m.mapper_irq_at_m2 = Some(9));
    pal_skip.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(12, 0xc080),
    ]));
    let skip_trace = run_traced(&mut pal_skip, 30 * PAL_CPU);
    let skip_cycles: Vec<(u64, u32)> = skip_trace
        .cycles
        .iter()
        .filter(|c| c.master == NES_MASTER_DMC_DMA)
        .map(|c| (c.grant / PAL_CPU, c.addr))
        .collect();
    assert_eq!(skip_cycles, vec![(18, 0xc020), (19, 0xc020), (20, 0xc080)]);
}

#[test]
fn pal_rp2a07_oam_dmc_overlap_and_sync_gated_abort() {
    // 1. Already-held opcode fetch stays SYNC-qualified across OAM + DMC overlap
    //    (+2 mid-OAM, +1 penultimate OAM PUT, +3 final OAM PUT).
    let oam_code: &[u8] = &[
        0xa9, 0x02, // LDA #$02
        0x8d, 0x14, 0x40, // STA $4014
        0xa9, 0x99, // LDA #$99
        0x85, 0x00, // STA $00
        0x4c, 0x09, 0xc0, // JMP $C009
    ];
    let oam_rom = make_nrom128(oam_code, &[(0xc080, 0x3c)], 0xc009, 0xc000, 0xc009);
    for (reload_cycle, expected_total_dma, expected_dmc_get) in [
        (35u64, 513usize + 2, 38u64),
        (523u64, 513usize + 1, 526u64),
        (525u64, 513usize + 3, 528u64),
    ] {
        let mut sys = System::<Nes>::nes_power_on(NesConfig::pal(), &oam_rom, INSTANCE).unwrap();
        fill_wram_page(&mut sys, 0x02);
        sys.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
            ScriptedDmcEvent::reload(reload_cycle, 0xc080),
        ]));
        let trace = run_traced(&mut sys, 560 * PAL_CPU);
        let total_dma = trace
            .grants
            .iter()
            .filter(|r| r.master != NES_MASTER_CPU)
            .count();
        assert_eq!(total_dma, expected_total_dma);
        assert_eq!(
            tamper(&mut sys, |m| m.dma.take_dmc_sample()),
            Some(DmcTransfer {
                address: 0xc080,
                byte: 0x3c,
                m2_cycle: expected_dmc_get,
            })
        );
        assert_eq!(sys.peek_cpu(0x0000), 0x99);
        assert_oam_matches_pattern(&sys);
    }

    // 2. PAL DMC abort with logical_sync gating:
    //    Disable(8) + Reload(9) on non-SYNC OpHi -> 0 stolen cycles on PAL (1 on Dendy).
    //    Disable(10) + Reload(11) on SYNC Opcode -> 1 stolen cycle on PAL.
    let abort_code: &[u8] = &[
        0xad, 0x16, 0x40, // LDA $4016 (7=F, 8=Lo, 9=Hi, 10=Data)
        0x85, 0x00, // STA $00 (11=F [SYNC], 12=Lo, 13=Write)
        0x4c, 0x05, 0xc0, // JMP $C005
    ];
    let abort_rom = make_nrom128(abort_code, &[(0xc080, 0x77)], 0xc005, 0xc000, 0xc005);

    let mut pal_zero = System::<Nes>::nes_power_on(NesConfig::pal(), &abort_rom, INSTANCE).unwrap();
    pal_zero.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::disable(8),
        ScriptedDmcEvent::reload(9, 0xc080),
    ]));
    let pal_zero_trace = run_traced(&mut pal_zero, 20 * PAL_CPU);
    assert!(
        pal_zero_trace
            .grants
            .iter()
            .all(|r| r.master != NES_MASTER_DMC_DMA)
    );
    assert_eq!(tamper(&mut pal_zero, |m| m.dma.take_dmc_sample()), None);
    assert_eq!(pal_zero.dma_state().dmc_phase, dma::DMC_IDLE);

    let mut dendy_one =
        System::<Nes>::nes_power_on(NesConfig::dendy(), &abort_rom, INSTANCE).unwrap();
    dendy_one.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::disable(8),
        ScriptedDmcEvent::reload(9, 0xc080),
    ]));
    let dendy_one_trace = run_traced(&mut dendy_one, 20 * DENDY_CPU);
    let dendy_one_dmc: Vec<u64> = dendy_one_trace
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / DENDY_CPU)
        .collect();
    assert_eq!(dendy_one_dmc, vec![9]);
    assert_eq!(tamper(&mut dendy_one, |m| m.dma.take_dmc_sample()), None);

    let mut pal_one = System::<Nes>::nes_power_on(NesConfig::pal(), &abort_rom, INSTANCE).unwrap();
    pal_one.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::disable(10),
        ScriptedDmcEvent::reload(11, 0xc080),
    ]));
    let pal_one_trace = run_traced(&mut pal_one, 20 * PAL_CPU);
    let pal_one_dmc: Vec<u64> = pal_one_trace
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / PAL_CPU)
        .collect();
    assert_eq!(pal_one_dmc, vec![11]);
    assert_eq!(tamper(&mut pal_one, |m| m.dma.take_dmc_sample()), None);
}

#[test]
fn pal_phi2_gated_oe_and_io_exec_split_decode_vs_dendy_contiguous_oe() {
    // 1. Consecutive reads of $4016 via IRQ entry at PC == $4016:
    //    PAL φ2-gated /OE produces 2 separate shifts; Dendy contiguous /OE merges into 1.
    let mut seq_code = vec![0xea_u8; 0x30];
    seq_code[0] = 0x58; // $C000: CLI (7, 8)
    seq_code[1..4].copy_from_slice(&[0x4c, 0x16, 0x40]); // $C001: JMP $4016 (9, 10=poll, 11=set PC)
    seq_code[0x20..0x23].copy_from_slice(&[0x4c, 0x20, 0xc0]); // $C020: JMP $C020
    let seq_rom = make_nrom128(&seq_code, &[], 0xc020, 0xc000, 0xc020);

    for (profile, cpu_ticks, expected_shifts) in [
        (NesConsoleProfile::PalNes, PAL_CPU, 2u8),
        (NesConsoleProfile::Dendy, DENDY_CPU, 1u8),
    ] {
        let mut sys =
            System::<Nes>::nes_power_on(NesConfig::new(profile), &seq_rom, INSTANCE).unwrap();
        tamper(&mut sys, |m| m.mapper_irq_at_m2 = Some(10));
        run_to(&mut sys, 11 * cpu_ticks);
        tamper(&mut sys, |m| m.joy.shift = [0x0f, 0x00]);
        tamper(&mut sys, |m| m.joy.shifts_done = [0, 0]);
        run_to(&mut sys, 25 * cpu_ticks);
        assert_eq!(
            sys.machine().joy.shifts_done[0],
            expected_shifts,
            "{profile:?} consecutive $4016 reads"
        );
    }

    // 2. PAL executing opcode fetch at $4016 held by PUT-halted DMC Reload from $C016:
    //    Halt/Dummy/Align retain φ2-gated $4016 reads (3 shifts), while PAL suppresses
    //    the DMA-get controller clock and returns raw ROM byte $AB.
    let jmp_4016: &[u8] = &[0x4c, 0x16, 0x40];
    let pal_io_rom = make_nrom128(jmp_4016, &[(0xc016, 0xab)], 0xc000, 0xc000, 0xc000);
    let mut pal_cfg = NesConfig::pal();
    pal_cfg.initial_put_phase = true;
    let mut pal_sys = System::<Nes>::nes_power_on(pal_cfg, &pal_io_rom, INSTANCE).unwrap();
    pal_sys.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc016),
    ]));
    run_to(&mut pal_sys, 9 * PAL_CPU);
    tamper(&mut pal_sys, |m| m.joy.shift = [0x00, 0x00]);
    tamper(&mut pal_sys, |m| m.joy.shifts_done = [0, 0]);
    run_to(&mut pal_sys, 14 * PAL_CPU);
    assert_eq!(
        tamper(&mut pal_sys, |m| m.dma.take_dmc_sample()),
        Some(DmcTransfer {
            address: 0xc016,
            byte: 0xab,
            m2_cycle: 13,
        })
    );
    assert_eq!(pal_sys.machine().joy.shifts_done[0], 3);

    // 3. Contrast Dendy: PUT-halted LDA $4016 + DMC GET $C016 uses 2A03 split decode
    //    (0 extra shifts, AND-merge 0xAB & controller bits -> 0xA1 / 0xA0).
    let lda_4016: &[u8] = &[0xad, 0x16, 0x40, 0x85, 0x00, 0x4c, 0x05, 0xc0];
    let dendy_io_rom = make_nrom128(lda_4016, &[(0xc016, 0xab)], 0xc005, 0xc000, 0xc005);
    for (pad_bits, expected_dmc_byte) in [(JoyButton::A as u8, 0xa1u8), (0x00u8, 0xa0u8)] {
        let mut dendy_cfg = NesConfig::dendy();
        dendy_cfg.initial_put_phase = true;
        let mut dendy_sys =
            System::<Nes>::nes_power_on(dendy_cfg, &dendy_io_rom, INSTANCE).unwrap();
        dendy_sys.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
            ScriptedDmcEvent::reload(10, 0xc016),
        ]));
        run_to(&mut dendy_sys, 9 * DENDY_CPU);
        tamper(&mut dendy_sys, |m| m.joy.shift = [pad_bits, 0x00]);
        tamper(&mut dendy_sys, |m| m.joy.shifts_done = [0, 0]);
        run_to(&mut dendy_sys, 25 * DENDY_CPU);
        assert_eq!(dendy_sys.machine().joy.shifts_done[0], 1);
        assert_eq!(
            tamper(&mut dendy_sys, |m| m.dma.take_dmc_sample()),
            Some(DmcTransfer {
                address: 0xc016,
                byte: expected_dmc_byte,
                m2_cycle: 13,
            })
        );
    }
}

fn boot_active_ppu(config: NesConfig, rom: &[u8]) -> System<Nes> {
    let mut sys = System::<Nes>::nes_power_on(config, rom, INSTANCE).unwrap();
    tamper(&mut sys, |m| m.ppu.state.flags = 0);
    tamper(&mut sys, |m| m.ppu.state.mask = 0x1e);
    assert!(tamper(&mut sys, |m| m
        .ppu
        .palette
        .write(0, &[0x0f, 0x16, 0x2a, 0x30])));
    sys
}

struct SplitBaseline<'a> {
    target: u64,
    info: FieldInfo,
    nesv: u64,
    hash: u64,
    file: &'a [u8],
}

fn verify_split_state_and_video(
    config: NesConfig,
    rom: &[u8],
    split: u64,
    baseline: &SplitBaseline<'_>,
) {
    let mut first = boot_active_ppu(config, rom);
    let mut split_lines = vec![SourceLine::default(); 320];
    let mut split_spans = vec![SourceSpan::default(); 640];
    let mut split_codes = vec![PixelCode(0); 341 * 320];
    let mut split_writer = FieldWriter::new(&mut split_lines, &mut split_spans, &mut split_codes);
    assert_eq!(
        first.nes_run_until_video(&mut Play, Time::nes(split), &mut split_writer),
        RunOutcome::Reached(Time::nes(split))
    );
    let snap_bytes = first.nes_capture_core1_snapshot().unwrap().encode();
    let decoded = Core1Snapshot::decode(&snap_bytes).unwrap();
    let mid_file = save_file(&first);

    // Core1Snapshot restore + video continuation.
    let mut resumed_snap = System::<Nes>::nes_power_on(config, rom, INSTANCE).unwrap();
    resumed_snap.nes_restore_core1_snapshot(&decoded).unwrap();
    assert_eq!(
        resumed_snap.nes_run_until_video(&mut Play, Time::nes(baseline.target), &mut split_writer),
        RunOutcome::Reached(Time::nes(baseline.target))
    );
    let split_field = split_writer.finish_source(baseline.info, SourceId::NesPpu, 0);
    assert_eq!(
        nesv_digest(&split_field, resumed_snap.nes_video_metadata()),
        Some(baseline.nesv)
    );
    let (mut snap_scratch, mut snap_cache) = resumed_snap.hash_tools();
    assert_eq!(
        resumed_snap
            .state_hash(&mut snap_scratch, &mut snap_cache)
            .unwrap(),
        baseline.hash
    );

    // Portable File restore + continuation.
    let mut resumed_file = System::<Nes>::nes_power_on(config, rom, INSTANCE).unwrap();
    let mut tools = resumed_file.nes_file_tools().unwrap();
    resumed_file.nes_load_file(&mid_file, &mut tools).unwrap();
    assert_eq!(resumed_file.cut(), Time::nes(split));
    assert_eq!(
        resumed_file.nes_run_until_video(&mut Play, Time::nes(baseline.target), &mut ()),
        RunOutcome::Reached(Time::nes(baseline.target))
    );
    assert_eq!(save_file(&resumed_file), baseline.file);

    // Positional restore + continuation.
    let mut pos_scratch = first.state_scratch();
    let mut pos_buf = vec![0u8; first.nes_positional_len()];
    first.nes_encode(&mut pos_buf, &mut pos_scratch).unwrap();
    let mut resumed_pos = System::<Nes>::nes_power_on(config, rom, INSTANCE).unwrap();
    resumed_pos.nes_decode(&pos_buf, &mut pos_scratch).unwrap();
    assert_eq!(
        resumed_pos.nes_run_until_video(&mut Play, Time::nes(baseline.target), &mut ()),
        RunOutcome::Reached(Time::nes(baseline.target))
    );
    assert_eq!(save_file(&resumed_pos), baseline.file);
}

#[test]
fn pal_and_dendy_video_and_state_split_round_trips() {
    let rom = active_media_rom();
    let target = 295 * 341 * PAL_DOT + 19;

    for (config, splits) in [
        (
            NesConfig::pal(),
            [20 * PAL_CPU + 17, 270 * 341 * PAL_DOT + 7],
        ),
        (
            NesConfig::dendy(),
            [20 * DENDY_CPU + 13, 260 * 341 * PAL_DOT + 7],
        ),
    ] {
        let mut base = boot_active_ppu(config, &rom);
        let mut base_lines = vec![SourceLine::default(); 320];
        let mut base_spans = vec![SourceSpan::default(); 640];
        let mut base_codes = vec![PixelCode(0); 341 * 320];
        let mut base_writer = FieldWriter::new(&mut base_lines, &mut base_spans, &mut base_codes);
        assert_eq!(
            base.nes_run_until_video(&mut Play, Time::nes(target), &mut base_writer),
            RunOutcome::Reached(Time::nes(target))
        );
        let rev = PpuRevision::from_timing(config.profile.timing());
        let info = FieldInfo {
            index: 0,
            complete: true,
            aperture: Aperture::FullRaster,
            standard: rev.video_standard(),
            start: 0,
            end: target,
            parity: Parity::Even,
            aligned: true,
            start_cut: None,
        };
        let base_field = base_writer.finish_source(info, SourceId::NesPpu, 0);
        let base_nesv = nesv_digest(&base_field, base.nes_video_metadata()).unwrap();
        let (mut base_scratch, mut base_cache) = base.hash_tools();
        let base_hash = base.state_hash(&mut base_scratch, &mut base_cache).unwrap();
        let base_file = save_file(&base);
        let baseline = SplitBaseline {
            target,
            info,
            nesv: base_nesv,
            hash: base_hash,
            file: &base_file,
        };

        for split in splits {
            verify_split_state_and_video(config, &rom, split, &baseline);
        }
    }
}

#[test]
fn pal_and_dendy_audio_split_and_cross_profile_rejection() {
    let rom = active_media_rom();
    let first_pcm = 709_379 / 640;

    for (config, foreign_profiles) in [
        (NesConfig::pal(), [NesConfig::dendy(), NesConfig::ntsc()]),
        (NesConfig::dendy(), [NesConfig::pal(), NesConfig::ntsc()]),
    ] {
        let mut whole = System::<Nes>::nes_power_on(config, &rom, INSTANCE).unwrap();
        let mut whole_pcm = PcmCapture::default();
        assert_eq!(
            whole.nes_run_until_audio(&mut Play, Time::nes(40_000), &mut whole_pcm),
            RunOutcome::Reached(Time::nes(40_000))
        );
        let expected_audio = audio_digest(whole_pcm.first, &whole_pcm.frames);
        assert!(whole_pcm.frames.iter().any(|frame| frame[0] != 0));

        for cut in [first_pcm - 1, first_pcm, first_pcm + 1] {
            let mut split_pcm = PcmCapture::default();
            let mut before = System::<Nes>::nes_power_on(config, &rom, INSTANCE).unwrap();
            assert_eq!(
                before.nes_run_until_audio(&mut Play, Time::nes(cut), &mut split_pcm),
                RunOutcome::Reached(Time::nes(cut))
            );
            let file = save_file(&before);
            let snap = before.nes_capture_core1_snapshot().unwrap();

            let mut after = System::<Nes>::nes_power_on(config, &rom, INSTANCE).unwrap();
            let mut tools = after.nes_file_tools().unwrap();
            after.nes_load_file(&file, &mut tools).unwrap();
            assert_eq!(
                after.nes_run_until_audio(&mut Play, Time::nes(40_000), &mut split_pcm),
                RunOutcome::Reached(Time::nes(40_000))
            );
            assert_eq!(
                audio_digest(split_pcm.first, &split_pcm.frames),
                expected_audio
            );

            for foreign_cfg in foreign_profiles {
                let mut foreign = System::<Nes>::nes_power_on(foreign_cfg, &rom, INSTANCE).unwrap();
                let mut foreign_tools = foreign.nes_file_tools().unwrap();
                assert_ne!(before.nes_state_identity(), foreign.nes_state_identity());
                assert!(foreign.nes_restore_core1_snapshot(&snap).is_err());
                assert!(foreign.nes_load_file(&file, &mut foreign_tools).is_err());
                assert_eq!(foreign.cut(), Time::nes(0));
            }
        }
    }
}
