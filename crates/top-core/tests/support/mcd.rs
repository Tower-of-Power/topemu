// SPDX-License-Identifier: MPL-2.0
extern crate std;
use super::*;
use crate::md::MdPass;
use crate::{Inspect, Play, RunOutcome, Silent};
use alloc::vec::Vec;

fn machine(rom: Vec<u8>, id: u64) -> System<MdCd> {
    System::power_on_cd(
        Board::EARLY_NTSC,
        rom.into_boxed_slice(),
        0,
        false,
        NonZeroU64::new(id).unwrap(),
    )
    .unwrap()
}

fn mounted_media(m: &System<MdCd>) -> &CdToc {
    m.machine
        .sys
        .config
        .media(m.machine.sys.expansion.island.c.inserted)
}

pub(super) fn digest(m: &mut System<MdCd>) -> crate::StateHash {
    let (mut scratch, mut cache) = m.hash_tools();
    m.state_hash(&mut scratch, &mut cache).unwrap()
}

fn fixture() -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(&std::env::var_os("TOP_MCD_FIXTURE_DIR").unwrap()).join("main.bin"),
    )
    .unwrap()
}

#[test]
#[ignore = "requires testroms/mcd/build.sh in TOP_MCD_FIXTURE_DIR"]
fn six_button_reacquires_during_continuous_polling() {
    use top_io::{Accessory, Attachment, Event, PortId, buttons};

    let path = std::path::PathBuf::from(std::env::var_os("TOP_MCD_FIXTURE_DIR").unwrap());
    let rom = std::fs::read(path.join("pad-main.bin")).unwrap();
    let mut play = machine(rom.clone(), 1);
    let mut exact = machine(rom, 2);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    for m in [&mut play, &mut exact] {
        m.submit_input(
            m.next_md_tick(),
            PortId::One,
            Event::Attach(Attachment::single(Accessory::Pad6, buttons::X)),
        )
        .unwrap();
    }
    // A wrapping phase counter would answer too early. Rearming the
    // timeout on each edge would leave Sub waiting indefinitely.
    for (tick, expected) in [(180_000, 0), (450_000, 0x60bb)] {
        let cut = Time::md(tick);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut inspect, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        for m in [&mut play, &mut exact] {
            let gate = &mut m.machine.sys.expansion.island.c.gate;
            assert_eq!(
                gate.register(Port::Main, 0x20, &CycleReq::default(), 0),
                Ok(expected)
            );
        }
    }
}

#[test]
#[ignore = "requires testroms/mcd/build.sh in TOP_MCD_FIXTURE_DIR"]
fn palette_dma_sustains_one_word_per_slot() {
    let path = std::path::PathBuf::from(std::env::var_os("TOP_MCD_FIXTURE_DIR").unwrap());
    let rom = std::fs::read(path.join("palette-main.bin")).unwrap();
    let mut play = machine(rom.clone(), 1);
    let mut exact = machine(rom, 2);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    let cut = Time::md(180_000);
    assert_eq!(
        play.run_until(&mut Play, cut, &mut play.slot()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(
        exact.run_until(&mut inspect, cut, &mut exact.slot()),
        RunOutcome::Reached(cut)
    );
    for m in [&mut play, &mut exact] {
        let gate = &mut m.machine.sys.expansion.island.c.gate;
        let mut read = |offset| {
            gate.register(Port::Main, offset, &CycleReq::default(), 0)
                .unwrap()
        };
        let slots = read(0x10);
        assert_eq!(read(0x20), 0x6000 | slots);
        assert_eq!(read(0x12), 0x0c4e);
        // Includes the compare, branch, command, startup and refresh.
        // An idle source slot per word would take over 64 slots.
        assert!((32..64).contains(&slots), "{slots} H32 slots");
    }
}

#[test]
#[ignore = "requires testroms/mcd/build.sh in TOP_MCD_FIXTURE_DIR"]
fn authored_upload_command_and_iack() {
    let rom = fixture();
    let mut play = machine(rom.clone(), 1);
    let mut exact = machine(rom.clone(), 2);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    inspect.steps = NonZeroU32::MIN;
    for (i, cut) in [
        Time::md(73),
        cd(349),
        Time::md(2311),
        cd(3781),
        // The MD write releases SRES before W = CD 23,416. At NTSC W
        // lies strictly between MD ticks 75,436 and 75,437.
        Time::md(75_436),
        Time::md(75_437),
        cd(23_421),
        cd(23_433),
        Time::md(240_013),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut inspect, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        if cut == Time::md(75_436) || cut == Time::md(75_437) {
            let held = cut.edge == 75_436;
            assert_eq!(
                play.machine.sys.expansion.island.c.cpu.held_in_reset(),
                held
            );
            assert_eq!(
                play.machine.sys.expansion.island.c.lines.awaiting_release,
                held
            );
        }
        let mut slot = play.slot();
        play.save(&mut slot).unwrap();
        let mut restored = machine(rom.clone(), i as u64 + 3);
        restored.load(&mut slot).unwrap();
        assert_eq!(digest(&mut play), digest(&mut restored));
        let mut scratch = restored.state_scratch();
        let mut bytes = alloc::vec![0;restored.cd_positional_len()];
        play.encode_cd(&mut bytes, &mut scratch).unwrap();
        restored.decode_cd(&bytes, &mut scratch).unwrap();
        assert_eq!(digest(&mut play), digest(&mut restored));
        let mut tools = restored.cd_file_tools().unwrap();
        bytes.resize(tools.size_bound(), 0);
        let used = play.save_cd_file(&mut bytes, &mut tools).unwrap();
        restored.load_cd_file(&bytes[..used], &mut tools).unwrap();
        assert!(
            restored
                .load_cd_file(&bytes[..used - 1], &mut tools)
                .is_err()
        );
        assert_eq!(digest(&mut play), digest(&mut restored));
        play = restored;
    }
    let c = &mut play.machine.sys.expansion.island.c;
    assert_eq!(&c.ram.bytes()[..8], &[0, 7, 0xff, 0xf0, 0, 0, 0, 0x80]);
    assert_eq!(c.lines.reset.released, Some(23_416));
    for bank in 0..4 {
        let at = bank * 0x20000 + 0x400;
        assert_eq!(
            c.ram.bytes()[at..at + 2],
            [0, u8::try_from(bank * 64).unwrap()]
        );
    }
    assert_eq!(&c.ram.bytes()[0x1fe..0x202], &[0xa5, 0x5a, 0xca, 0xfe]);
    assert_eq!(&c.ram.bytes()[0x402..0x404], &[0x67, 0x89]);
    assert!(!c.gate.granted && c.gate.requested);
    for (offset, expected) in [
        (0x0e, 0xa55a),
        (0x26, 0xf5f5),
        (0x28, 0x9999),
        (0x20, 0x1235),
        (0x22, 0x1ac2),
        (0x12, 0x51ac),
    ] {
        assert_eq!(
            c.gate.register(Port::Main, offset, &CycleReq::default(), 0),
            Ok(expected)
        );
    }
}

pub(super) fn loop_rom() -> Vec<u8> {
    let mut rom = alloc::vec![0;0x200];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
    rom[0x100..0x102].copy_from_slice(&[0x60, 0xfe]);
    rom
}

#[test]
fn fractional_cut_cannot_move_back_to_previous_md_tick() {
    for (pal, phase) in [(false, 0), (false, 551), (true, 0), (true, 1_000_000)] {
        let board = Board {
            pal,
            ..Board::EARLY_NTSC
        };
        let build = |id| {
            System::power_on_cd(
                board,
                loop_rom().into_boxed_slice(),
                phase,
                false,
                NonZeroU64::new(id).unwrap(),
            )
            .unwrap()
        };
        let mut play = build(1);
        let mut exact = build(2);
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        let edge = cd(5);
        let floor = if pal {
            (5 * 4_987_821 + phase) / 1_562_500
        } else {
            (5 * 567 + phase) / 176
        };
        for cut in [Time::md(floor), edge] {
            assert_eq!(
                play.run_until(&mut Play, cut, &mut play.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact.run_until(&mut reference, cut, &mut exact.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(digest(&mut play), digest(&mut exact));
            let mut slot = play.slot();
            play.save(&mut slot).unwrap();
            let mut copy = build(3);
            copy.load(&mut slot).unwrap();
            play = copy;
        }
        let hash = digest(&mut play);
        assert_eq!(
            play.run_until(&mut Play, Time::md(floor), &mut play.slot()),
            RunOutcome::InvalidTarget
        );
        assert_eq!(digest(&mut play), hash);
    }
}

#[test]
fn force_sequence_preserves_vector_and_restarts_stopwatch() {
    use top_bus::{CycleKind, Size};
    let mut gate = Gate::POWER;
    let mut req = CycleReq {
        addr: 0xa1_2006,
        data: 0x1234,
        kind: CycleKind::Write,
        size: Size::Word,
        ..CycleReq::default()
    };
    gate.register(Port::Main, 6, &req, 0).unwrap();
    for (at, (address, size, data)) in [
        (0xa1_2002, Size::Word, 0xff00),
        (0xa1_2001, Size::Byte, 3),
        (0xa1_2001, Size::Byte, 2),
        (0xa1_2001, Size::Byte, 0),
    ]
    .into_iter()
    .enumerate()
    {
        (req.addr, req.size, req.data) = (address, size, data);
        let edge = 10_000 + at as u64;
        gate.main_write(&req, edge);
        gate.register(Port::Main, address & 0x3e, &req, edge)
            .unwrap();
    }
    req.kind = CycleKind::Read;
    req.size = Size::Word;
    assert_eq!(gate.register(Port::Main, 6, &req, 10_004), Ok(0x1234));
    assert_eq!(gate.register(Port::Main, 12, &req, 11_538), Ok(0));
    assert_eq!(gate.register(Port::Main, 12, &req, 11_539), Ok(1));
}

#[test]
fn force_sequence_clears_ifl2_without_requiring_sub_acknowledgement() {
    use top_bus::{CycleKind, Size};
    for acknowledged in [false, true] {
        let mut gate = Gate::POWER;
        gate.register(Port::Sub, 0x32, &main_req(0xff_8032, Size::Word, 4), 0)
            .unwrap();
        gate.register(Port::Main, 0, &main_req(0xa1_2000, Size::Word, 0x0102), 0)
            .unwrap();
        let read = CycleReq {
            kind: CycleKind::Read,
            ..main_req(0xa1_2000, Size::Word, 0)
        };
        assert_eq!(
            gate.register(Port::Main, 0, &read, 0).unwrap() & 0x100,
            0x100
        );
        assert_eq!(gate.level(), 2);
        if acknowledged {
            gate.iack(2);
        }
        for (addr, size, data) in [
            (0xa1_2002, Size::Word, 0xff00),
            (0xa1_2001, Size::Byte, 3),
            (0xa1_2001, Size::Byte, 2),
            (0xa1_2001, Size::Byte, 0),
        ] {
            let req = main_req(addr, size, data);
            gate.main_write(&req, 4);
            gate.register(Port::Main, addr & 0x3e, &req, 4).unwrap();
        }
        assert_eq!(gate.register(Port::Main, 0, &read, 4).unwrap() & 0x100, 0);
        assert_eq!(gate.level(), 0);
    }
}

#[test]
fn strict_vector_byte_stops_before_effect_and_replays() {
    let mut rom = loop_rom();
    // MOVE.B #$56,$A12006.L; BRA.S *
    rom[0x100..0x10a].copy_from_slice(&[0x13, 0xfc, 0, 0x56, 0, 0xa1, 0x20, 6, 0x60, 0xfe]);
    let build = |id| {
        System::power_on_cd(
            Board::EARLY_NTSC,
            rom.clone().into_boxed_slice(),
            0,
            true,
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    };
    let mut play = build(1);
    let mut slot = play.slot();
    let result = play.run_until(&mut Play, Time::md(5001), &mut slot);
    let RunOutcome::UnknownHardware { cut, evidence } = result else {
        panic!("{result:?}")
    };
    assert_eq!(evidence, Unknown::VectorLane.evidence());
    assert_eq!(play.cut(), cut);
    let mut exact = build(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    assert_eq!(
        exact.run_until(&mut reference, Time::md(5001), &mut exact.slot()),
        result
    );
    assert_eq!(digest(&mut play), digest(&mut exact));
    play.save(&mut slot).unwrap();
    let mut copy = build(3);
    copy.load(&mut slot).unwrap();
    assert_eq!(copy.run_until(&mut Play, Time::md(5001), &mut slot), result);
    assert_eq!(digest(&mut copy), digest(&mut play));
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Picture(Vec<(u16, u64, u32)>);
impl crate::av::FrameSink for Picture {
    fn span(&mut self, span: crate::av::Span, codes: &[crate::av::PixelCode]) {
        self.0.extend(
            codes
                .iter()
                .enumerate()
                .map(|(i, c)| (span.raster, span.start + i as u64 * span.period, c.0)),
        );
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Audio(Vec<(u64, [i16; 2])>);
impl crate::av::AudioSink for Audio {
    fn push(&mut self, batch: crate::av::PcmBatch<'_>) {
        self.0.extend(
            batch
                .frames
                .iter()
                .enumerate()
                .map(|(i, &s)| (batch.first + i as u64, s)),
        );
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
struct Trace(Vec<(u16, top_bus::Apply)>, Vec<top_bus::Event>);
impl crate::Rewind for Trace {
    type Mark = (usize, usize);
    fn mark(&mut self) -> Self::Mark {
        (self.0.len(), self.1.len())
    }
    fn rewind(&mut self, to: &Self::Mark) {
        self.0.truncate(to.0);
        self.1.truncate(to.1);
    }
}
impl crate::Observer for Trace {
    const ENABLED: bool = true;
    type Reason = core::convert::Infallible;
    fn event(&mut self, master: u8, event: &top_bus::Event) {
        if master == sub::SUB {
            self.1.push(*event);
        }
    }
    fn apply(&mut self, resource: u16, event: &top_bus::Apply) {
        self.0.push((resource, *event));
    }
    fn probe(&mut self, _: &top_bus::ProbeEvent, _: bool) -> top_bus::Flow<Self::Reason> {
        top_bus::Flow::Continue
    }
}

#[test]
#[ignore = "requires testroms/mcd/build.sh in TOP_MCD_FIXTURE_DIR"]
fn pal_reverse_rank_phases_replay_native_output_and_effects() {
    let board = Board {
        pal: true,
        reverse_priority: true,
        ..Board::EARLY_NTSC
    };
    let build = |id| {
        System::power_on_cd(
            board,
            fixture().into_boxed_slice(),
            1_000_003,
            false,
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    };
    let mut play = build(1);
    let mut fast = build(2);
    let mut exact = build(3);
    let mut whole = build(4);
    let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    let mut observed = Inspect::trace(Trace::default(), TableKind::Fast);
    let (mut video, mut audio) = (Picture::default(), Audio::default());
    let (mut expected_video, mut expected_audio) = (Picture::default(), Audio::default());
    for (i, cut) in [
        Time::md(203),
        cd(1663),
        cd(23_439),
        Time::md(90_013),
        Time::md(240_017),
        Time::md(3_209_011),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            play.run_cd_with_sinks(&mut Play, cut, &mut play.slot(), &mut video, &mut audio),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            fast.run_until(&mut observed, cut, &mut fast.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_cd_with_sinks(
                &mut reference,
                cut,
                &mut exact.slot(),
                &mut expected_video,
                &mut expected_audio
            ),
            RunOutcome::Reached(cut)
        );
        assert_eq!(digest(&mut fast), digest(&mut exact), "{cut:?}");
        assert_eq!(observed.obs, reference.obs, "{cut:?}");
        let before = digest(&mut play);
        let mut slot = play.slot();
        play.save(&mut slot).unwrap();
        let mut fresh = build(i as u64 + 5);
        fresh.load(&mut slot).unwrap();
        assert_eq!(digest(&mut fresh), before, "{cut:?}");
        play = fresh;
    }
    let cut = play.cut();
    let (mut v, mut a) = (Picture::default(), Audio::default());
    assert_eq!(
        whole.run_cd_with_sinks(&mut Play, cut, &mut whole.slot(), &mut v, &mut a),
        RunOutcome::Reached(cut)
    );
    assert_eq!(video, expected_video);
    assert_eq!(audio, expected_audio);
    assert_eq!(v, video);
    assert_eq!(a, audio);
    assert!(!v.0.is_empty() && !a.0.is_empty());
    assert_eq!(
        &play.machine.sys.expansion.island.c.ram.bytes()[0x1fe..0x202],
        &exact.machine.sys.expansion.island.c.ram.bytes()[0x1fe..0x202]
    );
    assert_eq!(
        &whole.machine.sys.expansion.island.c.ram.bytes()[0x1fe..0x202],
        &exact.machine.sys.expansion.island.c.ram.bytes()[0x1fe..0x202]
    );
    assert!(
        reference
            .obs
            .0
            .iter()
            .any(|(_, e)| e.at.domain == DomainId::Cd
                && e.addr == 0xff_8020
                && e.written == 0x1235)
    );
}

#[cfg(feature = "serial-measurement")]
#[derive(Default)]
struct Count([u64; crate::measurement::CdWork::PcmDma as usize + 1]);

#[cfg(feature = "serial-measurement")]
impl Exec for Count {
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        Some(core::any::TypeId::of::<Self>())
    }
    type Obs = Silent;
    const STEPPED: bool = false;
    const MEASURE: bool = true;
    fn cd_measurement(&mut self, _: Time, work: crate::measurement::CdWork) {
        self.0[work as usize] += 1;
    }
    fn observer(&mut self) -> Option<&mut Silent> {
        None
    }
    fn table_kind(&self) -> TableKind {
        TableKind::Fast
    }
    fn steps(&self) -> NonZeroU32 {
        NonZeroU32::MAX
    }
    fn stopping(&self) -> bool {
        false
    }
    fn resumed(&self, _: &top_bus::ProbeEvent) -> bool {
        false
    }
}

#[cfg(feature = "serial-measurement")]
fn measure<S>(
    s: &mut S,
    mut run: impl FnMut(&mut S, Time),
    target: impl Fn(u64) -> Time,
) -> [u128; 9] {
    run(s, target(1));
    core::array::from_fn(|i| {
        let start = std::time::Instant::now();
        run(s, target(4 + 3 * i as u64));
        start.elapsed().as_millis()
    })
}

#[cfg(feature = "serial-measurement")]
#[test]
#[ignore = "requires testroms/mcd/build.sh in TOP_MCD_FIXTURE_DIR"]
fn mode1_startup_work_count() {
    let rom = fixture();
    let mut system = machine(rom.clone(), 1);
    let mut anchor = system.slot();
    let mut count = Count::default();
    let mut plain = machine(rom.clone(), 2);
    let cut = Time::md(240_013);
    assert_eq!(
        system.run_until(&mut count, cut, &mut anchor),
        RunOutcome::Reached(cut)
    );
    assert_eq!(
        plain.run_until(
            &mut Inspect::trace(Silent, TableKind::Exact),
            cut,
            &mut plain.slot()
        ),
        RunOutcome::Reached(cut)
    );
    assert_eq!(digest(&mut system), digest(&mut plain));
    std::println!(
        "startup at {cut:?}, compare/resolver/post/Sub cycle/Sub instruction {:?}",
        count.0
    );
    // Off, quiescent PCM frames do not split dormant-Sub windows.
    assert_eq!(&count.0[..5], &[2604, 184, 184, 249, 65]);
    assert_eq!(count.0[crate::measurement::CdWork::PcmFrame as usize], 3);
    assert_eq!(
        &count.0[crate::measurement::CdWork::PcmFetch as usize..],
        &[0; 3]
    );
}

#[cfg(feature = "serial-measurement")]
#[test]
#[ignore = "warmed release cost with assembled diagnostic"]
fn cost_per_emulated_second() {
    let rom = fixture();
    let mut system = machine(rom.clone(), 1);
    let mut anchor = system.slot();
    // The 27-second measurement interval has exactly 27 nominal NTSC
    // seconds on the fractional master clock to within a single MD tick.
    let target = |seconds: u64| Time::md(seconds * 1_771_875_000 / 11);
    let mut md = System::<crate::Md>::power_on(
        Board::EARLY_NTSC,
        rom.into_boxed_slice(),
        Box::default(),
        NonZeroU64::new(3).unwrap(),
    )
    .unwrap();
    let mut md_anchor = md.slot();
    let run_cd = |s: &mut System<MdCd>, end| {
        assert_eq!(
            s.run_cd_with_sinks(&mut Play, end, &mut anchor, &mut (), &mut ()),
            RunOutcome::Reached(end)
        );
    };
    let baseline_run = |s: &mut System<crate::Md>, end| {
        assert_eq!(
            s.run_with_sinks(&mut Play, end, &mut md_anchor, &mut (), &mut ()),
            RunOutcome::Reached(end)
        );
    };
    let cd_times = measure(&mut system, run_cd, target);
    let md_times = measure(&mut md, baseline_run, target);
    std::println!("3 emulated seconds, ms: CD {cd_times:?}, MD {md_times:?}");
}

#[test]
fn arbiter_start_and_held_dtack_have_different_equality_rules() {
    // At nominal NTSC, CD edge 176, MD tick 567 and Main clock 27 coincide.
    let time = DomainTimebase::new(Epoch::NTSC_CD);
    assert_eq!(Crossing::release_edges(&time, 0, Time::md(567)), (176, 588));
    assert_eq!(Crossing::release_edges(&time, 0, cd(175)), (175, 567));
    assert_eq!(Crossing::release_edges(&time, 0, Time::md(568)), (177, 588));
}

#[test]
fn rebased_release_edges_match_at_subtick_phases() {
    for (num, den, phase) in [(567, 176, 3), (4_987_821, 1_562_500, 1_111_111)] {
        let epoch = Epoch::new(0, 0, num, den, phase).unwrap();
        let original = DomainTimebase::new(epoch);
        let rebased = DomainTimebase::new(epoch.rebased(2).unwrap());
        for i in 1..220 {
            for at in [Time::md(num * 2 + i + 8), cd(den * 2 + i)] {
                assert_eq!(
                    Crossing::release_edges(&original, 0, at),
                    Crossing::release_edges(&rebased, 0, at)
                );
            }
        }
    }
}

#[test]
fn timer_expiry_and_iack_share_an_edge() {
    use top_bus::{CycleKind, SampleAt, Size};
    let mut system = machine(loop_rom(), 1);
    let board = &mut system.machine.sys;
    let write = CycleReq {
        master: 3,
        kind: CycleKind::Write,
        size: Size::Word,
        data: 8,
        ..CycleReq::default()
    };
    board
        .expansion
        .island
        .c
        .gate
        .register(Port::Sub, 0x32, &write, 0)
        .unwrap();
    board
        .expansion
        .island
        .c
        .gate
        .register(Port::Sub, 0x30, &CycleReq { data: 1, ..write }, 0)
        .unwrap();
    board.expansion.island.c.gate.tick(3072);
    assert_eq!(board.expansion.island.c.gate.level(), 3);
    let edge = 6144;
    board.expansion.island.c.cycle = Transaction::posted(CycleReq {
        kind: CycleKind::Iack,
        addr: 6,
        request: cd(edge - 16),
        ..write
    });
    assert!(board.expansion.island.c.cycle.grant(
        0,
        Timing {
            grant: edge - 16,
            sample: SampleAt::None,
            effect: Some(edge),
            end: Some(edge)
        },
        4
    ));
    let time = DomainTimebase::new(board.config.epoch);
    let mut play = Play;
    let mut exec = Execution::new(&mut play, 30000, &FAST);
    let mut window = Window::default();
    board.config.strict = true;
    assert_eq!(
        board.settle::<false, _>(&mut exec, &time, cd(edge), 0, true, false, &mut window),
        Err((cd(edge), Unknown::TimerPhase.into()))
    );
    board.config.strict = false;
    board
        .settle::<false, _>(&mut exec, &time, cd(edge), 0, true, false, &mut window)
        .unwrap();
    assert_eq!(board.expansion.island.c.gate.level(), 0);
    board.expansion.island.c.gate.tick(edge);
    assert_eq!(board.expansion.island.c.gate.level(), 3);
}

fn main_req(addr: u32, size: top_bus::Size, data: u32) -> CycleReq {
    CycleReq {
        addr,
        size,
        data,
        kind: top_bus::CycleKind::Write,
        ..CycleReq::default()
    }
}

#[test]
fn strict_control_edges_name_their_unknowns() {
    use top_bus::Size;
    let mut gate = Gate::POWER;
    let irq = main_req(0xa1_2000, Size::Byte, 1);
    // `crates/top-mcd/src/gate.rs` §4.2 (consensus G/B): held writes and release are exact.
    assert!(gate.requested);
    for value in [0, 2, 3, 1] {
        let req = main_req(0xa1_2001, Size::Byte, value);
        assert_eq!(gate.control_edge(&req, false, false), None);
        assert_eq!(gate.control_edge(&req, true, false), None);
        gate.register(Port::Main, 0, &req, 0).unwrap();
    }
    let same = main_req(0xa1_2001, Size::Byte, 1);
    assert_eq!(gate.control_edge(&same, false, false), None);
    for value in [0, 2, 3] {
        assert_eq!(
            gate.control_edge(&main_req(0xa1_2001, Size::Byte, value), false, false),
            Some(Unknown::InterruptLatency)
        );
    }
    assert_eq!(gate.control_edge(&irq, false, true), None);
    gate.register(Port::Sub, 0x32, &main_req(0xff_8032, Size::Word, 4), 0)
        .unwrap();
    assert_eq!(gate.control_edge(&irq, false, false), None);
    assert_eq!(
        gate.control_edge(&irq, false, true),
        Some(Unknown::SimultaneousWrite)
    );
    assert_eq!(
        gate.control_edge(&main_req(0xa1_2000, Size::Word, 0x0100), true, true),
        Some(Unknown::SimultaneousWrite)
    );
    assert_eq!(
        gate.control_edge(&main_req(0xa1_2001, Size::Byte, 0), true, false),
        Some(Unknown::ResetDuringGrant)
    );
}

#[test]
fn int2_request_needs_ien2() {
    use top_bus::{CycleKind, Size};
    let mut gate = Gate::POWER;
    let request = main_req(0xa1_2000, Size::Word, 0x0100);
    let read = CycleReq {
        kind: CycleKind::Read,
        ..request
    };
    gate.register(Port::Main, 0, &request, 0).unwrap();
    assert_eq!(gate.register(Port::Main, 0, &read, 0).unwrap() & 0x8100, 0);
    assert_eq!(gate.level(), 0);
    let enable = CycleReq {
        master: sub::SUB,
        ..main_req(0xff_8032, Size::Word, 4)
    };
    gate.register(Port::Sub, 0x32, &enable, 0).unwrap();
    // Writing zero to the request bit has no effect.
    gate.register(Port::Main, 0, &main_req(0xa1_2000, Size::Word, 0), 0)
        .unwrap();
    assert_eq!(gate.level(), 0);
    gate.register(Port::Main, 0, &request, 0).unwrap();
    assert_eq!(
        gate.register(Port::Main, 0, &read, 0).unwrap() & 0x8100,
        0x8100
    );
    assert_eq!(gate.level(), 2);
}

/// Give the Sub a granted cycle whose effect falls at `edge`.
fn sub_cycle(board: &mut CdMachine, req: CycleReq, edge: u64) {
    board.expansion.island.c.cycle = Transaction::posted(CycleReq {
        master: sub::SUB,
        request: cd(edge - 16),
        ..req
    });
    assert!(board.expansion.island.c.cycle.grant(
        0,
        Timing {
            grant: edge - 16,
            sample: top_bus::SampleAt::None,
            effect: Some(edge),
            end: Some(edge)
        },
        4
    ));
}

#[test]
fn res0_is_immediately_ready_and_strict_stops_only_on_the_write() {
    use top_bus::{CycleKind, Size};
    let mut system = machine(loop_rom(), 1);
    let board = &mut system.machine.sys;
    let time = DomainTimebase::new(board.config.epoch);
    let mut play = Play;
    let mut exec = Execution::new(&mut play, 30000, &FAST);
    let mut window = Window::default();
    let edge = 4096;
    let res0 = main_req(0xff_8001, Size::Byte, 0);
    let status = CycleReq {
        kind: CycleKind::Read,
        ..res0
    };
    board.config.strict = true;
    sub_cycle(board, res0, edge);
    assert_eq!(
        board.settle::<false, _>(&mut exec, &time, cd(edge), 0, true, false, &mut window),
        Err((cd(edge), Unknown::ResetFanout.into()))
    );
    board.config.strict = false;
    sub_cycle(board, res0, edge);
    board
        .settle::<false, _>(&mut exec, &time, cd(edge), 0, true, false, &mut window)
        .unwrap();
    let read = |board: &mut CdMachine, at| {
        board
            .expansion
            .island
            .c
            .gate
            .register(Port::Sub, 0, &status, at)
            .unwrap()
            & 1
    };
    assert_eq!(read(board, edge), 1);
    assert_eq!(read(board, edge + 4), 1);
    board.config.strict = true;
    sub_cycle(board, status, edge + 16);
    board
        .settle::<false, _>(&mut exec, &time, cd(edge + 16), 0, true, false, &mut window)
        .unwrap();
    let word = CycleReq {
        addr: 0xff_8000,
        size: Size::Word,
        ..status
    };
    assert_eq!(
        board
            .expansion
            .island
            .c
            .gate
            .register(Port::Sub, 0, &word, edge + 16)
            .unwrap(),
        1
    );
}

#[test]
fn res0_cdda_stem_uses_the_drive_domain() {
    #[derive(Default)]
    struct Stems(Vec<(Time, [i16; 2])>);
    impl crate::Rewind for Stems {
        type Mark = usize;
        fn mark(&mut self) -> usize {
            self.0.len()
        }
        fn rewind(&mut self, to: &usize) {
            self.0.truncate(*to);
        }
    }
    impl crate::Observer for Stems {
        type Reason = core::convert::Infallible;
        const ENABLED: bool = true;
        fn event(&mut self, _: u8, _: &top_bus::Event) {}
        fn apply(&mut self, _: u16, _: &top_bus::Apply) {}
        fn probe(&mut self, _: &top_bus::ProbeEvent, _: bool) -> top_bus::Flow<Self::Reason> {
            top_bus::Flow::Continue
        }
        fn audio_stem(&mut self, stem: top_bus::AudioStem, at: Time, level: [i16; 2]) {
            if stem == top_bus::AudioStem::McdCdda {
                self.0.push((at, level));
            }
        }
    }
    let mut system = machine(loop_rom(), 1);
    let board = &mut system.machine.sys;
    board.expansion.island.c.stream.held = [123, -456];
    let at = cd(4096);
    let time = DomainTimebase::new(board.config.epoch);
    let expected = Time::drive(board.config.drive.align_up(time, at));
    let mut inspect = Inspect::trace(Stems::default(), TableKind::Fast);
    sub_cycle(board, main_req(0xff_8001, top_bus::Size::Byte, 0), at.edge);
    board
        .settle::<false, _>(
            &mut Execution::new(&mut inspect, 30000, &FAST),
            &time,
            at,
            0,
            true,
            false,
            &mut Window::default(),
        )
        .unwrap();
    assert_eq!(inspect.obs.0, [(expected, [0; 2])]);
}

/// `crates/top-mcd/src/gate.rs` §4.1 fan-out (single-source G), using only authored register data.
#[test]
#[allow(clippy::too_many_lines)] // Explicit kept/reset sentinel matrix from `crates/top-mcd/src/gate.rs` §4.1.
fn res0_resets_peripherals_and_keeps_main_latches_and_memories() {
    use top_bus::{CycleKind, Size};
    let mut system = machine(loop_rom(), 1);
    let board = &mut system.machine.sys;
    let edge = 4096;
    let write = |address, value| main_req(address, Size::Word, value);
    let read = main_req(0, Size::Word, 0);
    for (port, offset, data) in [
        (Port::Main, 2, 0x40c0),
        (Port::Main, 6, 0x1234),
        (Port::Main, 0x0e, 0x12ab),
        (Port::Sub, 0x0e, 0x34cd),
        (Port::Sub, 0, 0x0301),
        (Port::Sub, 0x30, 2),
        (Port::Sub, 0x32, 0x7e),
        (Port::Sub, 0x4c, 0xab),
        (Port::Sub, 0x4e, 0xffff),
    ] {
        board
            .expansion
            .island
            .c
            .gate
            .register(port, offset, &write(0, data), 0)
            .unwrap();
    }
    for i in 0..8 {
        board
            .expansion
            .island
            .c
            .gate
            .register(Port::Main, 0x10 + i * 2, &write(0, 0xa000 + i), 0)
            .unwrap();
        board
            .expansion
            .island
            .c
            .gate
            .register(Port::Sub, 0x20 + i * 2, &write(0, 0xb000 + i), 0)
            .unwrap();
    }
    board
        .expansion
        .island
        .c
        .gate
        .register(Port::Main, 0, &write(0, 0x0102), 0)
        .unwrap();
    board.expansion.island.c.gate.publish_subcode(&[0x5a; 96]);
    board.expansion.island.c.gate.drive_irq |= 0x30;
    board.expansion.island.c.gate.tick(4);
    assert_eq!(board.expansion.island.c.gate.level(), 6);
    board.expansion.island.c.gate.word.command(Port::Main, 2);
    for (offset, value) in [
        (0x58, 7),
        (0x5a, 0x1234),
        (0x5c, 3),
        (0x5e, 0x88),
        (0x60, 7),
        (0x62, 1),
        (0x64, 1),
        (0x66, 0x88),
    ] {
        board
            .expansion
            .island
            .c
            .gate
            .graphics
            .register(offset, &write(0, value), 0, true, false)
            .unwrap();
    }
    assert!(board.expansion.island.c.gate.graphics.active());
    program_cdc(
        &mut board.expansion.island.c,
        edge - 16,
        7,
        1,
        &[2, 0, 0, 0, 0, 0],
    );
    assert!(board.expansion.island.c.cdc.next.is_some());
    board
        .expansion
        .island
        .c
        .cdd
        .register(0x36, &write(0, 4), 0, false)
        .unwrap();
    board
        .expansion
        .island
        .c
        .cdd
        .register(0x34, &write(0, 0x02a2), 0, false)
        .unwrap();
    board.expansion.island.c.stream.gain = 42;
    for ram in [
        &mut board.expansion.island.c.ram,
        &mut board.expansion.island.c.word,
        &mut board.expansion.island.c.bram,
        &mut board.expansion.island.c.buffer,
    ] {
        assert!(ram.set(0x100, 0x5a));
    }
    let cpu_hash = |board: &CdMachine| {
        let mut h = top_state::Xxh64::new(0);
        board.expansion.island.c.cpu_image().put(&mut h);
        h.finish()
    };
    let cpu = cpu_hash(board);
    let mut play = Play;
    let mut exec = Execution::new(&mut play, 30000, &FAST);
    let t = DomainTimebase::new(board.config.epoch);
    let mut window = Window::default();
    sub_cycle(board, main_req(0xff_8001, Size::Byte, 0), edge);
    // Grant is complete, but no reset state changes before the effect.
    board
        .settle::<false, _>(&mut exec, &t, cd(edge - 1), 0, true, false, &mut window)
        .unwrap();
    assert_eq!(board.expansion.island.c.gate.level(), 6);
    board
        .settle::<false, _>(&mut exec, &t, cd(edge), 0, true, false, &mut window)
        .unwrap();
    assert_eq!(cpu_hash(board), cpu);
    let mut rd = |port, offset| {
        board
            .expansion
            .island
            .c
            .gate
            .register(
                port,
                offset,
                &CycleReq {
                    kind: CycleKind::Read,
                    ..read
                },
                edge,
            )
            .unwrap()
    };
    assert_eq!(rd(Port::Sub, 0), 0x0301);
    assert_eq!(rd(Port::Main, 2), 0x40c2);
    assert_eq!(rd(Port::Main, 6), 0x1234);
    assert_eq!(rd(Port::Main, 0x0e), 0xabcd);
    for i in 0..8 {
        assert_eq!(
            rd(Port::Main, 0x10 + i * 2),
            0xa000 + u16::try_from(i).unwrap()
        );
        assert_eq!(
            rd(Port::Sub, 0x20 + i * 2),
            0xb000 + u16::try_from(i).unwrap()
        );
    }
    for offset in [0x0c, 0x30, 0x32, 0x4c, 0x4e, 0x50, 0x52, 0x54, 0x56] {
        assert_eq!(rd(Port::Sub, offset), 0);
    }
    assert_eq!(rd(Port::Main, 0) & 0x100, 0x100);
    assert_eq!(board.expansion.island.c.gate.deadline(), None);
    assert_eq!(board.expansion.island.c.gate.level(), 0);
    assert_eq!(board.expansion.island.c.gate.drive_irq, 0);
    for offset in [0x68, 0x100, 0x102, 0x17e] {
        assert_eq!(
            board.expansion.island.c.gate.read_subcode(offset, false),
            Ok(0)
        );
    }
    for offset in (0x58..=0x66).step_by(2) {
        assert_eq!(
            board.expansion.island.c.gate.graphics.register(
                offset,
                &CycleReq {
                    kind: CycleKind::Read,
                    ..read
                },
                edge,
                false,
                false
            ),
            Ok(0)
        );
    }
    assert!(!board.expansion.island.c.gate.graphics.active());
    for (offset, expected) in [(4, 0), (8, 0xffff), (10, 0xffff)] {
        assert_eq!(
            board.expansion.island.c.cdc.register(
                Port::Sub,
                offset,
                &CycleReq {
                    kind: CycleKind::Read,
                    ..read
                },
                edge,
                false
            ),
            Ok(expected)
        );
    }
    assert!(!board.expansion.island.c.cdc.irq());
    assert_eq!(board.expansion.island.c.cdc.next, None);
    assert_eq!(
        board.expansion.island.c.cdd.register(
            0x36,
            &CycleReq {
                kind: CycleKind::Read,
                ..read
            },
            0,
            false
        ),
        Ok(0x100)
    );
    for offset in (0x38..=0x4a).step_by(2) {
        let expected = if offset >= 0x42 {
            0x0f0f
        } else if offset == 0x40 {
            0x000f
        } else {
            0
        };
        assert_eq!(
            board.expansion.island.c.cdd.register(
                offset,
                &CycleReq {
                    kind: CycleKind::Read,
                    ..read
                },
                0,
                false
            ),
            Ok(expected)
        );
    }
    assert_eq!(board.expansion.island.c.stream.gain, 1024);
    assert_eq!(board.expansion.island.c.cdd.gain_target, 1024);
    for ram in [
        &board.expansion.island.c.ram,
        &board.expansion.island.c.word,
        &board.expansion.island.c.bram,
        &board.expansion.island.c.buffer,
    ] {
        assert_eq!(ram.bytes()[0x100], 0x5a);
    }
    // RES0 erased the request without erasing Main IFL2; enabling cannot revive it.
    board
        .expansion
        .island
        .c
        .gate
        .register(Port::Sub, 0x32, &write(0, 4), edge)
        .unwrap();
    assert_eq!(board.expansion.island.c.gate.level(), 0);
    board
        .expansion
        .island
        .c
        .gate
        .register(Port::Main, 0, &write(0, 0x0102), edge)
        .unwrap();
    assert_eq!(board.expansion.island.c.gate.level(), 2);
    board.expansion.island.c.gate.iack(2);
    assert_eq!(
        board
            .expansion
            .island
            .c
            .gate
            .register(
                Port::Main,
                0,
                &CycleReq {
                    kind: CycleKind::Read,
                    ..read
                },
                edge
            )
            .unwrap()
            & 0x100,
        0
    );
}

/// `crates/top-mcd/src/gate.rs` §4.3: single-source G for the word, consensus for byte aliases.
#[test]
fn main_flag_word_uses_low_data_and_both_byte_addresses_alias() {
    use top_bus::Size;
    let mut gate = Gate::POWER;
    gate.register(Port::Sub, 0x0e, &main_req(0xff_800e, Size::Word, 0x34cd), 0)
        .unwrap();
    for (addr, size, data, expected) in [
        (0xa1_200e, Size::Word, 0x12ab, 0xabcd),
        (0xa1_200e, Size::Byte, 0x56, 0x56cd),
        (0xa1_200f, Size::Byte, 0x78, 0x78cd),
    ] {
        assert_eq!(
            gate.register(Port::Main, 0x0e, &main_req(addr, size, data), 0),
            Ok(expected)
        );
    }
}

#[test]
fn mailbox_read_racing_its_write_samples_old_data() {
    use top_bus::{CycleKind, Size};
    let mut system = machine(loop_rom(), 1);
    let board = &mut system.machine.sys;
    let time = DomainTimebase::new(board.config.epoch);
    // At nominal NTSC with zero phase, CD edge 176 is MD tick 567.
    let (edge, md_at) = (176, 567);
    assert_eq!(time.cmp(cd(edge), Time::md(md_at)), Ordering::Equal);
    let mut play = Play;
    let mut exec = Execution::new(&mut play, 30000, &FAST);
    let read = CycleReq {
        kind: CycleKind::Read,
        ..main_req(0xa1_2020, Size::Word, 0)
    };
    let pending = |board: &mut CdMachine| {
        let mut cycle = Transaction::posted(read);
        assert!(cycle.grant(
            0,
            Timing {
                grant: md_at - 84,
                sample: top_bus::SampleAt::None,
                effect: Some(md_at),
                end: Some(md_at)
            },
            4
        ));
        board.expansion.link.crossings[0] = Crossing {
            word: board.expansion.island.c.gate.word,
            cycle,
            address: read.addr,
            select: 0,
            dtack: 0,
        };
        sub_cycle(board, main_req(0xff_8020, Size::Word, 0x4321), edge);
    };
    let mut window = Window::default();
    board.config.strict = true;
    pending(board);
    assert_eq!(
        board.settle::<false, _>(&mut exec, &time, cd(edge), md_at, true, true, &mut window),
        Err((Time::md(md_at), Unknown::MailboxRace.into()))
    );
    board.config.strict = false;
    pending(board);
    board
        .settle::<false, _>(&mut exec, &time, cd(edge), md_at, true, true, &mut window)
        .unwrap();
    assert_eq!(window.effects[0].map(|(_, value)| value), Some(0));
    assert_eq!(
        board
            .expansion
            .island
            .c
            .gate
            .register(Port::Main, 0x20, &read, edge),
        Ok(0x4321)
    );
}

#[test]
fn main_observes_sub_status_cleared_between_two_publications() {
    let mut rom = loop_rom();
    for (out, word) in rom[0x100..].chunks_exact_mut(2).zip([
        0x33fcu16, 1, 0x00a1, 0x2010, // acknowledge the first status
        0x4a79, 0x00a1, 0x2020, // TST.W $A12020
        0x66f8, // BNE.S to TST
        0x33fc, 0, 0x00a1, 0x2010, // clear command 0
        0x60fe,
    ]) {
        out.copy_from_slice(&word.to_be_bytes());
    }
    let build = |id| {
        let mut m = machine(rom.clone(), id);
        let c = &mut m.machine.sys.expansion.island.c;
        c.gate.released = true;
        c.gate.requested = false;
        assert!(c.ram.set16(0, 7));
        assert!(c.ram.set16(2, 0xfff0));
        assert!(c.ram.set16(6, 0x100));
        c.gate
            .register(
                Port::Sub,
                0x20,
                &main_req(0xff_8020, top_bus::Size::Word, 3),
                0,
            )
            .unwrap();
        for (i, word) in [0x4a78, 0x8010, 0x67fa, 0x4278, 0x8020] // wait for ACK and clear status
            .into_iter()
            .chain(core::iter::repeat_n(0x4e71, 32))
            .chain([
                0x31fc, 3, 0x8020, // publish the same nonzero status again
                0x3038, 0x8010, 0x5240, 0x31c0, 0x8022, 0x60fe, // report command + 1
            ])
            .enumerate()
        {
            assert!(c.ram.set16(0x100 + i * 2, word));
        }
        m
    };
    let mut play = build(1);
    let mut exact = build(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    let cut = Time::md(10_260);
    assert_eq!(
        play.run_until(&mut Play, cut, &mut play.slot()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(
        exact.run_until(&mut reference, cut, &mut exact.slot()),
        RunOutcome::Reached(cut)
    );
    let read = |system: &mut System<MdCd>, offset| {
        system.machine.sys.expansion.island.c.gate.register(
            Port::Main,
            offset,
            &CycleReq {
                kind: top_bus::CycleKind::Read,
                ..main_req(0xa1_2000 + offset, top_bus::Size::Word, 0)
            },
            0,
        )
    };
    for system in [&mut play, &mut exact] {
        assert_eq!(read(system, 0x20), Ok(3));
        assert_eq!(read(system, 0x22), Ok(1));
    }
}

#[test]
fn main_observes_sub_flag_set_and_cleared_in_one_line() {
    let cut = Time::md(10_260);
    // Both the low byte and the word expose the Sub flag.
    for (test, address) in [(0x4a39, 0x200f), (0x4a79, 0x200e)] {
        let mut rom = loop_rom();
        for (out, word) in rom[0x100..].chunks_exact_mut(2).zip([
            test, 0x00a1, address, 0x67f8, // wait for Sub to set the flag
            test, 0x00a1, address, 0x66f8, // wait for Sub to clear the flag
            0x33fc, 1, 0x00a1, 0x2010, // report both transitions
            0x60fe,
        ]) {
            out.copy_from_slice(&u16::to_be_bytes(word));
        }
        let build = |id| {
            let mut m = machine(rom.clone(), id);
            let c = &mut m.machine.sys.expansion.island.c;
            c.gate.released = true;
            c.gate.requested = false;
            assert!(c.ram.set16(0, 7));
            assert!(c.ram.set16(2, 0xfff0));
            assert!(c.ram.set16(6, 0x100));
            for (i, word) in core::iter::repeat_n(0x4e71, 16)
                .chain([0x11fc, 1, 0x800f]) // set Sub flag
                .chain(core::iter::repeat_n(0x4e71, 32))
                .chain([0x4238, 0x800f, 0x60fe]) // clear Sub flag and loop
                .enumerate()
            {
                assert!(c.ram.set16(0x100 + i * 2, word));
            }
            m
        };
        let mut exact = build(1);
        let mut play = build(2);
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        for (name, system) in [("Exact", &mut exact), ("Play", &mut play)] {
            let command = system.machine.sys.expansion.island.c.gate.register(
                Port::Main,
                0x10,
                &CycleReq {
                    kind: top_bus::CycleKind::Read,
                    ..main_req(0xa1_2010, top_bus::Size::Word, 0)
                },
                0,
            );
            assert_eq!(command, Ok(1), "{name} missed a flag edge at {address:04x}");
        }
    }
}

#[test]
fn main_observes_a_sub_word_ram_switch_in_the_same_line() {
    let cut = Time::md(10_260);
    let mut rom = loop_rom();
    for (out, word) in rom[0x100..].chunks_exact_mut(2).zip([
        0x7000, // MOVEQ #0,D0
        0x5240, // ADDQ.W #1,D0
        0x0839, 2, 0x00a1, 0x2003, // BTST #2,$A12003
        0x67f4, // BEQ.S to ADDQ
        0x33c0, 0x00a1, 0x2010, // report the number of polls
        0x60fe,
    ]) {
        out.copy_from_slice(&u16::to_be_bytes(word));
    }
    let build = |id| {
        let mut m = machine(rom.clone(), id);
        let c = &mut m.machine.sys.expansion.island.c;
        c.gate.released = true;
        c.gate.requested = false;
        assert!(c.ram.set16(0, 7));
        assert!(c.ram.set16(2, 0xfff0));
        assert!(c.ram.set16(6, 0x100));
        for (i, word) in core::iter::repeat_n(0x4e71, 48)
            .chain([0x11fc, 4, 0x8003, 0x60fe]) // split the Word RAM and loop
            .enumerate()
        {
            assert!(c.ram.set16(0x100 + i * 2, word));
        }
        m
    };
    let mut exact = build(1);
    let mut play = build(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    assert_eq!(
        exact.run_until(&mut reference, cut, &mut exact.slot()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(
        play.run_until(&mut Play, cut, &mut play.slot()),
        RunOutcome::Reached(cut)
    );
    let [polls, fast] = [&mut exact, &mut play].map(|system| {
        let read = CycleReq {
            kind: top_bus::CycleKind::Read,
            ..main_req(0xa1_2010, top_bus::Size::Word, 0)
        };
        let gate = &mut system.machine.sys.expansion.island.c.gate;
        gate.register(Port::Main, 0x10, &read, 0).unwrap()
    });
    assert!(polls > 1, "Main never waited: {polls}");
    assert_eq!(fast, polls);
}

#[test]
fn ungranted_main_prg_access_stops_with_contention_evidence() {
    let mut rom = loop_rom();
    // MOVE.B #1,$A12001; MOVE.W $420000,D0; BRA.S *
    rom[0x100..0x10e].copy_from_slice(&[
        0x13, 0xfc, 0, 1, 0, 0xa1, 0x20, 1, 0x30, 0x39, 0, 0x42, 0, 0,
    ]);
    rom[0x10e..0x110].copy_from_slice(&[0x60, 0xfe]);
    let mut play = machine(rom.clone(), 1);
    let result = play.run_until(&mut Play, Time::md(5001), &mut play.slot());
    let RunOutcome::UnknownHardware { evidence, .. } = result else {
        panic!("{result:?}")
    };
    assert_eq!(evidence, Unknown::PrgContention.evidence());
    let mut exact = machine(rom, 2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    assert_eq!(
        exact.run_until(&mut reference, Time::md(5001), &mut exact.slot()),
        result
    );
    assert_eq!(digest(&mut play), digest(&mut exact));
}

#[test]
fn sub_samples_a_coincident_sres_release_on_its_next_edge() {
    // Main's write effects lie on its 21-tick grid. With these phases a Sub
    // edge can coincide with one, and padding moves the write by 84 ticks.
    let mut coincident = 0;
    for phase in [0, 84, 168] {
        for pad in 0..27 {
            let mut rom = loop_rom();
            let mut code = alloc::vec![];
            for _ in 0..pad {
                code.extend_from_slice(&[0x4e, 0x71]);
            }
            // MOVE.B #1,$A12001; BRA.S *
            code.extend_from_slice(&[0x13, 0xfc, 0, 1, 0, 0xa1, 0x20, 1, 0x60, 0xfe]);
            rom[0x100..0x100 + code.len()].copy_from_slice(&code);
            let build = |id| {
                System::power_on_cd(
                    Board::EARLY_NTSC,
                    rom.clone().into_boxed_slice(),
                    phase,
                    false,
                    NonZeroU64::new(id).unwrap(),
                )
                .unwrap()
            };
            let cut = Time::md(4000);
            let mut play = build(1);
            assert_eq!(
                play.run_until(&mut Play, cut, &mut play.slot()),
                RunOutcome::Reached(cut)
            );
            let mut exact = build(2);
            let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
            reference.steps = NonZeroU32::MIN;
            assert_eq!(
                exact.run_until(&mut reference, cut, &mut exact.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(digest(&mut play), digest(&mut exact));
            let writes: Vec<_> = reference
                .obs
                .0
                .iter()
                .filter(|(_, e)| e.addr == 0xa1_2001 && e.class == top_bus::Class::Change)
                .map(|(_, e)| e.at)
                .collect();
            let write = writes[0];
            assert!(writes.iter().all(|&at| at == write), "{writes:?}");
            let time = DomainTimebase::new(play.machine.sys.config.epoch);
            let after = time.align_after(&sub::CLOCK, write);
            if time.align_up(&sub::CLOCK, write) != after {
                coincident += 1;
            }
            for m in [&play, &exact] {
                assert_eq!(
                    m.machine.sys.expansion.island.c.lines.reset.released,
                    Some(after),
                    "{phase} {pad}"
                );
            }
        }
    }
    assert!(coincident > 0);
}

fn observe_word_wait(c: &sub::Island, held: &mut bool, woken: &mut bool) -> bool {
    if c.cycle.phase() == top_bus::RecordPhase::Granted && c.cycle.timing().end.is_none() {
        *held = true;
        assert_eq!(c.cycle.req().addr, 0x80002);
        assert_eq!(&c.word.bytes()[2..4], &[0, 0]);
    }
    let pending = c.cycle.phase() == top_bus::RecordPhase::Granted && c.cycle.req().addr == 0x80002;
    if pending && c.cycle.timing().end.is_some() {
        *woken = true;
        assert!(c.lines.arbitration.is_some());
        assert_eq!(&c.word.bytes()[2..4], &[0, 0]);
    }
    pending
}

#[test]
#[ignore = "requires assembled synthetic Word RAM diagnostic"]
fn word_ram_handoff_and_dma() {
    let rom = std::fs::read(
        std::path::Path::new(&std::env::var_os("TOP_MCD_FIXTURE_DIR").unwrap())
            .join("word-main.bin"),
    )
    .unwrap();
    let mut play = machine(rom.clone(), 1);
    let mut exact = machine(rom.clone(), 2);
    let mut fast = machine(rom.clone(), 3);
    let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    let mut observed = Inspect::trace(Trace::default(), TableKind::Fast);
    let (mut held, mut woken) = (false, false);
    let (mut play_held, mut play_woken) = (false, false);
    let mut pending_saves = Vec::new();
    let mut play_pending_saves = Vec::new();
    let (mut video, mut audio) = (Picture::default(), Audio::default());
    let (mut exact_video, mut exact_audio) = (Picture::default(), Audio::default());
    for (i, cut) in [
        Time::md(47),
        cd(3711),
        Time::md(36557),
        // DMNA lands at MD 43,260 and the held write's DTACK at CD 13,432
        // (MD 43,271.x). Cut strictly between them, never on either edge.
        Time::md(43_265),
        Time::md(50773),
        cd(20671),
        Time::md(90971),
        Time::md(130_003),
        Time::md(2_710_037),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            play.run_cd_with_sinks(&mut Play, cut, &mut play.slot(), &mut video, &mut audio),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            fast.run_until(&mut observed, cut, &mut fast.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_cd_with_sinks(
                &mut reference,
                cut,
                &mut exact.slot(),
                &mut exact_video,
                &mut exact_audio
            ),
            RunOutcome::Reached(cut)
        );
        assert_eq!(observed.obs, reference.obs);
        assert_eq!(digest(&mut fast), digest(&mut exact));
        assert_eq!(video.0.len(), exact_video.0.len(), "{cut:?}");
        assert_eq!(audio.0.len(), exact_audio.0.len(), "{cut:?}");
        let pending =
            observe_word_wait(&exact.machine.sys.expansion.island.c, &mut held, &mut woken);
        let play_pending = observe_word_wait(
            &play.machine.sys.expansion.island.c,
            &mut play_held,
            &mut play_woken,
        );
        let mut tools = exact.cd_file_tools().unwrap();
        let mut bytes = alloc::vec![0;tools.size_bound()];
        if pending {
            let len = exact.save_cd_file(&mut bytes, &mut tools).unwrap();
            pending_saves.push(bytes[..len].to_vec());
        }
        let before = digest(&mut play);
        let len = play.save_cd_file(&mut bytes, &mut tools).unwrap();
        if play_pending {
            play_pending_saves.push(bytes[..len].to_vec());
        }
        play = machine(rom.clone(), i as u64 + 4);
        play.load_cd_file(&bytes[..len], &mut tools).unwrap();
        assert_eq!(digest(&mut play), before);
    }
    assert!(held && woken);
    assert!(play_held && play_woken);
    assert!(!play_pending_saves.is_empty());
    assert!(!video.0.is_empty() && !audio.0.is_empty());
    let last = digest(&mut exact);
    check_restored_pending_writes(&rom, &pending_saves, last);
    let play_last = digest(&mut play);
    for (i, bytes) in play_pending_saves.iter().enumerate() {
        let mut restored = machine(rom.clone(), 200 + i as u64);
        let mut tools = restored.cd_file_tools().unwrap();
        restored.load_cd_file(bytes, &mut tools).unwrap();
        let end = Time::md(2_710_037);
        assert_eq!(
            restored.run_until(&mut Play, end, &mut restored.slot()),
            RunOutcome::Reached(end)
        );
        assert_eq!(digest(&mut restored), play_last);
        check_word_results(&reference.obs, &mut restored.machine.sys);
    }
    check_word_results(&reference.obs, &mut exact.machine.sys);
    check_word_results(&reference.obs, &mut play.machine.sys);
}

/// Each restored pending write completes exactly once, at the same edges.
fn check_restored_pending_writes(rom: &[u8], saves: &[Vec<u8>], last: crate::StateHash) {
    let end = Time::md(2_710_037);
    for (i, bytes) in saves.iter().enumerate() {
        let mut restored = machine(rom.to_vec(), 100 + i as u64);
        let mut tools = restored.cd_file_tools().unwrap();
        restored.load_cd_file(bytes, &mut tools).unwrap();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
        assert_eq!(
            restored.run_until(&mut trace, end, &mut restored.slot()),
            RunOutcome::Reached(end)
        );
        let writes: Vec<_> = trace
            .obs
            .1
            .iter()
            .filter_map(|e| match e {
                top_bus::Event::Cycle {
                    addr: 0x80002,
                    grant,
                    end,
                    ..
                } => Some((*grant, *end)),
                _ => None,
            })
            .collect();
        assert_eq!(writes, [(6_756, 13_432)]);
        assert_eq!(digest(&mut restored), last);
    }
}

fn check_word_results(trace: &Trace, machine: &mut CdMachine) {
    let held_writes: Vec<_> = trace
        .1
        .iter()
        .filter_map(|e| {
            if let top_bus::Event::Cycle {
                addr: 0x80002,
                grant,
                end,
                ..
            } = e
            {
                Some((*grant, *end))
            } else {
                None
            }
        })
        .collect();
    let uncontended: Vec<_> = trace
        .1
        .iter()
        .filter_map(|e| match e {
            top_bus::Event::Cycle {
                addr: 0xc0000,
                grant,
                end,
                ..
            } => Some(end - grant),
            _ => None,
        })
        .collect();
    assert_eq!(uncontended, [16, 16]);
    assert_eq!(held_writes, [(6_756, 13_432)]);
    let c = &mut machine.expansion.island.c;
    for (offset, expected) in [
        (0x10, 0xface),
        (0x12, 0xabcd),
        (0x22, 0xface),
        (0x14, 0),
        (0x16, 0xabcd),
    ] {
        assert_eq!(
            c.gate.register(Port::Main, offset, &CycleReq::default(), 0),
            Ok(expected)
        );
    }
    let dma: Vec<_> = trace
        .0
        .iter()
        .filter(|(s, e)| {
            *s == crate::Storage::CdWordRam as u16 && e.source == top_bus::SourceId::Master(2)
        })
        .map(|(_, e)| (e.addr, e.sampled))
        .collect();
    assert_eq!(dma, [(0x60_0000, 0), (0x60_0002, 0xabcd)]);
    assert_eq!(machine.expansion.link.dma_latch, 0x3456);
}

#[test]
fn split_banks_alias_the_physical_words_and_cell_raster() {
    use top_bus::{CycleKind, Size};
    let mut island = Island::new(&CdToc::default(), &DomainTimebase::new(Epoch::NTSC_CD));
    let req = CycleReq {
        size: Size::Word,
        ..CycleReq::default()
    };
    // Distinct per-address, per-bank data in 2M order. The oracle walks the
    // raster by row and column, independently of the bus decoder's permutation.
    let pattern = |bank: u32, p: u32| {
        u16::try_from((p.wrapping_mul(173) ^ (p >> 9) ^ (bank * 0x9797)) & 0xffff).unwrap()
    };
    for p in (0..0x20000).step_by(2) {
        for bank in 0..2 {
            island
                .gate
                .word
                .access(
                    Port::Main,
                    &CycleReq {
                        addr: 0x60_0000 + 2 * p + 2 * bank,
                        kind: CycleKind::Write,
                        data: u32::from(pattern(bank, p)),
                        ..req
                    },
                    &mut island.word,
                )
                .unwrap();
        }
    }
    for bank in 0..2_u8 {
        let mode = &mut island.gate.word;
        mode.command(Port::Sub, 4 | bank);
        for (base, height) in [
            (0, 32),
            (0x10000, 16),
            (0x18000, 8),
            (0x1c000, 4),
            (0x1e000, 4),
        ] {
            let mut aperture = 0x62_0000 + base;
            for col in 0..64 {
                for row in 0..8 * height {
                    for lane in [0, 2] {
                        let p = base + row * 256 + col * 4 + lane;
                        let expected = pattern(u32::from(bank), p);
                        for addr in [aperture, 0x60_0000 + p] {
                            assert_eq!(
                                mode.access(
                                    Port::Main,
                                    &CycleReq { addr, ..req },
                                    &mut island.word
                                ),
                                Ok(expected)
                            );
                        }
                        assert_eq!(
                            mode.access(
                                Port::Sub,
                                &CycleReq {
                                    addr: 0xc0000 + p,
                                    ..req
                                },
                                &mut island.word
                            ),
                            Ok(pattern(u32::from(bank ^ 1), p))
                        );
                        aperture += 2;
                    }
                }
            }
        }
    }
}

#[test]
fn dot_priority_lanes_and_latent_owner() {
    use top_bus::{CycleKind, Size};
    let mut island = Island::new(&CdToc::default(), &DomainTimebase::new(Epoch::NTSC_CD));
    let mode = &mut island.gate.word;
    mode.command(Port::Sub, 4);
    mode.command(Port::Main, 0);
    mode.command(Port::Sub, 4);
    assert_eq!(mode.status(Port::Main), 6);
    mode.command(Port::Sub, 5);
    assert_eq!(mode.status(Port::Main), 5);
    for (pm, expected) in [(0, 0x08cd), (1, 0xabcd), (2, 0xa8cd)] {
        mode.command(Port::Sub, 5 | pm << 3);
        let write = CycleReq {
            kind: CycleKind::Write,
            size: Size::Word,
            ..CycleReq::default()
        };
        mode.access(
            Port::Sub,
            &CycleReq {
                addr: 0xc0000,
                data: 0xabcd,
                ..write
            },
            &mut island.word,
        )
        .unwrap();
        mode.access(
            Port::Sub,
            &CycleReq {
                addr: 0x80000,
                data: 0xf0f8,
                ..write
            },
            &mut island.word,
        )
        .unwrap();
        let read = CycleReq {
            addr: 0xc0000,
            size: Size::Word,
            ..CycleReq::default()
        };
        assert_eq!(
            mode.access(Port::Sub, &read, &mut island.word),
            Ok(expected)
        );
        assert_eq!(
            mode.access(
                Port::Sub,
                &CycleReq {
                    addr: 0x80002,
                    ..read
                },
                &mut island.word
            ),
            Ok(0x0c0d)
        );
    }
    mode.command(Port::Sub, 5);
    mode.access(
        Port::Sub,
        &CycleReq {
            addr: 0x80003,
            kind: CycleKind::Write,
            data: 0xf1,
            ..CycleReq::default()
        },
        &mut island.word,
    )
    .unwrap();
    mode.command(Port::Sub, 0x1d);
    assert_eq!(
        mode.access(
            Port::Sub,
            &CycleReq {
                addr: 0x80003,
                kind: CycleKind::Write,
                data: 2,
                ..CycleReq::default()
            },
            &mut island.word
        ),
        Err(Unknown::WordRam)
    );
    assert_eq!(
        mode.access(
            Port::Sub,
            &CycleReq {
                addr: 0x80002,
                ..CycleReq::default()
            },
            &mut island.word
        ),
        Ok(0x0c01)
    );
    mode.command(Port::Main, 2);
    mode.command(Port::Sub, 0);
    assert_eq!(mode.status(Port::Main), 2);
    mode.command(Port::Sub, 1);
    assert_eq!(mode.status(Port::Main), 1);
}

#[test]
fn refresh_and_dtack_release_grids() {
    let profile = WordRamProfile {
        arbiter_period: 4,
        refresh_period: 32,
        refresh_busy: 8,
        dma_power_word: 0x55aa,
    };
    let time = DomainTimebase::new(Epoch::new(0, 0, 1, 1, 0).unwrap());
    for (release, select, dtack) in [
        (7, 8, 21),
        (8, 8, 21),
        (21, 24, 42),
        (32, 40, 42),
        (41, 44, 63),
    ] {
        assert_eq!(
            Crossing::for_address(&time, 0, release, 0x60_0000, profile, Boot::Cartridge),
            (select, dtack)
        );
    }
    let mut system = machine(loop_rom(), 1);
    let board = &mut system.machine.sys;
    board.config.word = profile;
    board.expansion.island.c.gate.released = true;
    board.expansion.island.c.gate.word.command(Port::Main, 2);
    let hold = |board: &mut CdMachine| {
        board.expansion.island.c.cycle = Transaction::posted(CycleReq {
            master: sub::SUB,
            request: cd(0),
            addr: 0x80004,
            size: top_bus::Size::Word,
            kind: top_bus::CycleKind::Write,
            data: 0xcafe,
            ..CycleReq::default()
        });
        assert!(board.expansion.island.c.cycle.grant(
            0,
            Timing {
                grant: 0,
                sample: top_bus::SampleAt::None,
                effect: None,
                end: None
            },
            4
        ));
    };
    hold(board);
    board.config.strict = true;
    assert_eq!(
        board.split_port().1.wake_word::<false>(&time, cd(32)),
        Err((cd(32), Unknown::WordRam.into()))
    );
    assert_eq!(board.expansion.island.c.cycle.timing().end, None);
    board.config.strict = false;
    board
        .split_port()
        .1
        .wake_word::<false>(&time, cd(32))
        .unwrap();
    assert_eq!(board.expansion.island.c.lines.arbitration, Some(40));
    assert_eq!(board.expansion.island.c.cycle.pending_effect(), Some(44));
    // A release on an arbiter edge outside refresh starts there (at or
    // after), and DTACK is sampled on the next Sub edge (strictly after).
    hold(board);
    board
        .split_port()
        .1
        .wake_word::<false>(&time, cd(20))
        .unwrap();
    assert_eq!(board.expansion.island.c.lines.arbitration, Some(20));
    assert_eq!(board.expansion.island.c.cycle.pending_effect(), Some(24));
}

#[test]
fn main_word_ram_effect_racing_ret_keeps_its_grant_view() {
    use top_bus::{CycleKind, Size};
    let mut system = machine(loop_rom(), 1);
    let board = &mut system.machine.sys;
    let time = DomainTimebase::new(board.config.epoch);
    board.expansion.island.c.gate.word.command(Port::Main, 2);
    let write = CycleReq {
        kind: CycleKind::Write,
        ..main_req(0x60_0000, Size::Word, 0xbeef)
    };
    let mut cycle = Transaction::posted(write);
    assert!(cycle.grant(
        0,
        Timing {
            grant: 1008,
            sample: top_bus::SampleAt::None,
            effect: Some(1092),
            end: Some(1092)
        },
        4
    ));
    // MD 1,008 is clear of the default profile's refresh slots.
    let (select, dtack) = Crossing::for_address(
        &time,
        0,
        1008,
        write.addr,
        board.config.word,
        board.config.boot,
    );
    // Granted while Sub owned both banks; Sub then returns them with RET=1.
    let crossing = Crossing {
        word: board.expansion.island.c.gate.word,
        cycle,
        address: write.addr,
        select,
        dtack,
    };
    board.expansion.island.c.gate.word.command(Port::Sub, 1);
    board.config.strict = true;
    assert_eq!(
        board
            .split_port()
            .1
            .main_effect::<false>(crossing, 0, false),
        Err(Unknown::WordRam)
    );
    board.config.strict = false;
    assert_eq!(
        board
            .split_port()
            .1
            .main_effect::<false>(crossing, 0, false),
        Ok(0)
    );
    assert_eq!(&board.expansion.island.c.word.bytes()[..2], &[0, 0]);
    // In 1M a read granted on bank 0 keeps that bank when Sub swaps before
    // its effect (ADR-0002 §4.3 grant latch, U-0021).
    assert!(board.expansion.island.c.word.set16(0, 0x0b00));
    assert!(board.expansion.island.c.word.set16(2, 0x0b01));
    board.expansion.island.c.gate.word.command(Port::Sub, 4);
    let read = Transaction::posted(CycleReq {
        kind: CycleKind::Read,
        ..write
    });
    let mut cycle = read;
    assert!(cycle.grant(
        0,
        Timing {
            grant: 1008,
            sample: top_bus::SampleAt::None,
            effect: Some(1092),
            end: Some(1092)
        },
        4
    ));
    let crossing = Crossing {
        word: board.expansion.island.c.gate.word,
        cycle,
        ..crossing
    };
    board.expansion.island.c.gate.word.command(Port::Sub, 5);
    board.config.strict = true;
    assert_eq!(
        board
            .split_port()
            .1
            .main_effect::<false>(crossing, 0, false),
        Err(Unknown::WordRam)
    );
    board.config.strict = false;
    assert_eq!(
        board
            .split_port()
            .1
            .main_effect::<false>(crossing, 0, false),
        Ok(0x0b00)
    );
}

#[test]
fn debugger_sub_view_follows_an_access_in_flight_across_a_mode_change() {
    let mut board = machine(loop_rom(), 1).machine.sys.expansion.island;
    // $080000 reads this word in 2M. In 1M it is a dot-image cell.
    assert!(board.c.word.set16(0, 0x1234));
    board.c.cycle = Transaction::default();
    assert_eq!(board.debug_sub_byte(0x08_0000), None);
    // No Sub cycle has run since the grant, so the latch still says Main.
    board.c.gate.word.command(Port::Main, 2);
    assert_eq!(board.debug_sub_byte(0x08_0000), Some(0x12));

    let grant = |addr| {
        let mut cycle = Transaction::posted(CycleReq {
            addr,
            size: top_bus::Size::Word,
            ..CycleReq::default()
        });
        assert!(cycle.grant(
            0,
            Timing {
                grant: 1008,
                sample: top_bus::SampleAt::None,
                effect: Some(1024),
                end: Some(1024)
            },
            4
        ));
        cycle
    };
    board.c.lines.word_mode = board.c.gate.word;
    board.c.cycle = grant(0x08_0000);
    board.c.gate.word.command(Port::Sub, 1);
    // The access in flight still owns the bank. The next one does not.
    assert_eq!(board.debug_sub_byte(0x08_0001), Some(0x34));
    board.c.cycle = Transaction::default();
    assert_eq!(board.debug_sub_byte(0x08_0001), None);
    // A program fetch in flight says nothing about the Word RAM view.
    board.c.cycle = grant(0x200);
    assert_eq!(board.debug_sub_byte(0x08_0001), None);
}

#[test]
fn blocked_sub_read_holds_until_dmna_and_samples_released_data() {
    let mut system = machine(loop_rom(), 1);
    let c = &mut system.machine.sys.expansion.island.c;
    // Vectors, then MOVE.W $080006,D0; MOVE.W D0,$FF8020; BRA.S *.
    for (at, word) in [
        (0, 7),
        (2, 0xfff0),
        (6, 0x100),
        (0x100, 0x3039),
        (0x102, 8),
        (0x104, 6),
        (0x106, 0x33c0),
        (0x108, 0xff),
        (0x10a, 0x8020),
        (0x10c, 0x60fe),
    ] {
        assert!(c.ram.set16(at, word));
    }
    assert!(c.word.set16(6, 0x1234));
    c.gate.released = true;
    c.gate.requested = false;
    let held = Time::md(20_000);
    assert_eq!(
        system.run_until(&mut Play, held, &mut system.slot()),
        RunOutcome::Reached(held)
    );
    let c = &mut system.machine.sys.expansion.island.c;
    // Main owns 2M Word RAM at power. The Sub read waits like a write.
    assert_eq!(c.cycle.phase(), top_bus::RecordPhase::Granted);
    assert_eq!(c.cycle.timing().end, None);
    assert_eq!(c.cycle.req().addr, 0x80006);
    assert!(!c.cycle.req().kind.is_write());
    c.gate.word.command(Port::Main, 2);
    let done = Time::md(40_000);
    assert_eq!(
        system.run_until(&mut Play, done, &mut system.slot()),
        RunOutcome::Reached(done)
    );
    assert_eq!(
        system.machine.sys.expansion.island.c.gate.register(
            Port::Main,
            0x20,
            &CycleReq::default(),
            0
        ),
        Ok(0x1234)
    );
}

fn drive_mailbox_fixture(id: u64) -> System<MdCd> {
    let path = std::path::PathBuf::from(std::env::var_os("TOP_MCD_FIXTURE_DIR").unwrap());
    let bytes = std::fs::read(path.join("disc/fixture.toc")).unwrap();
    let (tracks, end) = bytes.split_at(bytes.len() - 4);
    let mut tracks: Box<[CdTrack]> = tracks
        .chunks_exact(9)
        .map(|t| CdTrack {
            start: u32::from_be_bytes(t[..4].try_into().unwrap()),
            index_one: u32::from_be_bytes(t[4..8].try_into().unwrap()),
            data: t[8] != 0,
        })
        .collect();
    tracks[0].start = 0;
    let toc = CdToc::new(tracks, u32::from_be_bytes(end.try_into().unwrap())).unwrap();
    let toc = toc
        .with_sectors(materialize_pregap(fixture_sectors(&path.join("disc"))))
        .unwrap();
    System::power_on_cd_transport(
        Board::EARLY_NTSC,
        std::fs::read(path.join("drive-main.bin"))
            .unwrap()
            .into_boxed_slice(),
        0,
        false,
        NonZeroU64::new(id).unwrap(),
        WordRamProfile::default(),
        17,
        toc,
    )
    .unwrap()
}

#[test]
#[ignore = "requires testroms/mcd/build.sh in TOP_MCD_FIXTURE_DIR"]
fn drive_mailbox_crosses_irq_and_restores_partial_reply() {
    let mut play = drive_mailbox_fixture(1);
    let mut exact = drive_mailbox_fixture(2);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    inspect.steps = NonZeroU32::MIN;
    // First playing exchange: RS0 at FIRST + 13 report periods, then
    // RS1 (the status word is complete) and RS9 (the packet is complete).
    let drive = play.machine.sys.config.drive;
    let report = 121_600 + 13 * DriveClock::SECTOR_EDGES;
    let rs0 = drive.md_ceiling(report);
    let rs1 = drive.md_ceiling(report + 616);
    let rs9 = drive.md_ceiling(report + 9 * 616);
    assert_eq!((rs0, rs1, rs9), (29_077_111, 29_082_970, 29_129_845));
    for (md, irq) in [
        (1_155_813, false),
        (1_175_123, false),
        (1_199_111, true),
        (1_213_333, true),
        (3_600_037, true),  // first seeking report
        (17_003_039, true), // acquisition in progress
        (rs0 - 1, true),    // still the preceding seeking reply
        (rs0, true),        // RS0 changes to Playing; RS1 is still $F
        (rs1 - 1, true),
        (rs1, true), // complete Playing status word
        (rs9, true), // complete first Playing packet
    ] {
        let cut = Time::md(md);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut inspect, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        let a = MdCd::scalar_seed(&play.machine.sys);
        let b = MdCd::scalar_seed(&exact.machine.sys);
        let mut pa = Vec::new();
        let mut pb = Vec::new();
        CdMachine::scalar_instances(&a, |p, k, v| pa.push((p, k, v)));
        CdMachine::scalar_instances(&b, |p, k, v| pb.push((p, k, v)));
        for (x, y) in pa.iter().zip(pb.iter()) {
            assert_eq!(x, y, "first divergent instance at {cut:?}");
        }
        assert_eq!(digest(&mut play), digest(&mut exact));
        assert_eq!(play.machine.sys.expansion.island.c.gate.level() == 4, irq);
        let drive = &mut play.machine.sys.expansion.island.c.cdd;
        let req = CycleReq::default();
        if md == 1_213_333 {
            // Disc-present TOC reply (`crates/top-mcd/src/cdd.rs` §7.1). RS0 is 9,
            // including in the packet checksum.
            for (off, data) in [(0x38, 0x904), (0x3a, 1), (0x3c, 3), (0x3e, 0), (0x40, 14)] {
                assert_eq!(drive.register(off, &req, 0, false), Ok(data));
            }
        } else if md >= 3_600_037 {
            let playing = md >= rs0 - 1;
            let status = if md < rs0 {
                0x20f
            } else if md < rs1 {
                0x10f
            } else {
                0x104
            };
            assert_eq!(drive.register(0x38, &req, 0, false), Ok(status));
            if md == rs9 {
                assert_eq!(drive.register(0x40, &req, 0, false), Ok(6));
            }
            assert_eq!(
                drive.register(0x36, &req, 0, false).unwrap() & 0x100 == 0,
                playing
            );
        }
        let mut slot = play.slot();
        play.save(&mut slot).unwrap();
        let mut restored = drive_mailbox_fixture(3 + md);
        restored.load(&mut slot).unwrap();
        assert_eq!(
            digest(&mut play),
            digest(&mut restored),
            "reload at {cut:?}"
        );
        play = restored;
    }
}

fn fixture_sectors(path: &std::path::Path) -> Box<[CdSector]> {
    let bytes = std::fs::read(path.join("fixture.frames")).unwrap();
    let frames = bytes.chunks_exact(2352 + 96);
    assert!(frames.remainder().is_empty());
    frames
        .map(|frame| CdSector {
            raw: frame[..2352].try_into().unwrap(),
            subcode: frame[2352..].try_into().unwrap(),
        })
        .collect()
}

// The legacy generated fixture stores only frames 150 onward. Admission now
// requires its initial virtual pregap to be materialized as well.
fn materialize_pregap(sectors: Box<[CdSector]>) -> Box<[CdSector]> {
    let mut frames = alloc::vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96]
        };
        150
    ];
    frames.extend(Vec::from(sectors));
    frames.into_boxed_slice()
}

fn bus_write(addr: u32, data: u16) -> CycleReq {
    CycleReq {
        kind: top_bus::CycleKind::Write,
        size: top_bus::Size::Word,
        addr,
        data: u32::from(data),
        ..CycleReq::default()
    }
}

fn sector_machine(id: u64, pos: u32) -> System<MdCd> {
    sector_machine_with(id, pos, loop_rom())
}

fn sector_machine_with(id: u64, pos: u32, rom: Vec<u8>) -> System<MdCd> {
    let path =
        std::path::PathBuf::from(std::env::var_os("TOP_MCD_FIXTURE_DIR").unwrap()).join("disc");

    let tracks = alloc::vec![
        CdTrack {
            start: 0,
            index_one: 150,
            data: true
        },
        CdTrack {
            start: 158,
            index_one: 160,
            data: true
        },
        CdTrack {
            start: 166,
            index_one: 169,
            data: false
        }
    ];
    let toc = CdToc::new(tracks.into_boxed_slice(), 177)
        .unwrap()
        .with_sectors(materialize_pregap(fixture_sectors(&path)))
        .unwrap();
    let mut machine = System::power_on_cd_transport(
        Board::EARLY_NTSC,
        rom.into_boxed_slice(),
        0,
        false,
        NonZeroU64::new(id).unwrap(),
        WordRamProfile::default(),
        17,
        toc,
    )
    .unwrap();
    let c = &mut machine.machine.sys.expansion.island.c;
    c.cdd.acquiring(pos, 80);
    c.gate
        .register(Port::Sub, 0x32, &bus_write(0, 0x60), 0)
        .unwrap();
    if pos < 166 {
        c.cdc
            .register(Port::Sub, 4, &bus_write(0, 8), 0, false)
            .unwrap();
        // WA points twelve bytes before the chosen header address. Start
        // near the SRAM boundary to split the header from the payload.
        for value in [0xf0, 0x3f, 0x94, 0x88, 0xcc, 0x36] {
            c.cdc
                .register(Port::Sub, 6, &bus_write(0, value), 0, false)
                .unwrap();
        }
    } else {
        c.cdd.register(0x34, &bus_write(0, 0), 0, false).unwrap();
        c.stream.fade = Some(384);
    }
    machine
}

#[test]
#[ignore = "uses the 5c-1 generated mixed-mode disc"]
fn sector_delivery_and_fade_cross_exclusive_cuts() {
    for pos in [150, 160, 163, 169] {
        let mut play = sector_machine(1, pos);
        let mut exact = sector_machine(2, pos);
        let mut inspect = Inspect::trace(Silent, TableKind::Exact);
        inspect.steps = NonZeroU32::MIN;
        let mut heard = false;
        for md in [579, 3599, 10_217, 61_013, 2_157_081] {
            let cut = Time::md(md);
            let mut a = Audio::default();
            let mut b = Audio::default();
            assert_eq!(
                play.run_cd_with_sinks(&mut Play, cut, &mut play.slot(), &mut (), &mut a),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact.run_cd_with_sinks(&mut inspect, cut, &mut exact.slot(), &mut (), &mut b),
                RunOutcome::Reached(cut)
            );
            assert_eq!(a, b);
            heard |= a.0.iter().any(|(_, v)| v[0] > 0 && v[1] < 0);
            if pos == 169 && md == 61_013 {
                // Acquisition at D80; the 17th source pair starts at D6224.
                // The independent 384-edge fade clock has taken 16 steps.
                assert_eq!(
                    play.machine.sys.expansion.island.c.stream.held,
                    [1023, -1023]
                );
                assert_eq!(play.machine.sys.expansion.island.c.stream.gain, 1008);
            }

            assert_eq!(digest(&mut play), digest(&mut exact));
            if md > 579 {
                let c = &play.machine.sys.expansion.island.c;
                assert_eq!(c.gate.level(), 6);
                if md < 2_000_000 {
                    let sub = &mounted_media(&play).sector(pos).unwrap().subcode;
                    assert_eq!(
                        c.gate.read_subcode(0x164, false),
                        Ok(u16::from_be_bytes([sub[0], sub[1]]))
                    );
                }
            }
            if md == 2_157_081 {
                let c = &mut play.machine.sys.expansion.island.c;
                if pos < 166 {
                    let sec = &play
                        .machine
                        .sys
                        .config
                        .media(c.inserted)
                        .sector(pos)
                        .unwrap()
                        .raw;
                    assert_eq!(&c.buffer.bytes()[0x3ffc..], &sec[12..16]);
                    assert_eq!(&c.buffer.bytes()[..32], &sec[16..48]);
                    let mut probe = c.cdc;
                    probe
                        .register(Port::Sub, 4, &bus_write(0, 12), 0, false)
                        .unwrap();
                    assert_eq!(
                        probe.register(
                            Port::Sub,
                            6,
                            &CycleReq {
                                size: top_bus::Size::Word,
                                ..CycleReq::default()
                            },
                            0,
                            false
                        ),
                        Ok(128)
                    );
                } else {
                    assert!(heard);
                    assert!(c.stream.gain < 450);
                }
            }
            let mut tools = play.cd_file_tools().unwrap();
            let mut file = alloc::vec![0;tools.size_bound()];
            let n = play.save_cd_file(&mut file, &mut tools).unwrap();
            play = sector_machine(3 + md, pos);
            play.load_cd_file(&file[..n], &mut tools).unwrap();
            assert_eq!(digest(&mut play), digest(&mut exact));
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn dma_odd_lengths_and_word_owner_release_survive_cuts() {
    for dest in [2, 3, 4, 5, 7] {
        let build = |id| {
            let mut s = machine(loop_rom(), id);
            let c = &mut s.machine.sys.expansion.island.c;
            assert!(c.buffer.write(0x3ffc, &[0x11, 0x22, 0x33, 0x44]));
            assert!(c.buffer.write(0, &[0x55, 0x66, 0x77, 0x88, 0x99]));
            c.pcm.bank = 3;
            assert!(c.wave.fill(0x3000, 16, 0xbe));
            assert!(c.word.fill(0, 32, 0xbe));
            // PRG has a STOP program in the reset vectors, and data at 0x100.
            assert!(c.ram.write(0, &[0, 7, 0xff, 0xf0, 0, 0, 0, 0x80]));
            assert!(c.ram.write(0x80, &[0x4e, 0x72, 0x27, 0]));
            assert!(c.ram.fill(0x100, 16, 0xbe));
            let addr = if dest == 5 { 32 } else { 1 };
            c.cdc
                .register(Port::Sub, 4, &bus_write(0, dest << 8 | 1), 0, false)
                .unwrap();
            c.cdc
                .register(Port::Sub, 10, &bus_write(0, addr), 0, false)
                .unwrap();
            let dac = if matches!(dest, 5 | 7) { 0xfd } else { 0xfc };
            for byte in [0x42, 8, 0, dac, 0x3f, 1] {
                c.cdc
                    .register(Port::Sub, 6, &bus_write(0, byte), 0, false)
                    .unwrap();
            }
            s
        };
        let mut play = build(1);
        let mut exact = build(2);
        let mut observe = Inspect::trace(Silent, TableKind::Exact);
        observe.steps = NonZeroU32::MIN;
        let mut host = Vec::new();
        for edge in [19, 39, 85, 101, 139, 203, 281, 373, 559, 777, 959] {
            let cut = cd(edge);
            assert_eq!(
                play.run_until(&mut Play, cut, &mut play.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact.run_until(&mut observe, cut, &mut exact.slot()),
                RunOutcome::Reached(cut)
            );
            if dest != 5 {
                assert_eq!(digest(&mut play), digest(&mut exact));
            }
            for (record, c) in [
                (true, &mut play.machine.sys.expansion.island.c),
                (false, &mut exact.machine.sys.expansion.island.c),
            ] {
                if edge == 85 {
                    assert_eq!(&c.word.bytes()[8..10], &[0xbe, 0xbe]);
                    if dest == 7 {
                        c.gate.word.command(Port::Main, 2);
                    }
                    if dest == 5 {
                        c.gate.released = true;
                        c.gate.requested = false;
                    }
                }
                if dest <= 3 {
                    let port = if dest == 2 { Port::Main } else { Port::Sub };
                    let req = CycleReq {
                        size: top_bus::Size::Word,
                        ..CycleReq::default()
                    };
                    let aligned = (edge + 3) & !3;
                    let mode = c.cdc.register(port, 4, &req, aligned, false).unwrap();
                    if mode & 0x4000 != 0 {
                        let value = c.cdc.register(port, 8, &req, aligned, false).unwrap();
                        if record {
                            host.push(value);
                        }
                    }
                }
            }
            let before = digest(&mut play);
            let mut slot = play.slot();
            play.save(&mut slot).unwrap();
            play = build(edge + 10);
            play.load(&mut slot).unwrap();
            assert_eq!(digest(&mut play), before);
            if dest != 5 {
                assert_eq!(digest(&mut play), digest(&mut exact));
            }
        }
        let c = &play.machine.sys.expansion.island.c;
        match dest {
            2 | 3 => assert_eq!(host, [0x1122, 0x3344, 0x5566, 0x7788]),
            4 => assert_eq!(
                &c.wave.bytes()[0x3003..0x300e],
                &[
                    0xbe, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xbe
                ]
            ),
            5 => assert_eq!(
                &c.ram.bytes()[0x100..0x109],
                &[0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xbe]
            ),
            7 => assert_eq!(
                &c.word.bytes()[7..17],
                &[0xbe, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xbe]
            ),
            _ => unreachable!(),
        }
        assert!(c.cdc.irq());
    }
}

#[test]
#[ignore = "uses the 5c-1 generated mixed-mode disc"]
fn clean_sector_oracle_detects_and_repairs_bad_symbols() {
    let path =
        std::path::PathBuf::from(std::env::var_os("TOP_MCD_FIXTURE_DIR").unwrap()).join("disc");
    let sectors = fixture_sectors(&path);
    for lba in [0, 5, 7] {
        let expected = &sectors[lba].raw;
        for (p, q) in [(true, false), (false, true), (true, true)] {
            let mut raw = *expected;
            assert!(!ecc::correct(&mut raw, p, q));
            raw[191] ^= 0x85;
            raw[1562] ^= 0x38;
            assert!(ecc::correct(&mut raw, p, q));
            assert_eq!(raw, *expected);
        }
    }
}

#[cfg(feature = "serial-measurement")]
#[test]
#[ignore = "uses the 5c-1 generated mixed-mode disc"]
fn stream_work_counters() {
    for (pos, expected_pairs) in [(150, 0), (169, 588)] {
        let mut machine = sector_machine(1, pos);
        let mut work = Count::default();
        let cut = Time::md(2_157_081);
        assert_eq!(
            machine.run_until(&mut work, cut, &mut machine.slot()),
            RunOutcome::Reached(cut)
        );
        // Two sectors acquired. The second raw block has started; the audio
        // stream has emitted its first pairs beyond the 588 in sector one.
        let c = &machine.machine.sys.expansion.island.c;
        assert_eq!(work.0[crate::measurement::CdWork::Sector as usize], 2);
        let pairs = work.0[crate::measurement::CdWork::AudioPair as usize];
        assert_eq!(
            pairs,
            expected_pairs
                + if pos == 169 {
                    u64::from(c.stream.index)
                } else {
                    0
                }
        );
        std::println!(
            "frame {pos}, drive events {}, sectors 2, audio pairs {pairs}",
            work.0[crate::measurement::CdWork::DriveEvent as usize]
        );
    }
}

#[test]
#[ignore = "uses the 5c-1 generated mixed-mode disc"]
fn published_q_and_rw_survive_subcode_wrap() {
    let path =
        std::path::PathBuf::from(std::env::var_os("TOP_MCD_FIXTURE_DIR").unwrap()).join("disc");
    let sectors = fixture_sectors(&path);
    let mut gate = Gate::POWER;
    gate.register(Port::Sub, 0x32, &bus_write(0, 0x40), 0)
        .unwrap();
    let mut ring = [0u8; 128];
    for (i, sector) in sectors.iter().enumerate() {
        let start = ((i + 1) * 98) % 128;
        gate.publish_subcode(&sector.subcode);
        assert_eq!(gate.level(), 0);
        gate.tick(u64::try_from(i).unwrap() * 4);
        assert_eq!(gate.level(), 6);
        gate.iack(6);
        for (j, &b) in sector.subcode.iter().enumerate() {
            ring[(start + 2 + j) % 128] = b;
        }
        assert_eq!(
            gate.read_subcode(0x68, false),
            Ok(u16::try_from(start).unwrap())
        );
        let mut q = [0u8; 12];
        for (j, expected) in ring.chunks_exact(2).enumerate() {
            let offset = u32::try_from(2 * j).unwrap();
            let word = gate.read_subcode(0x100 + offset, false).unwrap();
            assert_eq!(word.to_be_bytes(), expected);
            assert_eq!(gate.read_subcode(0x180 + offset, false), Ok(word));
        }
        for j in 0..96 {
            let offset = (start + 2 + j) % 128;
            let word = gate
                .read_subcode(0x100 + u32::try_from(offset & !1).unwrap(), false)
                .unwrap();
            let symbol = word.to_be_bytes()[offset % 2];
            q[j / 8] |= ((symbol >> 6) & 1) << (7 - j % 8);
            assert_eq!(symbol & 63, 1 << ((i + j) % 6));
        }
        let track = if i < 8 {
            1
        } else if i < 16 {
            2
        } else {
            3
        };
        let index = u8::from(!matches!(i,8..=9|16..=18));
        assert_eq!(&q[1..3], &[track, index]);
    }
}

fn program_cdc(c: &mut sub::Island, edge: u64, dest: u16, mode_ar: u16, bytes: &[u8]) {
    c.cdc
        .register(
            Port::Sub,
            4,
            &bus_write(0, dest << 8 | mode_ar),
            edge,
            false,
        )
        .unwrap();
    for &byte in bytes {
        c.cdc
            .register(Port::Sub, 6, &bus_write(0, u16::from(byte)), edge, false)
            .unwrap();
    }
}

/// Reviewer test (reference 329): a DMA started while sector 150 is still arriving
/// reads the bytes the drive has already written, overtakes the write
/// address and then reads the sentinel. Play, one-step Exact and an
/// observed Fast run agree on state and on every destination effect at
/// dense cuts, including cuts on the drive edges of the next sector's
/// subcode publication.
#[test]
#[ignore = "uses the 5c-1 generated mixed-mode disc"]
#[allow(clippy::too_many_lines)]
fn sector_arrives_mid_dma_and_subcode_publication_on_cut_edges() {
    // Payload byte j (raw 16 + j) lands at SRAM j at drive edge 80 + 96 (16 + j).
    let start_drive = 80 + 96 * (16 + 200);
    let next_sector = 80 + top_time::DriveClock::SECTOR_EDGES;
    // Main holds the Sub bus throughout, so PRG beats stay denied.
    for (dest, split, expected) in [
        (4u16, false, 279),
        (7, false, 212),
        (7, true, 212),
        (5, false, 0),
    ] {
        let build = |id| {
            let mut s = sector_machine(id, 150);
            let c = &mut s.machine.sys.expansion.island.c;
            assert!(c.buffer.fill(0, 16384, 0xa5));
            assert!(c.wave.fill(0, 65536, 0x5a));
            assert!(c.word.fill(0, 0x40000, 0x5a));
            assert!(c.ram.fill(0, 0x80000, 0x5a));
            c.gate.word.command(Port::Main, 2);
            if split {
                // 1M with RET clear: Main owns bank 0, the DMA writes bank 1.
                c.gate.word.command(Port::Sub, 4);
            }
            s
        };
        let mut play = build(1);
        let mut exact = build(2);
        let mut fast = build(3);
        let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        let mut observed = Inspect::trace(Trace::default(), TableKind::Fast);
        let drive = play.machine.sys.config.drive;
        let first = drive.md_ceiling(start_drive);
        let publish = drive.md_ceiling(next_sector);
        let mut cuts: Vec<u64> = alloc::vec![first];
        cuts.extend((1..60).map(|k| first + 7 * k));
        cuts.extend([first + 997, first + 4001, first + 30_011]);
        cuts.extend([publish - 1, publish, publish + 1, publish + 2, publish + 40]);
        let mut programmed = false;
        for (i, md) in cuts.into_iter().enumerate() {
            let cut = Time::md(md);
            assert_eq!(
                play.run_until(&mut Play, cut, &mut play.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact.run_until(&mut reference, cut, &mut exact.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                fast.run_until(&mut observed, cut, &mut fast.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(digest(&mut play), digest(&mut exact), "{dest} {md}");
            assert_eq!(digest(&mut fast), digest(&mut exact), "{dest} {md}");
            assert_eq!(observed.obs, reference.obs, "{dest} {md}");
            if !programmed {
                programmed = true;
                for s in [&mut play, &mut exact, &mut fast] {
                    let edge = s.machine.sys.expansion.island.next_sub;
                    let c = &mut s.machine.sys.expansion.island.c;
                    // IFCTRL DTEIEN|DOUTEN, DBC 1535 (1,536 bytes), DAC 0, DTTRG.
                    program_cdc(c, edge, dest, 1, &[0x42, 0xff, 0x05, 0, 0, 1]);
                    c.cdc
                        .register(Port::Sub, 10, &bus_write(0, 2), edge, false)
                        .unwrap();
                }
            }
            // The next sector's subcode lands on its drive edge, which lies
            // strictly inside MD tick `publish - 1`.
            let published = play
                .machine
                .sys
                .expansion
                .island
                .c
                .gate
                .read_subcode(0x68, false)
                .unwrap();
            assert_eq!(published, if md >= publish { 68 } else { 98 }, "{md}");
            let mut tools = play.cd_file_tools().unwrap();
            let mut bytes = alloc::vec![0;tools.size_bound()];
            let n = play.save_cd_file(&mut bytes, &mut tools).unwrap();
            play = build(10 + i as u64);
            play.load_cd_file(&bytes[..n], &mut tools).unwrap();
            assert_eq!(digest(&mut play), digest(&mut exact));
        }
        let c = &play.machine.sys.expansion.island.c;
        let payload = &mounted_media(&play).sector(150).unwrap().raw[16..16 + 1536];
        let out: Vec<u8> = if dest == 4 {
            // Bank 0, wave offset 2 * 4 = 8.
            c.wave.bytes()[8..8 + 1536].to_vec()
        } else if dest == 5 {
            c.ram.bytes()[16..16 + 1536].to_vec()
        } else if split {
            (16..16 + 1536)
                .map(|a: usize| c.word.bytes()[(a & !1) * 2 + 2 + (a & 1)])
                .collect()
        } else {
            c.word.bytes()[16..16 + 1536].to_vec()
        };
        let fresh = out.iter().zip(payload).take_while(|(a, b)| a == b).count();
        std::println!("dest {dest} split {split}: {fresh} fresh bytes before the sentinel");
        // Pins the U-0211 profile: 80 or 16 edges per strobe, beat at +4.
        assert_eq!(fresh, expected, "{dest} {split}");
        if dest == 5 {
            assert!(out.iter().all(|&b| b == 0x5a));
            assert!(c.cdc.grant.is_some() && !c.cdc.irq());
            continue;
        }
        assert!(out[fresh..].iter().all(|&b| b == 0xa5), "{dest}");
        assert!(c.cdc.irq());
        // DTEI fell while IEN5 was set: level 5 waits under level 6.
        let mut gate = c.gate;
        gate.iack(6);
        assert_eq!(gate.level(), 5);
    }
}

/// Reviewer test (reference 329): indexed-port and handshake rules from `crates/top-mcd/src/cdd.rs`,
/// "CDC indexed port" and "Host transfers and interrupts" (S §§10–11.3,
/// H pp. 26–27, official). The flag values follow the baseline profile.
#[test]
#[allow(clippy::too_many_lines)]
fn cdc_indexed_port_flags_and_acknowledges() {
    use top_bus::{CycleKind, Size};
    let mut system = machine(loop_rom(), 1);
    let board = &mut system.machine.sys;
    let word = CycleReq {
        size: Size::Word,
        ..CycleReq::default()
    };
    let ar = |board: &mut CdMachine, ar: u32| {
        let lower = main_req(0xff_8005, Size::Byte, ar);
        board
            .expansion
            .island
            .c
            .cdc
            .register(Port::Sub, 4, &lower, 0, false)
            .unwrap()
    };
    let rd = |board: &mut CdMachine| {
        board
            .expansion
            .island
            .c
            .cdc
            .register(Port::Sub, 6, &word, 0, false)
            .unwrap()
    };
    let wr = |board: &mut CdMachine, v: u16| {
        board
            .expansion
            .island
            .c
            .cdc
            .register(Port::Sub, 6, &bus_write(0, v), 0, false)
            .unwrap();
    };
    let mode = |board: &mut CdMachine, port| {
        board
            .expansion
            .island
            .c
            .cdc
            .register(port, 4, &word, 0, false)
            .unwrap()
    };
    // AR 0 stays selected; COMIN is empty. F wraps to 0. Idle IFSTAT is FF.
    ar(board, 0);
    assert_eq!(
        (rd(board), rd(board), mode(board, Port::Sub) & 15),
        (255, 255, 0)
    );
    ar(board, 15);
    assert_eq!((rd(board), mode(board, Port::Sub) & 15), (0x80, 0));
    ar(board, 1);
    assert_eq!((rd(board), mode(board, Port::Sub) & 15), (0xff, 2));
    ar(board, 9);
    assert_eq!(mode(board, Port::Main) & 255, 0);
    assert_eq!(mode(board, Port::Sub) & 255, 9);
    // Destination 3, IFCTRL DTEIEN|DOUTEN, DBC 1 (two bytes), DAC 0x10, DTTRG.
    assert!(board.expansion.island.c.buffer.write(0x10, &[0x12, 0x34]));
    board
        .expansion
        .island
        .c
        .cdc
        .register(Port::Sub, 4, &bus_write(0, 0x301), 0, false)
        .unwrap();
    for v in [0x42, 1, 0, 0x10, 0, 1] {
        wr(board, v);
    }
    assert_eq!(board.expansion.island.c.cdc.next, Some(16));
    ar(board, 1);
    // /DTBSY and /DTEN low while the transfer runs.
    assert_eq!(rd(board), 0xf5);
    let c = &mut board.expansion.island.c;
    c.cdc.strobe(16, &c.buffer);
    assert_eq!((c.cdc.next, mode(board, Port::Sub) >> 8), (Some(32), 3));
    let c = &mut board.expansion.island.c;
    c.cdc.strobe(32, &c.buffer);
    assert!(board.expansion.island.c.cdc.irq());
    // Last word staged: EDT and DSR, DTEI pending, DBCH carries the borrow.
    assert_eq!(mode(board, Port::Sub) >> 8, 0xc3);
    ar(board, 1);
    assert_eq!(rd(board), 0xbf);
    assert_eq!(rd(board), 0xff);
    assert_eq!(rd(board) >> 4, 0xf);
    // Main sees the latch without consuming it; Sub consumes it once.
    assert_eq!(
        board
            .expansion
            .island
            .c
            .cdc
            .register(Port::Main, 8, &word, 0, false),
        Ok(0x1234)
    );
    assert_eq!(mode(board, Port::Main) >> 8, 0xc3);
    assert_eq!(
        board
            .expansion
            .island
            .c
            .cdc
            .register(Port::Sub, 8, &word, 36, false),
        Ok(0x1234)
    );
    assert_eq!(mode(board, Port::Sub) >> 8, 0x83);
    assert_eq!(board.expansion.island.c.cdc.next, None);
    // DTACK releases DTEI only.
    ar(board, 7);
    wr(board, 0);
    assert!(!board.expansion.island.c.cdc.irq());
    ar(board, 1);
    assert_eq!(rd(board), 0xff);
    // A decoded block raises DECI; reading STAT3 releases it, the valid
    // window then times out independently; clearing DECEN also releases it.
    let mut raw = [0u8; 2352];
    raw[15] = 1;
    for release_by_ctrl0 in [false, true] {
        ar(board, 1);
        wr(board, 0x20);
        ar(board, 10);
        wr(board, 0x80);
        let c = &mut board.expansion.island.c;
        c.cdc
            .incoming(cdc::MONITOR_REPORT_BYTE, &raw, &mut c.buffer, 1000);
        assert!(board.expansion.island.c.cdc.irq());
        ar(board, 1);
        assert_eq!(rd(board), 0xdf);
        if release_by_ctrl0 {
            ar(board, 10);
            wr(board, 0);
            assert!(!board.expansion.island.c.cdc.irq());
            ar(board, 15);
            assert_eq!(rd(board), 0x80);
        } else {
            ar(board, 15);
            assert_eq!(rd(board), 0);
            assert!(!board.expansion.island.c.cdc.irq());
            assert!(board.expansion.island.c.cdc.valid_until.is_some());
            board.expansion.island.c.cdc.expire();
            ar(board, 15);
            assert_eq!(rd(board), 0x80);
        }
        assert!(!board.expansion.island.c.cdc.irq());
    }
    // Enabling DECIEN while DECI is pending drives /INT low at the write.
    ar(board, 1);
    wr(board, 0);
    ar(board, 10);
    wr(board, 0x80);
    let c = &mut board.expansion.island.c;
    c.cdc
        .incoming(cdc::MONITOR_REPORT_BYTE, &raw, &mut c.buffer, 2000);
    assert!(!board.expansion.island.c.cdc.irq());
    ar(board, 1);
    board.expansion.island.c.gate.drive_irq = 0;
    let time = DomainTimebase::new(board.config.epoch);
    let mut play = Play;
    let mut exec = Execution::new(&mut play, 30000, &FAST);
    let mut window = Window::default();
    let enable = CycleReq {
        kind: CycleKind::Write,
        ..main_req(0xff_8007, Size::Byte, 0x20)
    };
    sub_cycle(board, enable, 4096);
    board
        .settle::<false, _>(&mut exec, &time, cd(4096), 0, true, false, &mut window)
        .unwrap();
    assert!(board.expansion.island.c.cdc.irq());
    assert_eq!(board.expansion.island.c.gate.drive_irq, 32);
    // Writing the destination resets the gate DMA address (H p. 27).
    let dma = |board: &mut CdMachine, req: &CycleReq| {
        board
            .expansion
            .island
            .c
            .cdc
            .register(Port::Sub, 10, req, 0, false)
            .unwrap()
    };
    dma(board, &bus_write(0, 5));
    assert_eq!(dma(board, &word), 5);
    board
        .expansion
        .island
        .c
        .cdc
        .register(Port::Sub, 4, &bus_write(0, 0x500), 0, false)
        .unwrap();
    assert_eq!(dma(board, &word), 0);
    // Clearing DOUTEN terminates data output (S §11.3).
    ar(board, 1);
    for v in [0x02, 1, 0, 0, 0, 1] {
        wr(board, v);
    }
    assert!(board.expansion.island.c.cdc.next.is_some());
    ar(board, 1);
    wr(board, 0);
    assert_eq!(board.expansion.island.c.cdc.next, None);
    ar(board, 1);
    assert_eq!(rd(board), 0xdf);
}

/// Reviewer test (reference 329): after one streamed block, the readable decoder
/// state follows `crates/top-mcd/src/cdd.rs` "Decoder controls, storage and status"
/// (S §§11.8–11.16, official): HEAD or the subheader (SHDREN), PT on the
/// block's minute byte, WA one block on, and STAT0–3 in the valid window.
#[test]
#[ignore = "uses the 5c-1 generated mixed-mode disc"]
fn decoded_block_registers_read_back() {
    for pos in [150, 160] {
        let mut s = sector_machine(1, pos);
        program_cdc(&mut s.machine.sys.expansion.island.c, 0, 0, 1, &[0x20]);
        let drive = s.machine.sys.config.drive;
        let cut = Time::md(drive.md_ceiling(80 + 96 * 2351) + 1);
        assert_eq!(
            s.run_until(&mut Play, cut, &mut s.slot()),
            RunOutcome::Reached(cut)
        );
        let raw = mounted_media(&s).sector(pos).unwrap().raw;
        // DECI fell with IEN5 set: level 5 waits under the subcode's level 6.
        let mut gate = s.machine.sys.expansion.island.c.gate;
        gate.iack(6);
        assert_eq!(gate.level(), 5);
        let mut probe = s.machine.sys.expansion.island.c.cdc;
        let word = CycleReq {
            size: top_bus::Size::Word,
            ..CycleReq::default()
        };
        let read_from = |probe: &mut cdc::Cdc, ar: u16, n: usize| -> Vec<u8> {
            probe
                .register(Port::Sub, 4, &bus_write(0, ar), 0, false)
                .unwrap();
            (0..n)
                .map(|_| {
                    probe
                        .register(Port::Sub, 6, &word, 0, false)
                        .unwrap()
                        .to_be_bytes()[1]
                })
                .collect()
        };
        assert_eq!(read_from(&mut probe, 4, 4), &raw[12..16], "{pos}");
        // PT 0x36cc + 2352 and WA 0x3ff0 + 2352, both kept as 16 bits.
        assert_eq!(read_from(&mut probe, 8, 4), [0xfc, 0x3f, 0x20, 0x49]);
        let preview = (raw[15] & 7) << 4 | u8::from(raw[15] > 7) << 7;
        // EDC passed; no header error; MODRQ (CTRL1 bit 3) and form preview.
        assert_eq!(
            read_from(&mut probe, 12, 4),
            [0x80, 0, preview | 8 | (raw[18] >> 5 & 1), 0],
            "{pos}"
        );
        probe
            .register(Port::Sub, 4, &bus_write(0, 11), 0, false)
            .unwrap();
        probe
            .register(Port::Sub, 6, &bus_write(0, 0x89), 0, false)
            .unwrap();
        assert_eq!(read_from(&mut probe, 4, 4), &raw[16..20], "{pos}");
        // The next frame delivers the next sector, not the same one again.
        let cut = Time::md(drive.md_ceiling(80 + 225_792 + 96 * 2351) + 1);
        assert_eq!(
            s.run_until(&mut Play, cut, &mut s.slot()),
            RunOutcome::Reached(cut)
        );
        let next = mounted_media(&s).sector(pos + 1).unwrap().raw;
        let mut probe = s.machine.sys.expansion.island.c.cdc;
        assert_eq!(read_from(&mut probe, 4, 4), &next[12..16], "{pos}");
    }
}

/// Reviewer test (reference 329): streaming correction of a Mode 1 block with one
/// bad payload symbol (`crates/top-mcd/src/cdc.rs`, CTRL0/CTRL1/STAT0/STAT3; S §§11.8–11.16,
/// official). E01RQ repairs, COWREN writes the repair back to SRAM, CBLK
/// reports it; without E01RQ the block fails EDC with UCEBLK set.
#[test]
#[ignore = "uses the 5c-1 generated mixed-mode disc"]
fn decoder_correction_writes_back_and_reports() {
    let path =
        std::path::PathBuf::from(std::env::var_os("TOP_MCD_FIXTURE_DIR").unwrap()).join("disc");
    let good = fixture_sectors(&path)[0].raw;
    for (ctrl0, ctrl1, stat0, stat3, written) in [
        (0xb7u8, 0x18u8, 0x80u8, 0x20u8, good[191]),
        (0xb7, 0x08, 0x80, 0x20, good[191] ^ 0x85),
        (0x97, 0x18, 0x01, 0, good[191] ^ 0x85),
    ] {
        let mut sectors = fixture_sectors(&path);
        sectors[0].raw[191] ^= 0x85;
        let tracks = alloc::vec![CdTrack {
            start: 0,
            index_one: 150,
            data: true
        }];
        let lead_out = 150 + u32::try_from(sectors.len()).unwrap();
        let toc = CdToc::new(tracks.into_boxed_slice(), lead_out)
            .unwrap()
            .with_sectors(materialize_pregap(sectors))
            .unwrap();
        let mut s = System::power_on_cd_transport(
            Board::EARLY_NTSC,
            loop_rom().into_boxed_slice(),
            0,
            false,
            NonZeroU64::MIN,
            WordRamProfile::default(),
            17,
            toc,
        )
        .unwrap();
        let c = &mut s.machine.sys.expansion.island.c;
        c.cdd.acquiring(150, 80);
        program_cdc(c, 0, 0, 8, &[0, 0, ctrl0, ctrl1]);
        let cut = Time::md(
            s.machine
                .sys
                .config
                .drive
                .md_ceiling(80 + top_time::DriveClock::SECTOR_EDGES + 96 * 2351)
                + 1,
        );
        assert_eq!(
            s.run_until(&mut Play, cut, &mut s.slot()),
            RunOutcome::Reached(cut)
        );
        let mut probe = s.machine.sys.expansion.island.c.cdc;
        probe
            .register(Port::Sub, 4, &bus_write(0, 12), 0, false)
            .unwrap();
        let word = CycleReq {
            size: top_bus::Size::Word,
            ..CycleReq::default()
        };
        let stat: Vec<u8> = (0..4)
            .map(|_| {
                probe
                    .register(Port::Sub, 6, &word, 0, false)
                    .unwrap()
                    .to_be_bytes()[1]
            })
            .collect();
        assert_eq!((stat[0], stat[3]), (stat0, stat3), "{ctrl0:x} {ctrl1:x}");
        assert_eq!(
            s.machine.sys.expansion.island.c.buffer.bytes()[191],
            written
        );
        probe
            .register(Port::Sub, 4, &bus_write(0, 8), 0, false)
            .unwrap();
        assert_eq!(probe.register(Port::Sub, 6, &word, 0, false), Ok(12));
    }
}

/// Reviewer test (reference 329): a drive source is captured only through its gate
/// enable (`crates/top-mcd/src/cdd.rs` "Host transfers and interrupts"; K `test_cdc.c:262–281`
/// single-source for the CDC line, applied here to the subcode source).
#[test]
fn subcode_irq_needs_ien6_at_the_edge() {
    let mut gate = Gate::POWER;
    gate.publish_subcode(&[0; 96]);
    gate.tick(0);
    assert_eq!(gate.level(), 0);
    gate.register(Port::Sub, 0x32, &bus_write(0, 0x40), 4)
        .unwrap();
    gate.tick(4);
    assert_eq!(gate.level(), 0);
    gate.publish_subcode(&[0; 96]);
    gate.tick(8);
    assert_eq!(gate.level(), 6);
}

/// Reviewer test (reference 329): CD-DA output must not depend on where a run is
/// cut. One uncut Exact run is compared with Play cut on every DAC edge's
/// MD ceiling, one tick either side, for 1,200 edges and on MD field
/// boundaries, reloading from a File at every 37th cut.
#[test]
#[ignore = "uses the 5c-1 generated mixed-mode disc"]
fn cdda_mix_is_independent_of_the_cut_schedule() {
    let end = Time::md(4_600_013);
    // The uncut reference is one-step Exact: Play with the Sub asleep takes
    // the skip path, whose own clamp would hide the resolver's DAC-edge rule.
    let mut whole = sector_machine(1, 169);
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    let mut a = Audio::default();
    assert_eq!(
        whole.run_cd_with_sinks(&mut exact, end, &mut whole.slot(), &mut (), &mut a),
        RunOutcome::Reached(end)
    );
    let mut split = sector_machine(2, 169);
    let drive = split.machine.sys.config.drive;
    // An MD window may overrun a DAC edge by less than one Sub clock, so
    // cover enough edges for mixer samples to land in that gap.
    let mut cuts: Vec<u64> = (0..1200u64)
        .flat_map(|n| {
            let c = drive.md_ceiling(80 + 384 * (16 + n));
            [c - 1, c + 1]
        })
        .collect();
    cuts.extend([896_040, 1_120_052, 3_584_160, end.edge]);
    cuts.sort_unstable();
    cuts.dedup();
    let mut b = Audio::default();
    for (i, md) in cuts.into_iter().enumerate() {
        let cut = Time::md(md);
        assert_eq!(
            split.run_cd_with_sinks(&mut Play, cut, &mut split.slot(), &mut (), &mut b),
            RunOutcome::Reached(cut)
        );
        if i % 37 != 0 {
            continue;
        }
        // Reload from a File: the held pair must come back.
        let mut tools = split.cd_file_tools().unwrap();
        let mut file = alloc::vec![0; tools.size_bound()];
        let n = split.save_cd_file(&mut file, &mut tools).unwrap();
        split = sector_machine(3 + md, 169);
        split.load_cd_file(&file[..n], &mut tools).unwrap();
    }
    assert!(a.0.iter().any(|(_, v)| v[0] > 0 && v[1] < 0));
    assert_eq!(a, b);
    assert_eq!(digest(&mut whole), digest(&mut split));
}

/// Reviewer test (reference 329): XA P/Q correction reports U-0210; a fader write
/// selecting de-emphasis stores DEF without a filter; EFDT (bit 15) is not
/// attenuation (H p. 31, official).
#[test]
fn evidence_stops_for_xa_correction_and_stores_def() {
    let mut system = machine(loop_rom(), 1);
    let c = &mut system.machine.sys.expansion.island.c;
    program_cdc(c, 0, 0, 10, &[0x87]);
    assert_eq!(c.cdc.check_mode(15, 1), Ok(()));
    assert_eq!(c.cdc.check_mode(15, 2), Err(Unknown::CdcDecode));
    assert_eq!(c.cdd.register(0x34, &bus_write(0, 4), 0, false), Ok(0));
    assert_eq!(c.cdd.register(0x34, &bus_write(0, 0xc000), 0, false), Ok(0));
    assert_eq!(c.cdd.gain_target, 1024);
}
/// Review test (reference 329): with the Sub running, Play never takes the skip
/// path, so the resolver's DAC-edge split in `main_limit` is the only rule
/// that keeps a mixer sample after a drive edge on the new pair. Uncut Play,
/// cut Play and uncut one-step Exact must mix the same samples.
#[test]
#[ignore = "uses the 5c-1 generated mixed-mode disc"]
fn cdda_mix_with_a_running_sub_is_independent_of_the_window_schedule() {
    let end = Time::md(2_400_017);
    let build = |id| {
        // Main: MOVE.B #1,$A12001 releases the Sub; BRA.S *.
        let mut rom = loop_rom();
        rom[0x100..0x10a].copy_from_slice(&[0x13, 0xfc, 0, 1, 0, 0xa1, 0x20, 1, 0x60, 0xfe]);
        let mut s = sector_machine_with(id, 169, rom);
        // Sub: SSP, PC = $200, then BRA.S * with interrupts masked.
        for (at, word) in [
            (0, 0x0007),
            (2, 0xfff0),
            (4, 0),
            (6, 0x0200),
            (0x200, 0x60fe),
        ] {
            assert!(s.machine.sys.expansion.island.c.ram.set16(at, word));
        }
        s
    };
    let mut reference = build(1);
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    let mut a = Audio::default();
    assert_eq!(
        reference.run_cd_with_sinks(&mut exact, end, &mut reference.slot(), &mut (), &mut a),
        RunOutcome::Reached(end)
    );
    let mut whole = build(2);
    let mut b = Audio::default();
    assert_eq!(
        whole.run_cd_with_sinks(&mut Play, end, &mut whole.slot(), &mut (), &mut b),
        RunOutcome::Reached(end)
    );
    let mut split = build(3);
    let drive = split.machine.sys.config.drive;
    let mut c = Audio::default();
    for n in 0..600u64 {
        let md = drive.md_ceiling(80 + 384 * (16 + n)) + n % 3;
        if md >= end.edge {
            break;
        }
        let cut = Time::md(md);
        assert_eq!(
            split.run_cd_with_sinks(&mut Play, cut, &mut split.slot(), &mut (), &mut c),
            RunOutcome::Reached(cut)
        );
    }
    assert_eq!(
        split.run_cd_with_sinks(&mut Play, end, &mut split.slot(), &mut (), &mut c),
        RunOutcome::Reached(end)
    );
    assert!(!reference.machine.sys.expansion.island.c.cpu.held_in_reset());
    assert!(a.0.iter().any(|(_, v)| v[0] > 0 && v[1] < 0));
    assert_eq!(a, b);
    assert_eq!(a, c);
    assert_eq!(digest(&mut reference), digest(&mut whole));
    assert_eq!(digest(&mut reference), digest(&mut split));
}
#[path = "mcd_graphics.rs"]
mod stamp_tests;

#[test]
#[ignore = "uses the generated mixed-mode disc"]
fn drive_stops_replay_the_exclusive_sector_or_decoder_edge() {
    for strict in [true, false] {
        let build = |id| {
            let mut s = sector_machine(id, if strict { 150 } else { 160 });
            s.machine.sys.config.strict = strict;
            if !strict {
                program_cdc(&mut s.machine.sys.expansion.island.c, 0, 0, 10, &[0x97]);
            }
            s
        };
        let end = Time::md(if strict { 61_013 } else { 2_157_081 });
        let mut play = build(1);
        let mut exact = build(2);
        let mut inspect = Inspect::trace(Silent, TableKind::Exact);
        inspect.steps = NonZeroU32::MIN;
        let result = play.run_until(&mut Play, end, &mut play.slot());
        let RunOutcome::UnknownHardware { cut, evidence } = result else {
            panic!("{result:?}")
        };
        assert_eq!(cut, Time::drive(if strict { 80 } else { 80 + 15 * 96 }));
        assert_eq!(
            evidence,
            if strict {
                Unknown::Subcode
            } else {
                Unknown::CdcDecode
            }
            .evidence()
        );
        assert_eq!(
            exact.run_until(&mut inspect, end, &mut exact.slot()),
            result
        );
        assert_eq!(digest(&mut play), digest(&mut exact));
        let mut clean = build(3);
        assert_eq!(
            clean.run_until(&mut Play, cut, &mut clean.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(digest(&mut play), digest(&mut clean));
        let mut tools = play.cd_file_tools().unwrap();
        let mut bytes = alloc::vec![0;tools.size_bound()];
        let n = play.save_cd_file(&mut bytes, &mut tools).unwrap();
        clean.load_cd_file(&bytes[..n], &mut tools).unwrap();
        assert_eq!(clean.run_until(&mut Play, end, &mut clean.slot()), result);
        assert_eq!(digest(&mut play), digest(&mut clean));
    }
}

#[test]
fn decoder_and_transfer_interrupts_release_independently() {
    let read = CycleReq {
        size: top_bus::Size::Word,
        ..CycleReq::default()
    };
    let select = |c: &mut cdc::Cdc, ar| {
        c.register(
            Port::Sub,
            4,
            &main_req(0xff_8005, top_bus::Size::Byte, ar),
            0,
            false,
        )
        .unwrap();
    };
    for decode_first in [true, false] {
        for ack_decode_first in [true, false] {
            let mut s = machine(loop_rom(), 1);
            let c = &mut s.machine.sys.expansion.island.c;
            program_cdc(c, 0, 3, 10, &[0x80]);
            program_cdc(c, 0, 3, 1, &[0x62, 0, 0, 0, 0, 1]);
            let raw = [0; 2352];
            for decode in [decode_first, !decode_first] {
                if decode {
                    c.cdc
                        .incoming(cdc::MONITOR_REPORT_BYTE, &raw, &mut c.buffer, 100);
                } else {
                    c.cdc.strobe(16, &c.buffer);
                }
                assert!(c.cdc.irq());
            }
            select(&mut c.cdc, 1);
            assert_eq!(
                c.cdc.register(Port::Sub, 6, &read, 0, false).unwrap() & 0x60,
                0
            );
            for (i, decode) in [ack_decode_first, !ack_decode_first]
                .into_iter()
                .enumerate()
            {
                if decode {
                    select(&mut c.cdc, 15);
                    c.cdc.register(Port::Sub, 6, &read, 0, false).unwrap();
                } else {
                    select(&mut c.cdc, 7);
                    c.cdc
                        .register(Port::Sub, 6, &bus_write(0, 0), 0, false)
                        .unwrap();
                }
                assert_eq!(c.cdc.irq(), i == 0);
                select(&mut c.cdc, 1);
                let pins = c.cdc.register(Port::Sub, 6, &read, 0, false).unwrap();
                assert_eq!(
                    pins & 0x60,
                    if i == 1 {
                        0x60
                    } else if decode {
                        0x20
                    } else {
                        0x40
                    }
                );
            }
        }
    }
}

#[test]
fn maximum_word_dma_switches_banks_after_a_denied_beat() {
    let source: Vec<u8> = (0..=4096_u16)
        .map(|i| (i ^ (i >> 8)).to_le_bytes()[0])
        .collect();
    let build = |id| {
        let mut s = System::power_on_cd_profile(
            Board::EARLY_NTSC,
            loop_rom().into_boxed_slice(),
            0,
            false,
            NonZeroU64::new(id).unwrap(),
            WordRamProfile {
                refresh_busy: 0,
                arbiter_period: 1,
                refresh_period: 768,
                dma_power_word: 0,
            },
        )
        .unwrap();
        let c = &mut s.machine.sys.expansion.island.c;
        assert!(c.buffer.write(0, &source));
        assert!(c.word.fill(0, 0x4000, 0xbe));
        // DBC=4095 is the maximum transfer, starting from odd DAC=1.
        program_cdc(c, 0, 7, 1, &[0x42, 0xff, 0x0f, 1, 0, 1]);
        c.cdc
            .register(Port::Sub, 10, &bus_write(0, 0x200), 0, false)
            .unwrap();
        s
    };
    let mut play = build(1);
    let mut exact = build(2);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    inspect.steps = NonZeroU32::MIN;
    #[cfg(feature = "serial-measurement")]
    let mut measured = Count::default();
    #[cfg(not(feature = "serial-measurement"))]
    let mut measured = Play;
    for edge in [19, 39, 47, 53, 93, 65_539, 65_545] {
        let cut = cd(edge);
        assert_eq!(
            play.run_until(&mut measured, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut inspect, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(digest(&mut play), digest(&mut exact));
        let mut tools = play.cd_file_tools().unwrap();
        let mut bytes = alloc::vec![0;tools.size_bound()];
        let n = play.save_cd_file(&mut bytes, &mut tools).unwrap();
        play = build(3 + edge);
        play.load_cd_file(&bytes[..n], &mut tools).unwrap();
        assert_eq!(digest(&mut play), digest(&mut exact));
        for s in [&mut play, &mut exact] {
            let mode = &mut s.machine.sys.expansion.island.c.gate.word;
            match edge {
                47 => mode.command(Port::Main, 2),
                53 => mode.command(Port::Sub, 4),
                93 => mode.command(Port::Sub, 0),
                _ => {}
            }
        }
    }
    let bytes = play.machine.sys.expansion.island.c.word.bytes();
    assert_eq!(&bytes[0x1000..0x1002], &source[1..3]);
    assert_eq!(&bytes[0x1002..0x1004], &[0xbe; 2]);
    assert_eq!(&bytes[0x2006..0x2008], &source[3..5]);
    assert_eq!(&bytes[0x1004..0x2000], &source[5..]);
    #[cfg(feature = "serial-measurement")]
    {
        use crate::measurement::CdWork;
        assert_eq!(measured.0[CdWork::CdcStrobe as usize], 4096);
        assert_eq!(measured.0[CdWork::CdcWait as usize], 3);
        assert_eq!(measured.0[CdWork::CdcEffect as usize], 2048);
    }
}

/// `crates/top-mcd/src/gate.rs` §14.1: odd-byte value is consensus; phase follows the
/// reference and the measured even-byte/word interval restart.
#[test]
fn timer_each_write_lane_restarts_repeats_and_zero_stops() {
    use top_bus::Size;
    for (addr, size) in [
        (0xff_8030, Size::Word),
        (0xff_8030, Size::Byte),
        (0xff_8031, Size::Byte),
    ] {
        let mut gate = Gate::POWER;
        gate.register(Port::Sub, 0x32, &main_req(0xff_8032, Size::Word, 8), 0)
            .unwrap();
        let write = main_req(addr, size, 3);
        gate.register(Port::Sub, 0x30, &write, 600).unwrap();
        assert_eq!(gate.deadline(), Some(600 + 4 * 1536));
        // Rewriting the same value starts a fresh interval.
        gate.register(Port::Sub, 0x30, &write, 1200).unwrap();
        for edge in [1200 + 4 * 1536, 1200 + 8 * 1536] {
            gate.tick(edge - 1);
            assert_eq!(gate.level(), 0);
            gate.tick(edge);
            assert_eq!(gate.level(), 3);
            gate.iack(3);
        }
        gate.register(Port::Sub, 0x30, &CycleReq { data: 0, ..write }, 15000)
            .unwrap();
        assert_eq!(gate.deadline(), None);
        gate.tick(100_000);
        assert_eq!(gate.level(), 0);
    }
}

/// `crates/top-mcd/src/gate.rs` §14.2, consensus: reset anchors the divider; ordinary
/// clears retain it, including either byte lane and every word value.
#[test]
fn stopwatch_clears_keep_the_reset_divider_phase_on_both_ports() {
    use top_bus::Size;
    for (addr, size, data) in [
        (0xff_800c, Size::Word, 0),
        (0xff_800c, Size::Word, 0x1234),
        (0xff_800c, Size::Word, 0xffff),
        (0xff_800c, Size::Byte, 0x12),
        (0xff_800d, Size::Byte, 0x34),
    ] {
        let mut gate = Gate::POWER;
        // RES0 establishes a deliberately nonzero phase.
        gate.register(Port::Sub, 0, &main_req(0xff_8001, Size::Byte, 0), 88)
            .unwrap();
        let boundary = 88 + 0x1ab * 1536;
        let read = CycleReq {
            size: Size::Word,
            ..CycleReq::default()
        };
        for port in [Port::Main, Port::Sub] {
            assert_eq!(gate.register(port, 12, &read, boundary + 600), Ok(0x1ab));
            // Register results stay in physical lanes; each bus selects its half.
            for (odd, expected) in [(false, 1), (true, 0xab)] {
                let req = CycleReq {
                    addr: u32::from(odd),
                    size: Size::Byte,
                    ..read
                };
                let value = gate.register(port, 12, &req, boundary + 600).unwrap();
                assert_eq!(value.to_be_bytes()[usize::from(odd)], expected);
            }
        }
        // Main word and either byte writes have no effect.
        for (addr, size) in [
            (0xa1_200c, Size::Word),
            (0xa1_200c, Size::Byte),
            (0xa1_200d, Size::Byte),
        ] {
            gate.register(
                Port::Main,
                12,
                &main_req(addr, size, 0xffff),
                boundary + 600,
            )
            .unwrap();
        }
        assert_eq!(
            gate.register(Port::Sub, 12, &read, boundary + 600),
            Ok(0x1ab)
        );
        gate.register(Port::Sub, 12, &main_req(addr, size, data), boundary + 600)
            .unwrap();
        assert_eq!(gate.register(Port::Main, 12, &read, boundary + 600), Ok(0));
        assert_eq!(gate.register(Port::Sub, 12, &read, boundary + 1535), Ok(0));
        assert_eq!(gate.register(Port::Main, 12, &read, boundary + 1536), Ok(1));
        assert_eq!(gate.register(Port::Sub, 12, &read, boundary + 2136), Ok(1));
    }
}

#[test]
fn authored_timer_odd_byte_strict_stop_replays_before_effect() {
    use super::mode1_tests::{move_b_imm, move_w_imm};
    for (addr, byte) in [(0xff_8031, true), (0xff_8030, true), (0xff_8030, false)] {
        let build = |id, strict| {
            let mut s = machine(loop_rom(), id);
            let mut code = Vec::new();
            if byte {
                move_b_imm(&mut code, 3, addr);
            } else {
                move_w_imm(&mut code, 3, addr);
            }
            code.extend_from_slice(&[0x4e, 0x72, 0x27, 0]);
            let c = &mut s.machine.sys.expansion.island.c;
            assert!(c.ram.write(0, &[0, 7, 0xff, 0xf0, 0, 0, 0, 0x80]));
            assert!(c.ram.write(0x80, &code));
            c.gate.released = true;
            c.gate.requested = false;
            s.machine.sys.config.strict = strict;
            s
        };
        let target = cd(5000);
        let mut play = build(1, true);
        let result = play.run_until(&mut Play, target, &mut play.slot());
        if addr == 0xff_8030 {
            assert_eq!(result, RunOutcome::Reached(target));
            assert!(
                play.machine
                    .sys
                    .expansion
                    .island
                    .c
                    .gate
                    .deadline()
                    .is_some()
            );
            continue;
        }
        assert!(
            matches!(result, RunOutcome::UnknownHardware { evidence, .. } if evidence == Unknown::TimerPhase.evidence()),
            "{result:?}"
        );
        assert_eq!(play.machine.sys.expansion.island.c.gate.deadline(), None);
        let mut exact = build(2, true);
        assert_eq!(
            exact.run_until(
                &mut Inspect::trace(Silent, TableKind::Exact),
                target,
                &mut exact.slot()
            ),
            result
        );
        assert_eq!(digest(&mut play), digest(&mut exact));
        let mut slot = play.slot();
        play.save(&mut slot).unwrap();
        let mut copy = build(3, true);
        copy.load(&mut slot).unwrap();
        assert_eq!(copy.run_until(&mut Play, target, &mut copy.slot()), result);
        assert_eq!(digest(&mut play), digest(&mut copy));
        let mut playable = build(4, false);
        assert_eq!(
            playable.run_until(&mut Play, target, &mut playable.slot()),
            RunOutcome::Reached(target)
        );
        assert!(
            playable
                .machine
                .sys
                .expansion
                .island
                .c
                .gate
                .deadline()
                .is_some()
        );
    }
}

/// Exercise actual lane selection on both CPU buses with authored code.
#[test]
fn authored_stopwatch_byte_accesses_run_in_strict_and_playable_profiles() {
    use super::mode1_tests::{Trace, move_b, move_b_imm, move_w, rom_with_code};
    use top_bus::{CycleKind, Event};
    for strict in [false, true] {
        let mut main = Vec::new();
        move_b(&mut main, 0xa1_200c, 0xff_0000);
        move_b(&mut main, 0xa1_200d, 0xff_0001);
        move_w(&mut main, 0xa1_200c, 0xff_0002);
        move_b_imm(&mut main, 0x55, 0xa1_200c);
        move_b_imm(&mut main, 0xaa, 0xa1_200d);
        main.extend_from_slice(&[0x60, 0x00]);
        let displacement = -i16::try_from(main.len()).unwrap();
        main.extend_from_slice(&displacement.to_be_bytes());
        let mut system = machine(rom_with_code(&main), 1);
        let mut code = Vec::new();
        move_b(&mut code, 0xff_800c, 0x1000);
        move_b(&mut code, 0xff_800d, 0x1001);
        move_w(&mut code, 0xff_800c, 0x1002);
        move_b_imm(&mut code, 0x12, 0xff_800c);
        move_b_imm(&mut code, 0x34, 0xff_800d);
        code.extend_from_slice(&[0x60, 0x00]);
        let displacement = -i16::try_from(code.len()).unwrap();
        code.extend_from_slice(&displacement.to_be_bytes());
        let c = &mut system.machine.sys.expansion.island.c;
        assert!(c.ram.write(0, &[0, 7, 0xff, 0xf0, 0, 0, 0, 0x80]));
        assert!(c.ram.write(0x80, &code));
        c.gate.released = true;
        c.gate.requested = false;
        system.machine.sys.config.strict = strict;
        let mut inspect = Inspect::trace(Trace::default(), TableKind::Exact);
        let target = cd(15000);
        assert_eq!(
            system.run_until(&mut inspect, target, &mut system.slot()),
            RunOutcome::Reached(target)
        );
        for addr in [0xff_800c, 0xff_800d] {
            assert!(inspect.obs.1.iter().any(
                |e| matches!(e, Event::Cycle { addr: a, kind: CycleKind::Read, .. } if *a == addr)
            ));
            assert!(inspect.obs.1.iter().any(
                |e| matches!(e, Event::Cycle { addr: a, kind: CycleKind::Write, .. } if *a == addr)
            ));
        }
        // Main reads and ignored writes retire too; no non-word stop remains.
        for addr in [0xa1_200c, 0xa1_200d] {
            assert!(
                inspect
                    .obs
                    .0
                    .iter()
                    .any(|(_, e)| e.addr == addr && e.source == top_bus::SourceId::Master(0))
            );
        }
    }
}

#[test]
fn play_wave_ram_dma_precedes_pcm_frame_within_slice() {
    use top_bus::{CycleKind, Size};
    let pcm_write = |addr, data: u8| CycleReq {
        master: sub::SUB,
        addr,
        kind: CycleKind::Write,
        size: Size::Byte,
        data: u32::from(data),
        ..CycleReq::default()
    };
    let build = |id| {
        let mut s = machine(loop_rom(), id);
        let c = &mut s.machine.sys.expansion.island.c;
        // Fill CDC buffer with non-zero positive PCM wave bytes ($FE, avoiding $FF loop marker).
        assert!(c.buffer.write(0, &[0xfe; 64]));
        // Configure RF5C164 channel 0 to play from wave RAM bank 0 offset 0 at full volume,
        // while wave RAM starts at 0x00 (silent) so only CDC DMA produces sound.
        for (addr, val) in [
            (0xf000f, 0xc0), // ON + select channel 0
            (0xf0001, 0xff), // ENV = 255
            (0xf0003, 0xff), // PAN = L15/R15
            (0xf0005, 0x00), // FDL = 0
            (0xf0007, 0x08), // FDH = 8 (step 1 byte/frame)
            (0xf0009, 0x00), // LSL = 0
            (0xf000b, 0x00), // LSH = 0
            (0xf000d, 0x00), // ST = 0 (bank 0, addr 0)
            (0xf0011, 0xfe), // enable channel 0 (bit 0 = 0)
        ] {
            c.pcm
                .access(&pcm_write(addr, val), 0, false, 0, &mut c.wave)
                .unwrap();
        }
        // Start CDC DMA to PCM wave RAM (dest = 4), 32 bytes from DAC 0 into wave offset 0.
        program_cdc(c, 0, 4, 1, &[0x42, 31, 0, 0, 0, 1]);
        s
    };
    let one_line = Time::md(3420 * 3);
    let mut play = build(1);
    let mut exact = build(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    let (mut pv, mut pa) = (Picture::default(), Audio::default());
    let (mut ev, mut ea) = (Picture::default(), Audio::default());
    assert_eq!(
        play.run_cd_with_sinks(&mut Play, one_line, &mut play.slot(), &mut pv, &mut pa),
        RunOutcome::Reached(one_line)
    );
    assert_eq!(
        exact.run_cd_with_sinks(
            &mut reference,
            one_line,
            &mut exact.slot(),
            &mut ev,
            &mut ea
        ),
        RunOutcome::Reached(one_line)
    );
    assert_eq!(
        pa, ea,
        "Play PCM output matches Exact when CDC DMA feeds wave RAM"
    );
    assert!(
        pa.0.iter().any(|(_, sample)| *sample != [0, 0]),
        "PCM played the DMA-written wave bytes within the same slice"
    );
}

#[test]
fn play_device_stop_replay_handles_earlier_sub_fault_without_panicking() {
    use super::mode1_tests::{mode1_config, move_w_imm, rom_with_code};
    let mut main = Vec::new();
    // Trigger a strict-video VDP device stop mid-scanline during Phase 1.
    move_w_imm(&mut main, 0x8104, 0xc0_0004);
    move_w_imm(&mut main, 0x01c0, 0xc0_001c);
    main.extend_from_slice(&[0x60, 0xfe]);
    let rom = rom_with_code(&main);
    let bios = CdBios::new(
        alloc::vec![0u8; CD_BIOS_LEN].into_boxed_slice(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    let mut cfg = mode1_config(Board::EARLY_NTSC, bios, 0, false);
    cfg.options.strict_video = true;
    let mut s = System::<MdCd>::power_on_mode1(
        cfg,
        crate::cartridge::Image::from_raw(rom.into_boxed_slice()),
        Box::default(),
        &[],
        None,
        NonZeroU64::new(1).unwrap(),
    )
    .unwrap();
    {
        let c = &mut s.machine.sys.expansion.island.c;
        c.gate.released = true;
        c.gate.requested = false;
        assert!(c.ram.write(0, &[0, 7, 0xff, 0xf0, 0, 0, 0, 0x80]));
        // Sub immediately writes to reserved gate offset $FF8200 (Unknown::Reserved),
        // strictly before Main's VDP device stop in the same scanline.
        let mut sub = Vec::new();
        move_w_imm(&mut sub, 0, 0x00ff_8200);
        sub.extend_from_slice(&[0x60, 0xfe]);
        assert!(c.ram.write(0x80, &sub));
    }
    let outcome = s.run_until(&mut Play, Time::md(3420 * 3), &mut s.slot());
    assert!(
        matches!(
            outcome,
            RunOutcome::UnknownHardware { evidence, .. } if evidence == Unknown::Reserved.evidence()
        ),
        "expected handled UnknownHardware without panic, got {outcome:?}"
    );
}

fn inline_main_read(samples: u8) {
    use top_bus::{Access, CycleKind, Size};
    let mut system = machine(loop_rom(), 1);
    let (_, mut view) = system.machine.sys.split_port();
    let mut window = Window::default();
    let mut port = md::CdPort::<true> {
        window: &mut window,
        cd: &mut view,
    };
    let req = CycleReq {
        kind: CycleKind::Read,
        ..main_req(0xa1_2006, Size::Word, 0)
    };
    let Access::Granted(timing) = port.post(req, req.addr, 0, None) else {
        panic!("inline H-INT read")
    };
    let at = timing.effect.unwrap();
    for _ in 0..samples {
        assert_eq!(port.sample(&req, at), Some((0xffff, 0xffff)));
    }
    assert!(port.window.effects[0].is_none());
    port.apply(&req, at);
    assert_eq!(
        port.cd.crossings[0].cycle.phase(),
        top_bus::RecordPhase::Idle
    );
}

#[test]
fn play_cd_port_finishes_inline_main_reads_at_sample() {
    inline_main_read(1);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "inline CD read sampled twice")]
fn play_cd_port_rejects_repeated_main_sample() {
    inline_main_read(2);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "inline CD read applied without a matching sample")]
fn play_cd_port_rejects_unsampled_main_read() {
    inline_main_read(0);
}

#[test]
fn play_cd_port_carries_inline_dma_across_exits_and_promotes_it_only_at_a_cut() {
    use top_bus::{Access, CycleKind, Size};
    let mut system = machine(loop_rom(), 1);
    let b = &mut system.machine.sys;
    let t = DomainTimebase::with_drive(b.config.epoch, b.config.drive);
    b.expansion.link.dma_latch = 0x1234;
    assert!(b.expansion.island.c.word.set16(0, 0x5678));
    let (md, mut view) = b.split_port();
    let mut window = Window::default();
    let req = CycleReq {
        master: crate::MasterSlot::MdVdpDma as u8,
        kind: CycleKind::Read,
        ..main_req(0x60_0000, Size::Word, 0)
    };
    let mut play = Play;
    let mut exec = Execution::new(&mut play, 10260, &FAST);
    let target = Time::md(exec.target);
    let limit = t.align_up(&CLOCK, target);
    let mut slice = view.next_play_slice(&t, 0, exec.target, limit, target);
    let mut port = md::CdPort::<true> {
        window: &mut window,
        cd: &mut view,
    };
    let Access::Granted(first) = port.post(req, req.addr, 0, None) else {
        panic!("inline DMA")
    };
    assert_eq!(slice.next_sync(port.cd), None);
    assert_eq!(*port.cd.next_sub, 0);
    // Sampling twice across an MD exit must not advance the delayed latch twice.
    let at = first.effect.unwrap();
    assert_eq!(port.sample(&req, at), Some((0x1234, 0xffff)));
    assert_eq!(port.sample(&req, at), Some((0x1234, 0xffff)));
    port.apply(&req, at);
    assert!(port.window.effects[2].is_none());
    assert_eq!(*port.cd.dma_latch, 0x5678);

    let req = CycleReq {
        seq: 1,
        addr: req.addr + 2,
        request: Time::md(at),
        ..req
    };
    let Access::Granted(second) = port.post(req, req.addr, at, None) else {
        panic!("inline DMA")
    };
    let effect = second.effect.unwrap();
    assert_eq!(slice.next_sync(port.cd), None);
    slice = port
        .cd
        .next_play_slice(&t, effect, exec.target, limit, target);
    assert_eq!(slice.next_sync(port.cd), Some(effect));
    port.cd
        .resolve_due::<false, _>(md, &mut exec, &t, effect, &mut slice, port.window)
        .unwrap();
    assert_eq!(*port.cd.next_sub, t.align_up(&CLOCK, Time::md(effect)));
    assert_eq!(port.sample(&req, effect), Some((0x5678, 0xffff)));
    port.apply(&req, effect);
    assert_eq!(*port.cd.dma_latch, 0);
    assert_eq!(slice.next_sync(port.cd), None);
}

#[test]
fn play_cd_port_bounds_the_slice_and_catches_sub_up_only_at_a_forced_write() {
    use top_bus::{Access, Size};
    let mut system = machine(loop_rom(), 1);
    let b = &mut system.machine.sys;
    let t = DomainTimebase::with_drive(b.config.epoch, b.config.drive);
    let timer = main_req(0xff_8030, Size::Word, 1);
    b.expansion
        .island
        .c
        .gate
        .register(Port::Sub, 0x30, &timer, 0)
        .unwrap();
    let (md, mut view) = b.split_port();
    let target = Time::md(20_520);
    let mut slice = view.next_play_slice(&t, 0, target.edge, t.align_up(&CLOCK, target), target);
    assert_eq!(slice.cut, cd(3072));
    assert_eq!(slice.md_end, t.align_up(&MD, slice.cut));
    let caller = cd(101);
    let short = view.next_play_slice(
        &t,
        0,
        t.align_up(&MD, caller),
        t.align_up(&CLOCK, caller),
        caller,
    );
    assert_eq!((short.cut, short.cd_end), (caller, 104));

    // At NTSC MD 567 and Sub 176 coincide. A write retains the old Sub sample.
    let mut window = Window::default();
    let mut port = md::CdPort::<true> {
        window: &mut window,
        cd: &mut view,
    };
    let req = main_req(0xa1_2010, Size::Word, 0xcafe);
    assert_eq!(port.post(req, req.addr, 483, None), Access::Posted);
    let pending = port.window.post.take().unwrap();
    slice.grant_post(port.cd, md, &t, 483, port.window, pending);
    assert!(matches!(
        port.post(req, req.addr, 483, None),
        Access::Granted(_)
    ));
    assert_eq!(*port.cd.next_sub, 0);
    assert_eq!(slice.next_sync(port.cd), Some(567));
    let mut play = Play;
    let mut exec = Execution::new(&mut play, target.edge, &FAST);
    port.cd
        .resolve_due::<false, _>(md, &mut exec, &t, 567, &mut slice, port.window)
        .unwrap();
    assert_eq!(*port.cd.next_sub, 180);
    assert_eq!(slice.next_sync(port.cd), None);
    port.apply(&req, 567);
    assert!(port.window.effects[0].is_none());
}

#[test]
fn play_cd_port_stretches_dma_until_a_granted_stamp_releases_word_ram() {
    use top_bus::{Access, CycleKind, Size};
    let mut system = machine(loop_rom(), 1);
    let b = &mut system.machine.sys;
    let t = DomainTimebase::with_drive(b.config.epoch, b.config.drive);
    // G8/G9 comparison model. A stamp beat remains granted across the handoff.
    b.expansion.island.c.gate.word.command(Port::Main, 2);
    for (offset, value) in [(0x62, 1), (0x64, 1), (0x66, 0)] {
        let write = main_req(0xff_8000 + offset, Size::Word, value);
        b.expansion
            .island
            .c
            .gate
            .graphics
            .register(offset, &write, 32, true, false)
            .unwrap();
    }
    b.expansion
        .island
        .c
        .gate
        .graphics
        .grant(32, None, false)
        .unwrap();
    b.expansion.island.c.gate.word.command(Port::Sub, 1);
    let (md, mut view) = b.split_port();
    let mut window = Window::default();
    let mut port = md::CdPort::<true> {
        window: &mut window,
        cd: &mut view,
    };
    let req = CycleReq {
        master: crate::MasterSlot::MdVdpDma as u8,
        kind: CycleKind::Read,
        ..main_req(0x60_0000, Size::Word, 0)
    };
    assert_eq!(port.post(req, req.addr, 104, None), Access::Posted);
    let pending = port.window.post.take().unwrap();
    port.cd.grant_post(md, &t, 104, port.window, pending);
    let Access::Granted(timing) = port.post(req, req.addr, 104, None) else {
        panic!("return grant")
    };
    assert_eq!(port.cd.crossings[2].select, 44);
    assert_eq!((timing.effect, timing.end), (Some(142), Some(142)));
}
