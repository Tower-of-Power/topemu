// SPDX-License-Identifier: MPL-2.0
//! Synthetic fixtures for the chip header's charged A7800 profile. Expectations
//! for reference-specific timing, holes and transparency are single-source.

use std::collections::BTreeMap;

use top_maria::{
    Beam, ColourCode, Cutoff, DMA_DOT, DmaAccess, DmaBus, DmaMemory, DmaPass, DmaStep, FetchKind,
    LINE_CELLS, LINE_DOTS, LineRam, Maria, RasterSpan, Region,
};
use top_state::{Pod, Put};

const BACKGROUND: u16 = 0x20;
const WSYNC: u16 = 0x24;
const MSTAT: u16 = 0x28;
const DPPH: u16 = 0x2c;
const DPPL: u16 = 0x30;
const CHARBASE: u16 = 0x34;
const CTRL: u16 = 0x3c;
const DLL: u16 = 0x2000;
const DL: u16 = 0x3000;
const ACTIVE: u16 = 134;

#[derive(Clone, Default)]
struct Memory {
    bytes: BTreeMap<u16, u8>,
    reads: Vec<DmaAccess>,
}

impl Memory {
    fn insert(&mut self, start: u16, bytes: &[u8]) {
        for (address, &byte) in (start..=u16::MAX).chain(0..start).zip(bytes) {
            self.bytes.insert(address, byte);
        }
    }

    fn trace(&self) -> Vec<(FetchKind, u16)> {
        self.reads
            .iter()
            .map(|read| (read.kind, read.address))
            .collect()
    }
}

impl DmaMemory for Memory {
    fn read_dma(&mut self, access: DmaAccess) -> u8 {
        self.reads.push(access);
        self.bytes.get(&access.address).copied().unwrap_or(0)
    }
}

struct Rig {
    maria: Maria,
    ram: LineRam,
    memory: Memory,
}

impl Rig {
    fn new(region: Region) -> Self {
        Self {
            maria: Maria::new(region),
            ram: [[0; LINE_CELLS]; 2],
            memory: Memory::default(),
        }
    }

    fn enabled(first: u8, ctrl_bits: u8) -> Self {
        let mut rig = Self::new(Region::Ntsc);
        rig.maria.write_register(DPPH, 0x20);
        rig.maria.write_register(CTRL, 0x40 | ctrl_bits);
        rig.memory.insert(DLL, &[first, 0x30, 0, 0, 0x31, 0]);
        rig
    }

    fn seek(&mut self, line: u16, dot: u16) {
        while self.maria.beam() != (Beam { line, dot }) {
            self.next();
        }
    }

    fn next(&mut self) -> RasterSpan {
        let sample = self.maria.emit_dot(&mut self.ram).unwrap();
        if self.maria.dma_bus() == DmaBus::Requested {
            self.run_pass();
        }
        sample
    }

    fn run_pass(&mut self) -> DmaPass {
        assert!(self.maria.grant_dma());
        loop {
            match self.maria.step_dma(&mut self.ram, &mut self.memory) {
                DmaStep::Complete(pass) => return pass,
                DmaStep::Read(..) => {}
                DmaStep::Inactive => panic!("granted pass lost"),
            }
        }
    }

    fn start_pass(&mut self, line: u16) -> DmaPass {
        self.seek(line, DMA_DOT);
        self.maria.emit_dot(&mut self.ram).unwrap();
        self.run_pass()
    }

    fn colours_as_indices(&mut self) {
        for index in 0..32u8 {
            if index == 0 || index & 3 != 0 {
                self.maria
                    .write_register(BACKGROUND + u16::from(index), index);
            }
        }
    }

    fn colours(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| self.next().code.dac).collect()
    }
}

#[test]
fn short_and_long_headers_all_rm_wm_pairings() {
    let narrow: [&[u8]; 4] = [
        &[22, 22, 21, 21, 22, 22, 23, 23],
        &[22, 22, 21, 21, 22, 22, 23, 23],
        &[18, 17, 0, 19, 18, 17, 18, 19],
        &[22, 0, 0, 22, 22, 0, 22, 22],
    ];
    let wide: [&[u8]; 4] = [
        &[26, 26, 29, 29],
        &[26, 26, 29, 29],
        &[19, 0, 17, 19],
        &[26, 0, 0, 30],
    ];
    for (mode, (&narrow, &wide)) in (0u8..4).zip(narrow.iter().zip(&wide)) {
        let mut rig = Rig::enabled(1, mode);
        rig.colours_as_indices();
        rig.memory.insert(
            DL,
            &[
                0, 0xbf, 0x40, 0, // Short, reset WM=0.
                0, 0xc0, 0x40, 0xbf, 8, // Long sets WM=1.
                0, 0xbf, 0x40, 16, // Short inherits WM=1, including on repeat.
                0, 0xa0, // Terminator alias: bits 5 and 7 are ignored.
            ],
        );
        rig.memory.insert(0x4100, &[0x9b]);
        let pass = rig.start_pass(16);
        assert_eq!(pass.charged_dots, 51);
        assert_eq!(pass.release_dot - pass.request_dot, 52);
        rig.seek(17, ACTIVE);
        assert_eq!(rig.colours(narrow.len()), narrow);
        rig.seek(17, ACTIVE + 16);
        assert_eq!(rig.colours(wide.len()), wide);
        rig.seek(17, ACTIVE + 32);
        assert_eq!(rig.colours(wide.len()), wide);
        rig.seek(18, ACTIVE);
        assert_eq!(rig.colours(wide.len()), wide);
    }
}

#[test]
fn long_width_zero_means_32_and_hpos_wraps_after_clipping() {
    let mut rig = Rig::enabled(1, 0);
    rig.colours_as_indices();
    rig.memory.insert(DL, &[0, 0x40, 0x40, 0, 254]);
    rig.memory.insert(0x4100, &[0x6f; 32]);
    let pass = rig.start_pass(16);
    assert_eq!(pass.charged_dots, 122);
    rig.seek(17, ACTIVE);
    assert_eq!(rig.colours(8), [3, 3, 3, 3, 1, 1, 2, 2]);
    assert_eq!(
        rig.memory
            .reads
            .iter()
            .filter(|a| a.kind == FetchKind::Graphics)
            .count(),
        64
    );
}

#[test]
fn kangaroo_and_pair_wide_priority() {
    for kangaroo in [false, true] {
        let mut rig = Rig::enabled(1, 2 | (u8::from(kangaroo) << 2));
        rig.colours_as_indices();
        rig.memory.insert(DL, &[0, 0x1f, 0x40, 0, 1, 0x7f, 0x40, 0]);
        rig.memory.insert(0x4100, &[0xff, 0x10]);
        rig.seek(17, ACTIVE);
        // First overlay cell has no low pair. Second has D0 set; its left
        // selects colour 1 and its right selects colour 3.
        let expected = if kangaroo { [1, 1, 1, 3] } else { [2, 2, 1, 3] };
        assert_eq!(rig.colours(4), expected);
    }
    let mut rig = Rig::enabled(1, 3);
    rig.colours_as_indices();
    rig.memory.insert(DL, &[0, 0x1f, 0x40, 0, 1, 0x1f, 0x40, 0]);
    rig.memory.insert(0x4100, &[0xff, 0x80]);
    rig.seek(17, ACTIVE);
    // A written pair's zero half resolves to background despite the older object.
    assert_eq!(rig.colours(4), [2, 0, 2, 2]);
}

#[test]
fn live_palette_mode_border_kill_and_disabled_buffer_drain() {
    let mut rig = Rig::enabled(1, 8);
    rig.maria.write_register(BACKGROUND, 0xb9);
    rig.maria.write_register(0x21, 0xda);
    rig.maria.write_register(0x22, 0xc2);
    rig.memory.insert(DL, &[0, 0x1f, 0x40, 0]);
    rig.memory.insert(0x4100, &[0x55]);
    rig.seek(16, 0);
    assert_eq!(
        rig.next().code,
        ColourCode {
            dac: 0xb9,
            border: true,
            blank: false,
            colour_kill: false
        },
    );
    rig.seek(16, 26);
    assert!(rig.next().code.border);
    assert_eq!(rig.next().code, ColourCode::BLANK);
    rig.seek(16, 108);
    assert_eq!(rig.next().code, ColourCode::BLANK);
    assert!(rig.next().code.border);
    rig.seek(16, ACTIVE);
    assert_eq!(rig.next().code.dac, 0xb9);

    rig.seek(17, 0);
    rig.maria.begin_dot();
    rig.maria.write_register(CTRL, 0xe0);
    assert_eq!(
        rig.next().code,
        ColourCode {
            dac: 0,
            border: true,
            blank: false,
            colour_kill: true
        },
    );
    rig.seek(17, ACTIVE);
    assert_eq!(rig.next().code.dac, 0x0a);
    rig.maria.begin_dot();
    rig.maria.write_register(0x121, 0xd7);
    assert_eq!(rig.next().code.dac, 7);
    rig.maria.write_register(CTRL, 0xe3);
    rig.maria.write_register(BACKGROUND, 0xbd);
    assert_eq!(rig.next().code.dac, 13);
    assert_eq!(rig.next().code.dac, 2);
    rig.seek(18, ACTIVE);
    assert_eq!(rig.next().code.dac, 13);
}

#[test]
fn full_raster_and_mstat_follow_both_regions() {
    for region in [Region::Ntsc, Region::Pal] {
        let mut rig = Rig::new(region);
        let mut active = 0;
        let mut border = 0;
        let mut blank = 0;
        for start_dot in 0..u64::from(region.field_lines()) * u64::from(LINE_DOTS) {
            rig.maria.begin_dot();
            let status = rig.maria.read_register(MSTAT | 0x300);
            let span = rig.next();
            assert_eq!(span.start_dot, start_dot);
            assert_eq!(span.dots, 1);
            let vertical_blank = span.beam.line < 16 || span.beam.line >= region.vblank_line();
            assert_eq!(status, if vertical_blank { 0x80 } else { 0 });
            match span.code {
                ColourCode { blank: true, .. } => blank += 1,
                ColourCode { border: true, .. } => border += 1,
                _ => active += 1,
            }
            if vertical_blank {
                assert_eq!(span.code, ColourCode::BLANK);
            }
        }
        let visible_lines = u32::from(region.vblank_line() - 16);
        assert_eq!(active, 320 * visible_lines);
        assert_eq!(border, 52 * visible_lines);
        assert_eq!(
            blank,
            u32::from(region.field_lines()) * 454 - active - border
        );
        assert_eq!(rig.maria.beam(), Beam { dot: 0, line: 0 });
    }
}

#[test]
fn line_16_lead_in_looks_ahead_and_rolls_only_on_line_17() {
    for (first, next) in [(0, 0x80), (0x80, 0)] {
        let mut rig = Rig::enabled(first, 0);
        rig.memory.insert(DLL + 3, &[next, 0x31, 0]);
        rig.memory.insert(DL, &[0, 0x1d, 0x40, 0]);
        let lead = rig.start_pass(16);
        assert_eq!(rig.maria.zone().dll, DLL);
        assert_eq!(rig.maria.zone().offset, 0);
        assert_eq!(lead.charged_dots, 41 + if next != 0 { 17 } else { 0 });
        assert_eq!(lead.dli, first != 0);
        assert_eq!(rig.memory.trace().last(), Some(&(FetchKind::Dll, DLL + 3)));
        rig.seek(16, 28 + lead.charged_dots.div_ceil(4) * 4);
        rig.maria.begin_dot();
        assert_eq!(rig.maria.take_dli(), first != 0);
        assert!(!rig.maria.take_dli());

        rig.memory.reads.clear();
        let rollover = rig.start_pass(17);
        assert_eq!(rollover.charged_dots, lead.charged_dots);
        assert_eq!(rollover.dli, next != 0);
        assert_eq!(rig.maria.zone().list, 0x3100);
        assert_eq!(
            rig.memory.trace()[9..],
            [
                (FetchKind::Dll, DLL + 3),
                (FetchKind::Dll, DLL + 4),
                (FetchKind::Dll, DLL + 5)
            ],
        );
    }
}

#[test]
fn dll_wrap_header_page_carry_and_low_dma_reads() {
    let mut rig = Rig::enabled(1, 0);
    rig.maria.write_register(DPPH, 0xff);
    rig.maria.write_register(DPPL, 0xff);
    rig.memory.insert(0xffff, &[1, 0xaa, 0xbb]);
    let pass = rig.start_pass(16);
    assert_eq!(pass.charged_dots, 16);
    assert_eq!(rig.maria.zone().list, 0);
    assert_eq!(rig.memory.trace(), [(FetchKind::Dll, 0xffff)]);

    let mut rig = Rig::enabled(1, 0);
    rig.memory.insert(DLL + 1, &[0x30, 0xfe]);
    rig.memory.insert(0x30fe, &[0xff, 0x1e, 0xfe, 0]);
    rig.seek(16, DMA_DOT);
    rig.maria.emit_dot(&mut rig.ram).unwrap();
    assert!(rig.maria.grant_dma());
    let mut reads = Vec::new();
    while let DmaStep::Read(access, byte) = rig.maria.step_dma(&mut rig.ram, &mut rig.memory) {
        reads.push((access, byte));
    }
    for (ordinal, (access, _)) in (0u16..).zip(&reads) {
        assert_eq!(access.ordinal, ordinal);
    }
    assert_eq!(
        reads.iter().map(|(r, _)| r.address).collect::<Vec<_>>(),
        [
            DLL,
            DLL + 1,
            DLL + 2,
            0x30fe,
            0x30ff,
            0x3100,
            0x3101,
            0xffff,
            0,
            0x3102,
            0x3103
        ]
    );
    assert_eq!(reads[8].1, 0);
    assert!(reads[8].0.forced_zero());
    assert_eq!(rig.memory.reads.len(), reads.len() - 1);
}

#[test]
fn direct_holes_charge_once_and_leave_hpos_for_next_valid_byte() {
    for flag in [0x20, 0x40] {
        let mut rig = Rig::enabled(1 | flag, 4);
        rig.colours_as_indices();
        // OFFSET takes $FEFE to $FFFE, which is a hole. Wrapping to $0000
        // leaves it. The forced-zero read still draws four cells in KM.
        rig.memory
            .insert(DL, &[0, 0x1f, 0x40, 0, 0xfe, 0x1d, 0xfe, 0]);
        rig.memory.insert(0x4100, &[0xff]);
        let pass = rig.start_pass(16);
        assert_eq!(pass.charged_dots, 41);
        assert_eq!(
            rig.memory
                .trace()
                .into_iter()
                .filter(|&(kind, _)| kind == FetchKind::Graphics)
                .collect::<Vec<_>>(),
            [(FetchKind::Graphics, 0x4100)],
        );
        rig.seek(17, ACTIVE);
        assert_eq!(rig.colours(8), [0; 8]);
    }
}

#[test]
fn map_reads_always_occur_and_wide_checks_only_first_pattern_address() {
    for (charbase, wide, expected, pattern) in [
        (0x86, true, 44, &[0x87ff, 0x8800, 0x87ff, 0x8800][..]),
        (0x86, false, 38, &[0x87ff, 0x87ff][..]),
        (0x87, true, 29, &[][..]),
        (0x87, false, 29, &[][..]),
        (0xfe, true, 29, &[][..]),
    ] {
        let mut rig = Rig::enabled(0x21, if wide { 0x10 } else { 0 });
        rig.maria.write_register(CHARBASE, charbase);
        rig.memory.insert(DL, &[0xff, 0x60, 0x4f, 0x1e, 0]);
        rig.memory.insert(0x4fff, &[0xff, 0xff]);
        let pass = rig.start_pass(16);
        assert_eq!(pass.charged_dots, expected);
        let trace = rig.memory.trace();
        let found = |kind| {
            trace
                .iter()
                .filter(|&&(k, _)| k == kind)
                .map(|&(_, addr)| addr)
                .collect::<Vec<_>>()
        };
        assert_eq!(found(FetchKind::Map), [0x4fff, 0x5000]);
        assert_eq!(found(FetchKind::Graphics), pattern);
    }
    let mut rig = Rig::enabled(1, 0x10);
    rig.maria.write_register(CHARBASE, 0xfe);
    rig.memory.insert(DL, &[0, 0x60, 0x50, 0x1f, 0]);
    rig.memory.insert(0x5000, &[0xff]);
    rig.seek(16, DMA_DOT);
    let pass = rig.start_pass(16);
    assert_eq!(pass.charged_dots, 35);
    // The second byte wraps $FFFF->$0000 and is supplied as a logical zero.
    assert_eq!(
        rig.memory
            .trace()
            .iter()
            .filter(|&&(k, _)| k == FetchKind::Graphics)
            .copied()
            .collect::<Vec<_>>(),
        [(FetchKind::Graphics, 0xffff)]
    );
}

fn direct_objects(memory: &mut Memory, widths: &[u8]) -> u16 {
    let mut list = DL;
    for &width in widths {
        memory.insert(list, &[0, 32 - width, 0x40, 0]);
        list += 4;
    }
    list
}

#[test]
fn final_admitted_wide_character_finishes_and_shutdown_still_runs() {
    let mut rig = Rig::enabled(0, 0x10);
    rig.maria.write_register(CHARBASE, 0x50);
    rig.memory.insert(DLL + 3, &[0x80, 0x31, 0]);
    let list = direct_objects(&mut rig.memory, &[31, 31, 31, 27, 1]);
    // 16 + 5*8 + 121*3 + 10 = 429 at the start of this object.
    rig.memory.insert(list, &[0, 0x60, 0x60, 0x1e, 4]);
    rig.memory.insert(0x6000, &[0x10, 0x20]);
    rig.memory.insert(0x5010, &[0xff, 0xaa]);
    rig.colours_as_indices();
    let pass = rig.start_pass(16);
    assert_eq!(pass.charged_dots, 463);
    assert_eq!(pass.cutoff, Cutoff::Graphics);
    assert_eq!(pass.release_dot - pass.request_dot, 426);
    assert_eq!(
        &rig.memory.trace()[rig.memory.reads.len() - 4..],
        &[
            (FetchKind::Map, 0x6000),
            (FetchKind::Graphics, 0x5010),
            (FetchKind::Graphics, 0x5011),
            (FetchKind::Dll, DLL + 3),
        ],
    );
    rig.seek(17, 0);
    rig.maria.begin_dot();
    assert_eq!(rig.maria.dma_bus(), DmaBus::Idle);
    assert!(!rig.maria.take_dli());
    rig.seek(17, ACTIVE + 8);
    assert_eq!(
        rig.colours(16),
        [3, 3, 3, 3, 3, 3, 3, 3, 2, 2, 2, 2, 2, 2, 2, 2]
    );
}

#[test]
fn final_admitted_header_sets_wm_even_when_graphics_are_truncated() {
    let mut rig = Rig::enabled(1, 0);
    // 16 + 5*8 + 124*3 = 428 with room to admit the long header.
    let list = direct_objects(&mut rig.memory, &[25, 25, 25, 25, 24]);
    rig.memory.insert(list, &[0, 0xc0, 0x60, 0x1f, 0]);
    let pass = rig.start_pass(16);
    assert_eq!(pass.charged_dots, 438);
    assert_eq!(pass.cutoff, Cutoff::Graphics);
    assert_eq!(rig.memory.reads.last().unwrap().address, list + 4);
    rig.memory.insert(DL, &[0, 0x1f, 0x40, 0, 0, 0]);
    rig.memory.insert(0x4100, &[0x9b]);
    rig.colours_as_indices();
    rig.seek(18, ACTIVE);
    assert_eq!(rig.colours(6), [10, 10, 13, 13, 0, 0]);
}

#[test]
fn overrun_at_header_boundary_does_not_read_the_following_tag() {
    let mut rig = Rig::enabled(1, 0);
    // 16 + 5*8 + 125*3 = 431 precisely at an object boundary.
    let list = direct_objects(&mut rig.memory, &[25; 5]);
    let pass = rig.start_pass(16);
    assert_eq!(pass.charged_dots, 431);
    assert_eq!(pass.cutoff, Cutoff::Header);
    assert!(
        !rig.memory
            .reads
            .iter()
            .any(|a| a.kind == FetchKind::Header && a.address >= list)
    );
}

#[test]
fn near_threshold_halt_spills_without_retaining_list_work() {
    for (widths, charge, release_x) in [
        (&[31, 31, 31, 30, 1][..], 428, 2),
        (&[31, 31, 31, 20, 2, 2, 2][..], 429, 6),
    ] {
        let mut rig = Rig::enabled(1, 0);
        direct_objects(&mut rig.memory, widths);
        let pass = rig.start_pass(16);
        assert_eq!(pass.charged_dots, charge);
        assert_eq!(pass.cutoff, Cutoff::None);
        rig.seek(17, 0);
        rig.maria.begin_dot();
        assert_eq!(rig.maria.dma_bus(), DmaBus::Holding);
        rig.seek(17, release_x);
        rig.maria.begin_dot();
        assert_eq!(rig.maria.dma_bus(), DmaBus::Idle);
        assert!(!rig.maria.grant_dma());
    }
}

#[test]
fn grant_delay_wsync_dot_zero_and_dli_release_are_independent() {
    let mut rig = Rig::enabled(0x80, 0);
    rig.seek(16, DMA_DOT);
    // DM=01 preserves enable, and the same-edge other bits take effect.
    rig.maria.begin_dot();
    rig.maria.write_register(CTRL, 0x28);
    let request = rig.maria.emit_dot(&mut rig.ram).unwrap();
    assert_eq!(rig.maria.dma_bus(), DmaBus::Requested);
    assert!(!rig.maria.take_dli());
    // An in-flight CPU access lands five dots after the request.
    for _ in 0..4 {
        rig.maria.emit_dot(&mut rig.ram).unwrap();
    }
    rig.maria.begin_dot();
    rig.maria.write_register(WSYNC, 0);
    rig.maria.write_register(DPPH, 0x77);
    let pass = rig.run_pass();
    assert_eq!(rig.memory.reads[0].address, DLL);
    assert_eq!(pass.request_dot, request.start_dot);
    assert_eq!(pass.release_dot, request.start_dot + 24);
    rig.seek(16, DMA_DOT + 24);
    rig.maria.begin_dot();
    assert!(rig.maria.wsync_wait());
    assert_eq!(rig.maria.dma_bus(), DmaBus::Idle);
    assert!(rig.maria.take_dli());
    assert!(!rig.maria.take_dli());
    rig.seek(17, 0);
    assert!(rig.maria.wsync_wait());
    rig.maria.begin_dot();
    assert!(!rig.maria.wsync_wait());
    rig.maria.write_register(WSYNC, 0);
    assert_eq!(
        rig.maria.wsync_release_dot(),
        Some(18 * u64::from(LINE_DOTS))
    );
    rig.seek(17, DMA_DOT);
    rig.maria.begin_dot();
    rig.maria.write_register(CTRL, 0x60);
    rig.next();
    assert_eq!(rig.maria.dma_bus(), DmaBus::Idle);
    assert!(rig.maria.wsync_wait());
}

#[test]
fn board_gate_suppresses_undelivered_dli_and_pending_dma() {
    let mut rig = Rig::enabled(0x81, 0);
    let pass = rig.start_pass(16);
    rig.seek(16, DMA_DOT + pass.charged_dots);
    rig.maria.begin_dot();
    rig.maria.set_board_enabled(false);
    assert!(!rig.maria.take_dli());
    rig.maria.set_board_enabled(true);
    rig.seek(17, DMA_DOT);
    rig.maria.emit_dot(&mut rig.ram).unwrap();
    assert_eq!(rig.maria.dma_bus(), DmaBus::Requested);
    rig.maria.set_board_enabled(false);
    assert!(!rig.maria.grant_dma());
    assert_eq!(rig.maria.dma_bus(), DmaBus::Idle);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Event {
    DotStart(bool),
    Raster(RasterSpan),
    Grant,
    Dma(DmaStep),
}

fn witness(rig: &mut Rig, dot_started: &mut bool) -> Event {
    match rig.maria.dma_bus() {
        DmaBus::Requested => {
            assert!(rig.maria.grant_dma());
            Event::Grant
        }
        DmaBus::Granted => Event::Dma(rig.maria.step_dma(&mut rig.ram, &mut rig.memory)),
        _ if !*dot_started => {
            rig.maria.begin_dot();
            *dot_started = true;
            if rig.maria.beam()
                == (Beam {
                    line: 17,
                    dot: ACTIVE + 1,
                })
            {
                rig.maria.write_register(0x21, 0xe7);
                rig.maria.write_register(WSYNC, 0);
            }
            Event::DotStart(rig.maria.take_dli())
        }
        _ => {
            *dot_started = false;
            Event::Raster(rig.maria.emit_dot(&mut rig.ram).unwrap())
        }
    }
}

#[derive(Default)]
struct StateBytes(Vec<u8>);

impl Put for StateBytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn resume_serialized_state_at_every_fetch_and_raster_cut() {
    let mut reference = Rig::enabled(0xa0, 0x10);
    reference.maria.write_register(CHARBASE, 0x87);
    reference.colours_as_indices();
    reference.memory.insert(DLL + 3, &[0x81, 0x31, 0]);
    reference.memory.insert(
        DL,
        &[
            0, 0xe0, 0x50, 0x1e, 0, // Two wide characters.
            0xfe, 0x1d, 0xff, 5, // Three direct bytes crossing $FFFF in H8.
            0, 0, // Terminator.
        ],
    );
    reference.memory.insert(0x5000, &[0xff, 0xfe]);
    reference.memory.insert(0x87fe, &[0x77, 0x55, 0xaa]);
    reference.seek(16, 0);
    let mut started = false;
    let mut events = Vec::new();
    let mut snapshots = Vec::new();
    while reference.maria.beam() != (Beam { line: 18, dot: 150 }) {
        assert!(reference.maria.valid(&reference.ram));
        let mut bytes = StateBytes::default();
        reference.maria.put(&mut bytes);
        reference.ram.put(&mut bytes);
        snapshots.push((bytes.0, started, reference.memory.reads.len()));
        events.push(witness(&mut reference, &mut started));
    }
    for (cut, (bytes, mut dot_started, prior_reads)) in snapshots.into_iter().enumerate() {
        let mut restored = Rig::new(Region::Ntsc);
        restored.memory.bytes.clone_from(&reference.memory.bytes);
        let mut bytes = bytes.as_slice();
        restored.maria.get(&mut bytes).unwrap();
        restored.ram.get(&mut bytes).unwrap();
        assert!(bytes.is_empty());
        assert!(restored.maria.valid(&restored.ram));
        for expected in &events[cut..] {
            assert_eq!(
                witness(&mut restored, &mut dot_started),
                *expected,
                "split at event {cut}"
            );
        }
        assert_eq!(restored.maria, reference.maria);
        assert_eq!(restored.ram, reference.ram);
        assert_eq!(restored.memory.reads, reference.memory.reads[prior_reads..]);
    }
}
