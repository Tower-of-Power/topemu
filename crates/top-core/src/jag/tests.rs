// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{Apply, CycleKind, Event, Flow, Observer, ProbeEvent};
use top_time::Time;

use super::{
    Board, Console, Expansion, Firmware, Jag, Profile,
    board::Board as FittedBoard,
    bus::{Arbiter, Beat, Target, arbiter::Request},
    device::Signals,
    firmware::Image,
    machine::{BLITTER, CPU, DSP, GPU, OP, REFRESH},
};
use crate::{
    Exec, Inspect, Play, Rewind, RunOutcome, System, TableKind,
    exec::{Composition, Execution},
};

const SP: [u8; 4] = [0x00, 0x20, 0x00, 0x00];
const PC: [u8; 4] = [0x00, 0xe0, 0x01, 0x00];
const MAILBOX: usize = 0x1000;
const RESULT: [u8; 2] = [0x58, 0x07];

fn firmware(profile: Profile) -> Firmware {
    let mut rom = vec![0xff; 0x2_0000];
    rom[..4].copy_from_slice(&SP);
    rom[4..8].copy_from_slice(&PC);
    // MOVE.W #imm,(abs.l), followed by BRA.S to itself. All bytes authored
    // for this fixture. The mailbox is installed through the real CPU port.
    let code = [
        0x33, 0xfc, 0x00, 0x19, 0x00, 0xf0, 0x00, 0x00, // MEMCON1, ROMHI
        0x33, 0xfc, 0x10, 0x0c, 0x00, 0xf0, 0x00, 0x02, // MEMCON2, big endian/64-bit
        0x33, 0xfc, 0x00, 0x00, 0x00, 0xf0, 0x00, 0x28, // VMODE
        0x33, 0xfc, 0x58, 0x07, 0x00, 0x00, 0x10, 0x00, // result
        0x60, 0xfe,
    ];
    rom[0x100..0x100 + code.len()].copy_from_slice(&code);
    Firmware {
        profile,
        console: Image::new(&rom),
        wave: Image::new(&[0; 0x1000]),
        expansion: (profile.board == Board::Cd).then(|| Image::new(&vec![0xff; 0x4_0000])),
        console_class: Console::Open,
        expansion_class: Expansion::Retail,
    }
}

fn system(seed: u64) -> System<Jag> {
    System::jag_power_on(firmware(Profile::default()), None, seed, NonZeroU64::MIN).unwrap()
}

#[derive(Default)]
struct Trace(Vec<(u8, Event)>);

impl Observer for Trace {
    const ENABLED: bool = true;
    type Reason = core::convert::Infallible;
    fn event(&mut self, master: u8, event: &Event) {
        self.0.push((master, *event));
    }
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Rewind for Trace {
    type Mark = usize;
    fn mark(&mut self) -> usize {
        self.0.len()
    }
    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

fn run<X: Exec>(sys: &mut System<Jag>, exec: &mut X, at: u64)
where
    X::Obs: Rewind,
{
    let mut recovery = sys.slot();
    let cut = Time::jag(at);
    assert!(matches!(sys.run_until(exec, cut, &mut recovery), RunOutcome::Reached(t) if t == cut));
}

#[test]
fn bootstrap_mailbox_and_exact_play_split_restore() {
    let mut dense = system(0);
    let s = dense.jag_timebase().system_period().get();
    let end = 320 * s;
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut dense, &mut exact, end);
    assert!(dense.jag_video_setup_seen());
    assert_eq!(&dense.jag_dram()[MAILBOX..MAILBOX + 2], &RESULT);
    assert!(exact.obs.0.iter().any(|&(master, event)| master == CPU
        && matches!(
            event,
            Event::Cycle {
                addr: 0,
                data: 0x0020,
                ..
            }
        )));

    for split in [17 * s - 1, 17 * s, 17 * s + 1] {
        let mut sliced = system(0);
        let mut observed = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sliced, &mut observed, split);
        let mut slot = sliced.slot();
        sliced.save(&mut slot).unwrap();
        let mark = observed.obs.mark();
        run(&mut sliced, &mut observed, end);
        assert_eq!(observed.obs.0, exact.obs.0);
        sliced.load(&mut slot).unwrap();
        observed.obs.rewind(&mark);
        run(&mut sliced, &mut observed, end);
        assert_eq!(observed.obs.0, exact.obs.0);
        assert_eq!(position(&sliced), position(&dense));
    }
    let mut play = system(0);
    run(&mut play, &mut Play, end);
    assert_eq!(position(&play), position(&dense));
}

fn position(sys: &System<Jag>) -> Vec<u8> {
    let mut out = vec![0; sys.jag_positional_len()];
    sys.jag_encode(&mut out, &mut sys.state_scratch()).unwrap();
    out
}

#[test]
fn files_and_positional_refuse_wrong_identity_atomically() {
    let mut source = system(0);
    let s = source.jag_timebase().system_period().get();
    run(&mut source, &mut Play, 17 * s);
    let bytes = position(&source);
    let mut tools = source.jag_file_tools().unwrap();
    let mut image = vec![0; tools.bound];
    let len = source.jag_save_file(&mut image, &mut tools).unwrap();
    let mut restored = system(0);
    let mut scratch = restored.state_scratch();
    restored.jag_decode(&bytes, &mut scratch).unwrap();
    assert_eq!(position(&restored), bytes);
    restored.jag_load_file(&image[..len], &mut tools).unwrap();
    assert_eq!(position(&restored), bytes);

    let mut other = system(1);
    let before = position(&other);
    let mut scratch = other.state_scratch();
    let mut other_tools = other.jag_file_tools().unwrap();
    assert!(other.jag_decode(&bytes, &mut scratch).is_err());
    assert!(
        other
            .jag_load_file(&image[..len], &mut other_tools)
            .is_err()
    );
    assert!(
        other
            .jag_load_file(&image[..len - 1], &mut other_tools)
            .is_err()
    );
    assert_eq!(position(&other), before);
}

fn request(owner: u8, ready: u64) -> Request {
    Request {
        owner,
        ready,
        width: 2,
        byte_enable: u8::MAX,
        kind: CycleKind::Read,
        ..Request::default()
    }
}

#[test]
fn all_rank_pairs_ready_before_on_after_a_free_edge() {
    for higher in [DSP, OP, GPU, BLITTER, CPU] {
        for lower in [DSP, OP, GPU, BLITTER, CPU]
            .into_iter()
            .skip_while(|&m| m != higher)
            .skip(1)
        {
            for ready in [9, 10, 11] {
                let mut bus = Arbiter::new(1);
                bus.post(request(higher, ready));
                bus.post(request(lower, 10));
                assert_eq!(
                    bus.winner(10, false, [false; 2], None),
                    Some(if ready <= 10 { higher } else { lower })
                );
            }
        }
    }
}

#[test]
fn priorities_recheck_dma_bushi_boost_and_refresh() {
    let mut bus = Arbiter::new(1);
    for master in [CPU, GPU, BLITTER, OP, DSP] {
        bus.post(Request {
            dma: master == DSP || master == GPU,
            ..request(master, 0)
        });
    }
    assert_eq!(bus.winner(0, false, [true, true], None), Some(DSP));
    assert_eq!(bus.winner(0, true, [true, false], None), Some(GPU));
    assert_eq!(bus.winner(0, true, [false; 2], None), Some(BLITTER));
    assert_eq!(bus.winner(0, false, [false; 2], None), Some(OP));
    bus.refresh_config(0x110c, 0);
    for n in 1..8 {
        bus.refresh(n * 128, false);
        assert_eq!(bus.winner(n * 128, false, [true; 2], None), Some(DSP));
    }
    bus.refresh(8 * 128, false);
    assert_eq!(bus.winner(8 * 128, false, [true; 2], None), Some(REFRESH));

    let mut boosted = Arbiter::new(1);
    boosted.post(request(CPU, 0));
    boosted.post(request(GPU, 0));
    assert_eq!(boosted.winner(0, false, [false; 2], None), Some(GPU));
    boosted.state.boost = true;
    assert_eq!(boosted.winner(0, false, [false; 2], None), Some(CPU));
}

fn effects() -> (FittedBoard, Arbiter) {
    let mut board = FittedBoard::new(firmware(Profile::default()), None);
    board.state.overlay_done = true;
    let mut bus = Arbiter::new(1);
    bus.state.memcon1 = 0x61;
    bus.state.memcon2 = 0x100c;
    (board, bus)
}

#[test]
fn page_and_lane_effects_and_op_gpu_ordering() {
    for ready in [9, 10, 11] {
        let (mut board, mut bus) = effects();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut exec =
            Execution::new_reference(&mut trace, Time::jag(80), Jag::table(TableKind::Exact));
        assert!(board.dram.write(0, &[1, 2, 3, 4, 5, 6, 7, 8]));
        bus.post(Request {
            kind: CycleKind::Write,
            width: 2,
            addr: 2,
            data: 0xabcd,
            ..request(GPU, ready)
        });
        let op = Request {
            width: 8,
            ..request(OP, 10)
        };
        bus.post(op);
        let boundary = ready.min(10);
        let owner = bus.winner(boundary, false, [false; 2], None).unwrap();
        bus.grant(boundary, owner, &board);
        let effect = bus.effect_deadline().unwrap();
        assert_eq!(effect, boundary + 5);
        bus.effect(effect, &mut board, &mut exec);
        let next = bus.winner(effect, false, [false; 2], None).unwrap();
        bus.grant(effect, next, &board);
        assert_eq!(bus.effect_deadline(), Some(effect + 2));
        bus.effect(effect + 2, &mut board, &mut exec);
        let expected = if ready < 10 {
            0x0102_abcd_0506_0708
        } else {
            0x0102_0304_0506_0708
        };
        assert_eq!(bus.dma_access(op), Some(expected));
        assert_eq!(&board.dram.bytes()[..8], &[1, 2, 0xab, 0xcd, 5, 6, 7, 8]);
    }

    let (mut board, mut bus) = effects();
    let mut play = Play;
    let mut exec =
        Execution::new_reference(&mut play, Time::jag(1000), Jag::table(TableKind::Fast));
    bus.post(request(OP, 0));
    bus.grant(0, OP, &board);
    bus.effect(5, &mut board, &mut exec);
    bus.post(Request {
        addr: 0x800,
        ..request(GPU, 5)
    });
    bus.grant(5, GPU, &board);
    assert_eq!(bus.effect_deadline(), Some(10));

    let (board, mut bus) = effects();
    bus.post(Request {
        kind: CycleKind::RmwRead,
        ..request(CPU, 0)
    });
    bus.grant(0, CPU, &board);
    bus.post(request(GPU, 0));
    assert_eq!(bus.winner(1, false, [true; 2], None), None);
}

fn mmio(
    board: &mut FittedBoard,
    bus: &mut Arbiter,
    addr: u32,
    word: u16,
    kind: CycleKind,
    at: u64,
) -> u64 {
    let [a, b] = word.to_be_bytes();
    board
        .effect(
            Beat {
                addr,
                target: Target::Asic,
                len: 2,
                lanes: 0xc0,
                byte_enable: u8::MAX,
                data: [a, b, 0, 0, 0, 0, 0, 0],
            },
            CPU,
            kind,
            at,
            bus,
        )
        .0
}

#[test]
fn gpu_interlock_independent_of_memcon_and_go() {
    let (mut board, mut bus) = effects();
    mmio(&mut board, &mut bus, 0xf0_3000, 0x1234, CycleKind::Write, 0);
    assert_eq!(
        mmio(&mut board, &mut bus, 0xf0_3000, 0, CycleKind::Read, 0),
        0xffff
    );
    let mut complete = Signals {
        gpu_bootstrap_complete: true,
        ..Signals::default()
    };
    board.settle(0, &mut complete, &mut bus);
    assert!(!board.state.unlocked);
    mmio(&mut board, &mut bus, 0xf0_2116, 1, CycleKind::Write, 1);
    assert_eq!(board.gpu.pc(), 0xff_0008);
    assert!(board.gpu.running());
    assert!(!board.state.unlocked);
    board.settle(2, &mut complete, &mut bus);
    assert!(board.state.unlocked);
    assert_eq!(
        mmio(&mut board, &mut bus, 0xf0_3000, 0, CycleKind::Read, 2),
        0
    );
}

#[test]
fn int1_iack_and_int2_keep_separate_latches() {
    for edge in [9, 10, 11] {
        let (mut board, mut bus) = effects();
        mmio(&mut board, &mut bus, 0xf0_00e0, 4, CycleKind::Write, 0);
        board.settle(0, &mut Signals::default(), &mut bus);
        for at in 9..=11 {
            let ipl_before = board.state.ipl.level;
            if at == 10 {
                assert_eq!(ipl_before, if edge < at { 2 } else { 0 });
                mmio(&mut board, &mut bus, 0xf0_00e2, 0, CycleKind::Write, at);
                let beat = Beat {
                    target: Target::Iack,
                    len: 2,
                    ..Beat::default()
                };
                assert_eq!(
                    board.effect(beat, CPU, CycleKind::Iack, at, &mut bus).0,
                    0x40
                );
            }
            board.settle(
                at,
                &mut Signals {
                    tom: if edge == at { 4 } else { 0 },
                    ..Signals::default()
                },
                &mut bus,
            );
        }
        assert_eq!(board.state.ipl.level, if edge > 10 { 2 } else { 0 });
        assert_eq!(bus.state.boost, edge > 10);
        assert_eq!(board.tom.status(), 4);
    }
}

#[test]
fn reset_at_or_before_mailbox_cancels_the_uncommitted_effect() {
    let mut first = system(0);
    let end = first.jag_timebase().system_period().get() * 320;
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut first, &mut trace, end);
    let t = trace
        .obs
        .0
        .iter()
        .find_map(|&(_, event)| match event {
            Event::Cycle {
                kind: CycleKind::Write,
                addr,
                effect,
                ..
            } if addr as usize == MAILBOX => Some(effect),
            _ => None,
        })
        .unwrap();
    for reset in [t - 1, t, t + 1] {
        let mut sys = system(0);
        assert!(sys.jag_schedule_reset(Time::jag(reset)));
        run(&mut sys, &mut Play, reset + 1);
        assert_eq!(
            &sys.jag_dram()[MAILBOX..MAILBOX + 2],
            if reset > t { &RESULT } else { &[0; 2] }
        );
        assert!(!sys.jag_video_setup_seen());
    }
}

#[test]
fn firmware_missing_role_diagnostic_names_selection() {
    let err = Firmware::resolve(
        Profile::default(),
        Console::ModelM,
        Expansion::Retail,
        None,
        None,
        None,
    )
    .err()
    .unwrap();
    assert!(alloc::format!("{err}").contains("jag-console-boot (Model M, 131072 bytes"));
}

#[test]
fn cpu_accepts_tom_vector_and_faults_on_unclaimed_cpu_space() {
    for level in [1, 2] {
        let mut firmware = firmware(Profile::default());
        let code = [
            0x33, 0xfc, 0x00, 0x19, 0x00, 0xf0, 0x00, 0x00, // MEMCON1
            0x33, 0xfc, 0x10, 0x0c, 0x00, 0xf0, 0x00, 0x02, // MEMCON2
            0x23, 0xfc, 0x00, 0xe0, 0x01, 0x80, 0x00, 0x00, 0x01, 0x00, // vector 64
            0x23, 0xfc, 0x00, 0xe0, 0x01, 0x90, 0x00, 0x00, 0x00, 0x60, // vector 24
            0x4e, 0x72, 0x20, 0x00, // STOP with IPL unmasked
            0x60, 0xfe,
        ];
        firmware.console.bytes[0x100..0x100 + code.len()].copy_from_slice(&code);
        firmware.console.bytes[0x180..0x18a]
            .copy_from_slice(&[0x33, 0xfc, 0x58, 0x07, 0, 0, 0x10, 0, 0x60, 0xfe]);
        firmware.console.bytes[0x190..0x19a]
            .copy_from_slice(&[0x33, 0xfc, 0xbe, 0x24, 0, 0, 0x10, 0, 0x60, 0xfe]);
        firmware.console = Image::new(&firmware.console.bytes);
        let mut sys = System::jag_power_on(firmware, None, 0, NonZeroU64::MIN).unwrap();
        let s = sys.jag_timebase().system_period().get();
        let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sys, &mut exact, 512 * s);
        sys.machine.sys.board.state.ipl = top_bus::Received {
            level,
            edge_id: 1,
            since: 512 * s - 1,
        };
        run(&mut sys, &mut exact, 1024 * s);
        assert!(exact.obs.0.iter().any(|&(master, event)| master == CPU && matches!(
            event, Event::Cycle { kind: CycleKind::Iack, status, .. }
                if status == if level == 2 { top_bus::CycleStatus::Ok } else { top_bus::CycleStatus::BusError }
        )));
        let expected = if level == 2 { RESULT } else { [0xbe, 0x24] };
        assert_eq!(&sys.jag_dram()[MAILBOX..MAILBOX + 2], &expected);
    }
}

#[test]
fn tom_field_digest_survives_retained_capture_and_file_restore() {
    use top_bus::av::{FieldWriter, PixelCode, SourceId, SourceLine, SourceSpan};

    let capture = |split: bool| {
        let mut sys = system(0);
        let raster = &mut sys.machine.sys.board.tom.raster;
        for (addr, word) in [
            (0x2e, 7),
            (0x3e, 1),
            (0x38, 2),
            (0x3a, 2),
            (0x3c, 5),
            (0x48, 2),
            (0x1000, 0xabcd),
            (0x1002, 0x1234),
            (0x28, 0x201),
        ] {
            raster.write(addr, word, u16::MAX);
        }
        let period = sys.jag_timebase().system_period().get();
        let mut recovery = sys.slot();
        let mut lines = [SourceLine::default(); 2];
        let mut spans = [SourceSpan::default(); 16];
        let mut codes = [PixelCode(0); 16];
        let mut video = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        if split {
            let at = Time::jag(3 * period);
            assert!(matches!(
                sys.jag_run_until_av(&mut Play, at, &mut recovery, &mut video, &mut ()),
                RunOutcome::Reached(cut) if cut == at
            ));
            let mut tools = sys.jag_file_tools().unwrap();
            let mut image = vec![0; tools.bound];
            let len = sys.jag_save_file(&mut image, &mut tools).unwrap();
            sys = system(0);
            sys.jag_load_file(&image[..len], &mut tools).unwrap();
            recovery = sys.slot();
        }
        let at = Time::jag(16 * period);
        assert!(matches!(
            sys.jag_run_until_av(&mut Play, at, &mut recovery, &mut video, &mut ()),
            RunOutcome::Reached(cut) if cut == at
        ));
        let info = sys.jag_last_field_info().unwrap();
        assert_eq!((info.start, info.end), (0, at.edge));
        let field = video.finish_source(info, SourceId::JagTom, 0);
        assert!(field.codes.contains(&PixelCode(0x1100_abcd)));
        assert!(field.codes.contains(&PixelCode(0x1100_1234)));
        field.digest().unwrap()
    };
    assert_eq!(capture(false), capture(true));
}
