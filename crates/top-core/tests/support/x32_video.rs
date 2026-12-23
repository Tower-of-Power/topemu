// SPDX-License-Identifier: MPL-2.0
use super::*;

fn video_cuts(
    make: impl Fn(u64) -> System<S32x>,
    cuts: &[u64],
    mut check: impl FnMut(&System<S32x>, u64),
) -> Trace {
    let (mut play, mut fast, mut exact) = (make(1), make(2), make(3));
    let observer = || Trace {
        all_grants: true,
        ..Trace::default()
    };
    let mut trace = Inspect::trace(observer(), TableKind::Fast);
    let mut one = Inspect::trace(observer(), TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    for &cut in cuts {
        run(&mut play, &mut Play, cut);
        run(&mut fast, &mut trace, cut);
        run(&mut exact, &mut one, cut);
        assert_eq!(trace.obs.reserves, one.obs.reserves, "grants at {cut}");
        assert_eq!(trace.obs.applies, one.obs.applies, "effects at {cut}");
        assert_eq!(trace.obs.adapter, one.obs.adapter, "observations at {cut}");
        assert_eq!(trace.obs.strict_adapter, one.obs.strict_adapter);
        assert_eq!(hash(&mut play), hash(&mut exact), "state at {cut}");
        for sys in [&mut play, &mut fast, &mut exact] {
            let mut slot = sys.slot();
            sys.save(&mut slot).unwrap();
            sys.load(&mut slot).unwrap();
        }
        check(&play, cut);
    }
    one.obs
}

fn sleeping_pair() -> [Box<[u8]>; 2] {
    [(); 2].map(|()| {
        let mut rom = vec![0, 0, 0, 8, 6, 3, 0xf0, 0];
        emit(&mut rom, &[0x001b, 0x0009]);
        rom.into()
    })
}

#[test]
fn md_autofill_finishes_while_both_sh_cpus_are_held_in_reset() {
    const END: u64 = 50_001;
    let make = |id| {
        let mut sys = machine(false, id);
        sys.machine.sys.slot.harness.fixture_endpoints = false;
        let mut writer = Vec::new();
        for (addr, value) in [
            (0xa1_5100, 1), // ADEN, without releasing either SH CPU
            (0xa1_5184, 223),
            (0xa1_5186, 0x120),
            (0xa1_5188, 0x5a5a),
        ] {
            store(&mut writer, addr, value, true);
        }
        emit(&mut writer, &[0x4e72, 0x2700]);
        sys.machine
            .sys
            .md
            .seed_writer(&[0, 0xff, 0xff, 0xf0, 0, 0xff, 0x10, 0], &writer);
        sys
    };
    let mut oracle = make(1);
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut oracle, &mut exact, END);
    let effect = exact
        .obs
        .applies
        .iter()
        .find(|(_, a)| a.addr == 0xa1_5188)
        .expect("MD starts the fill through the live adapter")
        .1
        .at
        .edge;
    let due = effect + (7 + 3 * 224) * u64::from(top_time::SH2_TICKS);
    assert!(due < END);

    let mut continuous = make(2);
    let mut policy = CountPlay::default();
    run(&mut continuous, &mut policy, END);
    assert!(policy.0.borrow().contains(&SchedulerPath::X32OwnerWindow));
    assert_eq!(hash(&mut continuous), hash(&mut oracle));

    // The fill is autonomous: reset inhibits the CPUs, not X-local devices.
    // At the exclusive completion cut it is still pending; reload and resume
    // must finish it exactly once, with the same state as Global Exact.
    let mut cuts = vec![effect, effect + 1, due - 1, due, due + 1, END];
    cuts.sort_unstable();
    cuts.dedup();
    video_cuts(make, &cuts, |sys, cut| {
        assert!(!sys.machine.sys.slot.link.map.released);
        let video = &sys.machine.sys.slot.island.video;
        assert_eq!(video.fill_pending(), effect < cut && cut <= due);
        let page = video.pages[1].bytes();
        assert_eq!(
            &page[0x240..0x242],
            if cut > due { &[0x5a, 0x5a] } else { &[0, 0] }
        );
        if cut > due {
            assert!(
                page[0x240..0x400]
                    .chunks_exact(2)
                    .all(|w| w == [0x5a, 0x5a])
            );
            assert_eq!(&page[0x23e..0x240], &[0, 0]);
            assert_eq!(&page[0x400..0x402], &[0, 0]);
        }
    });
}

fn sentinel_machine(id: u64) -> System<S32x> {
    let mut md = Vec::new();
    store(&mut md, 0xc0_0004, 0x8104, true);
    store(&mut md, 0xc0_0004, 0x8c81, true);
    for (addr, value, word) in [
        (0x84_0000, 0xabcd, true),
        (0x86_0000, 0x5400, true),
        (0x84_0001, 0, false),
        (0x84_0002, 0xffff, true),
        (0x84_0002, 0, true),
        (0xa1_5200, 0x801f, true),
        (0xa1_518a, 1, true),
        (0x84_0000, 0xbeef, true),
        (0xa1_5184, 0xff, true),
        (0xa1_5186, 0x20fe, true),
        (0xa1_5188, 0xbaad, true),
        (0xa1_5180, 2, true),
    ] {
        store(&mut md, addr, value, word);
    }
    emit(&mut md, &[0x4e71; 140]);
    store(&mut md, 0xa1_518a, 0, true);
    emit(&mut md, &[0x4e72, 0x2700]);
    interrupt_machine_md(id, sleeping_pair(), false, md)
}

#[test]
fn live_sentinels_fill_wrap_and_pending_switch_reload() {
    // Stay on either side of the hardware effects. Copy the full grant
    // stream from an uncut Fast run, then compare to single-step Exact.
    let mut fast = sentinel_machine(1);
    let mut traced = Inspect::trace(
        Trace {
            all_grants: true,
            ..Trace::default()
        },
        TableKind::Fast,
    );
    let end = 16_013;
    run(&mut fast, &mut traced, end);
    let applies = &traced.obs.applies;
    let fill = applies
        .iter()
        .find(|(t, a)| *t == Storage::X32VdpRegisters as u16 && a.addr == 0xa1_5188)
        .unwrap()
        .1
        .at
        .edge;
    let done = fill + 775 * u64::from(top_time::SH2_TICKS);
    let mut cuts = vec![337, fill - 13, fill + 11, done - 9, done + 19, end];
    cuts.sort_unstable();
    cuts.dedup();
    let exact = video_cuts(sentinel_machine, &cuts, |sys, cut| {
        let v = &sys.machine.sys.slot.island.video;
        if cut > fill {
            assert_eq!(&v.pages[1].bytes()[..4], &[0x54, 0xcd, 0, 0]);
            assert_eq!(&v.pages[0].bytes()[..2], &[0xbe, 0xef]);
            assert_eq!(&v.cram.bytes()[..2], &[0x80, 0x1f]);
        }
        if cut > done {
            let page = v.pages[0].bytes();
            assert!(
                page[0x4000..0x4200]
                    .chunks_exact(2)
                    .all(|w| w == [0xba, 0xad])
            );
            assert_eq!(&page[0x3ffe..0x4000], &[0, 0]);
            assert_eq!(&page[0x4200..0x4202], &[0, 0]);
        }
    });
    assert_eq!(traced.obs.reserves, exact.reserves);
    assert_eq!(traced.obs.applies, exact.applies);
    for addr in [0xa1_5188, 0xa1_518a] {
        assert!(exact.adapter.iter().any(|&(_, observation, a, _)| {
            a == addr && observation == top_bus::AdapterObservation::VdpTiming
        }));
    }
}

#[test]
fn fm_shared_between_cpus_and_md() {
    let mut md = Vec::new();
    store(&mut md, 0x84_0000, 0x1234, true);
    store(&mut md, 0xa1_5100, 0x8003, true);
    store(&mut md, 0x84_0000, 0xbeef, true);
    emit(&mut md, &[0x4e72, 0x2700]);
    let build = |id| {
        interrupt_machine_md(
            id,
            [
                irq_writer(&[
                    (100, 0x2400_0002, 0x56ab),
                    (0, 0x2000_4202, 0xfffc),
                    (0, 0x4000, 0),
                ]),
                irq_writer(&[]),
            ],
            false,
            md.clone(),
        )
    };
    video_cuts(build, &[419, 1613, 10_009, 40_013], |sys, at| {
        if at == 40_013 {
            let sys = &sys.machine.sys;
            assert_eq!(
                &sys.slot.island.video.pages[1].bytes()[..4],
                &[0x12, 0x34, 0x56, 0xab]
            );
            assert_eq!(&sys.slot.island.video.cram.bytes()[2..4], &[0xff, 0xfc]);
            assert!(!sys.slot.link.map.irq.fm);
        }
    });
}

#[test]
fn active_fs_request_exchanges_both_page_roles_at_vblank() {
    let mut play = sentinel_machine(1);
    let mut exact = sentinel_machine(2);
    // Warm up outside the crossing under test. Pin the 32X transition to
    // MD H40's vertical step at H=$14A, sixteen dots before the end of
    // picture at H=$15A, followed by the documented 224 M clocks.
    for sys in [&mut play, &mut exact] {
        run(sys, &mut Play, 16_013);
        // The synthetic program wrote a different line-table entry into each page.
        // Mark the pointed-to first dot so native scanout also identifies the exchange.
        for (page, ptr, word) in [(0, 0xbeef, 0x55aa_u16), (1, 0x54cd, 0x2a55)] {
            assert!(
                sys.machine.sys.slot.island.video.pages[page].write(2 * ptr, &word.to_be_bytes())
            );
        }
    }
    let nominal = play.field_end().unwrap() + (16 * 8 + 224) * u64::from(top_time::MCLK_TICKS);
    for sys in [&mut play, &mut exact] {
        run(sys, &mut Play, nominal - 997);
        let mut slot = sys.slot();
        sys.save(&mut slot).unwrap();
        sys.load(&mut slot).unwrap();
    }
    let edge = play
        .machine
        .sys
        .slot
        .island
        .video
        .switch_edge(nominal - 997);
    assert_eq!(edge, nominal);
    let mut one = Inspect::trace(Trace::default(), TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    for cut in [edge - 37, edge, edge + 1, edge + 41] {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut one, cut);
        for sys in [&mut play, &mut exact] {
            let video = &mut sys.machine.sys.slot.island.video;
            assert_eq!(
                video.native_line(0)[0].0 & 0x7fff,
                if cut <= edge { 0x2a55 } else { 0x55aa }
            );
            for (addr, expected) in [
                (0xa1_518a, u32::from(cut <= edge)),
                (0x84_0000, if cut <= edge { 0xbeef } else { 0x54cd }),
                (0xa1_5200, 0x801f),
            ] {
                let req = CycleReq {
                    kind: CycleKind::Read,
                    addr,
                    size: Size::Word,
                    ..CycleReq::default()
                };
                let (value, _) = video.access(&req, false, cut);
                assert_eq!(if addr == 0xa1_518a { value & 1 } else { value }, expected);
            }
            let mut slot = sys.slot();
            sys.save(&mut slot).unwrap();
            sys.load(&mut slot).unwrap();
        }
        assert_eq!(hash(&mut play), hash(&mut exact));
    }
}

#[test]
fn sh_long_write_survives_reload_between_buffered_words() {
    fn make(id: u64) -> System<S32x> {
        let mut boot = sleeping_pair();
        let mut rom = boot[0][..8].to_vec();
        // MOV.L literals into R1/R0, MOV.W to acquire FM, then MOV.L to draw.
        emit(
            &mut rom,
            &[
                0xd103, 0xd004, 0x2101, 0xd104, 0xd004, 0x2102, 0x001b, 0x0009,
            ],
        );
        for literal in [0x2000_4000_u32, 0x8000, 0x2400_0004, 0xabcd_1234] {
            rom.extend(literal.to_be_bytes());
        }
        boot[0] = rom.into();
        interrupt_machine_md(id, boot, false, vec![0x4e, 0x72, 0x27, 0])
    }
    let mut machine = make(1);
    let mut traced = Inspect::trace(Trace::default(), TableKind::Fast);
    run(&mut machine, &mut traced, 8009);
    let effect = traced
        .obs
        .applies
        .iter()
        .find(|(_, a)| a.addr == 0x2400_0004)
        .unwrap()
        .1
        .at
        .edge;
    let s = u64::from(top_time::SH2_TICKS);
    video_cuts(
        make,
        &[effect - s, effect + 1, effect + 3 * s, effect + 9 * s],
        |sys, cut| {
            let v = &sys.machine.sys.slot.island.video;
            assert_eq!(v.regs.half.is_some(), cut < effect);
            if cut > effect + 8 * s {
                assert_eq!(&v.pages[1].bytes()[4..8], &[0xab, 0xcd, 0x12, 0x34]);
            }
        },
    );
}

#[test]
fn banked_z80_samples_the_draw_page() {
    let make = |id| {
        let mut writer = Vec::new();
        store(&mut writer, 0x84_0100, 0xabcd, true);
        emit(&mut writer, &z80_bank_writer(0x108, &[0x3a, 0, 0x81]));
        interrupt_machine_md(id, sleeping_pair(), false, writer)
    };
    let trace = video_cuts(make, &[17_333, 30_077, 60_043], |_, _| {});
    assert!(
        trace
            .applies
            .iter()
            .any(|(s, a)| *s == Storage::X32DrawPage as u16
                && a.source == top_bus::SourceId::Master(1)
                && a.sampled == 0xab)
    );
}

#[test]
fn packed_palette_access_holds_the_bus_until_pen() {
    let make = |id| {
        let mut md = Vec::new();
        store(&mut md, 0xc0_0004, 0x8104, true);
        store(&mut md, 0xc0_0004, 0x8c81, true);
        store(&mut md, 0xa1_5180, 1, true);
        emit(&mut md, &[0x4e71; 130]);
        store(&mut md, 0xa1_5204, 0xfc1f, true);
        emit(&mut md, &[0x4e72, 0x2700]);
        interrupt_machine_md(id, sleeping_pair(), false, md)
    };
    let trace = video_cuts(make, &[11_579, 14_299, 17_389, 20_513], |sys, at| {
        let expected = if at == 20_513 { [0xfc, 0x1f] } else { [0, 0] };
        assert_eq!(
            &sys.machine.sys.slot.island.video.cram.bytes()[4..6],
            &expected
        );
    });
    let cycle = trace
        .cycles
        .iter()
        .find_map(|(_, e)| match e {
            Event::Cycle {
                addr: 0xa1_5204,
                grant,
                effect,
                ..
            } => Some((*grant, *effect)),
            _ => None,
        })
        .unwrap();
    assert!(cycle.1 - cycle.0 > 1000);
}

fn vdp_req(master: MasterSlot, kind: CycleKind, addr: u32, data: u32) -> CycleReq {
    CycleReq {
        master: master as u8,
        kind,
        addr,
        size: Size::Word,
        data,
        ..CycleReq::default()
    }
}

#[test]
fn fill_follows_the_worked_example_and_reports_busy() {
    // system.md, Autofill: $0F at $20FE writes 16 words through $200D and
    // leaves $200E. Provisional busy time 7 + 3 × 16 SH clocks (U-0055).
    let (md, w, r) = (MasterSlot::M68000, CycleKind::Write, CycleKind::Read);
    let mut v = video::Video::new(false);
    for (addr, data) in [(0xa1_5184, 0x0f), (0xa1_5186, 0x20fe), (0xa1_5188, 0xbaad)] {
        v.access(&vdp_req(md, w, addr, data), false, 0);
    }
    assert_eq!(v.fill_edge(), 55 * u64::from(top_time::SH2_TICKS));
    let status = |v: &mut video::Video| v.access(&vdp_req(md, r, 0xa1_518a, 0), false, 0).0;
    assert_eq!(status(&mut v) & 2, 2, "FEN while the fill is pending");
    v.finish_fill();
    assert_eq!(status(&mut v) & 2, 0);
    let page = v.pages[1].bytes();
    let word = |i: usize| u16::from_be_bytes([page[2 * i], page[2 * i + 1]]);
    assert_eq!(word(0x20fd), 0);
    assert!(
        (0x20fe..=0x20ff)
            .chain(0x2000..=0x200d)
            .all(|i| word(i) == 0xbaad)
    );
    assert_eq!(word(0x200e), 0);
    assert_eq!(v.access(&vdp_req(md, r, 0xa1_5186, 0), false, 0).0, 0x200e);
}

#[test]
fn sh_draw_queue_admits_four_words_and_drains_before_other_access() {
    // system.md: four-word queue, 5 S sustained service (U-0055); a read or
    // VDP register/CRAM access waits for every written word.
    let s = u64::from(top_time::SH2_TICKS);
    let (sh, w, r) = (MasterSlot::MasterSh2, CycleKind::Write, CycleKind::Read);
    let mut v = video::Video::new(false);
    let write = vdp_req(sh, w, 0x2400_0000, 0x1111);
    assert_eq!(v.earliest(&write, true, false, 0), 0, "not the owner");
    for i in 0..3 {
        assert_eq!(v.earliest(&write, true, true, 0), 0, "space for word {i}");
        v.access(&vdp_req(sh, w, 0x2400_0000 + 2 * i, 0x1111), true, 0);
    }
    assert_eq!(
        v.earliest(&write, true, true, 0),
        0,
        "space for the fourth word"
    );
    v.access(&vdp_req(sh, w, 0x2400_0006, 0x1111), true, 0);
    assert_eq!(v.drain_edge(), 5 * s);
    assert_eq!(v.earliest(&write, true, true, 0), 5 * s, "full queue");
    assert_eq!(v.earliest(&write, true, false, 0), 0, "ownership first");
    for addr in [0x2400_0000, 0x2000_4100, 0x2000_4200] {
        assert_eq!(v.earliest(&vdp_req(sh, r, addr, 0), true, true, 0), 20 * s);
    }
    v.drain();
    assert_eq!(v.drain_edge(), 10 * s);
    assert_eq!(&v.pages[1].bytes()[..4], &[0x11, 0x11, 0, 0]);
    // An SH page access during a fill waits for FEN to clear.
    while v.buffered() {
        v.drain();
    }
    v.access(&vdp_req(sh, w, 0x2000_4108, 0), true, 0);
    let end = v.fill_edge();
    assert_eq!(
        v.earliest(&vdp_req(sh, r, 0x2400_0000, 0), true, true, 0),
        end
    );
}

#[test]
fn packed_palette_waits_for_pen_after_the_line_latch() {
    // system.md: PEN opens 24 M clocks after HBlank in packed/RLE; direct
    // mode has no palette conflict. Mode applies from the line latch.
    let m = u64::from(top_time::MCLK_TICKS);
    let (md, w) = (MasterSlot::M68000, CycleKind::Write);
    let mut v = video::Video::new(false);
    let cram = vdp_req(md, w, 0xa1_5200, 0x1f);
    v.access(&vdp_req(md, w, 0xa1_5180, 1), false, 0);
    assert_eq!(v.earliest(&cram, false, false, 0), 0, "not yet latched");
    assert_eq!(v.latch_edge(0), (2560 + 668) * m);
    v.latch();
    assert_eq!(v.latch_edge(0), u64::MAX);
    let line = 3420 * m;
    assert_eq!(
        v.earliest(&cram, false, false, line),
        line + (2560 + 24) * m
    );
    assert_eq!(
        v.earliest(&cram, false, false, line + 2600 * m),
        line + 2600 * m
    );
    // VBlank leaves CRAM open in every mode.
    assert_eq!(v.earliest(&cram, false, false, 224 * line), 224 * line);
    // The last 1 µs before PEN falls is unreliable (U-0050).
    let observed = |v: &mut video::Video, at| v.access(&cram, false, at).1;
    assert_eq!(
        observed(&mut v, 2 * line - 10 * m),
        Some(top_bus::AdapterObservation::VdpAccess)
    );
    assert_eq!(observed(&mut v, 2 * line - 100 * m), None);
    v.access(&vdp_req(md, w, 0xa1_5180, 2), false, 0);
    v.latch();
    assert_eq!(v.earliest(&cram, false, false, line), line);
}

#[test]
fn fs_request_waits_for_vblank_unless_blank_or_in_vblank() {
    // system.md: an active-display request waits until VBlank, 224 M clocks
    // after HBlank on the last active line; a write in VBlank or while the
    // latched mode is blank switches at once. FS reads the displayed page.
    let m = u64::from(top_time::MCLK_TICKS);
    let line = 3420 * m;
    let vblank = 223 * line + (2560 + 224) * m;
    let (md, w, r) = (MasterSlot::M68000, CycleKind::Write, CycleKind::Read);
    let mut v = video::Video::new(false);
    let set = |v: &mut video::Video, addr, data, at| {
        v.access(&vdp_req(md, w, addr, data), false, at);
    };
    let fs = |v: &mut video::Video, at| v.access(&vdp_req(md, r, 0xa1_518a, 0), false, at).0 & 1;
    set(&mut v, 0xa1_5180, 2, 0);
    v.latch();
    // Blank written but not yet latched: still an active-display request.
    set(&mut v, 0xa1_5180, 0, 0);
    set(&mut v, 0xa1_518a, 1, 0);
    assert_eq!(fs(&mut v, 0), 0);
    assert_eq!(v.switch_edge(0), vblank);
    assert_eq!(v.switch_edge(vblank - 1), vblank);
    // The latched blank line commits the pending request.
    v.latch();
    assert_eq!(fs(&mut v, 0), 1);
    assert_eq!(v.switch_edge(0), u64::MAX);
    // Back to direct: a request inside VBlank switches at once.
    set(&mut v, 0xa1_5180, 2, 0);
    v.latch();
    set(&mut v, 0xa1_518a, 0, vblank - 1);
    assert_eq!(fs(&mut v, vblank - 1), 1);
    v.vblank();
    assert_eq!(fs(&mut v, 0), 0);
    set(&mut v, 0xa1_518a, 1, vblank);
    assert_eq!(fs(&mut v, vblank), 1);
}

#[test]
fn vdp_register_fields_and_frame_status() {
    // system.md register table: $A15180 bit 15 region (1 NTSC), 7 PRI,
    // 6 height, 1:0 mode; $A15182 bit 0 SFT; $A1518A 15 VBLK, 14 HBLK,
    // 13 PEN. PEN opens 24 M clocks into HBlank in packed/RLE (U-0050 for
    // the PEN=1 readback in direct and blank modes).
    let m = u64::from(top_time::MCLK_TICKS);
    let line = 3420 * m;
    let (md, w, r) = (MasterSlot::M68000, CycleKind::Write, CycleKind::Read);
    let mut v = video::Video::new(false);
    let read = |v: &mut video::Video, addr, at| v.access(&vdp_req(md, r, addr, 0), false, at).0;
    v.access(&vdp_req(md, w, 0xa1_5180, 0xffff), false, 0);
    assert_eq!(read(&mut v, 0xa1_5180, 0), 0x80c3);
    v.access(&vdp_req(md, w, 0xa1_5182, 0xffff), false, 0);
    assert_eq!(read(&mut v, 0xa1_5182, 0), 1);
    v.access(&vdp_req(md, w, 0xa1_5182, 2), false, 0);
    assert_eq!(read(&mut v, 0xa1_5182, 0), 0);
    let status = |v: &mut video::Video, at| read(v, 0xa1_518a, at) & 0xe000;
    v.access(&vdp_req(md, w, 0xa1_5180, 0), false, 0);
    v.latch();
    assert_eq!(status(&mut v, line), 0x2000);
    assert_eq!(status(&mut v, line + 2560 * m), 0x6000);
    assert_eq!(status(&mut v, 224 * line), 0xa000);
    v.access(&vdp_req(md, w, 0xa1_5180, 1), false, 0);
    v.latch();
    assert_eq!(status(&mut v, line), 0);
    assert_eq!(status(&mut v, line + (2560 + 23) * m), 0x4000);
    assert_eq!(status(&mut v, line + (2560 + 24) * m), 0x6000);
    assert_eq!(status(&mut v, 224 * line), 0xa000);
}

#[test]
fn vdp_access_costs_widths_and_unsynced_raster() {
    // system.md access table: MD palette write 7, VDP read 6, register write
    // 4 MD CPU clocks; SH framebuffer write 3 S with queue space, VDP 7 S.
    let (md, sh, w, r) = (
        MasterSlot::M68000,
        MasterSlot::MasterSh2,
        CycleKind::Write,
        CycleKind::Read,
    );
    assert_eq!(video::md_clocks(&vdp_req(md, w, 0xa1_5200, 0)), 7);
    assert_eq!(video::md_clocks(&vdp_req(md, r, 0xa1_5200, 0)), 6);
    assert_eq!(video::md_clocks(&vdp_req(md, r, 0x84_0000, 0)), 6);
    assert_eq!(video::md_clocks(&vdp_req(md, w, 0xa1_5180, 0)), 4);
    assert_eq!(video::sh_clocks(&vdp_req(sh, w, 0x2400_0000, 0)), 3);
    assert_eq!(video::sh_clocks(&vdp_req(sh, r, 0x2400_0000, 0)), 7);
    assert_eq!(video::sh_clocks(&vdp_req(sh, w, 0x2000_4100, 0)), 7);
    // CRAM is word-only (U-0201 for other widths).
    let mut v = video::Video::new(false);
    let byte = CycleReq {
        size: Size::Byte,
        ..vdp_req(md, w, 0xa1_5201, 0x1f)
    };
    assert_eq!(
        v.access(&byte, false, 0).1,
        Some(top_bus::AdapterObservation::VdpWidth)
    );
    assert_eq!(&v.cram.bytes()[..2], &[0, 0]);
    // Raster-dependent access before the adapter locks to MD H40 is U-0051.
    let line = 3420 * u64::from(top_time::MCLK_TICKS);
    let mode = vdp_req(md, w, 0xa1_5180, 1);
    v.sync(0, Some((0, 262 * line, false)));
    assert_eq!(
        v.access(&mode, false, 0).1,
        Some(top_bus::AdapterObservation::VdpPhase)
    );
    v.sync(0, Some((0, 262 * line, true)));
    assert_eq!(v.access(&mode, false, 0).1, None);
    // Both sides read the shared FM bit.
    let mut map = map::Map::POWER;
    let mut comm = map::Comm::EMPTY;
    map.write(&mut comm, 0xa1_5100, 0x80);
    assert_eq!(map.read(&[], &comm, 0xa1_5100), 0x80);
}

#[test]
fn mov_l_and_dmac_ts10_reach_both_vdp_words() {
    use Size::{Long, Word};
    let s = u64::from(top_time::SH2_TICKS);
    for (destination, source) in [
        (0x2000_4204, MasterSlot::MasterSh2),
        (0x2000_4200, MasterSlot::MasterDmac),
        (0x2000_4104, MasterSlot::MasterSh2),
    ] {
        let make = |id| {
            let mut writes = vec![(0, 0x2000_4000, 0x8000, Word)];
            if source == MasterSlot::MasterDmac {
                writes.extend([
                    // This fixture measures the two seven-clock beats after the
                    // FM handover. Held gains are swept by receiver fixtures.
                    (50, 0x2000_4208, 0x80ab, Word),
                    (0, 0x2000_420a, 0x1234, Word),
                    (0, 0xffff_ff80, 0x2000_4208, Long),
                    (0, 0xffff_ff84, destination, Long),
                    (0, 0xffff_ff88, 1, Long),
                    (0, 0xffff_ff8c, 0xa01, Long), // TS=10, auto-request, enable
                    (0, 0xffff_ffb0, 1, Long),
                ]);
            } else {
                writes.push((50, destination, 0x80ab_1234, Long));
            }
            interrupt_machine_md(
                id,
                [sh_writer(writes.into_iter()), sleeping_pair()[1].clone()],
                false,
                vec![0x4e, 0x72, 0x27, 0],
            )
        };
        let mut machine = make(1);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
        run(&mut machine, &mut trace, 16009);
        let cycle = trace
            .obs
            .cycles
            .iter()
            .find_map(|&(master, e)| match e {
                Event::Cycle {
                    addr,
                    grant,
                    effect,
                    ..
                } if master == source as u8 && addr == destination => Some((grant, effect)),
                _ => None,
            })
            .expect("SH VDP longword");
        let fm = trace
            .obs
            .cycles
            .iter()
            .find_map(|&(master, e)| match e {
                Event::Cycle {
                    addr: 0x2000_4000,
                    effect,
                    ..
                } if master == MasterSlot::MasterSh2 as u8 => Some(effect),
                _ => None,
            })
            .expect("FM handover");
        assert!(cycle.0 >= input::boundary(fm));
        assert_eq!(cycle.1 - cycle.0, 14 * s);
        let high = cycle.0 + 7 * s;
        video_cuts(
            make,
            &[high - 1, high + 1, cycle.1 - 1, cycle.1 + 1],
            |sys, cut| {
                let v = &sys.machine.sys.slot.island.video;
                assert_eq!(v.regs.half.is_some(), cut > high && cut < cycle.1);
                if destination >= 0x2000_4200 {
                    let i = (destination & 511) as usize;
                    assert_eq!(
                        &v.cram.bytes()[i..i + 2],
                        if cut > high { &[0x80, 0xab] } else { &[0, 0] }
                    );
                    assert_eq!(
                        &v.cram.bytes()[i + 2..i + 4],
                        if cut > cycle.1 {
                            &[0x12, 0x34]
                        } else {
                            &[0, 0]
                        }
                    );
                }
            },
        );
        if destination == 0x2000_4104 {
            let v = &mut machine.machine.sys.slot.island.video;
            for (addr, expected) in [(destination, 0xab), (destination + 2, 0x1234)] {
                assert_eq!(
                    v.access(&vdp_req(source, CycleKind::Read, addr, 0), true, 16009)
                        .0,
                    expected
                );
            }
        }
    }
}

#[test]
fn fill_retrigger_commits_elapsed_words_and_respects_programmed_start() {
    let (md, w, r) = (MasterSlot::M68000, CycleKind::Write, CycleKind::Read);
    let s = u64::from(top_time::SH2_TICKS);
    for reprogram in [false, true] {
        let mut v = video::Video::new(false);
        for (addr, data) in [(0xa1_5184, 5), (0xa1_5186, 0xff), (0xa1_5188, 0x1234)] {
            v.access(&vdp_req(md, w, addr, data), false, 0);
        }
        if reprogram {
            v.access(&vdp_req(md, w, 0xa1_5186, 0x400), false, 11 * s);
        }
        v.access(&vdp_req(md, w, 0xa1_5184, 0), false, 12 * s);
        assert_eq!(
            v.access(&vdp_req(md, w, 0xa1_5188, 0xbeef), false, 14 * s)
                .1,
            Some(top_bus::AdapterObservation::VdpTiming)
        );
        assert_eq!(&v.pages[1].bytes()[510..512], &[0x12, 0x34]);
        assert_eq!(&v.pages[1].bytes()[..4], &[0x12, 0x34, 0, 0]);
        // A START write even to the same value takes precedence over completion.
        let start = if reprogram { 0x400 } else { 1 };
        v.access(&vdp_req(md, w, 0xa1_5186, start), false, 16 * s);
        v.finish_fill();
        assert_eq!(
            v.access(&vdp_req(md, r, 0xa1_5186, 0), false, 24 * s).0,
            start
        );
        let index = start as usize * 2;
        assert_eq!(&v.pages[1].bytes()[index..index + 2], &[0xbe, 0xef]);
    }
}

#[test]
fn fs_exchange_reports_outstanding_work_at_vblank_and_blank_latch() {
    for (buffered, latch) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut machine = sentinel_machine(1);
        run(&mut machine, &mut Play, 40_001);
        let v = &mut machine.machine.sys.slot.island.video;
        let edge = if latch {
            v.access(
                &vdp_req(MasterSlot::M68000, CycleKind::Write, 0xa1_5180, 0),
                false,
                40_001,
            );
            v.latch_edge(40_001)
        } else {
            v.switch_edge(40_001)
        };
        assert!(edge < 3_000_000);
        run(&mut machine, &mut Play, edge - 10);
        let (master, addr) = if buffered {
            (MasterSlot::MasterSh2, 0x2400_0100)
        } else {
            (MasterSlot::M68000, 0xa1_5188)
        };
        let v = &mut machine.machine.sys.slot.island.video;
        v.access(
            &vdp_req(master, CycleKind::Write, addr, 0xabcd),
            buffered,
            edge - 10,
        );
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        trace.steps = NonZeroU32::MIN;
        run(&mut machine, &mut trace, edge + 1);
        let overlap = |(_, ob, addr, t): &(_, _, _, _)| {
            *ob == top_bus::AdapterObservation::VdpTiming && *addr == 0x2000_410a && *t == edge
        };
        assert!(trace.obs.adapter.iter().any(overlap));
        assert!(!trace.obs.strict_adapter.iter().any(overlap));
    }
}

#[test]
fn strict_vdp_diagnostics_select_pen_reads_and_contended_sh_writes() {
    let (md, sh, r, w) = (
        MasterSlot::M68000,
        MasterSlot::MasterSh2,
        CycleKind::Read,
        CycleKind::Write,
    );
    let status = vdp_req(md, r, 0xa1_518a, 0);
    let draw = vdp_req(sh, w, 0x2400_0100, 0x1234);
    let mut v = video::Video::new(false);
    assert!(v.strict_access(&status, false));
    assert!(!v.strict_access(
        &CycleReq {
            addr: 0xa1_518b,
            size: Size::Byte,
            ..status
        },
        false
    ));
    assert!(!v.strict_access(&status, true));
    for (mode, strict) in [(1, false), (2, true), (3, false)] {
        v.access(&vdp_req(md, w, 0xa1_5180, mode), false, 0);
        v.latch();
        assert_eq!(v.strict_access(&status, false), strict);
        assert_eq!(
            v.access(&status, false, 0).1,
            Some(top_bus::AdapterObservation::VdpAccess)
        );
    }
    assert!(!v.strict_access(&draw, true));
    assert_eq!(
        v.access(&draw, true, 0).1,
        Some(top_bus::AdapterObservation::VdpTiming)
    );
    v.access(&vdp_req(md, w, 0xa1_518a, 1), false, 0);
    assert!(v.strict_access(&draw, true));
    v.vblank();
    assert!(!v.strict_access(&draw, true));
    v.access(&vdp_req(md, w, 0xa1_5188, 0), false, 0);
    assert!(v.strict_access(&draw, true));
    assert!(!v.strict_access(&draw, false));
}

#[test]
fn pen_readback_data_width_and_retrigger_word_edge() {
    let mclk = u64::from(top_time::MCLK_TICKS);
    let sh_clock = u64::from(top_time::SH2_TICKS);
    let line = 3420 * mclk;
    let (md, w, r) = (MasterSlot::M68000, CycleKind::Write, CycleKind::Read);
    // system.md: PEN readback follows the line-latched mode, as the palette
    // wait does (PEN=1 in direct and blank modes is U-0050).
    let mut v = video::Video::new(false);
    let pen =
        |v: &mut video::Video| v.access(&vdp_req(md, r, 0xa1_518a, 0), false, line).0 & 0x2000;
    let status = vdp_req(md, r, 0xa1_518a, 0);
    v.access(&vdp_req(md, w, 0xa1_5180, 1), false, 0);
    assert_eq!(pen(&mut v), 0x2000, "blank is still latched");
    assert!(
        v.strict_access(&status, false),
        "strict uses the latched mode"
    );
    v.latch();
    assert_eq!(pen(&mut v), 0);
    v.access(&vdp_req(md, w, 0xa1_5180, 2), false, 0);
    assert_eq!(pen(&mut v), 0, "packed is still latched");
    assert!(!v.strict_access(&status, false));
    v.latch();
    assert_eq!(pen(&mut v), 0x2000);
    // system.md register table: autofill data is word-only (W). A byte
    // write to either lane is a width observation and starts no fill.
    for addr in [0xa1_5188, 0xa1_5189] {
        let byte = CycleReq {
            size: Size::Byte,
            ..vdp_req(md, w, addr, 0x55)
        };
        assert_eq!(
            v.access(&byte, false, 0).1,
            Some(top_bus::AdapterObservation::VdpWidth)
        );
        assert_eq!(v.fill_edge(), u64::MAX);
    }
    // U-0055 choice: 7 S of setup, then 3 S per word. A re-trigger on the
    // edge where word 2 completes keeps two words; one clock earlier, one.
    for (at, kept) in [(13 * sh_clock, 2u16), (13 * sh_clock - 1, 1)] {
        let mut v = video::Video::new(false);
        for (addr, data) in [(0xa1_5184, 3), (0xa1_5186, 0x10), (0xa1_5188, 0x1111)] {
            v.access(&vdp_req(md, w, addr, data), false, 0);
        }
        // Strict selects SH writes only; an MD write during the fill is not.
        assert!(!v.strict_access(&vdp_req(md, w, 0x84_0100, 0), false));
        v.access(&vdp_req(md, w, 0xa1_5188, 0x2222), false, at);
        let page = v.pages[1].bytes();
        let word = |i: usize| u16::from_be_bytes([page[2 * i], page[2 * i + 1]]);
        assert!(
            (0x10..0x10 + usize::from(kept)).all(|i| word(i) == 0x1111),
            "at {at}"
        );
        assert!(
            (0x10 + usize::from(kept)..0x14).all(|i| word(i) == 0),
            "at {at}"
        );
        v.finish_fill();
        assert_eq!(
            v.access(&vdp_req(md, r, 0xa1_5186, 0), false, 0).0,
            0x14 + u32::from(kept)
        );
    }
}

#[test]
fn sh_draw_write_posted_during_a_fill_is_a_strict_timing_stop() {
    // U-0055: SH draw writes wait for the fill, so the overlap is reported
    // when the write is posted. Strict selects it; the earlier write, posted
    // with no fill pending, stays out of the strict record.
    use Size::Word;
    let (before, during) = (0x2400_0200, 0x2400_0100);
    let writes = vec![
        (0, 0x2000_4000, 0x8000, Word),
        (0, before, 0x1111, Word),
        (0, 0x2000_4104, 0x20, Word),
        (0, 0x2000_4108, 0xbeef, Word),
        (0, during, 0x2222, Word),
    ];
    let make = |id| {
        interrupt_machine_md(
            id,
            [
                sh_writer(writes.clone().into_iter()),
                sleeping_pair()[1].clone(),
            ],
            false,
            vec![0x4e, 0x72, 0x27, 0],
        )
    };
    let mut strict = Vec::new();
    for kind in [TableKind::Fast, TableKind::Exact] {
        let mut machine = make(1);
        let mut trace = Inspect::trace(Trace::default(), kind);
        if kind == TableKind::Exact {
            trace.steps = NonZeroU32::MIN;
        }
        run(&mut machine, &mut trace, 20_000);
        let timing = |(_, ob, addr, _): &(u8, top_bus::AdapterObservation, u32, u64), a| {
            *ob == top_bus::AdapterObservation::VdpTiming && *addr == a
        };
        assert!(trace.obs.adapter.iter().any(|o| timing(o, during)));
        assert_eq!(
            trace
                .obs
                .strict_adapter
                .iter()
                .filter(|o| timing(o, during))
                .count(),
            1
        );
        assert!(!trace.obs.strict_adapter.iter().any(|o| timing(o, before)));
        assert!(
            machine.machine.sys.slot.island.video.fill_edge() == u64::MAX,
            "fill finished"
        );
        strict.push(trace.obs.strict_adapter.clone());
    }
    assert_eq!(strict[0], strict[1]);
}

#[test]
fn shifted_native_rows_include_the_last_source_dot() {
    // C4–C6 packed. Direct/RLE shift and $xxFF are single-source (U-0335).
    let src = (crate::av::SourceId::MarsVdp as u32) << 24;
    let through = 1 << 19;
    let pri = 1 << 20;
    for pointer in [0x0200_u16, 0x04ff] {
        let shifted = usize::from(pointer & 255 != 255);
        for mode in [1, 2, 3] {
            for prefix in [1_u16, 4] {
                let mut v = video::Video::new(false);
                let mut put = |addr, data| {
                    v.access(
                        &vdp_req(MasterSlot::M68000, CycleKind::Write, addr, data),
                        false,
                        0,
                    );
                };
                for i in [0, 1] {
                    put(0x84_0000 + 2 * i, u32::from(pointer));
                }
                let base = 0x84_0000 + 2 * u32::from(pointer);
                // Colour zero is driven black. Entries 1 and 2 have different through bits.
                for (i, colour) in [0, 0x8001, 0x03e0].into_iter().enumerate() {
                    put(0xa1_5200 + 2 * u32::try_from(i).unwrap(), colour);
                }
                match mode {
                    1 => {
                        put(base, 0x0001);
                        put(base + 320, 0x0200);
                    }
                    2 => {
                        put(base, 0x0000);
                        put(base + 2, 0x8001);
                        put(base + 640, 0x03e0);
                    }
                    _ => {
                        // prefix black, 256 + (64 - prefix) of entry 1, then entry 2.
                        put(base, u32::from(prefix - 1) << 8);
                        put(base + 2, 0xff01);
                        put(base + 4, u32::from(63 - prefix) << 8 | 1);
                        put(base + 6, 0xff02);
                    }
                }
                put(0xa1_518a, 1);
                put(0xa1_5180, mode | 0x80);
                v.latch();
                for sft in [0, 1] {
                    v.access(
                        &vdp_req(MasterSlot::M68000, CycleKind::Write, 0xa1_5182, sft),
                        false,
                        0,
                    );
                    if sft == 1 {
                        assert_ne!(v.latch_edge(0), u64::MAX, "SFT alone needs a latch");
                    }
                    v.latch();
                    let expected = core::array::from_fn(|x| {
                        let x = x + sft as usize * shifted;
                        let colour = match (mode, x) {
                            (_, 320) => 0x03e0,
                            (3, p) if p >= usize::from(prefix) => through | 1,
                            (1 | 2, 1) => through | 1,
                            _ => 0,
                        };
                        crate::av::PixelCode(src | pri | colour)
                    });
                    for line in [0, 1] {
                        assert_eq!(v.native_line(line), expected);
                    }
                }
            }
        }
    }
}

#[derive(Default, Debug, PartialEq)]
struct NativeDots(Vec<(u64, u16, u32)>);

impl crate::av::FrameSink for NativeDots {
    fn span(&mut self, span: crate::av::Span, codes: &[crate::av::PixelCode]) {
        assert_eq!(span.period, 8 * u64::from(top_time::MCLK_TICKS));
        self.0.extend(
            codes
                .iter()
                .enumerate()
                .map(|(i, code)| (span.start + i as u64 * span.period, span.raster, code.0)),
        );
    }
}

fn divider_pixels_boot(high: u32, low: u32, wait: bool) -> Box<[u8]> {
    fn literal(code: &mut Vec<u8>, pool: &mut Vec<(usize, u32)>, reg: u16, value: u32) {
        pool.push((code.len(), value));
        emit(code, &[0xd000 | reg << 8]);
    }
    let mut code = vec![0, 0, 0, 8, 6, 3, 0xf0, 0];
    let mut pool = Vec::new();
    literal(&mut code, &mut pool, 1, 0x2000_4000);
    literal(&mut code, &mut pool, 0, 0x8000);
    emit(&mut code, &[0x2101]); // MOV.W R0,@R1: acquire FM.
    literal(&mut code, &mut pool, 1, 0xffff_ff00);
    emit(
        &mut code,
        &[
            0xe003, 0x2102, // DVSR = 3.
            0xe000, 0x1104, // DVDNTH = 0.
            0xe010, 0x1105, // DVDNTL = 16, start 64/32 division.
        ],
    );
    if wait {
        // Isolate completed-result routing from busy access in these cases.
        emit(&mut code, &[0x0009; 48]);
    }
    literal(&mut code, &mut pool, 2, low);
    emit(&mut code, &[0x6022, 0x4018, 0x6303]); // Quotient into packed high byte.
    literal(&mut code, &mut pool, 2, high);
    emit(&mut code, &[0x6022, 0x203b]); // OR remainder into the low byte.
    literal(&mut code, &mut pool, 1, 0x2400_0400);
    emit(&mut code, &[0x2101]);
    for (addr, value) in [
        (0x2400_0000, 0x200),  // First visible row points at the two indices.
        (0x2000_4202, 0x801f), // Remainder 1: red, through set.
        (0x2000_420a, 0x83e0), // Quotient 5: green, through set.
        (0x2000_410a, 1),      // Display the page just written while bitmap blank.
        (0x2000_4100, 1),      // Packed pixels, PRI clear.
    ] {
        literal(&mut code, &mut pool, 1, addr);
        literal(&mut code, &mut pool, 0, value);
        emit(&mut code, &[0x2101]);
    }
    emit(&mut code, &[0xaffe, 0x0009]);
    if code.len() & 3 != 0 {
        emit(&mut code, &[0x0009]);
    }
    for (pc, value) in pool {
        code[pc + 1] = u8::try_from((code.len() - ((pc + 4) & !3)) / 4).unwrap();
        code.extend(value.to_be_bytes());
    }
    code.into_boxed_slice()
}

#[test]
fn completed_divider_results_feed_packed_scanout() {
    let period = 262 * 3420 * u64::from(top_time::MCLK_TICKS);
    let line = 3420 * u64::from(top_time::MCLK_TICKS);
    let src = (crate::av::SourceId::MarsVdp as u32) << 24;
    let through = crate::av::PixelCode::MARS_THROUGH;
    for chip in 0..2 {
        // Completed result equality is consensus; mirrors are the adopted
        // single-source Ymir contract (S-SH2 division-unit window, U-0536).
        for (high, low, wait) in [
            (0xffff_ff10, 0xffff_ff14, true),
            (0xffff_ff18, 0xffff_ff1c, true),
            (0xffff_ff30, 0xffff_ff34, true),
            (0xffff_ff38, 0xffff_ff3c, true),
            (0xffff_ff18, 0xffff_ff1c, false),
            (0xffff_ff38, 0xffff_ff3c, false),
        ] {
            let mut boot = sleeping_pair();
            boot[chip] = divider_pixels_boot(high, low, wait);
            let mut md = Vec::new();
            store(&mut md, 0xc0_0004, 0x8104, true);
            store(&mut md, 0xc0_0004, 0x8c81, true);
            emit(&mut md, &[0x4e72, 0x2700]);
            let mut sys = interrupt_machine_md(1, boot, false, md);
            let mut dots = NativeDots::default();
            let (outcome, missing) = sys.run_serial_with_sources(
                &mut Play,
                Time::md(period + line),
                &mut sys.slot(),
                &mut (),
                &mut dots,
                &mut (),
            );
            assert!(matches!(outcome, RunOutcome::Reached(_)));
            assert_eq!(missing, None);
            let row: Vec<_> = dots
                .0
                .iter()
                .filter(|&&(at, raster, _)| at >= period && raster == 0)
                .map(|&(_, _, code)| code)
                .collect();
            assert_eq!(row.len(), 320);
            assert_eq!(
                &row[..2],
                &[src | through | 0x03e0, src | through | 0x001f],
                "CPU {chip}, result ports {high:08x}/{low:08x}, wait {wait}"
            );
        }
    }
}

fn mixed_bands(id: u64) -> System<S32x> {
    mixed_backdrop(id, 0)
}

fn mixed_backdrop(id: u64, backdrop: u16) -> System<S32x> {
    let mut md = Vec::new();
    for (addr, value) in [
        (0xc0_0004, 0x8104),
        (0xc0_0004, 0x8c81),
        (0xc0_0004, 0xc000 | (backdrop * 2)), // CRAM write, resolved backdrop
        (0xc0_0004, 0),
        (0xc0_0000, 0),
        (0xc0_0004, 0x8700 | backdrop),
        (0xa1_5184, 31),
        (0xa1_5186, 0),
        (0xa1_5188, 0x200),
        (0x84_0400, 0x0000),
        (0x84_0402, 0xff00),
        (0x84_0404, 0xff01),
        (0xa1_5200, 0x8000),
        (0xa1_5202, 0x001f),
    ] {
        store(&mut md, addr, value, true);
    }
    store(&mut md, 0x84_0401, 1, false);
    store(&mut md, 0x84_0401, 0, false); // Zero byte preserves the 1.
    store(&mut md, 0xa1_518a, 1, true);
    for mode in [0x82, 1, 0x83, 0] {
        store(&mut md, 0xa1_5180, mode, true);
        emit(&mut md, &[0x4e71; 200]);
    }
    emit(&mut md, &[0x4e72, 0x2700]);
    interrupt_machine_md(id, sleeping_pair(), false, md)
}

#[test]
fn mixed_bands_publish_native_dots_across_cuts_and_reload() {
    fn capture<X: Exec>(sys: &mut System<S32x>, exec: &mut X, at: u64, out: &mut NativeDots)
    where
        X::Obs: crate::Rewind,
    {
        let t = Time::md(at);
        let (result, missing) =
            sys.run_serial_with_sources(exec, t, &mut sys.slot(), &mut (), out, &mut ());
        assert!(matches!(result, crate::RunOutcome::Reached(cut) if cut == t));
        assert_eq!(missing, None);
    }
    let end = 88_001;
    let mut whole = NativeDots::default();
    let mut play = mixed_bands(1);
    capture(&mut play, &mut Play, end, &mut whole);

    let mut fast = mixed_bands(2);
    let mut exact = mixed_bands(3);
    let observer = || Trace {
        all_grants: true,
        ..Trace::default()
    };
    let mut trace = Inspect::trace(observer(), TableKind::Fast);
    let mut one = Inspect::trace(observer(), TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    let (mut a, mut b) = (NativeDots::default(), NativeDots::default());
    for cut in [13_009, 23_551, 38_917, 59_999, end] {
        capture(&mut fast, &mut trace, cut, &mut a);
        capture(&mut exact, &mut one, cut, &mut b);
        assert_eq!(a, b);
        assert_eq!(trace.obs.reserves, one.obs.reserves);
        assert_eq!(trace.obs.applies, one.obs.applies);
        assert_eq!(hash(&mut fast), hash(&mut exact));
        let mut slot = exact.slot();
        exact.save(&mut slot).unwrap();
        exact.load(&mut slot).unwrap();
    }
    assert_eq!(whole, b);
    assert_eq!(hash(&mut play), hash(&mut exact));
    let src = (crate::av::SourceId::MarsVdp as u32) << 24;
    let (blank, through, pri) = (1 << 18, 1 << 19, 1 << 20);
    let mut signatures = Vec::new();
    for row in whole.0.chunk_by(|a, b| a.1 == b.1) {
        if row.len() == 320 {
            let triple = [row[0].2 ^ src, row[1].2 ^ src, row[319].2 ^ src];
            if signatures.last() != Some(&triple) {
                signatures.push(triple);
            }
        }
    }
    assert!(
        signatures.windows(4).any(|four| four
            == [
                [pri | 1, pri | through | 0x7f00, pri],
                [through, 0x001f, through],
                [pri | 0x001f, pri | through, pri | 0x001f],
                [blank; 3],
            ]),
        "{signatures:?}"
    );
}

#[test]
fn raster_drives_local_masks_and_shared_h_count() {
    let m = u64::from(top_time::MCLK_TICKS);
    let line = 3420 * m;
    let h = 2560 * m;
    let v = 3 * line + h + 224 * m;
    for hen in [0, 0x80] {
        let make = |id| {
            let boot = [
                irq_writer(&[(0, 0x2000_4000, hen | 4), (0, 0x2000_4004, 2)]),
                irq_writer(&[(0, 0x2000_4000, hen | 8)]),
            ];
            let mut sys = interrupt_machine_md(id, boot, false, vec![0x4e, 0x72, 0x27, 0]);
            // Start the synthetic scan at active line 220. Its fourth HBlank precedes VINT.
            sys.machine
                .sys
                .slot
                .island
                .video
                .sync(0, Some((220 * line, 262 * line, true)));
            sys.machine.sys.slot.island.receiver = input::Receiver::new(
                sys.machine.sys.slot.link.map.irq,
                sys.machine.sys.slot.island.video.irq_raster(),
                sys.machine.sys.slot.island.video.raster_phase(),
            );
            sys
        };
        let sh = u64::from(top_time::SH2_TICKS);
        let sample = |at| (at / sh + 1) * sh;
        let trace = video_cuts(
            make,
            &[
                h,
                h + 1,
                sample(h) + 1,
                2 * line + 1,
                3 * line + h + 1,
                v,
                v + 1,
                sample(v) + 1,
                6 * line + h + 1,
            ],
            |sys, cut| {
                let board = &sys.machine.sys;
                assert_eq!(
                    board.slot.link.map.irq.levels(),
                    [if cut > h { 10 } else { 0 }, if cut > v { 12 } else { 0 }]
                );
                assert_eq!(
                    board.slot.island.pair.irq_levels(),
                    [
                        if cut > sample(h) { 10 } else { 0 },
                        if cut > sample(v) { 12 } else { 0 }
                    ]
                );
            },
        );
        // The opposite CPU masks each event. Its U-0202 observation exposes the source edge
        // even after the enabled CPU already holds the pending request.
        let missed = |cpu: MasterSlot| {
            trace
                .adapter
                .iter()
                .filter_map(|&(id, ob, _, at)| {
                    (id == cpu as u8 && ob == top_bus::AdapterObservation::IrqLatch).then_some(at)
                })
                .collect::<Vec<_>>()
        };
        let mut expected = vec![h, h + 3 * line];
        if hen != 0 {
            expected.push(h + 6 * line);
        }
        assert_eq!(missed(MasterSlot::SlaveSh2), expected);
        assert_eq!(missed(MasterSlot::MasterSh2), [v]);
    }
}

#[test]
fn h_count_byte_lanes_reload_only_on_eligible_hblank_end() {
    let mut irq = map::Map::POWER.irq;
    let mut access = |master, addr, kind, size, data| {
        let req = CycleReq {
            size,
            ..vdp_req(master, kind, addr, data)
        };
        assert!(map::Encoder::register(&req));
        irq.access(&req, true).0
    };
    let (master, slave) = (MasterSlot::MasterSh2, MasterSlot::SlaveSh2);
    let (w, r) = (CycleKind::Write, CycleKind::Read);
    access(master, 0x4005, w, Size::Byte, 2);
    access(slave, 0x4004, w, Size::Byte, 0xff);
    assert_eq!(access(slave, 0x4004, r, Size::Word, 0), 2);
    assert_eq!(access(slave, 0x4005, r, Size::Byte, 0), 2);
    assert_eq!(access(master, 0x4004, r, Size::Byte, 0), 0);
    let v = video::Video::new(false);
    let m = u64::from(top_time::MCLK_TICKS);
    let line = 3420 * m;
    // R4 worked example, extended across VBlank using the U-0202 deferred reload.
    assert_eq!(v.raster_irq(224 * line, &mut irq), None);
    assert_eq!(v.raster_irq(224 * line + 2560 * m, &mut irq), None);
    v.raster_irq(262 * line, &mut irq);
    for (i, expected) in [None, None, Some(4)].into_iter().enumerate() {
        assert_eq!(
            v.raster_irq((262 + i as u64) * line + 2560 * m, &mut irq),
            expected
        );
    }
    // The running count just reloaded 2. A write of 0 mid-line is deferred
    // through the next HBlank start, then takes effect at its trailing edge.
    let req = vdp_req(master, w, 0x4004, 0);
    assert_eq!(irq.access(&req, true), (0, true));
    assert_eq!(v.raster_irq(265 * line + 2560 * m, &mut irq), None);
    assert_eq!(v.raster_irq(266 * line, &mut irq), None);
    assert_eq!(v.raster_irq(266 * line + 2560 * m, &mut irq), Some(4));
}

/// "Page end" in the video spec: the word after $FFFF is $0000 of the same page.
#[test]
fn rows_crossing_the_page_end_continue_at_its_first_word() {
    for (mode, pointer, sft) in [1_u16, 2, 3].into_iter().flat_map(|mode| {
        [0xfec0_u16, 0xff00, 0xff60, 0xff61, 0xfff0, 0xffff]
            .into_iter()
            .flat_map(move |pointer| [0_u16, 1].map(|sft| (mode, pointer, sft)))
    }) {
        // Word 0 is this row's own pointer. RLE uses runs of one to four pixels,
        // or only single pixels at $FF00 and $FFFF. The first with the shift is
        // the longest possible fetch, 321 words.
        let word = |a: u16| match (a, mode) {
            (0, _) => pointer,
            (_, 3) if matches!(pointer, 0xff00 | 0xffff) => a & 0xff,
            (_, 3) => (a & 3) << 8 | (a & 0xff),
            _ => a.wrapping_mul(0x9e5b),
        };
        let colour = |index: u16| index * 0x0101;
        let mut v = video::Video::new(false);
        let mut put = |addr, data: u16| {
            v.access(
                &vdp_req(MasterSlot::M68000, CycleKind::Write, addr, data.into()),
                false,
                0,
            );
        };
        for a in (0..0x200).chain(0xfec0..=0xffff) {
            put(0x84_0000 + 2 * u32::from(a), word(a));
        }
        for index in 0..256 {
            put(0xa1_5200 + 2 * u32::from(index), colour(index));
        }
        put(0xa1_518a, 1);
        // The other page must never show through.
        for a in 0..0x200 {
            put(0x84_0000 + 2 * a, 0x5555);
        }
        put(0xa1_5182, sft);
        put(0xa1_5180, mode);
        v.latch();

        let skip = usize::from(sft == 1 && pointer & 0xff != 0xff);
        let words = (0..321).map(|i| word(pointer.wrapping_add(i)));
        let expected: Vec<u16> = match mode {
            1 => words
                .flat_map(u16::to_be_bytes)
                .map(|i| colour(i.into()))
                .collect(),
            2 => words.collect(),
            _ => words
                .flat_map(|w| vec![colour(w & 0xff); usize::from(w >> 8) + 1])
                .collect(),
        };
        let row = v.native_line(0).map(|p| {
            u16::try_from(p.0 & 0x7fff | (p.0 & crate::av::PixelCode::MARS_THROUGH) >> 4).unwrap()
        });
        assert_eq!(
            row.as_slice(),
            &expected[skip..skip + 320],
            "mode {mode}, pointer {pointer:#06x}, shift {sft}"
        );
    }
}

#[test]
fn native_capture_reports_unsynced_rows_and_wraps_at_the_page_end() {
    use top_bus::AdapterObservation::VdpPhase;
    let line = 3420 * u64::from(top_time::MCLK_TICKS);
    let mut v = video::Video::new(false);
    let write = |v: &mut video::Video, addr, data| {
        v.access(
            &vdp_req(MasterSlot::M68000, CycleKind::Write, addr, data),
            false,
            0,
        );
    };
    write(&mut v, 0x84_0000, 0xffff);
    write(&mut v, 0x84_0002, 0x200);
    write(&mut v, 0x84_0400, 0x801f);
    write(&mut v, 0xa1_518a, 1);
    for mode in [1, 2, 3] {
        write(&mut v, 0xa1_5180, mode);
        v.latch();
        for locked in [false, true] {
            v.sync(0, Some((0, 262 * line, locked)));
            v.capture = Some(Box::new(video::Capture::new(0)));
            v.capture_until(2 * line);
            let mut dots = NativeDots::default();
            let missing = v.capture.take().unwrap().publish(&mut dots);
            if locked {
                assert_eq!(missing, None);
                assert_eq!(dots.0.len(), 640);
                assert!(dots.0[..320].iter().all(|dot| dot.1 == 0));
                assert!(dots.0[320..].iter().all(|dot| dot.1 == 1));
            } else {
                assert_eq!(missing, Some(VdpPhase));
                assert!(dots.0.is_empty());
            }
        }
    }
}

#[test]
fn mux_mixed_bands_match_exact_for_black_backdrops_single_source_u0333() {
    #[derive(Default, Debug, PartialEq)]
    struct Dots(Vec<(u64, u32)>);
    impl crate::av::FrameSink for Dots {
        fn span(&mut self, s: crate::av::Span, c: &[crate::av::PixelCode]) {
            self.0.extend(
                c.iter()
                    .enumerate()
                    .map(|(i, p)| (s.start + i as u64 * s.period, p.0)),
            );
        }
    }
    const END: u64 = 88_001;
    for backdrop in [0x10, 0x11] {
        let mut play = mixed_backdrop(1, backdrop);
        let (mut output, mut md, mut mars) = (Dots::default(), Dots::default(), Dots::default());
        let (result, missing) = play.run_serial_video(
            &mut Play,
            Time::md(END),
            &mut play.slot(),
            &mut output,
            &mut (),
            Some((&mut md, &mut mars)),
        );
        assert!(matches!(result, crate::RunOutcome::Reached(_)));
        assert_eq!(missing, None);
        assert_eq!(output.0.len(), md.0.len());
        let mut cases = [false; 4];
        for (&(at, x), &(m_at, m)) in output.0.iter().zip(&md.0) {
            assert_eq!(at, m_at);
            let Ok(i) = mars.0.binary_search_by_key(&at, |p| p.0) else {
                continue;
            };
            let code = mars.0[i].1;
            if code & (1 << 18) != 0 {
                assert_eq!(x, m);
                continue;
            }
            let pair = ((code >> 19) & 3) as usize;
            cases[pair] = true;
            assert_eq!(m & 0x7fff, 0);
            assert_eq!(m & (1 << 19) != 0, backdrop == 0x10, "at {at}");
            let expected = if backdrop == 0x10 || [false, true, true, false][pair] {
                code
            } else {
                m
            };
            assert_eq!(x, expected, "at {at}, pair {pair}");
        }
        assert_eq!(cases, [true; 4]);
        for kind in [TableKind::Fast, TableKind::Exact] {
            let mut board = mixed_backdrop(2, backdrop);
            let mut ex = Inspect::trace(Trace::default(), kind);
            if kind == TableKind::Exact {
                ex.steps = NonZeroU32::MIN;
            }
            let mut result = Dots::default();
            for cut in [13_009, 23_551, 38_917, 59_999, END] {
                assert!(matches!(
                    board.run_serial_with_sinks(
                        &mut ex,
                        Time::md(cut),
                        &mut board.slot(),
                        &mut result,
                        &mut ()
                    ),
                    crate::RunOutcome::Reached(_)
                ));
            }
            assert_eq!(result, output);
        }
    }
}

#[test]
fn mask_write_tied_to_raster_observes_only_a_request_or_reload() {
    let mask = 0x2000_4000;
    let build = |hen: bool| {
        interrupt_machine(
            1,
            [
                irq_writer(&[(30, mask, 0x0c | (u32::from(hen) << 7))]),
                irq_writer(&[]),
            ],
            false,
        )
    };
    let mut probe = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut build(false), &mut probe, 3000);
    let at = probe
        .obs
        .cycles
        .iter()
        .find_map(|(_, e)| match e {
            Event::Cycle { addr, effect, .. } if *addr == mask => Some(*effect),
            _ => None,
        })
        .unwrap();
    let line = 3420 * u64::from(top_time::MCLK_TICKS);
    let h = 2560 * u64::from(top_time::MCLK_TICKS);
    for (row, phase, count, pending, (old_hen, new_hen), expected) in [
        (5, h, 0, false, (false, false), true),
        (5, h, 2, false, (false, false), false),
        (5, 0, 2, false, (false, false), false),
        (5, 0, 2, true, (false, false), true),
        (5, h, 2, false, (false, true), false),
        // In VBlank, HEN decides whether this edge clocks the counter.
        (225, h, 0, false, (false, true), true),
        (225, h, 2, false, (true, false), true),
        (225, 0, 2, true, (false, true), true),
        (225, h, 0, false, (false, false), false),
    ] {
        let mut sys = build(new_hen);
        let board = &mut sys.machine.sys;
        board.slot.link.map.irq.hen = old_hen;
        board
            .slot
            .island
            .video
            .sync(0, Some((row * line + phase - at, 262 * line, true)));
        let req = vdp_req(MasterSlot::MasterSh2, CycleKind::Write, 0x4004, count);
        board.slot.link.map.irq.access(&req, true);
        if !pending {
            board.slot.link.map.irq.hblank_end();
        }
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sys, &mut trace, at + 1);
        assert_eq!(
            trace
                .obs
                .strict_adapter
                .iter()
                .any(|e| e.1 == top_bus::AdapterObservation::IrqLatch && e.2 == mask && e.3 == at),
            expected,
            "row {row}, phase {phase}, HEN {old_hen} -> {new_hen}"
        );
    }
}
