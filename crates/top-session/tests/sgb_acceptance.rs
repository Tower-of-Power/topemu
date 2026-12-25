// SPDX-License-Identifier: MPL-2.0
//! Session-level acceptance tests for Super Game Boy / Super Game Boy 2 (`#820`):
//!
//! 1. Live ICD2 divider transitions (`÷4 -> ÷5 -> ÷7 -> ÷9`) and exact
//!    same-instant tied events across NTSC/PAL for both SGB1 and SGB2 against
//!    an independent `u128` rational oracle.
//! 2. Synthetic SGB1 (256 KiB) and SGB2 (512 KiB) border/palette rendering,
//!    live `gb.run_ahead` option handling, unbroken vs split (`Positional`
//!    across a fractional APU cut and `File` at a field boundary) `VID2`/`AUD1`
//!    digest and PCM parity, and durable GB battery-backed save persistence
//!    (`SnesSaveKey` / `take_sgb_save_write` / `acknowledge_sgb_save` /
//!    `export_sgb_save` / `import_sgb_save`).
//! 3. Ignored owner-corpus LLE test booting stock SGB1 (`snes-sgb1-v12` +
//!    `sgb1.boot.rom`) and stock SGB2 (`snes-sgb2-v10` + `sgb2.boot.rom`) from
//!    `$HOME/corpus/tower-of-power/bios/game-boy/` with a synthetic SGB-enhanced
//!    GB ROM emitting `PAL01`, `MASK_EN(1)`, `CHR_TRN`, `PCT_TRN`, and `MASK_EN(0)`.
//! 4. Durable SGB save round-trip for MBC3+RTC, Pocket Camera (excluding
//!    volatile frames), and MBC6 containers.
//!
//! Zero retail ROM, BIOS, boot ROM, or memory-dump bytes are embedded anywhere
//! in this file.

use std::num::{NonZeroU8, NonZeroU64};

use top_core::{
    gb::{BootSource, sgb::SgbClock},
    snes::{
        Board, BootMode, BusBeat, DebugObserver, DebugRequest, IplRequest, Memory,
        PRESENTATION_RGB8_LUT_V1, SNES_PRESENT_WIDTH, SgbBiosInput, SgbModel, SnesDebugExt,
        SnesExt, SnesRunExt, StopOutcome, board::PowerOnPolicy, snes_sgb_digest_bios,
        snes_sgb_synthetic_bios,
    },
};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, HostEvent,
    HostEventKind, PcmBatch, RunControl, RunOutcome, StateContext, StateError, StateSink,
    StateSource, Time, VideoOut,
    clock::{CivilTime, ClockChoice, ClockValue, HostInstant},
};

use top_session::{FrameDigests, SnesSession, SnesSgbBoot, WriteAck};

#[derive(Default)]
struct MemSink(Vec<u8>);

impl StateSink for MemSink {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

const INSTANCE: NonZeroU64 = NonZeroU64::new(0x8200_0001).unwrap();
const FIXED: ClockChoice = ClockChoice::Fixed(CivilTime::Y2000);

fn host(utc: u64) -> ClockChoice {
    ClockChoice::Host(HostInstant {
        utc,
        offset_seconds: 0,
    })
}
const SYNTH_SGB1_ROLE: &str = "snes-sgb1-synth-accept";
const SYNTH_SGB2_ROLE: &str = "snes-sgb2-synth-accept";

/// Standard 48-byte Game Boy header logo required by stock SGB boot ROMs.
const GB_HEADER_LOGO: [u8; 48] = [
    0xce, 0xed, 0x66, 0x66, 0xcc, 0x0d, 0x00, 0x0b, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0c, 0x00, 0x0d,
    0x00, 0x08, 0x11, 0x1f, 0x88, 0x89, 0x00, 0x0e, 0xdc, 0xcc, 0x6e, 0xe6, 0xdd, 0xdd, 0xd9, 0x99,
    0xbb, 0xbb, 0x67, 0x63, 0x6e, 0x0e, 0xec, 0xcc, 0xdd, 0xdc, 0x99, 0x9f, 0xbb, 0xb9, 0x33, 0x3e,
];

#[derive(Default)]
struct CaptureAudio {
    frames: Vec<[i16; 2]>,
}

impl AudioSink for CaptureAudio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.frames.extend_from_slice(batch.frames);
    }
}

#[derive(Default)]
struct CaptureEffects(Vec<Effect>);

impl EffectSink for CaptureEffects {
    fn stage(&mut self, effect: Effect) {
        self.0.push(effect);
    }
}

#[derive(Default)]
struct ControlWriteObserver {
    writes: Vec<(u64, u8)>,
}

impl DebugObserver for ControlWriteObserver {
    fn bus(&mut self, beat: BusBeat) {
        if beat.write && !beat.dma && (beat.address & 0x40_f80f) == 0x6003 {
            self.writes.push((beat.at.edge, beat.data));
        }
    }
}

/// Minimal 256-byte synthetic SM83 boot stub: sets SP, unmaps `$FF50`, falls through to `$0100`.
fn gb_boot_stub() -> Box<[u8]> {
    let mut bytes = vec![0u8; 0x100];
    bytes[..6].copy_from_slice(&[0x31, 0xfe, 0xff, 0xc3, 0xfc, 0x00]);
    bytes[0xfc..].copy_from_slice(&[0x3e, 0x01, 0xe0, 0x50]);
    bytes.into_boxed_slice()
}

/// Build a 32 KiB SGB-enhanced Game Boy ROM with valid logo, header checksum, and global checksum.
fn gb_cart_with_sections(program: &[u8], extra: &[(usize, &[u8])], battery_ram: bool) -> Box<[u8]> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x104..0x134].copy_from_slice(&GB_HEADER_LOGO);
    rom[0x134..0x13b].copy_from_slice(b"SGBTEST");
    rom[0x146] = 0x03; // SGB flag
    rom[0x14b] = 0x33; // New licensee code required for SGB commands
    if battery_ram {
        rom[0x147] = 0x09; // ROM + RAM + BATTERY
        rom[0x149] = 0x02; // 8 KiB RAM
    }
    let code_end = 0x150usize
        .checked_add(program.len())
        .expect("program end overflow");
    assert!(
        code_end <= rom.len(),
        "program 0x150..{code_end:#x} exceeds ROM len {:#x}",
        rom.len()
    );
    rom[0x150..code_end].copy_from_slice(program);
    let mut occupied = vec![(0x150usize, code_end)];
    for &(offset, data) in extra {
        let end = offset
            .checked_add(data.len())
            .expect("section end overflow");
        assert!(
            end <= rom.len(),
            "section {offset:#x}..{end:#x} exceeds ROM len {:#x}",
            rom.len()
        );
        for &(prev_start, prev_end) in &occupied {
            assert!(
                end <= prev_start || offset >= prev_end,
                "section {offset:#x}..{end:#x} overlaps {prev_start:#x}..{prev_end:#x}"
            );
        }
        occupied.push((offset, end));
        rom[offset..end].copy_from_slice(data);
    }
    let mut header_sum = 0u8;
    for &b in &rom[0x134..0x14d] {
        header_sum = header_sum.wrapping_sub(b).wrapping_sub(1);
    }
    rom[0x14d] = header_sum;
    let mut global_sum = 0u16;
    for (i, &b) in rom.iter().enumerate() {
        if i != 0x14e && i != 0x14f {
            global_sum = global_sum.wrapping_add(u16::from(b));
        }
    }
    let [hi, lo] = global_sum.to_be_bytes();
    rom[0x14e] = hi;
    rom[0x14f] = lo;
    rom.into_boxed_slice()
}

fn gb_ldh(prog: &mut Vec<u8>, port: u8, val: u8) {
    prog.extend([0x3e, val, 0xe0, port]);
}

/// Emit one 16-byte SGB JOYP packet with `>= 5` M-cycle pulses and `>= 15` M-cycle idle spaces.
fn gb_emit_packet(prog: &mut Vec<u8>, bytes: &[u8; 16], stop_pulse: u8) {
    gb_ldh(prog, 0x00, 0x00);
    prog.extend([0x00; 5]);
    for &byte in bytes {
        for bit in 0..8 {
            gb_ldh(prog, 0x00, 0x30);
            prog.extend([0x00; 15]);
            let pulse = if byte & (1 << bit) == 0 { 0x20 } else { 0x10 };
            gb_ldh(prog, 0x00, pulse);
            prog.extend([0x00; 5]);
        }
    }
    gb_ldh(prog, 0x00, 0x30);
    prog.extend([0x00; 15]);
    gb_ldh(prog, 0x00, stop_pulse);
    prog.extend([0x00; 5]);
    gb_ldh(prog, 0x00, 0x30);
}

/// Emit a tight SM83 loop calling `gb_wait_vblank` `frames` times by polling `LY` (`$FF44`).
fn gb_wait_vblanks(prog: &mut Vec<u8>, frames: u8) {
    prog.extend([0x06, frames]); // LD B, frames
    let outer = prog.len();
    // Wait until LY < 144 (leave current VBlank if already inside).
    let wait_active = prog.len();
    prog.extend([0xf0, 0x44, 0xfe, 0x90]); // LDH A,($44); CP $90
    let rel_active = i8::try_from(
        isize::try_from(wait_active).unwrap() - isize::try_from(prog.len() + 2).unwrap(),
    )
    .unwrap();
    prog.extend([0x30, rel_active.to_le_bytes()[0]]); // JR NC, wait_active
    // Wait until LY >= 144 (enter next VBlank).
    let wait_vb = prog.len();
    prog.extend([0xf0, 0x44, 0xfe, 0x90]); // LDH A,($44); CP $90
    let rel_vb =
        i8::try_from(isize::try_from(wait_vb).unwrap() - isize::try_from(prog.len() + 2).unwrap())
            .unwrap();
    prog.extend([0x38, rel_vb.to_le_bytes()[0]]); // JR C, wait_vb
    prog.push(0x05); // DEC B
    let rel_outer =
        i8::try_from(isize::try_from(outer).unwrap() - isize::try_from(prog.len() + 2).unwrap())
            .unwrap();
    prog.extend([0x20, rel_outer.to_le_bytes()[0]]); // JR NZ, outer
}

/// Minimal 65C816 assembler targeting bank `$00` origin `$8000` (emulation mode, 8-bit A/X/Y).
struct Asm65816 {
    code: Vec<u8>,
}

impl Asm65816 {
    fn new() -> Self {
        Self { code: Vec::new() }
    }

    fn pc(&self) -> u16 {
        0x8000u16.wrapping_add(u16::try_from(self.code.len()).unwrap())
    }

    fn lda_imm(&mut self, v: u8) {
        self.code.extend([0xa9, v]);
    }
    fn ldx_imm(&mut self, v: u8) {
        self.code.extend([0xa2, v]);
    }
    fn lda_abs(&mut self, addr: u16) {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend([0xad, lo, hi]);
    }
    fn lda_abs_x(&mut self, addr: u16) {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend([0xbd, lo, hi]);
    }
    fn sta_abs(&mut self, addr: u16) {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend([0x8d, lo, hi]);
    }
    fn sta_abs_x(&mut self, addr: u16) {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend([0x9d, lo, hi]);
    }
    fn and_imm(&mut self, v: u8) {
        self.code.extend([0x29, v]);
    }
    fn cpx_imm(&mut self, v: u8) {
        self.code.extend([0xe0, v]);
    }
    fn inx(&mut self) {
        self.code.push(0xe8);
    }
    fn dex(&mut self) {
        self.code.push(0xca);
    }
    fn beq_back(&mut self, target_pc: u16) {
        let next = self.pc().wrapping_add(2);
        let rel = i8::try_from(i32::from(target_pc) - i32::from(next)).unwrap();
        self.code.extend([0xf0, rel.to_le_bytes()[0]]);
    }
    fn bne_back(&mut self, target_pc: u16) {
        let next = self.pc().wrapping_add(2);
        let rel = i8::try_from(i32::from(target_pc) - i32::from(next)).unwrap();
        self.code.extend([0xd0, rel.to_le_bytes()[0]]);
    }
    fn store8(&mut self, addr: u16, v: u8) {
        self.lda_imm(v);
        self.sta_abs(addr);
    }
    fn delay_loop(&mut self, count: u8) {
        self.ldx_imm(count);
        let loop_pc = self.pc();
        self.dex();
        self.bne_back(loop_pc);
    }
    fn wait_packet_ready(&mut self) {
        let loop_pc = self.pc();
        self.lda_abs(0x6002);
        self.and_imm(0x01);
        self.beq_back(loop_pc);
    }
    fn read_packet_to(&mut self, dst: u16) {
        self.ldx_imm(1);
        let loop_pc = self.pc();
        self.lda_abs_x(0x7000);
        self.sta_abs_x(dst);
        self.inx();
        self.cpx_imm(16);
        self.bne_back(loop_pc);
        self.lda_abs(0x7000);
        self.sta_abs(dst);
    }
    fn stp(&mut self) {
        self.code.push(0xdb);
    }
    fn finish(self) -> Vec<u8> {
        self.code
    }
}

fn boot_synth_session(
    board: Board,
    model: SgbModel,
    snes_program: &[u8],
    gb_rom: Box<[u8]>,
) -> SnesSession {
    let bios = snes_sgb_synthetic_bios(model, snes_program, 0x8000);
    let role_id = if model.is_sgb2() {
        SYNTH_SGB2_ROLE
    } else {
        SYNTH_SGB1_ROLE
    };
    let spec = snes_sgb_digest_bios(role_id, model, &bios);
    SnesSession::boot_with_sgb_spec(
        &spec,
        false,
        SnesSgbBoot {
            board,
            bios: SgbBiosInput::Image {
                role_id,
                bytes: &bios,
            },
            gb_boot: BootSource::TestStub(gb_boot_stub()),
            gb_rom,
            gb_save_ram: None,
            power: PowerOnPolicy::Zeroed,
            instance: INSTANCE,
            ipl: IplRequest::OpenIpl,
            mode: BootMode::Play,
            peripherals: [top_core::snes::SnesPeripheral::Pad; 2],
            machine_altering_options: Vec::new(),
        },
    )
    .expect("synthetic SGB session boot")
}

fn step_field(
    session: &mut SnesSession,
    phase: ExecutionPhase,
) -> (RunOutcome, Vec<[i16; 2]>, Option<FrameDigests>) {
    let mut audio = CaptureAudio::default();
    let mut effects = CaptureEffects::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    let ctl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase,
    };
    let outcome = session.run_frame(ctl, &mut out);
    (outcome, audio.frames, session.digests())
}

fn distinct_nonblack_colors(session: &SnesSession) -> (usize, usize) {
    let frame = session
        .retained_picture()
        .expect("retained frame after running fields");
    let width = usize::try_from(frame.width).unwrap();
    let height = usize::try_from(frame.height).unwrap();
    let row_stride = SNES_PRESENT_WIDTH * 4;
    let mut colors = Vec::new();
    let mut border_nonblack = 0usize;
    for y in 0..height {
        let row = &frame.pixels[y * row_stride..y * row_stride + width * 4];
        let in_border_y = y < height / 6 || y >= (height * 5) / 6;
        for x in 0..width {
            let px = &row[x * 4..x * 4 + 4];
            let rgb = [px[0], px[1], px[2]];
            if rgb != [0, 0, 0] {
                if in_border_y || x < width / 6 || x >= (width * 5) / 6 {
                    border_nonblack += 1;
                }
                if !colors.contains(&rgb) && colors.len() < 16 {
                    colors.push(rgb);
                }
            }
        }
    }
    (colors.len(), border_nonblack)
}

fn border_rgb_count(session: &SnesSession, target: [u8; 3]) -> usize {
    let frame = session
        .retained_picture()
        .expect("retained frame after running fields");
    let width = usize::try_from(frame.width).unwrap();
    let height = usize::try_from(frame.height).unwrap();
    let row_stride = SNES_PRESENT_WIDTH * 4;
    let mut hits = 0usize;
    for y in 0..height {
        let row = &frame.pixels[y * row_stride..y * row_stride + width * 4];
        let in_border_y = y < height / 6 || y >= (height * 5) / 6;
        for x in 0..width {
            if !in_border_y && x >= width / 6 && x < (width * 5) / 6 {
                continue;
            }
            let px = &row[x * 4..x * 4 + 4];
            let word = u32::from_ne_bytes([px[0], px[1], px[2], px[3]]);
            let rgb = [
                u8::try_from((word >> 16) & 0xff).unwrap(),
                u8::try_from((word >> 8) & 0xff).unwrap(),
                u8::try_from(word & 0xff).unwrap(),
            ];
            if rgb == target {
                hits += 1;
            }
        }
    }
    hits
}

fn clock_ratio(board: Board, model: SgbModel) -> (u128, u128, u128) {
    match model {
        SgbModel::Sgb1 => {
            let scale = u128::from(SgbClock::Sgb1.subticks_per_master());
            (1260, scale, scale)
        }
        SgbModel::Sgb2 => {
            let clock = if board.pal() {
                SgbClock::Sgb2Pal
            } else {
                SgbClock::Sgb2Ntsc
            };
            let scale = u128::from(clock.subticks_per_master());
            let l_num = if board.pal() {
                21_281_370u128 * 1260
            } else {
                236_250_000u128 * 1260
            };
            (l_num, scale, scale)
        }
    }
}

/// Independent rational oracle advancing from `next_edge_subticks` under `div` up to `end_subticks`.
fn oracle_advance(
    start_edge_subticks: u128,
    end_subticks: u128,
    l_num: u128,
    div: u128,
) -> (u64, u128) {
    let step = l_num * div;
    if start_edge_subticks >= end_subticks {
        return (0, start_edge_subticks);
    }
    let fired = (end_subticks - start_edge_subticks).div_ceil(step);
    let next = start_edge_subticks + fired * step;
    (u64::try_from(fired).unwrap(), next)
}

// ============================================================================
// Test 1: Live divider transitions and exact same-instant events (SGB1 & SGB2)
// ============================================================================

#[test]
#[allow(clippy::too_many_lines)] // One scenario over both models and regions.
fn sgb1_and_sgb2_divider_writes_and_same_instant_events() {
    // 1a. Individual divider oracle across both regions and both models, including
    //     NTSC tied edge spacing (39_375 master ticks).
    for (board, model) in [
        (Board::Ntsc3Chip213, SgbModel::Sgb1),
        (Board::Pal3Chip213, SgbModel::Sgb1),
        (Board::Ntsc3Chip213, SgbModel::Sgb2),
        (Board::Pal3Chip213, SgbModel::Sgb2),
    ] {
        let (l_num, s_den, _) = clock_ratio(board, model);
        for (code, div) in [(0u8, 4u128), (1, 5), (2, 7), (3, 9)] {
            let mut snes = Asm65816::new();
            snes.store8(0x6003, 0x80 | code);
            snes.stp();
            let mut session = boot_synth_session(
                board,
                model,
                &snes.finish(),
                gb_cart_with_sections(&[0x76], &[], false),
            );
            let mut obs = ControlWriteObserver::default();
            let settle = Time::snes_master(500);
            assert_eq!(
                session
                    .system_mut()
                    .run_snes(settle, DebugRequest::default(), &mut obs),
                StopOutcome::Reached(settle)
            );
            assert_eq!(obs.writes.len(), 1);
            let (write_edge, write_val) = obs.writes[0];
            assert_eq!(write_val, 0x80 | code);

            let horizon = write_edge + 39_375;
            let end = Time::snes_master(horizon);
            assert_eq!(
                session
                    .system_mut()
                    .run_snes(end, DebugRequest::default(), &mut obs),
                StopOutcome::Reached(end)
            );
            let (expected_edges, expected_next) = oracle_advance(
                u128::from(write_edge) * s_den,
                u128::from(horizon) * s_den,
                l_num,
                div,
            );
            assert_eq!(
                session.system().snes_sgb_gb_cut(),
                Some(Time::gb(expected_edges))
            );
            assert_eq!(
                session.system().snes_sgb_next_edge().unwrap().subticks,
                expected_next
            );
        }
    }

    // 1b. Live chained divider writes ÷4 -> ÷5 -> ÷7 -> ÷9 inside one BIOS program
    //     for both SGB1 and SGB2, plus fractional APU-domain cut verification.
    let mut seq = Asm65816::new();
    seq.store8(0x6003, 0x80); // ÷4
    seq.delay_loop(200);
    seq.store8(0x6003, 0x81); // ÷5
    seq.delay_loop(200);
    seq.store8(0x6003, 0x82); // ÷7
    seq.delay_loop(200);
    seq.store8(0x6003, 0x83); // ÷9
    seq.stp();
    let seq_prog = seq.finish();

    for (board, model) in [
        (Board::Ntsc3Chip213, SgbModel::Sgb1),
        (Board::Pal3Chip213, SgbModel::Sgb1),
        (Board::Ntsc3Chip213, SgbModel::Sgb2),
        (Board::Pal3Chip213, SgbModel::Sgb2),
    ] {
        let mut session = boot_synth_session(
            board,
            model,
            &seq_prog,
            gb_cart_with_sections(&[0x76], &[], false),
        );
        let mut obs = ControlWriteObserver::default();
        let target = Time::snes_master(25_000);
        assert_eq!(
            session
                .system_mut()
                .run_snes(target, DebugRequest::default(), &mut obs),
            StopOutcome::Reached(target)
        );
        assert_eq!(
            obs.writes.iter().map(|&(_, v)| v).collect::<Vec<_>>(),
            vec![0x80, 0x81, 0x82, 0x83]
        );
        let (l_num, s_den, _) = clock_ratio(board, model);
        let mut total_edges = 0u64;
        let (w0, _) = obs.writes[0];
        let mut next_edge = u128::from(w0) * s_den;
        let mut cur_div = 4u128;
        for &(w_edge, w_val) in &obs.writes[1..] {
            let (fired, updated_next) =
                oracle_advance(next_edge, u128::from(w_edge) * s_den, l_num, cur_div);
            total_edges += fired;
            let now_sub = u128::from(w_edge) * s_den;
            let new_div = [4u128, 5, 7, 9][usize::from(w_val & 3)];
            debug_assert_eq!((updated_next - now_sub) % cur_div, 0);
            next_edge = now_sub + ((updated_next - now_sub) / cur_div) * new_div;
            cur_div = new_div;
        }
        let (final_fired, final_next) =
            oracle_advance(next_edge, u128::from(25_000u64) * s_den, l_num, cur_div);
        total_edges += final_fired;
        assert_eq!(
            session.system().snes_sgb_gb_cut(),
            Some(Time::gb(total_edges))
        );
        assert_eq!(
            session.system().snes_sgb_next_edge().unwrap().subticks,
            final_next
        );

        // Advance to an APU-domain fractional cut between whole master edges.
        let (_, apu_now) = session
            .system()
            .snes_board()
            .clocks()
            .frontiers(session.cut())
            .expect("APU frontier at master cut");
        let apu_cut = Time::snes_apu(apu_now + 2_001);
        assert_eq!(session.run_to_cut(apu_cut), StopOutcome::Reached(apu_cut));
        assert_ne!(session.system().snes_sgb_scalars().unwrap().cut_rem, 0);
    }
}

// ============================================================================
// Test 2: Synthetic border/palettes, split vs unbroken digests, battery saves
// ============================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn sgb1_and_sgb2_border_palettes_split_vs_unbroken_digests_and_battery_save() {
    // Synthetic GB ROM writes 0x5C to battery RAM $A000, emits PAL01 + MASK_EN(0), and halts.
    let pal01: [u8; 16] = [
        0x01, 0x1f, 0x00, 0xe0, 0x03, 0x00, 0x7c, 0xff, 0x7f, 0x1f, 0x7c, 0xe0, 0x7f, 0xff, 0x03,
        0x00,
    ];
    let mask_cancel: [u8; 16] = [0xb9, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut gb_prog = Vec::new();
    gb_prog.extend([0x3e, 0x5c, 0xea, 0x00, 0xa0]); // LD A,$5C; LD ($A000),A
    gb_emit_packet(&mut gb_prog, &pal01, 0x20);
    gb_prog.extend([0x06, 0x20, 0x05, 0x20, 0xfd]);
    gb_emit_packet(&mut gb_prog, &mask_cancel, 0x20);
    // Keep GB CPU and APU live across the field-3 split restores (CH1 active + WRAM counter loop).
    for (port, val) in [
        (0x26, 0x80),
        (0x24, 0x77),
        (0x25, 0x11),
        (0x11, 0x80),
        (0x12, 0xf0),
        (0x13, 0x00),
        (0x14, 0x80),
    ] {
        gb_ldh(&mut gb_prog, port, val);
    }
    gb_prog.extend([0x21, 0x00, 0xc0, 0x34, 0x18, 0xfd]); // LD HL,$C000; INC (HL); JR -3
    let gb_rom = gb_cart_with_sections(&gb_prog, &[], true);

    // Synthetic SNES BIOS: draw a solid Mode-1 BG1 border, release GB, apply PAL01 CGRAM
    // colors from $7000..$700F, enable display, then wait for MASK_EN(0) and STP.
    let mut snes = Asm65816::new();
    snes.store8(0x2100, 0x80); // force blank
    snes.store8(0x2105, 0x01); // Mode 1
    snes.store8(0x2107, 0x00); // BG1SC = $0000 words (32x32)
    snes.store8(0x210b, 0x01); // BG1NBA = $1000 words
    // Upload 4bpp tile 1 (solid pixel value 1) at VRAM word $1010..$1020.
    snes.store8(0x2115, 0x80);
    snes.store8(0x2116, 0x10);
    snes.store8(0x2117, 0x10);
    for _row in 0..8 {
        snes.store8(0x2118, 0xff);
        snes.store8(0x2119, 0x00);
    }
    for _row in 0..8 {
        snes.store8(0x2118, 0x00);
        snes.store8(0x2119, 0x00);
    }
    // Fill top 4 rows (128 tiles) of BG1 tilemap at VRAM $0000 with tile 1.
    snes.store8(0x2116, 0x00);
    snes.store8(0x2117, 0x00);
    snes.ldx_imm(128);
    let fill_top = snes.pc();
    snes.store8(0x2118, 0x01);
    snes.store8(0x2119, 0x00);
    snes.dex();
    snes.bne_back(fill_top);

    snes.store8(0x6003, 0x81); // release GB at ÷5
    snes.wait_packet_ready();
    snes.read_packet_to(0x0400);
    snes.store8(0x2121, 0x00); // CGRAM colors 0..3 from PAL01
    for off in 0u16..8 {
        snes.lda_abs(0x0401 + off);
        snes.sta_abs(0x2122);
    }
    snes.store8(0x212c, 0x01); // TM = BG1
    snes.store8(0x2100, 0x0f); // display on, brightness 15
    snes.wait_packet_ready();
    snes.read_packet_to(0x0410);
    snes.stp();
    let snes_prog = snes.finish();

    for model in [SgbModel::Sgb1, SgbModel::Sgb2] {
        let mut unbroken =
            boot_synth_session(Board::Ntsc3Chip213, model, &snes_prog, gb_rom.clone());
        let mut unbroken_digests = Vec::new();
        let mut unbroken_pcm = Vec::new();
        for _ in 0..8 {
            let (outcome, pcm, digest) = step_field(&mut unbroken, ExecutionPhase::Retained);
            assert_eq!(outcome, RunOutcome::FrameDone);
            unbroken_digests.push(digest.expect("unbroken field digest"));
            unbroken_pcm.push(pcm);
        }
        assert_eq!(unbroken.system().snes_memory(Memory::Wram)[0x0400], 0x01);
        assert_eq!(unbroken.system().snes_memory(Memory::Wram)[0x0410], 0xb9);
        assert_eq!(unbroken.system().snes_sgb_cart_ram().unwrap()[0], 0x5c);
        let (color_count, border_lit) = distinct_nonblack_colors(&unbroken);
        assert!(
            color_count >= 2,
            "expected multiple palette colors, got {color_count}"
        );
        assert!(border_lit > 0, "expected visible non-black border pixels");

        // Battery save key tracks the GB ROM digest and uses GbSession's durable save queue.
        let save_key = unbroken.save_key().expect("GB battery save key");
        assert_eq!(save_key.sram_bytes, 8192);
        assert_eq!(
            save_key.normalized_prg_sha256,
            unbroken
                .system()
                .snes_sgb_boot_identity()
                .unwrap()
                .gb_rom_sha256
        );
        let write = unbroken
            .take_sgb_save_write()
            .expect("dirty GB battery RAM write");
        assert_eq!(write.bytes().len(), 8192);
        assert_eq!(write.bytes()[0], 0x5c);
        assert!(unbroken.acknowledge_sgb_save(write.id(), WriteAck::Complete));
        // Live `gb.run_ahead` option updates SGB sessions without requiring reload.
        unbroken
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: "gb.run_ahead".into(),
                    value: "1".into(),
                },
            })
            .expect("live gb.run_ahead on SGB session");
        assert_eq!(unbroken.run_ahead_depth(), NonZeroU8::new(1));
        unbroken
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: "gb.run_ahead".into(),
                    value: "0".into(),
                },
            })
            .expect("reset live gb.run_ahead on SGB session");
        assert_eq!(unbroken.run_ahead_depth(), None);
        let exported = unbroken
            .export_sgb_save(0)
            .expect("export SGB save")
            .expect("battery-backed export");
        assert_eq!(exported.len(), 8192);
        assert_eq!(exported[0], 0x5c);
        let mut reloaded =
            boot_synth_session(Board::Ntsc3Chip213, model, &snes_prog, gb_rom.clone());
        reloaded
            .import_sgb_save(&exported, FIXED)
            .expect("re-import exported plain SRAM save");
        assert_eq!(reloaded.system().snes_sgb_cart_ram().unwrap()[0], 0x5c);

        // Split run A: irregular mid-field fractional APU cut pause/resume matches fields 3..8.
        let mut split_pause =
            boot_synth_session(Board::Ntsc3Chip213, model, &snes_prog, gb_rom.clone());
        for f in 0..3 {
            let (outcome, pcm, digest) = step_field(&mut split_pause, ExecutionPhase::Retained);
            assert_eq!(outcome, RunOutcome::FrameDone);
            assert_eq!(digest.unwrap(), unbroken_digests[f]);
            assert_eq!(pcm, unbroken_pcm[f]);
        }
        let field_start = split_pause.cut();
        let (_, apu_now) = split_pause
            .system()
            .snes_board()
            .clocks()
            .frontiers(field_start)
            .expect("APU frontier at field start");
        let apu_mid = Time::snes_apu(apu_now + 2_001);
        assert_eq!(
            split_pause.run_to_cut(apu_mid),
            StopOutcome::Reached(apu_mid)
        );
        assert_ne!(split_pause.system().snes_sgb_scalars().unwrap().cut_rem, 0);
        for f in 3..8 {
            let (outcome, pcm, digest) = step_field(&mut split_pause, ExecutionPhase::Retained);
            assert_eq!(outcome, RunOutcome::FrameDone);
            assert_eq!(digest.unwrap(), unbroken_digests[f]);
            assert_eq!(pcm, unbroken_pcm[f]);
        }
        assert_eq!(
            split_pause.system().snes_sgb_cart_ram().unwrap(),
            unbroken.system().snes_sgb_cart_ram().unwrap()
        );

        // Split run B: Positional (SameInstance) save/restore across a mid-field fractional APU cut.
        // `load_state` intentionally clears the in-progress A/V prefix, so field 3 finishes to the
        // exact raster wrap and fields 4..8 match the unbroken run's VID2/AUD1 digests and PCM.
        let mut split_pos =
            boot_synth_session(Board::Ntsc3Chip213, model, &snes_prog, gb_rom.clone());
        for f in 0..3 {
            let (outcome, pcm, digest) = step_field(&mut split_pos, ExecutionPhase::Retained);
            assert_eq!(outcome, RunOutcome::FrameDone);
            assert_eq!(digest.unwrap(), unbroken_digests[f]);
            assert_eq!(pcm, unbroken_pcm[f]);
        }
        assert_eq!(split_pos.run_to_cut(apu_mid), StopOutcome::Reached(apu_mid));
        let mid_scalars = split_pos.system().snes_sgb_scalars().unwrap();
        assert_ne!(mid_scalars.cut_rem, 0);
        let mut pos_buf = MemSink::default();
        split_pos
            .save_state(StateContext::SameInstance, &mut pos_buf)
            .expect("positional save at fractional APU cut");
        // Advance past the cut, then restore and finish fields 3..8.
        let _ = step_field(&mut split_pos, ExecutionPhase::Retained);
        split_pos
            .load_state(StateContext::SameInstance, StateSource::Bytes(&pos_buf.0))
            .expect("positional restore at fractional APU cut");
        assert_eq!(split_pos.cut(), apu_mid);
        assert_eq!(
            split_pos.system().snes_sgb_scalars().unwrap().cut_rem,
            mid_scalars.cut_rem
        );
        let (outcome3, _, _) = step_field(&mut split_pos, ExecutionPhase::Retained);
        assert_eq!(outcome3, RunOutcome::FrameDone);
        assert!(split_pos.slot_ready());
        for f in 4..8 {
            let (outcome, pcm, digest) = step_field(&mut split_pos, ExecutionPhase::Retained);
            assert_eq!(outcome, RunOutcome::FrameDone);
            assert_eq!(digest.unwrap(), unbroken_digests[f]);
            assert_eq!(pcm, unbroken_pcm[f]);
        }
        assert_eq!(
            split_pos.system().snes_sgb_cart_ram().unwrap(),
            unbroken.system().snes_sgb_cart_ram().unwrap()
        );

        // Split run C: Portable File save/restore at an exact field boundary (V=0, H=0).
        let mut split_file =
            boot_synth_session(Board::Ntsc3Chip213, model, &snes_prog, gb_rom.clone());
        for f in 0..3 {
            let (outcome, pcm, digest) = step_field(&mut split_file, ExecutionPhase::Retained);
            assert_eq!(outcome, RunOutcome::FrameDone);
            assert_eq!(digest.unwrap(), unbroken_digests[f]);
            assert_eq!(pcm, unbroken_pcm[f]);
        }
        assert!(split_file.slot_ready());
        let mut file_buf = MemSink::default();
        split_file
            .save_state(StateContext::File, &mut file_buf)
            .expect("file save at field boundary");
        let _ = step_field(&mut split_file, ExecutionPhase::Retained);
        split_file
            .load_state(StateContext::File, StateSource::Bytes(&file_buf.0))
            .expect("file restore at field boundary");
        for f in 3..8 {
            let (outcome, pcm, digest) = step_field(&mut split_file, ExecutionPhase::Retained);
            assert_eq!(outcome, RunOutcome::FrameDone);
            assert_eq!(digest.unwrap(), unbroken_digests[f]);
            assert_eq!(pcm, unbroken_pcm[f]);
        }
        assert_eq!(
            split_file.system().snes_sgb_cart_ram().unwrap(),
            unbroken.system().snes_sgb_cart_ram().unwrap()
        );
    }
}

// ============================================================================
// Test 3: Real stock SGB1/SGB2 LLE owner-corpus test (ignored in CI)
// ============================================================================

/// Build a synthetic SGB-enhanced GB ROM that emits `PAL01`, uploads a solid
/// border tile via `CHR_TRN(0)` and a 32x28 border tilemap + border palette 4
/// via `PCT_TRN`, and cancels the display mask via `MASK_EN(0)`.
#[allow(clippy::too_many_lines)] // One guest program, in execution order.
fn synthetic_lle_sgb_border_rom() -> Box<[u8]> {
    let pal01: [u8; 16] = [
        0x01, 0x1f, 0x00, 0xe0, 0x03, 0x00, 0x7c, 0xff, 0x7f, 0x1f, 0x7c, 0xe0, 0x7f, 0xff, 0x03,
        0x00,
    ];
    let chr_trn0: [u8; 16] = [0x99, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let pct_trn: [u8; 16] = [0xa1, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mask_freeze: [u8; 16] = [0xb9, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mask_off: [u8; 16] = [0xb9, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    // 4 KiB CHR payload at ROM $1000..$2000: tile 1 = solid color 1 in 4bpp planar.
    let mut chr_data = vec![0u8; 0x1000];
    for row in 0..8 {
        chr_data[32 + row * 2] = 0xff;
    }

    // 4 KiB PCT payload at ROM $2000..$3000: 32x28 map with border tile 1 / palette 4
    // around the center 20x18 window, plus border palette 4 colors at offset $0800.
    let mut pct_data = vec![0u8; 0x1000];
    for ty in 0..28usize {
        for tx in 0..32usize {
            let in_window = (6..26).contains(&tx) && (5..23).contains(&ty);
            if !in_window {
                let off = (ty * 32 + tx) * 2;
                pct_data[off] = 0x01; // tile 1
                pct_data[off + 1] = 0x10; // palette 4 (bits 4..2 = 4)
            }
        }
    }
    // Palette 4 color 0 = black, color 1 = bright magenta ($7C1F).
    pct_data[0x802] = 0x1f;
    pct_data[0x803] = 0x7c;

    // Compact 80-byte packet table stored at ROM $0800..$0850, disjoint from code ($0150..<$0400)
    // and CHR/PCT payloads ($1000..$3000).
    let mut packet_table = Vec::with_capacity(5 * 16);
    for pkt in [&pal01, &mask_freeze, &chr_trn0, &pct_trn, &mask_off] {
        packet_table.extend_from_slice(pkt);
    }

    let mut prog = Vec::new();
    prog.extend([0x31, 0xfe, 0xff]); // LD SP,$FFFE
    // Prepare LCD identity tilemap (tiles 0..255 sequential in 20x13 grid at $9800).
    gb_ldh(&mut prog, 0x47, 0xe4); // BGP = identity
    gb_ldh(&mut prog, 0x42, 0x00); // SCY = 0
    gb_ldh(&mut prog, 0x43, 0x00); // SCX = 0
    gb_ldh(&mut prog, 0x40, 0x91); // LCD on, unsigned $8000, map $9800
    gb_wait_vblanks(&mut prog, 10);

    let mut call_patches = Vec::new();
    let emit_call_send = |p: &mut Vec<u8>, patches: &mut Vec<usize>, index: u16| {
        let addr = 0x0800u16 + index * 16;
        let [lo, hi] = addr.to_le_bytes();
        p.extend([0x21, lo, hi]); // LD HL, packet_addr
        p.push(0xcd); // CALL send_packet
        patches.push(p.len());
        p.extend([0x00, 0x00]);
    };

    // Helper inline: copy 4 KiB from ROM `src` to VRAM $8000 (LCD off briefly).
    let emit_copy_vram = |p: &mut Vec<u8>, src_hi: u8| {
        gb_ldh(p, 0x40, 0x00);
        p.extend([0x21, 0x00, src_hi, 0x11, 0x00, 0x80, 0x01, 0x00, 0x10]); // LD HL,src; LD DE,$8000; LD BC,$1000
        p.extend([0x2a, 0x12, 0x13, 0x0b, 0x78, 0xb1, 0x20, 0xf8]);
        // Populate 20x13 display grid at $9800 with tiles 0..255.
        p.extend([0x21, 0x00, 0x98, 0x16, 0x00, 0x06, 0x0d]); // LD HL,$9800; LD D,0; LD B,13
        p.extend([
            0x0e, 0x14, // LD C,20
            0x7a, 0x22, 0x14, 0x0d, 0x20, 0xfa, // LD A,D; LD (HL+),A; INC D; DEC C; JR NZ,-6
            0xc5, 0x01, 0x0c, 0x00, 0x09, 0xc1, // PUSH BC; LD BC,12; ADD HL,BC; POP BC
            0x05, 0x20, 0xef, // DEC B; JR NZ,-17
        ]);
        gb_ldh(p, 0x40, 0x91);
    };

    // 1. Send PAL01 and freeze GB display window before LCD-off VRAM uploads.
    emit_call_send(&mut prog, &mut call_patches, 0);
    gb_wait_vblanks(&mut prog, 4);
    emit_call_send(&mut prog, &mut call_patches, 1);
    gb_wait_vblanks(&mut prog, 4);
    // 2. Upload CHR_TRN(0) tiles.
    emit_copy_vram(&mut prog, 0x10);
    gb_wait_vblanks(&mut prog, 2);
    emit_call_send(&mut prog, &mut call_patches, 2);
    gb_wait_vblanks(&mut prog, 8);
    // 3. Upload PCT_TRN border map + palette 4.
    emit_copy_vram(&mut prog, 0x20);
    gb_wait_vblanks(&mut prog, 2);
    emit_call_send(&mut prog, &mut call_patches, 3);
    gb_wait_vblanks(&mut prog, 8);
    // 4. Cancel mask so the border and palette window display cleanly.
    emit_call_send(&mut prog, &mut call_patches, 4);
    gb_wait_vblanks(&mut prog, 4);
    prog.push(0x76); // HALT

    // Subroutine send_packet(HL): transmit 16-byte SGB JOYP packet from (HL+).
    let send_sub_addr = u16::try_from(0x0150 + prog.len()).expect("subroutine fits in u16");
    prog.extend([0xaf, 0xe0, 0x00]); // XOR A; LDH ($00),A (reset pulse)
    prog.extend([0x00; 5]);
    prog.extend([0x1e, 0x10]); // LD E,16
    let byte_loop = prog.len();
    prog.extend([0x4e, 0x23, 0x06, 0x08]); // LD C,(HL); INC HL; LD B,8
    let bit_loop = prog.len();
    prog.extend([0x3e, 0x30, 0xe0, 0x00]); // idle separator
    prog.extend([0x00; 15]);
    prog.extend([0xcb, 0x09]); // RRC C (LSB -> carry)
    prog.extend([0x38, 0x04]); // JR C,+4
    prog.extend([0x3e, 0x20, 0x18, 0x02]); // bit 0: LD A,$20; JR +2
    prog.extend([0x3e, 0x10]); // bit 1: LD A,$10
    prog.extend([0xe0, 0x00]); // LDH ($00),A
    prog.extend([0x00; 5]);
    prog.push(0x05); // DEC B
    let bit_rel =
        i8::try_from(isize::try_from(bit_loop).unwrap() - isize::try_from(prog.len() + 2).unwrap())
            .unwrap();
    prog.extend([0x20, bit_rel.to_le_bytes()[0]]); // JR NZ,bit_loop
    prog.push(0x1d); // DEC E
    let byte_rel = i8::try_from(
        isize::try_from(byte_loop).unwrap() - isize::try_from(prog.len() + 2).unwrap(),
    )
    .unwrap();
    prog.extend([0x20, byte_rel.to_le_bytes()[0]]); // JR NZ,byte_loop
    prog.extend([0x3e, 0x30, 0xe0, 0x00]); // stop idle
    prog.extend([0x00; 15]);
    prog.extend([0x3e, 0x20, 0xe0, 0x00]); // stop pulse ($20)
    prog.extend([0x00; 5]);
    prog.extend([0x3e, 0x30, 0xe0, 0x00]); // final idle
    prog.push(0xc9); // RET

    let [sub_lo, sub_hi] = send_sub_addr.to_le_bytes();
    for patch_idx in call_patches {
        prog[patch_idx] = sub_lo;
        prog[patch_idx + 1] = sub_hi;
    }

    gb_cart_with_sections(
        &prog,
        &[
            (0x0800, &packet_table),
            (0x1000, &chr_data),
            (0x2000, &pct_data),
        ],
        false,
    )
}

#[test]
#[ignore = "requires local owner corpus SGB1/SGB2 BIOSes"]
fn stock_sgb1_and_sgb2_lle_border_and_split_vs_unbroken_digests() {
    let home = std::env::var_os("HOME").expect("HOME set");
    let dir = std::path::PathBuf::from(home).join("corpus/tower-of-power/bios/game-boy");
    let gb_rom = synthetic_lle_sgb_border_rom();

    for (role_id, bios_file, boot_file) in [
        ("snes-sgb1-v12", "SGB1.sfc", "sgb1.boot.rom"),
        ("snes-sgb2-v10", "SGB2.sfc", "sgb2.boot.rom"),
    ] {
        let bios = std::fs::read(dir.join(bios_file)).expect("read local stock SGB BIOS");
        let gb_boot = std::fs::read(dir.join(boot_file)).expect("read local stock SGB boot ROM");
        let boot_session = |rom: Box<[u8]>| {
            SnesSession::boot_with_sgb(SnesSgbBoot {
                board: Board::Ntsc3Chip213,
                bios: SgbBiosInput::Image {
                    role_id,
                    bytes: &bios,
                },
                gb_boot: BootSource::Official(gb_boot.clone().into_boxed_slice()),
                gb_rom: rom,
                gb_save_ram: None,
                power: PowerOnPolicy::Zeroed,
                instance: INSTANCE,
                ipl: IplRequest::OpenIpl,
                mode: BootMode::Play,
                peripherals: [top_core::snes::SnesPeripheral::Pad; 2],
                machine_altering_options: Vec::new(),
            })
            .expect("stock SGB LLE session boot")
        };

        let total_fields = 720usize;
        let split_at = 600usize;

        let mut unbroken = boot_session(gb_rom.clone());
        let mut unbroken_digests = Vec::with_capacity(total_fields);
        let mut unbroken_pcm = Vec::with_capacity(total_fields);
        for _ in 0..total_fields {
            let (outcome, pcm, digest) = step_field(&mut unbroken, ExecutionPhase::Retained);
            assert_eq!(outcome, RunOutcome::FrameDone);
            unbroken_digests.push(digest.expect("unbroken LLE digest"));
            unbroken_pcm.push(pcm);
        }
        let (colors, border_lit) = distinct_nonblack_colors(&unbroken);
        let full = PRESENTATION_RGB8_LUT_V1[15][31];
        let magenta_border = border_rgb_count(&unbroken, [full, 0, full]);
        let cgram = unbroken.system().snes_palette_bgr555();
        assert!(
            colors >= 2 && border_lit > 0,
            "{role_id}: expected non-blank border/palette pixels (colors={colors}, border_lit={border_lit})"
        );
        assert!(
            magenta_border > 0,
            "{role_id}: expected PCT_TRN bright magenta border pixels (got {magenta_border}, cgram[65]={:#06x})",
            cgram[65]
        );
        for color in [0x7c1fu16, 0x001f, 0x03e0, 0x7c00] {
            assert!(
                cgram.contains(&color),
                "{role_id}: expected CGRAM color {color:#06x} from PAL01/PCT_TRN"
            );
        }

        let mut split = boot_session(gb_rom.clone());
        for f in 0..split_at {
            let (outcome, pcm, digest) = step_field(&mut split, ExecutionPhase::Retained);
            assert_eq!(outcome, RunOutcome::FrameDone);
            assert_eq!(digest.unwrap(), unbroken_digests[f]);
            assert_eq!(pcm, unbroken_pcm[f]);
        }
        assert!(split.slot_ready());
        let mut file_buf = MemSink::default();
        split
            .save_state(StateContext::File, &mut file_buf)
            .expect("save stock SGB LLE file state");
        let _ = step_field(&mut split, ExecutionPhase::Retained);
        split
            .load_state(StateContext::File, StateSource::Bytes(&file_buf.0))
            .expect("load stock SGB LLE file state");
        for f in split_at..total_fields {
            let (outcome, pcm, digest) = step_field(&mut split, ExecutionPhase::Retained);
            assert_eq!(outcome, RunOutcome::FrameDone);
            assert_eq!(digest.unwrap(), unbroken_digests[f]);
            assert_eq!(pcm, unbroken_pcm[f]);
        }
    }
}

// ============================================================================
// Test 4: Durable SGB save codec round-trip (MBC3+RTC, Pocket Camera, MBC6)
// ============================================================================

fn gb_cart_custom(program: &[u8], cart_type: u8, rom_size: u8, ram_code: u8) -> Box<[u8]> {
    let total_len = match rom_size {
        0 => 0x8000,
        1 => 0x1_0000,
        _ => panic!("unsupported test rom_size {rom_size}"),
    };
    let mut rom = vec![0u8; total_len];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
    rom[0x104..0x134].copy_from_slice(&GB_HEADER_LOGO);
    rom[0x134..0x13b].copy_from_slice(b"SGBSAVE");
    rom[0x146] = 0x03;
    rom[0x147] = cart_type;
    rom[0x148] = rom_size;
    rom[0x149] = ram_code;
    rom[0x14b] = 0x33;
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    let mut header_sum = 0u8;
    for &b in &rom[0x134..0x14d] {
        header_sum = header_sum.wrapping_sub(b).wrapping_sub(1);
    }
    rom[0x14d] = header_sum;
    let mut global_sum = 0u16;
    for (i, &b) in rom.iter().enumerate() {
        if i != 0x14e && i != 0x14f {
            global_sum = global_sum.wrapping_add(u16::from(b));
        }
    }
    let [hi, lo] = global_sum.to_be_bytes();
    rom[0x14e] = hi;
    rom[0x14f] = lo;
    rom.into_boxed_slice()
}

#[test]
#[allow(clippy::too_many_lines)] // One round trip per mapper, with the same steps.
fn sgb_durable_save_round_trip_mbc3_rtc_camera_and_mbc6() {
    use top_core::{
        cartridge::gb::{decode_mbc3_rtc, decode_mbc6_save, encode_mbc3_rtc},
        gb::CartInspect,
    };

    let mut snes_release = Asm65816::new();
    snes_release.store8(0x6003, 0x81);
    snes_release.stp();
    let snes_prog = snes_release.finish();

    // 1. MBC3 + TIMER + RAM + BATTERY (0x10, 8 KiB SRAM + 48-byte RTC footer).
    let mbc3_prog: [u8; 16] = [
        0x3e, 0x0a, 0xea, 0x00, 0x00, // LD A,$0A; LD ($0000),A (enable RAM/RTC)
        0x3e, 0x00, 0xea, 0x00, 0x40, // LD A,$00; LD ($4000),A (RAM bank 0)
        0x3e, 0xa7, 0xea, 0x00, 0xa0, // LD A,$A7; LD ($A000),A
        0x76, // HALT
    ];
    let mbc3_rom = gb_cart_custom(&mbc3_prog, 0x10, 0x00, 0x02);
    let mut mbc3_save = vec![0u8; 8192];
    mbc3_save.extend_from_slice(&encode_mbc3_rtc([0; 5], [0; 5], 1_700_000_000));
    let mut mbc3 = boot_synth_session(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes_prog,
        mbc3_rom.clone(),
    );
    let report = mbc3
        .import_sgb_save(&mbc3_save, host(1_700_003_661))
        .expect("import MBC3+RTC save");
    assert_eq!(report.stamp, Some(1_700_000_000));
    let clock = mbc3
        .clock_reading()
        .expect("the Game Boy cartridge's clock");
    assert_eq!(clock.value, ClockValue::Counter(3661));
    assert_eq!(clock.origin.unwrap().away, Some(3661));
    mbc3.set_sgb_save_epoch(Some(1_700_003_700));
    for _ in 0..4 {
        let (outcome, _, _) = step_field(&mut mbc3, ExecutionPhase::Retained);
        assert_eq!(outcome, RunOutcome::FrameDone);
    }
    let mbc3_write = mbc3
        .take_sgb_save_write()
        .expect("confirmed MBC3+RTC write");
    assert_eq!(mbc3_write.bytes().len(), 8192 + 48);
    assert_eq!(mbc3_write.bytes()[0], 0xa7);
    let rtc = decode_mbc3_rtc(&mbc3_write.bytes()[8192..]);
    assert_eq!(rtc.live[2], 1, "expected 1 hour elapsed");
    assert_eq!(rtc.live[1], 1, "expected 1 minute elapsed");
    assert!(rtc.live[0] >= 1, "expected at least 1 second elapsed");
    // Four fields ran, and the host went on by 39 seconds.
    assert_eq!(rtc.stamp, Some(1_700_003_661));
    assert!(mbc3.acknowledge_sgb_save(mbc3_write.id(), WriteAck::Complete));
    for _ in 0..70 {
        step_field(&mut mbc3, ExecutionPhase::Retained);
    }
    assert!(mbc3.take_sgb_save_write().is_none(), "it only ticked");
    mbc3.save_sgb_clock();
    let last = mbc3.take_sgb_save_write().expect("the clock at the end");
    let later = decode_mbc3_rtc(&last.bytes()[8192..]);
    assert_eq!(later.live[0], rtc.live[0] + 1);
    assert_eq!(later.stamp, Some(1_700_003_662));
    let mut mbc3_reloaded =
        boot_synth_session(Board::Ntsc3Chip213, SgbModel::Sgb1, &snes_prog, mbc3_rom);
    mbc3_reloaded
        .import_sgb_save(mbc3_write.bytes(), host(1_700_003_700))
        .expect("reload MBC3+RTC durable save");
    assert_eq!(mbc3_reloaded.system().snes_sgb_cart_ram().unwrap()[0], 0xa7);
    let reloaded_rtc = mbc3_reloaded
        .system()
        .snes_sgb_cart()
        .unwrap()
        .rtc_snapshot()
        .expect("reloaded MBC3 RTC snapshot");
    assert_eq!(reloaded_rtc.live[2], 1);
    assert_eq!(reloaded_rtc.live[1], 1);
    assert!(reloaded_rtc.live[0] >= 1);

    // 2. Pocket Camera (0xFC, 128 KiB battery SRAM; volatile frames excluded from durable save).
    let cam_prog: [u8; 16] = [
        0x3e, 0x0a, 0xea, 0x00, 0x00, // LD A,$0A; LD ($0000),A (enable RAM)
        0x3e, 0x00, 0xea, 0x00, 0x40, // LD A,$00; LD ($4000),A (RAM bank 0)
        0x3e, 0x3e, 0xea, 0x00, 0xa0, // LD A,$3E; LD ($A000),A
        0x76, // HALT
    ];
    let cam_rom = gb_cart_custom(&cam_prog, 0xfc, 0x00, 0x04);
    let mut cam = boot_synth_session(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes_prog,
        cam_rom.clone(),
    );
    assert!(
        cam.system().snes_sgb_cart_ram().unwrap().len() > 128 * 1024,
        "Pocket Camera raw ram_block includes volatile frames"
    );
    for _ in 0..4 {
        let (outcome, _, _) = step_field(&mut cam, ExecutionPhase::Retained);
        assert_eq!(outcome, RunOutcome::FrameDone);
    }
    let cam_write = cam
        .take_sgb_save_write()
        .expect("confirmed Pocket Camera write");
    assert_eq!(cam_write.bytes().len(), 128 * 1024);
    assert_eq!(cam_write.bytes()[0], 0x3e);
    assert!(cam.acknowledge_sgb_save(cam_write.id(), WriteAck::Complete));
    let mut cam_reloaded =
        boot_synth_session(Board::Ntsc3Chip213, SgbModel::Sgb1, &snes_prog, cam_rom);
    cam_reloaded
        .import_sgb_save(cam_write.bytes(), FIXED)
        .expect("reload Pocket Camera durable save");
    assert_eq!(cam_reloaded.system().snes_sgb_cart_ram().unwrap()[0], 0x3e);

    // 3. MBC6 (0x20, 32 KiB SRAM + flash + hidden encoded in MBC6 container).
    let mbc6_prog: [u8; 16] = [
        0x3e, 0x0a, 0xea, 0x00, 0x00, // LD A,$0A; LD ($0000),A (enable RAM)
        0x3e, 0x00, 0xea, 0x00, 0x04, // LD A,$00; LD ($0400),A (bank 0 at $A000)
        0x3e, 0x6d, 0xea, 0x00, 0xa0, // LD A,$6D; LD ($A000),A
        0x76, // HALT
    ];
    let mbc6_rom = gb_cart_custom(&mbc6_prog, 0x20, 0x01, 0x03);
    let mut mbc6 = boot_synth_session(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes_prog,
        mbc6_rom.clone(),
    );
    for _ in 0..4 {
        let (outcome, _, _) = step_field(&mut mbc6, ExecutionPhase::Retained);
        assert_eq!(outcome, RunOutcome::FrameDone);
    }
    let mbc6_write = mbc6.take_sgb_save_write().expect("confirmed MBC6 write");
    assert_ne!(
        mbc6_write.bytes().len(),
        mbc6.system().snes_sgb_cart_ram().unwrap().len()
    );
    let decoded = decode_mbc6_save(mbc6_write.bytes()).expect("valid MBC6 durable container");
    assert_eq!(decoded.sram[0], 0x6d);
    assert!(mbc6.acknowledge_sgb_save(mbc6_write.id(), WriteAck::Complete));
    let mut mbc6_reloaded =
        boot_synth_session(Board::Ntsc3Chip213, SgbModel::Sgb1, &snes_prog, mbc6_rom);
    mbc6_reloaded
        .import_sgb_save(mbc6_write.bytes(), FIXED)
        .expect("reload MBC6 durable container");
    assert_eq!(mbc6_reloaded.system().snes_sgb_cart_ram().unwrap()[0], 0x6d);
}
