// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_bus::{Apply, CycleKind, Size, SourceId};

const NO_REFRESH: WordRamProfile = WordRamProfile {
    refresh_busy: 0,
    arbiter_period: 1,
    refresh_period: 768,
    dma_power_word: 0,
};

fn power(rom: Vec<u8>, id: u64, strict: bool, profile: WordRamProfile) -> System<MdCd> {
    System::power_on_cd_profile(
        Board::EARLY_NTSC,
        rom.into_boxed_slice(),
        0,
        strict,
        NonZeroU64::new(id).unwrap(),
        profile,
    )
    .unwrap()
}

fn words(ram: &mut MemBlock, base: usize, data: &[u16]) {
    for (i, &word) in data.iter().enumerate() {
        assert!(ram.set16(base + i * 2, word));
    }
}

fn req(offset: u32, kind: CycleKind, data: u16) -> CycleReq {
    CycleReq {
        master: sub::SUB,
        addr: 0xff_8000 + offset,
        kind,
        size: Size::Word,
        data: u32::from(data),
        ..CycleReq::default()
    }
}

fn start(board: &mut CdMachine, registers: [u16; 8], edge: u64) {
    board.expansion.island.c.gate.word.command(Port::Main, 2);
    for (i, value) in registers.into_iter().enumerate() {
        let offset = 0x58 + 2 * u32::try_from(i).unwrap();
        board
            .expansion
            .island
            .c
            .gate
            .graphics
            .register(
                offset,
                &req(offset, CycleKind::Write, value),
                edge,
                true,
                board.config.strict,
            )
            .unwrap();
    }
}

fn run(machine: &mut System<MdCd>, exec: &mut Play, edge: u64) {
    assert_eq!(
        machine.run_until(exec, cd(edge), &mut machine.slot()),
        RunOutcome::Reached(cd(edge))
    );
}

#[test]
fn stamp_transforms_use_asymmetric_column_major_art() {
    // At local (2,5), the eight transform codes sample the eight distinct
    // art nibbles below (G4 consensus), for expected colours 1 through 8.
    let samples = [
        (21, 0x10),
        (73, 0x20),
        (106, 0x03),
        (54, 0x04),
        (86, 0x05),
        (117, 0x60),
        (41, 0x70),
        (10, 0x08),
    ];
    for transform in 0..8u16 {
        let mut m = power(loop_rom(), 1, false, NO_REFRESH);
        let board = &mut m.machine.sys;
        words(
            &mut board.expansion.island.c.word,
            0x2000,
            &[transform << 13 | 1],
        );
        words(&mut board.expansion.island.c.word, 0x3000, &[16, 40, 0, 0]);
        words(&mut board.expansion.island.c.word, 0x1000, &[0xabcd]);
        for (byte, value) in samples {
            assert!(board.expansion.island.c.word.set(0x80 + byte, value));
        }
        start(board, [0, 0x800, 0, 0x400, 2, 1, 1, 0xc00], 16);
        run(&mut m, &mut Play, 137);
        let c = &m.machine.sys.expansion.island.c;
        assert_eq!(
            &c.word.bytes()[0x1000..0x1002],
            &[0xab, (u8::try_from(transform).unwrap() + 1) << 4 | 0xd]
        );
    }
}

#[test]
fn stamp_masks_address_all_four_map_geometries() {
    // Sample stamp row 1/column 1 in each of the four map layouts. Only
    // that one entry points to art with a nonzero nibble at local (2,5).
    for (size, map_reg, table_entry, side) in [
        (0, 0x08ff, 0x2222, 16),
        (2, 0x083f, 0x2092, 32),
        (4, 0x9fff, 0x20202, 16),
        (6, 0x7fff, 0x18102, 32),
    ] {
        let mut m = power(loop_rom(), 1, false, NO_REFRESH);
        let b = &mut m.machine.sys;
        words(&mut b.expansion.island.c.word, table_entry, &[4]);
        words(
            &mut b.expansion.island.c.word,
            0x3000,
            &[(side + 2) * 8, (side + 5) * 8, 0, 0],
        );
        assert!(b.expansion.island.c.word.set(0x215, 0x90));
        start(b, [size, map_reg, 0, 0x400, 0, 1, 1, 0xc00], 16);
        run(&mut m, &mut Play, 137);
        assert_eq!(m.machine.sys.expansion.island.c.word.bytes()[0x1000], 0x90);
    }
}

#[test]
fn stamp_fractional_reverse_step_repeat_clip_and_priority() {
    // X starts at 1.5 and steps by -1.5. Samples are 1, 0, -2, -3.
    // The last two select dots 254 and 253 (local 14 and 13) on repeat.
    for (repeat, priority, expected) in [
        (0, 0, [0xa2, 0x10, 0x0f, 0xed]),
        (1, 0, [0xa2, 0x16, 0x5f, 0xed]),
        (0, 1, [0xa2, 0xb0, 0xcf, 0xed]),
        (1, 1, [0xa2, 0xb6, 0xcf, 0xed]),
        (0, 2, [0xa2, 0x10, 0xcf, 0xed]),
    ] {
        let mut m = power(loop_rom(), 1, false, NO_REFRESH);
        let b = &mut m.machine.sys;
        words(&mut b.expansion.island.c.word, 0x2000, &[1]);
        words(&mut b.expansion.island.c.word, 0x201e, &[1]);
        words(&mut b.expansion.island.c.word, 0x80, &[0x1200]);
        words(&mut b.expansion.island.c.word, 0xc2, &[0x0560]);
        words(&mut b.expansion.island.c.word, 0x3000, &[12, 0, 0xf400, 0]);
        words(&mut b.expansion.island.c.word, 0x1000, &[0xa0b0, 0xcfed]);
        start(b, [repeat, 0x800, 0, 0x400, 1, 4, 1, 0xc00], 16);
        b.expansion
            .island
            .c
            .gate
            .word
            .command(Port::Sub, priority << 3);
        run(&mut m, &mut Play, 203);
        assert_eq!(
            &m.machine.sys.expansion.island.c.word.bytes()[0x1000..0x1004],
            &expected
        );
    }
}

fn alias_board(id: u64, strict: bool) -> System<MdCd> {
    let mut m = power(loop_rom(), id, strict, NO_REFRESH);
    let b = &mut m.machine.sys;
    words(&mut b.expansion.island.c.word, 0x2000, &[1]);
    words(&mut b.expansion.island.c.word, 0x80, &[0x2345, 0x6789]);
    // With DOT=3 and H=5, the first packed write changes art dot 3
    // from 5 to 2. Subsequent samples of 3 then see the new nibble.
    words(&mut b.expansion.island.c.word, 0x3000, &[0, 0, 3 * 2048, 0]);
    // Dot 6 lies in the same stamp, dot 9 in the next 8x8 cell,
    // dot 12 is one byte farther along in that cell.
    words(&mut b.expansion.island.c.word, 0xc0, &[0x0a00, 0xb000]);
    start(b, [0, 0x800, 0, 0x20, 3, 5, 1, 0xc00], 16);
    b.expansion
        .island
        .c
        .gate
        .register(Port::Sub, 0x32, &req(0x32, CycleKind::Write, 2), 0)
        .unwrap();
    m
}

fn stamp_writes(trace: &Trace) -> Vec<(u64, u32, u32)> {
    trace
        .0
        .iter()
        .filter_map(|(_, a)| match a {
            Apply {
                source: SourceId::Master(5),
                class: top_bus::Class::Change,
                at,
                addr,
                written,
                ..
            } => Some((at.edge, *addr, *written)),
            _ => None,
        })
        .collect()
}

fn stamp_samples(trace: &Trace, edges: core::ops::Range<u64>) -> Vec<u64> {
    trace
        .0
        .iter()
        .map(|(_, a)| a)
        .filter(|a| {
            a.source == SourceId::Master(graphics::MASTER)
                && a.class == top_bus::Class::Sample
                && a.at.domain == top_time::DomainId::Cd
                && edges.contains(&a.at.edge)
        })
        .map(|a| a.at.edge)
        .collect()
}

#[test]
fn stamp_partial_word_alias_is_visible_at_each_cut_and_after_reload() {
    let mut exact = alias_board(1, false);
    let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    let mut play = alias_board(2, false);
    let mut whole = alias_board(3, false);
    let mut file_tools = play.cd_file_tools().unwrap();
    let mut file = alloc::vec![0; file_tools.size_bound()];
    let mut positional = crate::Scratch::new(MdCd::scalar_seed(&play.machine.sys));
    let mut image = alloc::vec![0; play.cd_positional_len()];
    // Grant at 16, four vector reads, two reads for the first dot,
    // first store at 100, last store at 208. Cuts flank each store.
    for (index, cut) in [5, 19, 33, 65, 93, 105, 149, 199, 213, 281]
        .into_iter()
        .enumerate()
    {
        run(&mut play, &mut Play, cut);
        assert_eq!(
            exact.run_until(&mut reference, cd(cut), &mut exact.slot()),
            RunOutcome::Reached(cd(cut))
        );
        assert_eq!(digest(&mut play), digest(&mut exact), "cut {cut}");
        let board = &play.machine.sys.expansion.island.c;
        let old = if cut < 100 { 0x2345u16 } else { 0x2342u16 };
        let next = if cut < 208 { 0x6789u16 } else { 0x28ab_u16 };
        assert_eq!(
            &board.word.bytes()[0x80..0x84],
            &[old.to_be_bytes(), next.to_be_bytes()].concat()
        );
        assert_eq!(board.gate.level(), u8::from(cut > 208));
        let status = board.gate.graphics;
        let mut status = status;
        assert_eq!(
            status
                .register(0x58, &req(0x58, CycleKind::Read, 0), cut, true, false)
                .unwrap(),
            if cut < 208 { 0x8000 } else { 0 }
        );
        play.encode_cd(&mut image, &mut positional).unwrap();
        let size = play.save_cd_file(&mut file, &mut file_tools).unwrap();
        play = power(loop_rom(), 4 + index as u64, false, NO_REFRESH);
        play.decode_cd(&image, &mut positional).unwrap();
        assert_eq!(digest(&mut play), digest(&mut exact));
        play.load_cd_file(&file[..size], &mut file_tools).unwrap();
        assert_eq!(digest(&mut play), digest(&mut exact));
    }
    run(&mut whole, &mut Play, 281);
    assert_eq!(digest(&mut play), digest(&mut whole));
    assert_eq!(
        stamp_writes(&reference.obs),
        [(100, 0x80080, 0x2342), (208, 0x80082, 0x28ab)]
    );
    assert_eq!(play.machine.sys.expansion.island.c.gate.iack(1), 25);
    assert_eq!(play.machine.sys.expansion.island.c.gate.level(), 0);
}

#[test]
fn stamp_strict_stops_on_a_pending_aliased_fetch() {
    let mut m = alias_board(1, true);
    let result = m.run_until(&mut Play, cd(173), &mut m.slot());
    assert_eq!(
        result,
        RunOutcome::UnknownHardware {
            cut: cd(124),
            evidence: Unknown::StampSample.evidence(),
        }
    );
    assert_eq!(
        &m.machine.sys.expansion.island.c.word.bytes()[0x80..0x84],
        &[0x23, 0x42, 0x67, 0x89]
    );
}

#[test]
fn stamp_strict_stops_on_a_v_poll_during_a_job() {
    // U-0233: the G7 bulletin lets V read 0 during the last line, while
    // the comparison model decrements it on each line's final store.
    let mut m = power(loop_rom(), 1, true, NO_REFRESH);
    let b = &mut m.machine.sys;
    let read = |g: &mut graphics::Graphics, offset| {
        g.register(offset, &req(offset, CycleKind::Read, 0), 16, true, true)
    };
    assert_eq!(read(&mut b.expansion.island.c.gate.graphics, 0x64), Ok(0));
    start(b, [0, 0x800, 0, 0x400, 0, 1, 1, 0xc00], 16);
    let g = &mut b.expansion.island.c.gate.graphics;
    assert_eq!(read(g, 0x64), Err(Unknown::GraphicsLatches));
    assert_eq!(read(g, 0x58), Ok(0x8000));
    assert_eq!(
        g.register(0x64, &req(0x64, CycleKind::Read, 0), 16, true, false),
        Ok(1)
    );
}

fn stamp_events(m: &mut System<MdCd>) -> Vec<bool> {
    use crate::{DiagnosticEvent, DiagnosticMachine as _};

    let mut stamp = Vec::new();
    m.drain_diagnostics(&mut |event| {
        if let DiagnosticEvent::Stamp { active } = event {
            stamp.push(active);
        }
    });
    stamp
}

#[test]
#[allow(clippy::too_many_lines)]
fn stamp_start_waits_for_main_to_finish_the_vector_and_grant_2m() {
    use crate::DiagnosticMachine as _;

    // G10 comparison model (single-source). Main finishes the vector
    // after TVBA, then grants Word RAM. Only the second dot is nonzero.
    let mut rom = loop_rom();
    let mut main = alloc::vec![0x4e71u16; 90];
    main.extend([
        0x33fc, 8, 0x0060, 0x3000, // X = 1.0 at the vector base
        0x13fc, 2, 0x00a1, 0x2003, // DMNA
        0x60fe,
    ]);
    for (out, word) in rom[0x100..].chunks_exact_mut(2).zip(main) {
        out.copy_from_slice(&word.to_be_bytes());
    }
    let build = |id, strict| {
        let mut m = power(rom.clone(), id, strict, NO_REFRESH);
        let c = &mut m.machine.sys.expansion.island.c;
        c.gate.released = true;
        c.gate.requested = false;
        words(&mut c.ram, 0, &[7, 0xfff0, 0, 0x0100]);
        words(&mut c.ram, 25 * 4, &[0, 0x0200]);
        words(
            &mut c.ram,
            0x100,
            &[
                0x33fc, 0x0800, 0x00ff, 0x805a, // map
                0x33fc, 0x0400, 0x00ff, 0x805e, // destination
                0x33fc, 1, 0x00ff, 0x8062, // H
                0x33fc, 1, 0x00ff, 0x8064, // V
                0x33fc, 2, 0x00ff, 0x8032, // enable IRQ1
                0x33fc, 0x0c00, 0x00ff, 0x8066, // TVBA while Main owns 2M
                0x33f9, 0x00ff, 0x8058, 0x00ff, 0x8020, // report GRON
                0x4e72, 0x2000, // wait for IRQ1
                0x60fe,
            ],
        );
        words(
            &mut c.ram,
            0x200,
            &[0x33fc, 1, 0x00ff, 0x8022, 0x4e72, 0x2700],
        );
        words(&mut c.word, 0x80, &[0x0700]);
        words(&mut c.word, 0x1000, &[0xabcd]);
        words(&mut c.word, 0x2000, &[1]);
        m
    };
    let status = |c: &mut sub::Island, offset| {
        c.gate
            .register(Port::Sub, offset, &req(offset, CycleKind::Read, 0), 0)
            .unwrap()
    };
    let mut play = build(1, false);
    let mut exact = build(2, false);
    play.set_diagnostics(true);
    exact.set_diagnostics(true);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    for cut in [1400, 5000] {
        run(&mut play, &mut Play, cut);
        assert_eq!(
            exact.run_until(&mut reference, cd(cut), &mut exact.slot()),
            RunOutcome::Reached(cd(cut))
        );
        for m in [&mut play, &mut exact] {
            let waiting = cut == 1400;
            let expected: &[bool] = if waiting { &[] } else { &[true, false] };
            assert_eq!(stamp_events(m), expected);
            let c = &mut m.machine.sys.expansion.island.c;
            assert_eq!(status(c, 0x20), 0x8000);
            assert_eq!(status(c, 0x22), u16::from(!waiting));
            assert_eq!(c.gate.graphics.active(), waiting);
            assert_eq!(c.gate.level(), 0);
            let v = req(0x64, CycleKind::Read, 0);
            assert_eq!(
                c.gate.graphics.register(0x64, &v, cut, true, false),
                Ok(u16::from(waiting))
            );
            let expected = if waiting { [0xab, 0xcd] } else { [0x7b, 0xcd] };
            assert_eq!(&c.word.bytes()[0x1000..0x1002], &expected);
            if waiting {
                assert_eq!(m.machine.sys.split_port().1.stamp_deadline(), None);
                let mut tools = m.cd_file_tools().unwrap();
                let mut file = alloc::vec![0; tools.size_bound()];
                let size = m.save_cd_file(&mut file, &mut tools).unwrap();
                *m = build(4, false);
                m.load_cd_file(&file[..size], &mut tools).unwrap();
                m.set_diagnostics(true);
            }
        }
    }
    for strict in [true, false] {
        let mut m = build(3, strict);
        if !strict {
            m.machine
                .sys
                .expansion
                .island
                .c
                .gate
                .word
                .command(Port::Sub, 4); // 1M
        }
        let result = m.run_until(&mut Play, cd(1400), &mut m.slot());
        assert!(
            matches!(result, RunOutcome::UnknownHardware { evidence, .. }
            if evidence == Unknown::WordRam.evidence()),
            "{result:?}"
        );
        assert!(!m.machine.sys.expansion.island.c.gate.graphics.active());
    }
}

#[test]
fn stamp_release_moves_only_a_waiting_beat_to_the_release_edge() {
    // A stalled beat resumes at the release edge, never at its stale
    // earlier deadline. A granted beat keeps its own end.
    let mut m = power(loop_rom(), 1, false, NO_REFRESH);
    let b = &mut m.machine.sys;
    start(b, [0, 0x800, 0, 0x400, 0, 1, 1, 0xc00], 16);
    let g = &mut b.expansion.island.c.gate.graphics;
    assert_eq!(g.deadline(false, NO_REFRESH), None);
    g.release(2047);
    assert_eq!(g.deadline(true, NO_REFRESH), Some(2047));
    g.release(1000);
    assert_eq!(g.deadline(true, NO_REFRESH), Some(2047));
    g.grant(2047, None, false).unwrap();
    g.release(2050);
    assert_eq!(g.occupied_until(), Some(2059));
    assert_eq!(g.deadline(false, NO_REFRESH), Some(2059));
}

fn handoff_rom() -> Vec<u8> {
    let mut rom = loop_rom();
    let mut offset = 0x100;
    for word in [
        0x13fcu16, 2, 0x00a1, 0x2003, // DMNA (2M to Sub)
        0x13fc, 1, 0x00a1, 0x2001, // release Sub reset
        0x0c79, 0x1111, 0x00a1, 0x2020, 0x66f6, // wait for Sub's RET notice
        0x33f9, 0x0060, 0x1000, 0x00a1, 0x2010, // read first image word
        0x4e71, 0x4e71, 0x13fc, 2, 0x00a1, 0x2003, // DMNA again
        0x60fe,
    ] {
        rom[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
        offset += 2;
    }
    rom
}

fn handoff_board(id: u64) -> System<MdCd> {
    handoff_board_with(id, 4, Board::EARLY_NTSC, true)
}

// `nops` sets when Sub's contending read selects Word RAM: each NOP is one
// four-clock fetch from PRG-RAM, 16 CD ticks. `hold` keeps a Sub read
// waiting on Word RAM through Main's DMNA.
fn handoff_board_with(id: u64, nops: usize, board: Board, hold: bool) -> System<MdCd> {
    let mut m = System::power_on_cd_profile(
        board,
        handoff_rom().into_boxed_slice(),
        0,
        false,
        NonZeroU64::new(id).unwrap(),
        WordRamProfile::default(),
    )
    .unwrap();
    let c = &mut m.machine.sys.expansion.island.c;
    words(&mut c.ram, 0, &[7, 0xfff0, 0, 0x0100]);
    words(&mut c.ram, 25 * 4, &[0, 0x0200]);
    let mut code = alloc::vec![
        0x33fc, 0x0800, 0x00ff, 0x805a, // map at $2000
        0x33fc, 0x0400, 0x00ff, 0x805e, // image at $1000
        0x33fc, 44, 0x00ff, 0x8062, // 44 dots, 11 writes
        0x33fc, 1, 0x00ff, 0x8064, 0x33fc, 2, 0x00ff, 0x8032, // enable IRQ1
        0x33fc, 0x0c00, 0x00ff, 0x8066, // start
    ];
    code.extend(core::iter::repeat_n(0x4e71u16, nops));
    code.extend([
        0x33f9, 0x0008, 0x1000, 0x00ff, 0x8022, // contending read
        0x13fc, 1, 0x00ff, 0x8003, // RET
        0x33fc, 0x1111, 0x00ff, 0x8020,
    ]);
    if hold {
        code.extend([0x33f9, 0x0008, 0x1000, 0x00ff, 0x8024]); // holds /AS through DMNA
    }
    code.extend([0x4e72, 0x2000, 0x60fe]); // wait for IRQ1
    words(&mut c.ram, 0x100, &code);
    words(
        &mut c.ram,
        0x200,
        &[0x33fc, 0x2222, 0x00ff, 0x8026, 0x4e72, 0x2700],
    );
    words(&mut c.word, 0x80, &[0x9000]);
    words(&mut c.word, 0x2000, &[1]);
    m
}

fn assert_play_handoff_results(play: &mut System<MdCd>) {
    for i in 0..11usize {
        let addr = 0x1000 + (i / 2) * 32 + (i % 2) * 2;
        assert_eq!(
            &play.machine.sys.expansion.island.c.word.bytes()[addr..addr + 2],
            &0x9999u16.to_be_bytes(),
            "Play stamp write {i} at {addr:#x}"
        );
    }
    for (offset, expected, label) in [
        (0x26, 0x2222, "Play IRQ1 status write"),
        (0x20, 0x1111, "Play RET status write"),
        (0x24, 0x9999, "Play resumed Word RAM read"),
        (0x10, 0x9999, "Play Main Word RAM read"),
    ] {
        assert_eq!(
            play.machine
                .sys
                .expansion
                .island
                .c
                .gate
                .register(Port::Sub, offset, &req(offset, CycleKind::Read, 0), 3599)
                .unwrap(),
            expected,
            "{label}"
        );
    }
    assert!(!play.machine.sys.expansion.island.c.gate.graphics.active());
    assert_eq!(play.machine.sys.expansion.island.c.gate.level(), 0);
}

#[test]
fn stamp_cpu_contention_handoff_and_irq_use_the_live_bus() {
    let mut play = handoff_board(1);
    let mut exact = handoff_board(2);
    let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    let mut tools = play.cd_file_tools().unwrap();
    let mut file = alloc::vec![0; tools.size_bound()];
    // Odd cuts (both domain grids), between arbitrations and writes.
    for (i, cut) in [181, 791, 1021, 1189, 1343, 1501, 1681, 2059, 2803, 3599]
        .into_iter()
        .enumerate()
    {
        run(&mut play, &mut Play, cut);
        assert_eq!(
            exact.run_until(&mut reference, cd(cut), &mut exact.slot()),
            RunOutcome::Reached(cd(cut))
        );
        let before = digest(&mut play);
        let used = play.save_cd_file(&mut file, &mut tools).unwrap();
        play = power(
            handoff_rom(),
            3 + i as u64,
            false,
            WordRamProfile::default(),
        );
        play.load_cd_file(&file[..used], &mut tools).unwrap();
        assert_eq!(digest(&mut play), before, "cut {cut}");
    }
    let writes = stamp_writes(&reference.obs);
    assert_eq!(writes.len(), 11);
    for (i, &(_, addr, value)) in writes.iter().enumerate() {
        let i = u32::try_from(i).unwrap();
        assert_eq!(addr, 0x81000 + i / 2 * 32 + i % 2 * 2);
        assert_eq!(value, 0x9999);
    }
    let event = |master, addr, kind| {
        reference
            .obs
            .0
            .iter()
            .map(|(_, apply)| apply)
            .find(|a| a.source == SourceId::Master(master) && a.addr == addr && a.class == kind)
            .unwrap()
    };
    let main_read = event(0, 0x60_1000, top_bus::Class::Sample);
    let sub_read = event(sub::SUB, 0x08_1000, top_bus::Class::Sample);
    assert_eq!(main_read.sampled, 0x9999);
    assert_eq!(sub_read.sampled, 0);
    assert!(sub_read.at.edge < writes[0].0);
    let resumed_read = reference
        .obs
        .0
        .iter()
        .map(|(_, apply)| apply)
        .filter(|a| {
            a.source == SourceId::Master(sub::SUB)
                && a.addr == 0x08_1000
                && a.class == top_bus::Class::Sample
        })
        .nth(1)
        .unwrap();
    assert_eq!(resumed_read.sampled, 0x9999);
    let ret = event(sub::SUB, 0xff_8003, top_bus::Class::Change).at.edge;
    let time = DomainTimebase::new(play.machine.sys.config.epoch);
    // Hand-derived on the G8/G9 comparison budget (12 ticks per beat) from
    // the TVBA effect at 1120: vectors end at 1168, dots 0-2 take beats
    // to 1240. Sub's read selected at 1232 and holds the store until its
    // end at 1248, so dot 3 runs 1248..1272 and the first store lands at
    // 1284. RET at 1376 lets the dot-7 art beat granted at 1368 finish at
    // 1380. DMNA (MD 6594) releases on CD edge 2047. The held Sub read
    // restarts there and samples at 2048. The ASIC store, already pending,
    // waits for that holder and lands at 2048 + 12.
    assert_eq!(sub_read.at.edge, 1248);
    assert_eq!(ret, 1376);
    assert_eq!(resumed_read.at.edge, 2048);
    assert_eq!(writes[0].0, 1284);
    assert_eq!(writes[1].0, 2060);
    assert_eq!(stamp_samples(&reference.obs, ret..2060), [1380]);
    assert!(writes.iter().any(|&(edge, _, _)| edge < ret));
    assert!(
        writes
            .iter()
            .any(|&(edge, _, _)| time.cmp(cd(edge), main_read.at).is_gt())
    );
    assert!(
        writes
            .iter()
            .all(|&(edge, _, _)| edge <= ret || time.cmp(cd(edge), main_read.at).is_gt())
    );
    let irq = event(sub::SUB, 0xff_8026, top_bus::Class::Change);
    assert_eq!(irq.written, 0x2222);
    assert!(irq.at.edge > writes.last().unwrap().0);
    assert!(reference.obs.1.iter().any(|event| matches!(
        event,
        top_bus::Event::Cycle {
            kind: CycleKind::Iack,
            data: 25,
            ..
        }
    )));
    assert_play_handoff_results(&mut play);
}

#[test]
fn stamp_refresh_delays_a_new_start_and_old_irq_clears_on_mask() {
    // At 768 a fetch reaches the chosen 12-edge refresh window. Its
    // grant is 780, so 7 beats for one dot finish at 864.
    let setup = |id, strict, profile| {
        let mut m = power(loop_rom(), id, strict, profile);
        let b = &mut m.machine.sys;
        words(&mut b.expansion.island.c.word, 0x2000, &[1]);
        words(&mut b.expansion.island.c.word, 0x80, &[0x7000]);
        start(b, [0, 0x800, 0, 0x400, 0, 1, 1, 0xc00], 768);
        m
    };
    let mut m = setup(1, false, WordRamProfile::default());
    let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    let c = &mut m.machine.sys.expansion.island.c;
    let mask = req(0x32, CycleKind::Write, 2);
    c.gate.register(Port::Sub, 0x32, &mask, 0).unwrap();
    c.gate.stamp_done();
    assert_eq!(c.gate.level(), 1);
    c.gate
        .register(Port::Sub, 0x32, &CycleReq { data: 0, ..mask }, 0)
        .unwrap();
    c.gate.register(Port::Sub, 0x32, &mask, 0).unwrap();
    assert_eq!(c.gate.level(), 0);
    c.gate
        .register(Port::Sub, 0x32, &CycleReq { data: 0, ..mask }, 0)
        .unwrap();
    assert_eq!(
        m.run_until(&mut reference, cd(879), &mut m.slot()),
        RunOutcome::Reached(cd(879))
    );
    assert_eq!(stamp_writes(&reference.obs), [(864, 0x81000, 0x7000)]);
    m.machine
        .sys
        .expansion
        .island
        .c
        .gate
        .register(Port::Sub, 0x32, &mask, 879)
        .unwrap();
    assert_eq!(m.machine.sys.expansion.island.c.gate.level(), 0);

    let mut strict = setup(2, true, WordRamProfile::default());
    assert_eq!(
        strict.run_until(&mut Play, cd(879), &mut strict.slot()),
        RunOutcome::UnknownHardware {
            cut: cd(780),
            evidence: Unknown::Refresh.evidence(),
        }
    );
    let mut strict_finish = setup(3, true, NO_REFRESH);
    assert_eq!(
        strict_finish.run_until(&mut Play, cd(879), &mut strict_finish.slot()),
        RunOutcome::UnknownHardware {
            cut: cd(852),
            evidence: Unknown::GraphicsLatches.evidence(),
        }
    );
    let c = &strict_finish.machine.sys.expansion.island.c;
    assert!(c.gate.graphics.active());
    assert_eq!(&c.word.bytes()[0x1000..0x1002], &[0, 0]);
}

#[test]
fn stamp_offsets_spill_and_wrap_at_the_end_of_word_ram() {
    // Image base $3ffe0, DOT=7, LINE=7, one cell per column. Line
    // zero writes the last RAM word then wraps into cell x=1 row 7.
    // On line one, y=8 spills into the next cell's row zero.
    let mut m = power(loop_rom(), 1, false, NO_REFRESH);
    let b = &mut m.machine.sys;
    words(&mut b.expansion.island.c.word, 0x2000, &[1]);
    words(&mut b.expansion.island.c.word, 0x80, &[0x1234, 0x5678]);
    words(
        &mut b.expansion.island.c.word,
        0x3000,
        &[0, 0, 0x0800, 0, 16, 0, 0x0800, 0],
    );
    words(&mut b.expansion.island.c.word, 0x3fffe, &[0xaaa0]);
    words(&mut b.expansion.island.c.word, 0x1c, &[0x0bbb]);
    words(&mut b.expansion.island.c.word, 2, &[0xccc0]);
    words(&mut b.expansion.island.c.word, 0x20, &[0x0ddd]);
    start(b, [0, 0x800, 0, 0xfff8, 63, 2, 2, 0xc00], 16);
    let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    assert_eq!(
        m.run_until(&mut reference, cd(269), &mut m.slot()),
        RunOutcome::Reached(cd(269))
    );
    assert_eq!(
        stamp_writes(&reference.obs),
        [
            (100, 0xbfffe, 0xaaa1),
            (136, 0x8001c, 0x2bbb),
            (220, 0x80002, 0xccc3),
            (256, 0x80020, 0x4ddd),
        ]
    );
}

#[test]
fn stamp_resumes_on_the_dmna_release_edge_without_a_holder() {
    // Same job and handoff, but Sub waits in STOP after RET. DMNA
    // (MD 6594) releases on CD edge 2047 and nothing else claims the
    // store, so the pending store starts there and lands at 2059.
    let mut m = handoff_board_with(1, 4, Board::EARLY_NTSC, false);
    let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    assert_eq!(
        m.run_until(&mut reference, cd(2101), &mut m.slot()),
        RunOutcome::Reached(cd(2101))
    );
    assert_eq!(
        stamp_writes(&reference.obs),
        [(1284, 0x81000, 0x9999), (2059, 0x81002, 0x9999)]
    );
}

#[test]
fn stamp_tie_with_a_fresh_sub_select_follows_the_composition_rank() {
    // Two more NOPs move Sub's Word RAM read select from 1232 to 1264,
    // the edge where the ASIC's first store beat (beat 12 after the start
    // at 1120) asks for the store. Default rank grants Sub first: it
    // samples the old word at 1280 and the store lands at 1280 + 12.
    // The reverse rank grants the store first (1264..1276), and Sub's
    // read, released at 1276, samples the stored word on its own edge.
    for (reverse, sampled, store) in [(false, 0, 1292), (true, 0x9999, 1276)] {
        let board = Board {
            reverse_priority: reverse,
            ..Board::EARLY_NTSC
        };
        let mut m = handoff_board_with(1, 6, board, true);
        let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        assert_eq!(
            m.run_until(&mut reference, cd(1301), &mut m.slot()),
            RunOutcome::Reached(cd(1301))
        );
        let sub_read = reference
            .obs
            .0
            .iter()
            .map(|(_, apply)| apply)
            .find(|a| {
                a.source == SourceId::Master(sub::SUB)
                    && a.addr == 0x08_1000
                    && a.class == top_bus::Class::Sample
            })
            .unwrap();
        assert_eq!(
            (sub_read.at.edge, sub_read.sampled),
            (1280, sampled),
            "reverse {reverse}"
        );
        assert_eq!(
            stamp_writes(&reference.obs),
            [(store, 0x81000, 0x9999)],
            "reverse {reverse}"
        );
    }
}

#[test]
fn stamp_strict_stops_on_word_ram_contention_in_either_order() {
    // U-0021: the comparison timetable for contention is not hardware.
    // 4 NOPs: Sub's read selects at 1232 inside the beat granted at 1228.
    // 6 NOPs: Sub and the ASIC select together at 1264. With the default
    // rank the ASIC finds Sub holding the store; with the reverse rank Sub
    // finds the ASIC's beat granted on the same edge.
    for (nops, reverse, cut) in [(4, false, 1232), (6, false, 1264), (6, true, 1264)] {
        let board = Board {
            reverse_priority: reverse,
            ..Board::EARLY_NTSC
        };
        // Strict from power-on stops at Main's Sub reset release (U-0023),
        // so switch at an odd cut after the start and before either edge.
        let mut m = handoff_board_with(1, nops, board, true);
        run(&mut m, &mut Play, 1201);
        m.machine.sys.config.strict = true;
        assert_eq!(
            m.run_until(&mut Play, cd(1501), &mut m.slot()),
            RunOutcome::UnknownHardware {
                cut: cd(cut),
                evidence: Unknown::WordRam.evidence(),
            },
            "nops {nops}, reverse {reverse}"
        );
    }
}

#[cfg(feature = "serial-measurement")]
#[test]
fn stamp_work_counts_reads_writes_dots_and_contention() {
    use crate::measurement::CdWork;
    let mut m = handoff_board(1);
    let mut count = Count::default();
    assert_eq!(
        m.run_until(&mut count, cd(3599), &mut m.slot()),
        RunOutcome::Reached(cd(3599))
    );
    assert_eq!(count.0[CdWork::StampRead as usize], 92);
    assert_eq!(count.0[CdWork::StampWrite as usize], 11);
    assert_eq!(count.0[CdWork::StampDot as usize], 44);
    let waits = count.0[CdWork::StampWait as usize];
    assert!(waits > 0);
    std::println!("stamp job: 92 reads, 11 writes, 44 dots, {waits} contested waits");
}

#[test]
fn stamp_occupancy_delays_a_staged_cdc_word() {
    let build = |id| {
        let mut s = power(loop_rom(), id, false, NO_REFRESH);
        let b = &mut s.machine.sys;
        words(&mut b.expansion.island.c.buffer, 0, &[0x1234]);
        words(&mut b.expansion.island.c.word, 0x4000, &[0xbeef]);
        program_cdc(&mut b.expansion.island.c, 0, 7, 1, &[0x42, 1, 0, 0, 0, 1]);
        b.expansion
            .island
            .c
            .cdc
            .register(Port::Sub, 10, &bus_write(0, 0x800), 0, false)
            .unwrap();
        start(b, [0, 0x800, 0, 0x400, 0, 1, 1, 0xc00], 16);
        s
    };
    let mut play = build(1);
    let mut exact = build(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    for edge in [17, 35, 39, 59, 101, 141] {
        let cut = cd(edge);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(digest(&mut play), digest(&mut exact));
        let c = &play.machine.sys.expansion.island.c;
        assert_eq!(
            &c.word.bytes()[0x4000..0x4002],
            &if edge <= 101 { 0xbeef_u16 } else { 0x1234 }.to_be_bytes()
        );
        let mut slot = play.slot();
        play.save(&mut slot).unwrap();
        play = build(3 + edge);
        play.load(&mut slot).unwrap();
        assert_eq!(digest(&mut play), digest(&mut exact));
    }
}

#[test]
fn combined_word_ram_attribution_joins_main_sub_cdc_and_stamp() {
    let mut rom = loop_rom();
    rom[0x100..0x10a].copy_from_slice(&[
        0x13, 0xfc, 0, 0x56, 0, 0x60, 0x10, 0x01, // MOVE.B #$56,$601001
        0x60, 0xfe,
    ]);
    let mut system = power(rom, 1, false, NO_REFRESH);
    let b = &mut system.machine.sys;
    words(&mut b.expansion.island.c.buffer, 0, &[0x1234]);
    words(&mut b.expansion.island.c.word, 0x1000, &[0xbeef]);
    let timebase = b.config.timebase();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let first = cd(500);
    let first_md = timebase.align_up(&MD, first);
    let mut exec = Execution::new(&mut trace, first_md, MdCd::table(TableKind::Exact));
    assert_eq!(
        b.with_cd_bank(&mut exec, true, |b, exec| b.advance(exec, 0, first)),
        Ok(())
    );
    assert_eq!(b.expansion.island.c.word.bytes()[0x1001], 0x56);

    program_cdc(
        &mut b.expansion.island.c,
        first.edge,
        7,
        1,
        &[0x42, 1, 0, 0, 0, 1],
    );
    b.expansion
        .island
        .c
        .cdc
        .register(Port::Sub, 10, &bus_write(0, 0x200), first.edge, false)
        .unwrap();
    start(b, [0, 0x800, 0, 0x400, 0, 1, 1, 0xc00], first.edge + 16);
    b.expansion.island.c.gate.released = true;
    b.expansion.island.c.gate.requested = false;
    words(&mut b.expansion.island.c.ram, 0, &[7, 0xfff0, 0, 0x100]);
    words(
        &mut b.expansion.island.c.ram,
        0x100,
        &[0x13fc, 0x78, 0x0008, 0x1001, 0x60fe],
    );

    let target = cd(2000);
    let mut exec = Execution::new(
        &mut trace,
        timebase.align_up(&MD, target),
        MdCd::table(TableKind::Exact),
    );
    assert_eq!(
        b.with_cd_bank(&mut exec, true, |b, exec| b.advance(exec, first_md, target)),
        Ok(())
    );
    let writes: Vec<_> = trace
        .obs
        .0
        .iter()
        .filter(|(storage, a)| {
            *storage == crate::Storage::CdWordRam as u16
                && a.class == top_bus::Class::Change
                && a.addr == 0x1001
        })
        .map(|(_, a)| (a.source, a.order, a.at, a.written))
        .collect();
    assert_eq!(writes.len(), 4);
    assert_eq!(
        writes
            .iter()
            .map(|x| (x.0, x.2.domain, x.3))
            .collect::<Vec<_>>(),
        [
            (SourceId::Master(0), DomainId::Md, 0x56),
            (SourceId::Master(9), DomainId::Cd, 0x56),
            (SourceId::Master(8), DomainId::Cd, 0x34),
            (SourceId::Master(7), DomainId::Cd, 0x78),
        ]
    );
    assert_eq!((writes[1].1, writes[2].1), (246, 247));
    assert!(
        writes
            .windows(2)
            .all(|pair| timebase.cmp(pair[0].2, pair[1].2).is_lt())
    );
    assert_eq!(
        &b.expansion.island.c.word.bytes()[0x1000..0x1002],
        &[0x12, 0x78]
    );
}

#[test]
fn play_mid_run_stamp_start_delivers_irq1() {
    // Sub starts a short stamp job mid-slice, reads Word RAM past completion
    // (exercising SubPlayBus Word RAM stamp completion delivery), and waits for IRQ1.
    let mut m = power(loop_rom(), 1, false, NO_REFRESH);
    {
        let c = &mut m.machine.sys.expansion.island.c;
        c.gate.word.command(Port::Main, 2); // 2M Sub-owned
        c.gate.released = true;
        c.gate.requested = false;
        words(&mut c.ram, 0, &[7, 0xfff0, 0, 0x0100]);
        words(&mut c.ram, 25 * 4, &[0, 0x0200]); // IRQ1 autovector
        let mut code = alloc::vec![
            0x33fc, 0x0800, 0x00ff, 0x805a, // map at $2000
            0x33fc, 0x0400, 0x00ff, 0x805e, // image at $1000
            0x33fc, 1, 0x00ff, 0x8062, // 1 dot
            0x33fc, 1, 0x00ff, 0x8064, // 1 line
            0x33fc, 2, 0x00ff, 0x8032, // enable IRQ1
            0x33fc, 0x0c00, 0x00ff, 0x8066, // start stamp mid-run
        ];
        // Wait past the 1-dot stamp (~110 CD ticks) in PRG RAM, then read Word RAM and STOP.
        code.extend(core::iter::repeat_n(0x4e71u16, 12));
        code.extend([
            0x3039, 0x0008, 0x1000, // MOVE.W $081000, D0 (Word RAM hit after stamp finish)
            0x4e72, 0x2000, // STOP #$2000 (enable IRQ1)
            0x60fe,
        ]);
        words(&mut c.ram, 0x100, &code);
        words(
            &mut c.ram,
            0x200,
            &[0x33fc, 0x2222, 0x00ff, 0x8026, 0x4e72, 0x2700],
        );
        words(&mut c.word, 0x80, &[0x7000]);
        words(&mut c.word, 0x2000, &[1]);
    }
    let one_line = Time::md(3420 * 3);
    assert_eq!(
        m.run_until(&mut Play, one_line, &mut m.slot()),
        RunOutcome::Reached(one_line)
    );
    assert_eq!(
        &m.machine.sys.expansion.island.c.word.bytes()[0x1000..0x1002],
        &0x7000u16.to_be_bytes()
    );
    assert!(!m.machine.sys.expansion.island.c.gate.graphics.active());
    assert_eq!(
        m.machine
            .sys
            .expansion
            .island
            .c
            .gate
            .register(Port::Sub, 0x26, &req(0x26, CycleKind::Read, 0), 3000)
            .unwrap(),
        0x2222,
        "mid-run stamp completion delivered IRQ1 within the same slice"
    );
}

#[test]
fn play_sub_f8002_write_releases_stalled_stamp() {
    // Stamp job started in 2M Sub-owned mode is stalled by 1M mode until Sub's
    // own $FF8002 write switches back to 2M Sub-owned, which must call graphics.release
    // so the waiting beat moves to the release edge instead of firing at its stale edge.
    let build_f8002 = |id| {
        let mut s = power(loop_rom(), id, false, NO_REFRESH);
        let b = &mut s.machine.sys;
        words(&mut b.expansion.island.c.word, 0x2000, &[1]);
        words(&mut b.expansion.island.c.word, 0x80, &[0x5000]);
        start(b, [0, 0x800, 0, 0x400, 0, 1, 1, 0xc00], 16);
        b.expansion.island.c.gate.word.command(Port::Sub, 4); // switch to 1M so stamp stalls at edge 16
        assert!(!b.expansion.island.c.gate.word.main_blocked());
        b.expansion.island.c.gate.released = true;
        b.expansion.island.c.gate.requested = false;
        words(&mut b.expansion.island.c.ram, 0, &[7, 0xfff0, 0, 0x0100]);
        words(
            &mut b.expansion.island.c.ram,
            0x100,
            &[
                0x4e71, 0x4e71, 0x13fc, 0x0000, 0x00ff, 0x8003, 0x4e72, 0x2700,
            ],
        );
        s
    };
    let one_line = Time::md(3420 * 3);
    let mut play = build_f8002(2);
    let mut exact = build_f8002(3);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    let mid = cd(200);
    assert_eq!(
        play.run_until(&mut Play, mid, &mut play.slot()),
        RunOutcome::Reached(mid)
    );
    assert_eq!(
        exact.run_until(&mut reference, mid, &mut exact.slot()),
        RunOutcome::Reached(mid)
    );
    assert_eq!(
        play.machine.sys.expansion.island.c.gate.graphics.deadline(
            play.machine.sys.expansion.island.c.gate.word.main_blocked(),
            NO_REFRESH
        ),
        exact.machine.sys.expansion.island.c.gate.graphics.deadline(
            exact
                .machine
                .sys
                .expansion
                .island
                .c
                .gate
                .word
                .main_blocked(),
            NO_REFRESH
        ),
        "Sub $F8002 release moves waiting stamp beat to release edge"
    );
    assert_eq!(
        play.run_until(&mut Play, one_line, &mut play.slot()),
        RunOutcome::Reached(one_line)
    );
    assert_eq!(
        exact.run_until(&mut reference, one_line, &mut exact.slot()),
        RunOutcome::Reached(one_line)
    );
    assert!(!play.machine.sys.expansion.island.c.gate.graphics.active());
    assert_eq!(
        &play.machine.sys.expansion.island.c.word.bytes()[0x1000..0x1002],
        &0x5000u16.to_be_bytes()
    );
    assert_eq!(
        &play.machine.sys.expansion.island.c.word.bytes()[0x1000..0x1002],
        &exact.machine.sys.expansion.island.c.word.bytes()[0x1000..0x1002]
    );
}

/// Hashes of the CD state by part, so that a failure names the device.
fn parts(m: &System<MdCd>) -> [(&'static str, u64); 9] {
    fn hash(value: &impl Pod) -> u64 {
        let mut h = top_state::Xxh64::new(0);
        value.put(&mut h);
        h.finish()
    }
    let s = MdCd::scalar_seed(&m.machine.sys);
    let c = &m.machine.sys.expansion.island.c;
    [
        ("main", hash(&s.md)),
        ("sub", hash(&s.cpu)),
        ("sub cycle", hash(&s.board.cycle)),
        ("gate", hash(&s.board.gate)),
        ("lines", hash(&s.board.lines)),
        ("cdc", hash(&s.board.cdc)),
        ("pcm", hash(&s.board.pcm)),
        ("word", top_state::xxh64(0, c.word.bytes())),
        ("prg", top_state::xxh64(0, c.ram.bytes())),
    ]
}

/// Sub reads and writes the image, polls the busy flag and starts a CDC DMA
/// while the stamp jobs run. Sub, the DMA and the job take Word RAM from each
/// other, and the slices have to give the states of the serial path at each cut.
/// The DMA also goes to the PRG-RAM and to the wave RAM that Sub uses. The 1M
/// scenes have no job: Sub and the DMA use the Sub bank, and Sub also reads it
/// as a dot image. At some cuts inside a Sub access to Word RAM the slices go
/// on from a File, written by either path.
#[test]
#[allow(clippy::too_many_lines)] // One table of scenes and one comparison.
fn slices_share_cd_memory_like_the_serial_path() {
    let scenes = [(7, false), (5, false), (4, false), (7, true)];
    let profiles = [NO_REFRESH, WordRamProfile::default()];
    for (profile, (destination, split)) in profiles.into_iter().flat_map(|p| scenes.map(|s| (p, s)))
    {
        let packed = if split { 0x000c } else { 0x0008 }; // Word RAM as Sub sees it
        let build = |id| {
            let mut m = power(loop_rom(), id, false, profile);
            let c = &mut m.machine.sys.expansion.island.c;
            c.gate.word.command(Port::Main, 2); // 2M Sub-owned
            if split {
                c.gate.word.command(Port::Sub, 4);
            }
            c.gate.released = true;
            c.gate.requested = false;
            words(&mut c.ram, 0, &[7, 0xfff0, 0, 0x0100]);
            words(&mut c.ram, 25 * 4, &[0, 0x0200]); // IRQ1 autovector
            let mut code = alloc::vec![
                0x33fc, 0x0800, 0x00ff, 0x805a, // map at $2000
                0x33fc, 0x0003, 0x00ff, 0x805c, // 4 cells high
                0x33fc, 0x0400, 0x00ff, 0x805e, // image at $1000
                0x33fc, 0x0005, 0x00ff, 0x8060, // offset 5
                0x33fc, 0x0025, 0x00ff, 0x8062, // 37 dots
                0x33fc, 0x0002, 0x00ff, 0x8032, // enable IRQ1
                0x46fc, 0x2000, // MOVE #$2000, SR
            ];
            let start = code.len();
            code.extend([
                0x33fc, 0x0006, 0x00ff, 0x8064, // 6 lines
            ]);
            code.extend(if split {
                [0x4e71; 4] // no job: it would wait for 2M
            } else {
                [0x33fc, 0x0c00, 0x00ff, 0x8066] // start
            });
            code.extend([
                0x3039,
                packed,
                0x1020, // MOVE.W $081020, D0
                0xd240, // ADD.W D0, D1
                0x13fc,
                destination,
                0x00ff,
                0x8004, // CDC DMA
                0x33fc,
                0x0380,
                0x00ff,
                0x800a, // at $1C00 in Word RAM and PRG-RAM
                0x13fc,
                0x0001,
                0x00ff,
                0x8005, // IFCTRL and the next registers
                0x13fc,
                0x0002,
                0x00ff,
                0x8007, // DOUTEN
                0x13fc,
                0x001f,
                0x00ff,
                0x8007, // 32 bytes
                0x13fc,
                0x0000,
                0x00ff,
                0x8007,
                0x13fc,
                0x0000,
                0x00ff,
                0x8007, // from 0
                0x13fc,
                0x0000,
                0x00ff,
                0x8007,
                0x13fc,
                0x0000,
                0x00ff,
                0x8007, // trigger
            ]);
            let poll = code.len();
            code.extend([
                0x3039, 0x0008, 0x1042, // MOVE.W $081042, D0: part of the image
                0xd240, // ADD.W D0, D1
                0x3439, 0x00ff, 0x8064, // MOVE.W $FF8064, D2: lines left
                0xd242, // ADD.W D2, D1
                0x33c1, packed, 0x1800, // MOVE.W D1, $081800
                0x1039, 0x00ff, 0x2001, // MOVE.B $FF2001, D0: wave RAM
                0x4e71, 0x4a79, 0x00ff, 0x8058, // NOP; TST.W $FF8058
            ]);
            let back = |from: usize, to: usize| {
                let words = i16::try_from(to).unwrap() - i16::try_from(from + 1).unwrap();
                u16::from_be_bytes((words * 2).to_be_bytes())
            };
            let end = code.len();
            code.extend([0x6b00, back(end, poll)]); // BMI.W: busy
            code.extend([0x6000, back(end + 2, start)]); // BRA.W: the next job
            words(&mut c.ram, 0x100, &code);
            words(&mut c.ram, 0x200, &[0x5243, 0x4e73]); // ADDQ.W #1, D3; RTE
            words(
                &mut c.word,
                0x80,
                &(0..64)
                    .map(|i| 0x1357u16.rotate_left(i))
                    .collect::<Vec<_>>(),
            );
            words(&mut c.word, 0x2000, &[1, 1, 1, 1]);
            for row in 0..6u16 {
                let at = 0x3000 + 8 * usize::from(row);
                words(&mut c.word, at, &[row * 9, row * 8, 0x0700, 0x0100]);
            }
            m
        };
        let (mut play, mut exact) = (build(1), build(2));
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        let (mut active, mut shared, mut held, mut started) = (0, 0, 0, 0);
        let (mut inside, mut restored) = (0, 0);
        let mut was = false;
        for cut in (1..=200).map(|i| Time::md(i * 1_021)) {
            assert_eq!(
                play.run_until(&mut Play, cut, &mut play.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact.run_until(&mut reference, cut, &mut exact.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                parts(&play),
                parts(&exact),
                "at {cut:?}, CDC destination {destination}, 1M {split}, refresh {}",
                profile.refresh_busy
            );
            assert_eq!(digest(&mut play), digest(&mut exact), "at {cut:?}");
            let c = &exact.machine.sys.expansion.island.c;
            let runs = c.gate.graphics.active();
            active += u32::from(runs);
            shared += u32::from((runs || split) && c.cdc.next.is_some());
            held += u32::from(
                runs && c.gate.graphics.occupied_until().is_none()
                    && c.cycle.pending_effect().is_some()
                    && matches!(c.cycle.req().addr & 0xf_ffff, 0x80000..=0xbffff),
            );
            started += u32::from(runs && !was);
            was = runs;
            if c.cycle.pending_effect().is_some()
                && matches!(c.cycle.req().addr & 0xf_ffff, 0x80000..=0xdffff)
            {
                inside += 1;
                if inside % 3 == 1 && restored < 4 {
                    let source = if restored % 2 == 0 {
                        &mut play
                    } else {
                        &mut exact
                    };
                    let mut fresh = build(10);
                    let mut tools = fresh.cd_file_tools().unwrap();
                    let mut file = alloc::vec![0; tools.size_bound()];
                    let used = source.save_cd_file(&mut file, &mut tools).unwrap();
                    fresh.load_cd_file(&file[..used], &mut tools).unwrap();
                    play = fresh;
                    restored += 1;
                }
            }
        }
        let scene = (destination, split, profile.refresh_busy);
        assert!(restored > 1, "{scene:?}: {inside} cuts inside an access");
        assert!(shared > 0, "{scene:?}: no cut with a CDC DMA");
        if !split {
            assert!(active > 50, "{scene:?}: {active} cuts inside a job");
            assert!(held > 0, "{scene:?}: no beat waits for Sub at a cut");
            assert!(started > 1, "{scene:?}: {started} jobs started");
        }
    }
}

/// DMAs to CRAM, VSRAM and VRAM from `source`, without an end. Main changes
/// one word of the source between two rounds. With `handoff` it also gives the
/// 2M Word RAM to Sub and waits until Sub gives it back.
fn dma_rounds(source: u32, display: bool, handoff: bool) -> Vec<u8> {
    fn write(code: &mut Vec<u16>, address: u32, value: u16) {
        let [a, b, c, d] = address.to_be_bytes();
        let address = [u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])];
        code.extend([0x33fc, value, address[0], address[1]]);
    }
    const CONTROL: u32 = 0xc0_0004;
    let mut code = alloc::vec![
        0x207c, 0x00ff, 0x8000, // MOVEA.L #$FF8000, A0
        0x303c, 0x00ff, // MOVE.W #$FF, D0
        0x30c0, // MOVE.W D0, (A0)+
        0x51c8, 0xfffc, // DBRA D0
    ];
    let mode = if display { 0x8174 } else { 0x8114 };
    for word in [mode, 0x8c81, 0x8f02, 0x9400] {
        write(&mut code, CONTROL, word);
    }
    let round = code.len();
    let [low, middle, high, _] = (source / 2).to_le_bytes().map(u16::from);
    for (length, command) in [
        (64, [0xc000, 0x0080]),
        (40, [0x4000, 0x0090]),
        (120, [0x4000, 0x0080]),
    ] {
        let registers = [
            0x9300 | length,
            0x9500 | low,
            0x9600 | middle,
            0x9700 | high,
        ];
        for word in registers.into_iter().chain(command) {
            write(&mut code, CONTROL, word);
        }
        write(&mut code, 0xc0_0000, 0x0246);
    }
    let [_, page, c, d] = (source + 4).to_be_bytes();
    code.extend([
        0x5287, // ADDQ.L #1, D7
        0x33c7,
        u16::from(page),
        u16::from_be_bytes([c, d]), // MOVE.W D7, source + 4
    ]);
    if handoff {
        code.extend([
            0x13fc, 0x0002, 0x00a1, 0x2003, // MOVE.B #2, $A12003: DMNA
            0x1039, 0x00a1, 0x2003, // MOVE.B $A12003, D0
            0x0800, 0x0000, 0x67f4, // BTST #0, D0; BEQ: until RET
        ]);
    }
    let words = i16::try_from(round).unwrap() - i16::try_from(code.len() + 1).unwrap();
    code.extend([0x6000, u16::from_be_bytes((words * 2).to_be_bytes())]); // BRA.W
    let mut rom = loop_rom();
    rom.truncate(0x100);
    rom.extend(code.iter().flat_map(|word| word.to_be_bytes()));
    rom
}

/// A VDP DMA takes many source words in one turn of the slices. Compare the
/// picture, the sound and the state with the serial path, where each word has
/// a request and a beat of its own. The cuts end bursts at any word, and at
/// some of them the slices go on from a File of either path. With the refresh
/// some beats are longer than the distance between two slots.
#[test]
#[allow(clippy::too_many_lines)] // One table of scenes and one comparison.
fn slices_give_a_dma_the_words_of_the_serial_path() {
    use crate::md::BURSTS_STARTED;
    let scenes = [
        (0x61_ffc0, false, true, true), // the source leaves its window of 128 KiB
        (0x60_0000, false, false, true),
        (0x60_0000, true, false, false),
        (0x62_0040, true, true, false), // the cell view
        (0xff_8000, false, true, false),
    ];
    let profiles = [NO_REFRESH, WordRamProfile::default()];
    for (profile, scene) in profiles.into_iter().flat_map(|p| scenes.map(|s| (p, s))) {
        let (source, split, display, handoff) = scene;
        let rom = dma_rounds(source, display, handoff);
        let build = |id| {
            let mut m = power(rom.clone(), id, false, profile);
            let c = &mut m.machine.sys.expansion.island.c;
            let pattern: Vec<_> = (0..=u16::MAX)
                .map(|i| i.wrapping_mul(0x6255).rotate_left(3))
                .collect();
            words(&mut c.word, 0, &pattern);
            words(&mut c.word, 0x2_0000, &pattern);
            if split {
                c.gate.word.command(Port::Sub, 4);
            }
            c.gate.released = true;
            c.gate.requested = false;
            words(&mut c.ram, 0, &[7, 0xfff0, 0, 0x0100]);
            let sub: &[u16] = if split {
                // ADDQ.W #1, D3; MOVE.W D3, $0C0010; BRA
                &[0x5243, 0x33c3, 0x000c, 0x0010, 0x60f6]
            } else {
                &[
                    0x1039, 0x00ff, 0x8003, // MOVE.B $FF8003, D0
                    0x0800, 0x0001, 0x67f4, // BTST #1, D0; BEQ: until DMNA
                    0x5243, // ADDQ.W #1, D3
                    0x33c3, 0x0009, 0xffc8, // MOVE.W D3, $09FFC8
                    0x13fc, 0x0001, 0x00ff, 0x8003, // MOVE.B #1, $FF8003: RET
                    0x60e2, // BRA
                ]
            };
            words(&mut c.ram, 0x100, sub);
            m
        };
        for (step, end, files) in [(1_009, 200_000, true), (97_001, 1_000_000, false)] {
            let (mut play, mut exact) = (build(1), build(2));
            let mut reference = Inspect::trace(Silent, TableKind::Exact);
            reference.steps = NonZeroU32::MIN;
            let (mut video, mut audio) = (Picture::default(), Audio::default());
            let (mut exact_video, mut exact_audio) = (Picture::default(), Audio::default());
            BURSTS_STARTED.set(0);
            for (turn, tick) in (1..)
                .map(|n| n * step)
                .take_while(|&at| at < end)
                .enumerate()
            {
                let cut = Time::md(tick);
                let what = (scene, profile.refresh_busy, tick);
                let played = play.run_cd_with_sinks(
                    &mut Play,
                    cut,
                    &mut play.slot(),
                    &mut video,
                    &mut audio,
                );
                assert_eq!(played, RunOutcome::Reached(cut));
                let stepped = exact.run_cd_with_sinks(
                    &mut reference,
                    cut,
                    &mut exact.slot(),
                    &mut exact_video,
                    &mut exact_audio,
                );
                assert_eq!(stepped, RunOutcome::Reached(cut));
                assert_eq!(parts(&play), parts(&exact), "{what:x?}");
                assert_eq!(digest(&mut play), digest(&mut exact), "{what:x?}");
                assert!(video.0 == exact_video.0, "picture, {what:x?}");
                assert!(audio.0 == exact_audio.0, "sound, {what:x?}");
                if files && turn % 16 == 15 {
                    let from = if turn % 32 == 15 {
                        &mut play
                    } else {
                        &mut exact
                    };
                    let mut fresh = build(10);
                    let mut tools = fresh.cd_file_tools().unwrap();
                    let mut file = alloc::vec![0; tools.size_bound()];
                    let used = from.save_cd_file(&mut file, &mut tools).unwrap();
                    fresh.load_cd_file(&file[..used], &mut tools).unwrap();
                    play = fresh;
                }
            }
            let bursts = BURSTS_STARTED.get();
            assert!(bursts > 8, "{scene:x?}, step {step}: {bursts} bursts");
        }
    }
}
