// SPDX-License-Identifier: MPL-2.0
//! Single-source firmware contract, crates/top-core/src/md/board.rs §7.
extern crate std;
use super::*;
use crate::{Event, Flow, Inspect, Observer, Play, ProbeEvent, RunOutcome, TableKind};
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use sha1::{Digest, Sha1};
use top_bus::CycleKind;

const ENTRY: u32 = 0x1000;
const A: &[u8; 16] = b"SEGA TEST CART  ";
const B: &[u8; 16] = b" SEGA TEST CART ";

fn pattern(n: usize) -> Vec<u8> {
    let mut x = 20_261_206_u32;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            x.to_be_bytes()[0] | 1
        })
        .collect()
}
fn boot(firmware: &[u8], header: &[u8; 16], pal: bool, version: u8) -> System<Md> {
    let mut cart = vec![0; 0x2000];
    cart[..8].copy_from_slice(&[0, 0xff, 0xfc, 0, 0, 0, 0x10, 0]);
    cart[0x100..0x110].copy_from_slice(header);
    // MOVE.W $C00004,D0; BRA.S * (also the Cart E re-lock sentinel).
    cart[0x1000..0x1008].copy_from_slice(&[0x30, 0x39, 0, 0xc0, 0, 4, 0x60, 0xfe]);
    let board = Board {
        boot_tmss: true,
        tmss: true,
        version,
        pal,
        ..Board::EARLY_NTSC
    };
    let mut md = System::power_on(board, cart.into(), firmware.into(), NonZeroU64::MIN).unwrap();
    let m = &mut md.machine.sys;
    let mut regs = initial_main();
    regs.d[2] = 0xcafe_babe;
    regs.sr |= 31;
    m.island.main = top_m68000::M68000::power_on(MAIN_CONFIG, regs, 0);
    assert!(m.island.board.work.write(0, &pattern(65536)));
    assert!(m.island.board.sound.write(0, &pattern(8192)));
    m.chips
        .console
        .vdp
        .blocks_mut(|block| assert!(block.write(0, &pattern(block.len()))));
    // Exercise non-muted PSG registers. The chip sees the writes on its own clocks.
    for command in [
        0x85, 0x04, 0xa9, 0x02, 0xc3, 0x01, 0xe4, 0x91, 0xb2, 0xd3, 0xf4,
    ] {
        m.chips.console.psg.write(command);
        m.chips.console.psg.advance_master_ticks(720);
    }
    md
}

// Never retain or print firmware instruction/data fetches or graphics.
#[derive(Clone, Default, Debug)]
struct Trace {
    phases: Vec<u8>,
    registers: Vec<u16>,
    vector_words: [bool; 4],
    dma_armed: bool,
    fill_started: bool,
    dma_finished: bool,
    clear_words: usize,
    psg_mute: Vec<u8>,
    ram_words: usize,
    header_reads: usize,
    screen_words: usize,
    cart_vectors: Vec<u32>,
    on: Option<u64>,
    off: Option<u64>,
    entry: Option<u64>,
    first_fetch: Option<u32>,
    prefetch: [bool; 2],
    versions: u32,
    signatures: u32,
    select: Vec<bool>,
}
impl Trace {
    fn phase(&mut self, phase: u8) {
        if self.phases.last() != Some(&phase) {
            self.phases.push(phase);
        }
    }

    fn bus(&mut self, addr: u32, kind: CycleKind, target: u16, data: u32) {
        let write = kind.is_write();
        let cart = target == u16::from(decode::Target::Cartridge as u8);
        if !write && addr <= 6 && addr & 1 == 0 {
            if cart {
                self.cart_vectors.push(addr);
            } else if target == u16::from(decode::Target::TmssRom as u8) {
                self.vector_words[addr as usize / 2] = true;
                self.phase(0);
            }
        }
        match (addr, write) {
            (0xa1_0001, false) => self.phase(if self.versions == 0 { 1 } else { 8 }),
            (0xc0_0004, false) if self.phases.last() == Some(&1) => self.phase(2),
            (0xc0_0004, true) if self.registers.len() < 24 => {
                self.registers.push(u16::try_from(data).unwrap());
            }
            (0xc0_0004, true) if data == 0x4000 && self.phases.last() == Some(&2) => self.phase(3),
            (0xc0_0006, true) if data == 0x80 && self.phases.last() == Some(&3) => {
                self.dma_armed = true;
            }
            (0xc0_0000, true) if self.dma_armed && !self.fill_started => {
                assert_eq!(data, 0);
                self.fill_started = true;
            }
            (0xc0_0004, false) if self.fill_started && data & 2 == 0 => self.dma_finished = true,
            (0xc0_0004, true) if data == 0x8104 => {
                self.phase(if self.on.is_some() { 7 } else { 4 });
            }
            (0xc0_0000 | 0xc0_0002, true) if self.phases.last() == Some(&4) => {
                assert_eq!(data, 0);
                self.clear_words += 1;
            }
            (0xc0_0011, true) => self.psg_mute.push(u8::try_from(data).unwrap()),
            (0xff_c000..=0xff_c07f, true) => self.ram_words += 1,
            (0xa1_4101, true) if self.select.is_empty() => self.phase(5),
            (0x100..=0x104, false) if cart => self.header_reads += 1,
            (0xc0_0004, true) if data == 0xc002 => self.phase(6),
            (0xc0_0000 | 0xc0_0002, true) if self.phases.last() == Some(&6) => {
                self.screen_words += 1;
            }
            _ => {}
        }
    }
}
impl crate::Rewind for Trace {
    type Mark = Self;
    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, mark: &Self) {
        self.clone_from(mark);
    }
}
impl Observer for Trace {
    const ENABLED: bool = true;
    type Reason = ();
    fn event(&mut self, master: u8, event: &Event) {
        if master != 0 {
            return;
        }
        if let Event::Cycle {
            kind,
            addr,
            data,
            effect,
            target,
            ..
        } = *event
        {
            let addr = addr & 0xff_ffff;
            self.bus(addr, kind, target, data);
            match (addr, kind.is_write()) {
                (0xc0_0004, true) if data == 0x8144 => self.on = Some(effect),
                (0xc0_0004, true) if data == 0x8104 && self.on.is_some() => self.off = Some(effect),
                (0xa1_0001, false) => self.versions += 1,
                (0xa1_4000 | 0xa1_4002, true) => self.signatures += 1,
                (0xa1_4101, true) => self.select.push(data & 1 != 0),
                _ => {}
            }
            if kind == CycleKind::Fetch && target == decode::Target::Cartridge as u16 {
                assert_eq!(self.phases.last(), Some(&8), "early cartridge opcode fetch");
                self.first_fetch.get_or_insert(addr);
                if addr == ENTRY || addr == ENTRY + 2 {
                    self.prefetch[((addr - ENTRY) / 2) as usize] = true;
                }
            }
        }
    }
    fn apply(&mut self, _: u16, _: &crate::Apply) {}
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<()> {
        if let ProbeEvent::Insn {
            master: 0,
            pc: ENTRY,
            at,
        } = *event
        {
            self.entry.get_or_insert(at);
        }
        Flow::Continue
    }
}
fn trace_to(md: &mut System<Md>, trace: &mut Inspect<Trace>, tick: u64) {
    let target = Time::md(tick);
    assert_eq!(
        md.run_until(trace, target, &mut md.slot()),
        RunOutcome::Reached(target)
    );
}
fn play_to(md: &mut System<Md>, tick: u64) {
    let target = Time::md(tick);
    assert_eq!(
        md.run_until(&mut Play, target, &mut md.slot()),
        RunOutcome::Reached(target)
    );
}
fn pass(fw: &[u8], header: &[u8; 16], pal: bool) -> (System<Md>, Trace) {
    let mut md = boot(fw, header, pal, 1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    trace_to(&mut md, &mut trace, 3 * 2_000_000);
    let on = trace.obs.on.expect("never enabled display");
    // Run the interior of the RAM delay at normal playback speed.
    play_to(&mut md, on + 3 * 162_000_000);
    let mut slot = md.slot();
    md.save(&mut slot).unwrap();
    trace_to(&mut md, &mut trace, on + 3 * 169_000_000);
    let end = trace.obs.entry.expect("never entered cartridge");
    md.load(&mut slot).unwrap();
    // Cuts are exclusive. Include the CPU edge which installs the prefetch pair.
    play_to(&mut md, end + 1);
    (md, trace.obs)
}
fn check_ram(md: &System<Md>, pass: bool) {
    let seed = pattern(65536);
    let work = md.work_ram();
    let stack = if pass { 0xfef8 } else { 0xfefc };
    for range in [0..0xc000, 0xc080..stack, 0xff00..65536] {
        assert!(
            work[range.clone()] == seed[range],
            "work RAM outside trampoline/stack"
        );
    }
    assert!(
        md.sound_ram().iter().copied().eq(pattern(8192)),
        "Z80 RAM changed"
    );
}
fn check_video(md: &System<Md>, pass: bool) {
    let vdp = &md.machine.sys.chips.console.vdp;
    let port = vdp.inspect_ports();
    assert_eq!(port.registers[1], 4);
    assert!(!port.second_word);
    assert_eq!(vdp.dma_phase(), top_vdp::DmaPhase::Idle);
    if pass {
        assert_eq!((port.code, port.address), (1, 0xc7be));
        assert_eq!(port.pending, 6);
        assert_eq!(port.status & 0x03eb, 0x288 | u16::from(md.md_board().pal));
        let regs = port.registers;
        assert_eq!(
            regs[..21],
            [
                4, 4, 0x30, 0x3c, 7, 0x6c, 0, 0, 0, 0, 0xff, 0, 0x81, 0x37, 0, 2, 1, 0, 0, 0, 0
            ]
        );
        assert_eq!(regs[23], 0x80);
    }
    vdp.blocks(|block| {
        let bytes = block.bytes();
        match block.id().key {
            1 => {
                for (offset, &byte) in bytes.iter().enumerate() {
                    let artwork = matches!(offset, 0x0c20..=0x0fff | 0xc594..=0xc5bd | 0xc694..=0xc6bd | 0xc794..=0xc7bd);
                    if !pass || !artwork {
                        assert!(byte == 0, "uncleared VRAM at {offset:x}");
                    }
                }
            }
            2 => {
                let mut expected = [0; 128];
                if pass {
                    expected[2..6].copy_from_slice(&[0x0e, 0xee, 0x0e, 0xe8]);
                }
                assert!(bytes == expected, "CRAM palette");
            }
            3 => assert!(bytes == [0; 80], "VSRAM clear"),
            _ => panic!("unexpected VDP storage")
        }
    });
}
fn handoff(md: &System<Md>, trace: &Trace) {
    let m = &md.machine.sys;
    assert_eq!(trace.phases, [0, 1, 2, 3, 4, 5, 6, 7, 8]);
    assert!(trace.vector_words.iter().all(|&b| b));
    assert_eq!(
        trace.registers,
        [
            0x8004, 0x8114, 0x8230, 0x833c, 0x8407, 0x856c, 0x8600, 0x8700, 0x8800, 0x8900, 0x8aff,
            0x8b00, 0x8c81, 0x8d37, 0x8e00, 0x8f01, 0x9001, 0x9100, 0x9200, 0x93ff, 0x94ff, 0x9500,
            0x9600, 0x9780
        ]
    );
    assert!(trace.dma_armed && trace.fill_started && trace.dma_finished);
    assert_eq!(trace.clear_words, 64 + 40);
    assert_eq!(trace.psg_mute, [0x9f, 0xbf, 0xdf, 0xff]);
    assert_eq!(trace.ram_words, 64);
    assert!(trace.header_reads >= 2);
    assert_eq!(trace.screen_words, 2 + 496 + 57);
    assert_eq!(trace.cart_vectors, [0, 2, 4, 6]);
    assert_eq!(trace.first_fetch, Some(ENTRY));
    assert_eq!(trace.prefetch, [true; 2]);
    assert_eq!(trace.select, [true, false, true]);
    assert_eq!((trace.versions, trace.signatures), (2, 4));
    assert_eq!(md.main_debug_pc(), ENTRY);
    let r = m.island.main.registers();
    assert_eq!(
        r.d,
        [
            0,
            0xffff,
            0xcafe_babe,
            0xffff,
            0x2053_4547,
            0x4794_0003,
            0xffff,
            0x5345_4741
        ]
    );
    assert_eq!(
        r.a,
        [
            ENTRY, 0x78c, 0xa1_4000, 0xa1_4101, 0xc0_0004, 0xc0_0000, 0xa1_0001
        ]
    );
    assert_eq!(
        (r.usp, r.ssp, r.sr, r.ird, r.irc),
        (0, 0xff_fc00, 0x2704, 0x3039, 0x00c0)
    );
    assert_eq!(
        m.island.board.effect_map_inputs(),
        (0, [0, 0], false, false)
    );
    assert!(m.island.board.state.awaiting_release[1]);
    assert_eq!(m.island.board.state.busreq.level, 0);
    let psg = m.chips.console.psg.view();
    assert_eq!((psg.atten, psg.latched), ([15; 4], 7));
    check_ram(md, true);
    check_video(md, true);
}
fn check_stall(md: &System<Md>) {
    let board = &md.machine.sys.island.board.state;
    assert_eq!(board.transactions[0].req().addr, 0xc0_0004);
    assert_eq!(board.route(0).target, decode::Target::Open);
    assert_eq!(board.mode[0], scheduler::Mode::Waiting);
}
fn rejected(fw: &[u8]) {
    // The last header matches " SEG" and fails only on the fifth byte.
    for h in [
        b"XSEGA TEST CART ",
        b"OPEN HOMEBREW   ",
        b" SEGX TEST CART ",
    ] {
        let mut md = boot(fw, h, false, 1);
        let mut t = Inspect::trace(Trace::default(), TableKind::Fast);
        trace_to(&mut md, &mut t, 3 * 10_000_000);
        let pc = md.main_debug_pc();
        assert!((0x200..0x800).contains(&pc));
        trace_to(&mut md, &mut t, 3 * 10_001_000);
        assert_eq!(md.main_debug_pc(), pc);
        assert_eq!(t.obs.select, [true, false]);
        assert!(t.obs.first_fetch.is_none() && t.obs.on.is_none());
        let m = &md.machine.sys;
        assert_eq!(m.island.board.effect_map_inputs(), (0, [0, 0], true, false));
        let r = m.island.main.registers();
        assert_eq!((r.ssp, r.sr & 0x700), (0xff_ff00, 0x700));
        check_video(&md, false);
        check_ram(&md, false);
    }
    let mut md = boot(fw, A, false, 0);
    let mut t = Inspect::trace(Trace::default(), TableKind::Fast);
    trace_to(&mut md, &mut t, 3 * 10_000);
    assert_eq!((t.obs.versions, t.obs.signatures), (1, 0));
    check_stall(&md);
}
// I/O state includes time-stamped port histories. Compare the canonical
// fields at a common cut without adding comparison traits to production I/O.
fn io_bytes(io: &top_io::Io) -> Vec<u8> {
    struct Bytes(Vec<u8>);
    impl top_state::Put for Bytes {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }
    let mut bytes = Bytes(Vec::new());
    top_state::Pod::put(&io.snapshot(), &mut bytes);
    bytes.0
}

fn original() -> Option<Vec<u8>> {
    let Some(path) = std::env::var_os("TOP_MD_TMSS_ROM") else {
        std::eprintln!("skipped: set TOP_MD_TMSS_ROM to the private reference image");
        return None;
    };
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(bytes.len(), 2048);
    assert_eq!(
        alloc::format!("{:x}", Sha1::digest(&bytes)),
        "3f50b76b0529db7f79c396b5e808cc0786ffc311"
    );
    Some(bytes)
}
#[test]
#[ignore = "requires private md-tmss-us.bin in TOP_MD_TMSS_ROM"]
fn tmss_differential() {
    let Some(reference) = original() else { return };
    for pal in [false, true] {
        for header in [A, B] {
            let (mut reference_md, a) = pass(&reference, header, pal);
            let (mut open_md, b) = pass(OPEN_TMSS_ROM, header, pal);
            let visible = |t: &Trace| t.off.unwrap() - t.on.unwrap();
            std::eprintln!(
                "{} {}: reference/open hand-off {}/{} MCLK, visible {}/{} MCLK",
                if pal { "PAL" } else { "NTSC" },
                if header == B { "B" } else { "A" },
                a.entry.unwrap() / 3,
                b.entry.unwrap() / 3,
                visible(&a) / 3,
                visible(&b) / 3
            );
            handoff(&reference_md, &a);
            handoff(&open_md, &b);
            assert_eq!(
                reference_md
                    .machine
                    .sys
                    .chips
                    .console
                    .vdp
                    .inspect_ports()
                    .registers,
                open_md
                    .machine
                    .sys
                    .chips
                    .console
                    .vdp
                    .inspect_ports()
                    .registers
            );
            if a.entry == b.entry {
                let vdp_a = &reference_md.machine.sys.chips.console.vdp;
                let vdp_b = &open_md.machine.sys.chips.console.vdp;
                assert_eq!(vdp_a.inspect_ports(), vdp_b.inspect_ports());
                assert_eq!(vdp_a.raster().scalars(), vdp_b.raster().scalars());
            }
            let common = a.entry.unwrap().max(b.entry.unwrap()) + 3 * 1000;
            for md in [&mut reference_md, &mut open_md] {
                play_to(md, common);
                check_stall(md);
            }
            let m = &reference_md.machine.sys;
            let n = &open_md.machine.sys;
            assert_eq!(m.chips.console.psg.view(), n.chips.console.psg.view());
            assert_eq!(m.chips.console.fm.state(), n.chips.console.fm.state());
            assert_eq!(m.island.sound.state(), n.island.sound.state());
            assert!(
                io_bytes(&m.chips.console.io) == io_bytes(&n.chips.console.io),
                "I/O state at common cut"
            );
            assert!(visible(&a).abs_diff(visible(&b)) <= 3 * 140);
            assert!(a.entry.unwrap().abs_diff(b.entry.unwrap()) <= 3 * 140);
        }
    }
    rejected(&reference);
}
#[test]
fn open_image_rejects_other_headers_and_stalls_on_a_locked_vdp() {
    rejected(OPEN_TMSS_ROM);
}
#[test]
fn tmss_notice_frame() {
    let mut md = boot(OPEN_TMSS_ROM, A, false, 1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    trace_to(&mut md, &mut trace, 3 * 2_000_000);
    assert!(
        trace.obs.on.is_some(),
        "{:?} open PC={:x}",
        trace.obs,
        md.main_debug_pc()
    );
    let start = md.predict_field().unwrap().end;
    play_to(&mut md, start);
    let end = Time::md(md.predict_field().unwrap().end);
    let mut frame = Frame {
        digest: sha2::Sha256::new(),
        last_row: None,
        origin: 0,
        active_start: md.video_active_area().0.start,
        white: [0; 3],
        red: false,
        lines: 0,
    };
    assert_eq!(
        md.run_with_sinks(&mut Play, end, &mut md.slot(), &mut frame, &mut ()),
        RunOutcome::Reached(end)
    );
    assert!(frame.white.iter().all(|n| *n > 0));
    assert!(frame.red);
    assert_eq!(end.edge - start, 3 * 3420 * 262);
    assert_eq!(frame.lines, 263); // The field boundary splits one raster row.
    assert_eq!(
        alloc::format!("{:x}", frame.digest.finalize()),
        "bfa676c377040dc56a0382781cb539626a599737cabd1d646bbb163585c27da2"
    );
}

#[test]
fn open_image_layout_and_branding() {
    let image = OPEN_TMSS_ROM;
    let vector =
        |index: usize| u32::from_be_bytes(image[index * 4..index * 4 + 4].try_into().unwrap());
    assert_eq!(vector(0), 0x00ff_ff00);
    assert!((0x200..0x800).contains(&vector(1)));
    let halt = vector(2);
    assert!((0x200..0x800).contains(&halt));
    assert!((2..64).all(|index| vector(index) == halt));
    let offset = usize::try_from(halt).unwrap();
    assert_eq!(image[offset..offset + 2], [0x60, 0xfe]);

    let mut remaining = *image;
    let notice = concat!(
        "|}~ produced by or",
        "under license from",
        "sega enterprises ltd{"
    )
    .as_bytes(); // '|}~' indexes the red NOT tiles and '{' indexes the period.
    for allowed in [b"SEGA".as_slice(), b" SEG", notice] {
        let mut matches = image
            .windows(allowed.len())
            .enumerate()
            .filter(|(_, w)| *w == allowed);
        let at = matches.next().unwrap().0;
        assert!(matches.next().is_none());
        remaining[at..at + allowed.len()].fill(0);
    }
    for word in [b"sega".as_slice(), b"licen", b"trademark", b"copyright"] {
        assert!(
            !remaining
                .windows(word.len())
                .any(|w| w.eq_ignore_ascii_case(word))
        );
    }
    assert_eq!(OPEN_TMSS_ROM.len(), 2048);
    assert_eq!(OPEN_TMSS_ROM[0x100..0x118], *b"Tower of Power open boot");
    assert!(OPEN_TMSS_ROM[0x118..0x200].iter().all(|&b| b == 0));
}

// A full field, from raster edge to raster edge. Hash every DAC sample
// (including blanking), independent of how the scheduler batches its spans.
struct Frame {
    digest: sha2::Sha256,
    last_row: Option<u16>,
    origin: u64,
    active_start: u16,
    white: [usize; 3],
    red: bool,
    lines: usize,
}
impl top_bus::av::FrameSink for Frame {
    fn span(&mut self, span: top_bus::av::Span, codes: &[top_bus::av::PixelCode]) {
        if self.last_row != Some(span.raster) {
            self.last_row = Some(span.raster);
            self.origin = span.start;
            self.lines += 1;
            self.digest.update(span.raster.to_be_bytes());
        }
        for (i, code) in codes.iter().enumerate() {
            self.digest.update(code.0.to_be_bytes());
            let colour = code.0 & 0xeee;
            if colour == 0 {
                continue;
            }
            let x = (span.start - self.origin + i as u64 * span.period)
                .checked_sub(u64::from(self.active_start))
                .unwrap()
                / 24;
            let row = usize::from(span.raster) / 8;
            assert!(
                (80..248).contains(&x) && matches!(row, 11 | 13 | 15),
                "pixel {x},{}",
                span.raster
            );
            if row == 11 && (88..112).contains(&x) {
                assert_eq!(colour, 0x44e);
                self.red = true;
            } else {
                assert_eq!(colour, 0xeee);
                self.white[(row - 11) / 2] += 1;
            }
        }
    }
}
