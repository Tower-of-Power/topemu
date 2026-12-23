// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_bus::av::{AudioSink, PcmBatch};
use top_opnb::{ADPCM_PERIOD, FM_PERIOD, Opnb, SSG_PERIOD};
use top_sound_rig::{
    EventLog, TimedWrite,
    ngcd::{NgcdRig, NgcdWrite, OpnbBank},
};

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(super) struct Samples {
    pub(super) first: u64,
    pub(super) frames: Vec<[i16; 2]>,
}

impl AudioSink for Samples {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.first, self.first + self.frames.len() as u64);
        self.frames.extend_from_slice(batch.frames);
    }
}

pub(super) fn capture<X: Exec>(
    sys: &mut System<Ngcd>,
    exec: &mut X,
    cut: u64,
    slot: &mut Slot<NgcdMachine>,
    pcm: &mut Samples,
) where
    X::Obs: Rewind,
{
    assert!(matches!(
        sys.run_ngcd_with_audio(exec, Time::ngcd(cut), slot, pcm),
        RunOutcome::Reached(time) if time.edge == cut
    ));
    assert_eq!(
        pcm.first + pcm.frames.len() as u64,
        cut.div_ceil(Grid::OUTPUT_PAIR)
    );
}

fn register(chip: &mut Opnb, bank: u8, register: u8, value: u8) {
    chip.write(4 + 2 * bank, register);
    chip.write(5 + 2 * bank, value);
}

pub(super) fn sound_program(m: &mut NgcdMachine, from: u64, code: &[u8]) {
    assert!(m.memory.ram[board::SOUND_RAM].write(0, code));
    write(m, 0xff_0183, Size::Byte, 1);
    m.sound = Z80::new(SOUND_CPU, top_z80::Registers::power_on(), from);
}

fn io_edge(code: &[u8]) -> u64 {
    let mut sys = boot(&[0x60fe]);
    tamper(&mut sys, |m| sound_program(m, 0, code));
    let mut slot = sys.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut sys, &mut trace, 100_000, &mut slot);
    trace
        .obs
        .events
        .iter()
        .find_map(|(master, event)| match *event {
            Event::Cycle {
                kind: CycleKind::IoRead | CycleKind::IoWrite,
                effect,
                ..
            } if *master == SOUND => Some(effect),
            _ => None,
        })
        .unwrap()
}

fn run_tie(sys: &mut System<Ngcd>, at: u64, end: u64) -> (Samples, Trace) {
    let (mut origin, mut restore) = (sys.slot(), sys.slot());
    sys.save(&mut origin).unwrap();
    let mut pcm = Samples::default();
    let mut whole = Inspect::trace(Trace::default(), TableKind::Fast);
    capture(sys, &mut whole, end, &mut restore, &mut pcm);
    let video = sys.ngcd_video().digest();
    let state = hash(sys);

    sys.load(&mut origin).unwrap();
    let mut split = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut prefix = Samples::default();
    capture(sys, &mut split, at - 1, &mut restore, &mut prefix);
    sys.save(&mut restore).unwrap();
    let mark = split.obs.mark();
    for replay in [false, true] {
        if replay {
            sys.load(&mut restore).unwrap();
            split.obs.rewind(&mark);
        }
        let mut actual = prefix.clone();
        for cut in [at, at, at + 1, end] {
            capture(sys, &mut split, cut, &mut origin, &mut actual);
        }
        assert_eq!(actual, pcm);
        assert_eq!(split.obs.effects, whole.obs.effects);
        assert_eq!(split.obs.grants, whole.obs.grants);
        assert_eq!(sys.ngcd_video().digest(), video);
        assert_eq!(hash(sys), state);
    }
    (pcm, whole.obs)
}

#[test]
fn timer_overflow_precedes_status_read_and_tied_clear_leaves_timer_b_on_int() {
    // IN A,($04) and OUT ($05),A with a control byte that clears A only.
    let read_status = [0xdb, 4, 0x76];
    let clear_a = [0x3e, 0x1f, 0xd3, 5, 0x76];
    let t = 17 * FM_PERIOD;
    for (code, port) in [(read_status.as_slice(), 4), (clear_a.as_slice(), 5)] {
        let delay = io_edge(code);
        for expiry in [t - 1, t, t + 1] {
            let mut sys = boot(&[0x60fe]);
            tamper(&mut sys, |m| {
                sound_program(m, t - delay, code);
                m.audio.chip = Opnb::power_on(expiry - 16 * FM_PERIOD);
                for (addr, value) in [(0x24, 0xfc), (0x26, 0xff), (0x27, 0x0f)] {
                    register(&mut m.audio.chip, 0, addr, value);
                }
            });
            let (_, trace) = run_tie(&mut sys, t, t + 2);
            let effects: Vec<_> = trace
                .effects
                .iter()
                .filter(|e| e.source == top_bus::SourceId::Master(SOUND) && e.at.edge == t)
                .collect();
            assert_eq!(effects.len(), 1);
            assert_eq!(effects[0].addr & 255, port);
            if port == 4 {
                assert_eq!(effects[0].sampled, if expiry <= t { 3 } else { 0 });
            }
            assert_eq!(
                tamper(&mut sys, |m| m.audio.chip.read(4)) & 3,
                if port == 5 && expiry <= t { 2 } else { 3 }
            );
            assert!(sys.machine().audio.chip.irq());
        }
    }
}

#[test]
fn z80_accepts_timer_interrupt_and_busyreq_does_not_stop_ym() {
    let mut sys = boot(&[0x60fe]);
    tamper(&mut sys, |m| {
        // IM 1 enables a handler at $0038, which writes the mailbox result.
        sound_program(m, 0, &[0x31, 0x00, 0x80, 0xed, 0x56, 0xfb, 0x76, 0x76]);
        assert!(m.memory.ram[board::SOUND_RAM].write(0x38, &[0x3e, 0x73, 0xd3, 0x0c, 0x76]));
        for (addr, value) in [(0x24, 0xff), (0x25, 3), (0x27, 5)] {
            register(&mut m.audio.chip, 0, addr, value);
        }
        write(m, 0xff_0127, Size::Byte, 0);
    });
    let mut slot = sys.slot();
    run(&mut sys, &mut Play, FM_PERIOD + 1, &mut slot);
    tamper(&mut sys, |m| {
        assert!(m.audio.chip.irq());
        assert_eq!(read(m, 0x32_0000, Size::Byte), 0);
    });
    // Release on a legal scheduler edge through a main-CPU strobe.
    let mut code = Vec::new();
    immediate_move(&mut code, 0x13fc, 0, 0xff_0147);
    code.push(0x60fe);
    let mut live = boot(&code);
    tamper(&mut live, |m| {
        sound_program(m, 0, &[0x31, 0x00, 0x80, 0xed, 0x56, 0xfb, 0x76, 0x76]);
        assert!(m.memory.ram[board::SOUND_RAM].write(0x38, &[0x3e, 0x73, 0xd3, 0x0c, 0x76]));
        for (addr, value) in [(0x24, 0xff), (0x25, 3), (0x27, 5)] {
            register(&mut m.audio.chip, 0, addr, value);
        }
        write(m, 0xff_0127, Size::Byte, 0);
    });
    let mut slot = live.slot();
    run(&mut live, &mut Play, 4 * FM_PERIOD, &mut slot);
    assert_eq!(tamper(&mut live, |m| read(m, 0x32_0000, Size::Byte)), 0x73);
}

#[test]
fn pcm_upload_tie_latches_the_whole_old_byte_and_changes_later_fetches() {
    let mut code = Vec::new();
    immediate_move(&mut code, 0x13fc, 0x80, 0xe0_0001);
    code.push(0x60fe);
    let mut reference = boot(&code);
    let mut slot = reference.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut reference, &mut trace, 100_000, &mut slot);
    let delay = effect_edge(&trace.obs, MAIN, 0xe0_0001);
    let t = 2 * ADPCM_PERIOD;
    for fetch in [t - 1, t, t + 1] {
        let mut sys = boot(&code);
        tamper(&mut sys, |m| {
            m.main = M68000::power_on(MAIN_CPU, crate::cpu_identity::initial_main(), t - delay);
            write(m, 0xff_0105, Size::Byte, 1);
            write(m, 0xff_0123, Size::Byte, 0);
            write(m, 0xe0_0001, Size::Byte, 0x17);
            m.audio.chip = Opnb::power_on(fetch - ADPCM_PERIOD);
            for (addr, value) in [(1, 0x3f), (8, 0x9f), (0, 1)] {
                register(&mut m.audio.chip, 1, addr, value);
            }
        });
        let high = t.div_ceil(Grid::OUTPUT_PAIR) + 1;
        let low = (t + ADPCM_PERIOD).div_ceil(Grid::OUTPUT_PAIR) + 1;
        let (pcm, trace) = run_tie(&mut sys, t, low * Grid::OUTPUT_PAIR + 1);
        assert_eq!(effect_edge(&trace, MAIN, 0xe0_0001), t);
        let expected = if fetch <= t { [44, 268] } else { [-16, 0] };
        assert_eq!(pcm.frames[usize::try_from(high).unwrap()], [expected[0], 0]);
        assert_eq!(pcm.frames[usize::try_from(low).unwrap()], [expected[1], 0]);
    }
}

#[test]
fn register_write_at_generator_edge_only_changes_the_next_held_mix() {
    let code = [0x3e, 15, 0xd3, 5, 0x76];
    let t = 5 * SSG_PERIOD;
    let delay = io_edge(&code);
    for edge in [t - 1, t, t + 1] {
        let mut sys = boot(&[0x60fe]);
        tamper(&mut sys, |m| {
            sound_program(m, t - delay, &code);
            m.audio.chip = Opnb::power_on(edge - 4 * SSG_PERIOD);
            register(&mut m.audio.chip, 0, 7, 0x3f);
            m.audio.chip.write(4, 8);
        });
        let (pcm, _) = run_tie(&mut sys, t, 3 * Grid::OUTPUT_PAIR + 1);
        let first = if edge <= t {
            0
        } else {
            i16::try_from(10_921 * (Grid::OUTPUT_PAIR - edge) / Grid::OUTPUT_PAIR).unwrap()
        };
        assert_eq!(pcm.frames[0], [0; 2]);
        assert_eq!(pcm.frames[1], [first; 2]);
        assert!(pcm.frames[2][0] > 0);
    }
}

const PAIRS: [[i16; 2]; 8] = [
    [1000, -2000],
    [944, -1888],
    [-15, 22],
    [512, -727],
    [0, 45],
    [100, 292],
    [-456, 305],
    [119, 239],
];

#[test]
fn state_resumes_from_a_partial_output_interval_and_pcm_byte() {
    let configured = || {
        let mut sys = boot(&[0x60fe]);
        tamper(&mut sys, |m| {
            m.audio.pairs = &PAIRS;
            assert!(m.memory.ram[PCM].write(0, &[0x17; 256]));
            for (addr, value) in [(1, 0x3f), (8, 0x9f), (0, 1)] {
                register(&mut m.audio.chip, 1, addr, value);
            }
            for (addr, value) in [(7, 0x3f), (8, 0x10), (11, 3), (13, 0xe)] {
                register(&mut m.audio.chip, 0, addr, value);
            }
        });
        sys
    };
    let mut sys = configured();
    let mut slot = sys.slot();
    let mut pcm = Samples::default();
    let cut = ADPCM_PERIOD + 123;
    let end = 5 * ADPCM_PERIOD + 101;
    capture(&mut sys, &mut Play, cut, &mut slot, &mut pcm);
    assert_eq!(pcm.frames[0], [0; 2]);
    assert_ne!(pcm.frames[2][0], pcm.frames[2][1]);
    let first = pcm.frames.len() as u64;
    let current_cdda = PAIRS[1];
    let meter = |v: i16| u32::from(u16::from_ne_bytes(v.to_ne_bytes()).reverse_bits());
    assert_eq!(
        tamper(&mut sys, |m| read(m, 0xff_0188, Size::Word)),
        meter(current_cdda[0])
    );
    assert_eq!(
        tamper(&mut sys, |m| read(m, 0xff_018a, Size::Word)),
        meter(current_cdda[1])
    );

    let mut image = vec![0; sys.ngcd_positional_size()];
    let mut file = vec![0; 9 * 1024 * 1024];
    let mut scratch = sys.state_scratch();
    sys.positional_checkpoint(&mut image, &mut scratch).unwrap();
    let len = sys.save_ngcd_file(&mut file, &mut scratch).unwrap();
    let pending = hash(&mut sys);

    let mut expected = Samples {
        first,
        ..Samples::default()
    };
    capture(&mut sys, &mut Play, end, &mut slot, &mut expected);
    let final_hash = hash(&mut sys);

    for portable in [false, true] {
        let mut again = configured();
        let mut scratch = again.state_scratch();
        let mut slot = again.slot();
        if portable {
            again
                .load_ngcd_file(
                    &file[..len],
                    &mut scratch,
                    &mut top_state::file::Directory::new(32),
                )
                .unwrap();
        } else {
            again.load_ngcd_positional(&image, &mut scratch).unwrap();
        }
        assert_eq!(hash(&mut again), pending);
        let mut actual = Samples {
            first,
            ..Samples::default()
        };
        for edge in [2 * ADPCM_PERIOD, 2 * ADPCM_PERIOD + 1, end] {
            capture(&mut again, &mut Play, edge, &mut slot, &mut actual);
        }
        assert_eq!(actual, expected);
        assert_eq!(hash(&mut again), final_hash);
    }
    let mut no_sink = configured();
    let mut slot = no_sink.slot();
    run(&mut no_sink, &mut Play, end, &mut slot);
    assert_eq!(hash(&mut no_sink), final_hash);
}

#[test]
fn tray_open_withdraws_only_cdda_and_keeps_area_before_the_edge() {
    let pair_edge = 2 * Grid::CDDA_PAIR;
    for open in [pair_edge - 1, pair_edge, pair_edge + 1] {
        let mut sys = boot(&[0x60fe]);
        tamper(&mut sys, |m| {
            m.audio.pairs = &PAIRS;
            register(&mut m.audio.chip, 0, 7, 0x3f);
            register(&mut m.audio.chip, 0, 8, 15);
        });
        sys.submit_ngcd(Time::ngcd(open), Input::TrayOpen(true))
            .unwrap();
        let (pcm, _) = run_tie(&mut sys, pair_edge, 5 * Grid::OUTPUT_PAIR + 1);
        assert_ne!(pcm.frames[2][0], pcm.frames[2][1]);
        // The interval has 10921 SSG units with the prior two intervals'
        // DC estimate. CD-DA contributes from 2P to the lid edge, about
        // 26182 ticks of [1000, -2000]. All three phases truncate alike.
        assert_eq!(pcm.frames[3], [11_078, 10_547]);
        assert!(pcm.frames[4][0] > 0);
        assert_eq!(pcm.frames[4][0], pcm.frames[4][1]);
        assert_eq!(tamper(&mut sys, |m| read(m, 0xff_0188, Size::Word)), 0);
    }
}

#[test]
fn output_deadline_is_exclusive_and_reset_preserves_the_old_area() {
    let edge = Grid::OUTPUT_PAIR;
    let mut sys = boot(&[0x60fe]);
    tamper(&mut sys, |m| {
        register(&mut m.audio.chip, 0, 7, 0x3f);
        register(&mut m.audio.chip, 0, 8, 15);
    });
    sys.submit_ngcd(Time::ngcd(edge), Input::Reset).unwrap();
    let (samples, _) = run_tie(&mut sys, edge, 2 * edge + 1);
    let first = i16::try_from(10_921 * (edge - SSG_PERIOD) / edge).unwrap();
    assert_eq!(samples.frames, [[0; 2], [first; 2], [-8; 2]]);
}

#[test]
fn host_and_watchdog_resets_restart_dividers_on_the_ym_input_grid() {
    for watchdog in [false, true] {
        let mut sys = boot(&[0x60fe]);
        // A watchdog deadline can be on a master edge between YM clocks.
        let at = 5 * Grid::YM + if watchdog { Grid::MASTER } else { 1 };
        if watchdog {
            tamper(&mut sys, |m| m.controls.watchdog = Some(at));
        } else {
            sys.submit_ngcd(Time::ngcd(at), Input::Reset).unwrap();
        }
        let mut slot = sys.slot();
        run(&mut sys, &mut Play, at, &mut slot);
        assert_eq!(sys.machine().audio.chip.next(), SSG_PERIOD);
        run(&mut sys, &mut Play, at + 1, &mut slot);

        // These are the ordered /32 SSG, /144 FM and /432 ADPCM deadlines.
        // Clocks 288 and 432 also service FM on a shared edge.
        for clocks in [
            32, 64, 96, 128, 144, 160, 192, 224, 256, 288, 320, 352, 384, 416, 432, 448,
        ] {
            let deadline = (6 + clocks) * Grid::YM;
            assert_eq!(sys.machine().audio.chip.next(), deadline);
            run(&mut sys, &mut Play, deadline + 1, &mut slot);
        }
    }
}

pub(super) fn batch_fixture() -> System<Ngcd> {
    let mut sys = boot(&[
        0x46fc, 0x2000, // Allow IRQs
        0x13fc, 0x40, 0xff, 0x0061, // Start DMA
        0x13fc, 0, 0xff, 0x0127, // Take sound bus
        0x13fc, 0, 0xff, 0x0147, // Release sound bus
        0x33fc, 0x1234, 0, 0x1000, // MOVE.W #$1234,$1000
        0x3039, 0, 0x1000, // MOVE.W $1000,D0
        0x13c0, 0x32, 0, // MOVE.B D0,$320000
        0x1039, 0x32, 0,      // MOVE.B $320000,D0
        0x60e4, // BRA.S back to the first write
    ]);
    tamper(&mut sys, |m| {
        sound_program(
            m,
            0,
            &[
                0x31, 0, 0x80, // LD SP,$8000
                0xed, 0x56, // IM 1
                0xfb, // EI
                0xd3, 8, // Enable command NMI
                0xdb, 0, // IN A,($00)
                0x32, 0, 0x80, // LD ($8000),A
                0x3a, 0, 0x80, // LD A,($8000)
                0xd3, 0x0c, // OUT ($0C),A
                0x18, 0xf4, // JR back to IN
            ],
        );
    });
    visible_sprite(&mut sys);
    tamper(&mut sys, |m| {
        // Select $27, stop Timer A and clear its IRQ, then RETI.
        assert!(m.memory.ram[board::SOUND_RAM].write(
            0x38,
            &[0x3e, 0x27, 0xd3, 4, 0x3e, 0x10, 0xd3, 5, 0xed, 0x4d]
        ));
        // The first command disables further NMIs in the handler, then RETN.
        assert!(m.memory.ram[board::SOUND_RAM].write(0x66, &[0xd3, 0x18, 0xed, 0x45]));
        write(m, 0xff_0004, Size::Word, 0x30);
        dma_tests::program(m, 0xffcd, 0x400, 0, 32);
        register(&mut m.audio.chip, 0, 7, 0x3f);
        register(&mut m.audio.chip, 0, 8, 15);
        // Timer A starts at $3fd and overflows on the third FM tick.
        for (addr, value) in [(0x24, 0xff), (0x25, 1), (0x27, 5)] {
            register(&mut m.audio.chip, 0, addr, value);
        }
    });
    sys.submit_ngcd(Time::ngcd(Grid::FIELD), Input::Reset)
        .unwrap();
    sys
}

fn batch_cuts() -> (Vec<u64>, u64, u64) {
    let mut probe = batch_fixture();
    let mut probe_slot = probe.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let overflow = 3 * FM_PERIOD;
    run(&mut probe, &mut trace, overflow, &mut probe_slot);
    assert!(!probe.machine().audio.chip.irq());
    run(&mut probe, &mut trace, overflow + 1, &mut probe_slot);
    assert!(probe.machine().audio.chip.irq());
    run(&mut probe, &mut trace, 1_000_000, &mut probe_slot);
    assert!(!probe.machine().audio.chip.irq());
    let dma = effect_edge(&trace.obs, MAIN, 0xff_0061);
    let iack = |cpu| {
        trace
            .obs
            .events
            .iter()
            .find_map(|&(master, event)| match event {
                Event::Cycle {
                    kind: CycleKind::Iack,
                    effect,
                    ..
                } if master == cpu => Some(effect),
                _ => None,
            })
            .expect("interrupt acknowledged")
    };
    let sound_iack = iack(SOUND);
    let clear = trace
        .obs
        .events
        .iter()
        .find_map(|&(master, event)| match event {
            Event::Cycle {
                kind: CycleKind::IoWrite,
                addr,
                data: 0x10,
                effect,
                ..
            } if master == SOUND && addr & 0xff == 5 => Some(effect),
            _ => None,
        })
        .expect("Timer A flag clear");
    assert!(overflow < sound_iack && sound_iack < clear);
    let mut cuts = vec![
        Grid::LINE + 58 * Grid::MASTER, // VBlank
        iack(MAIN),
        overflow,
        sound_iack,
        clear,
        effect_edge(&trace.obs, SOUND, 0x66),
        dma,
        dma + 32 * 4 * u64::from(Grid::M68000.get()),
        effect_edge(&trace.obs, MAIN, 0xff_0127),
        effect_edge(&trace.obs, MAIN, 0xff_0147),
        effect_edge(&trace.obs, MAIN, 0x32_0000),
        effect_edge(&trace.obs, SOUND, 0x8000),
        40 * Grid::LINE + top_lspc::LINE_SAMPLE,
        1,
        SSG_PERIOD,
        Grid::OUTPUT_PAIR,
        3 * Grid::OUTPUT_PAIR,
        Grid::FIELD,
    ];
    for clock in [Grid::Z80, Grid::M68000] {
        for edge in [2, 3, 4, 7, 11, 20, 45, 99, 164] {
            cuts.push(edge * u64::from(clock.get()));
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    (cuts, dma, sound_iack)
}

fn lockstep(
    fixture: impl Fn() -> System<Ngcd>,
    cuts: &[u64],
    restores: &[u64],
) -> (System<Ngcd>, Samples) {
    let (mut reference, mut play) = (fixture(), fixture());
    let (mut a, mut b) = (reference.slot(), play.slot());
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    let (mut expected, mut actual) = (Samples::default(), Samples::default());
    let (mut sa, mut ca) = reference.hash_tools();
    let (mut sb, mut cb) = play.hash_tools();
    let mut save = play.slot();
    for cut in cuts
        .iter()
        .copied()
        .flat_map(|t| [t.saturating_sub(1), t, t + 1])
    {
        capture(&mut reference, &mut exact, cut, &mut a, &mut expected);
        capture(&mut play, &mut Play, cut, &mut b, &mut actual);
        assert_eq!(expected, actual, "PCM at {cut}");
        assert_eq!(
            reference.state_hash(&mut sa, &mut ca).unwrap(),
            play.state_hash(&mut sb, &mut cb).unwrap(),
            "state at {cut}"
        );
        if restores.contains(&cut) {
            play.save(&mut save).unwrap();
            run(&mut play, &mut Play, cut + Grid::OUTPUT_PAIR, &mut b);
            play.load(&mut save).unwrap();
        }
    }
    assert_eq!(reference.ngcd_video().digest(), play.ngcd_video().digest());
    (play, actual)
}

#[test]
fn play_matches_single_step_across_private_cycles_and_shared_strobes() {
    let (cuts, dma, sound_iack) = batch_cuts();
    // Cross the overflow without forcing a run boundary just after it.
    lockstep(batch_fixture, &[sound_iack], &[]);
    let (play, pcm) = lockstep(batch_fixture, &cuts, &[dma + 1, Grid::OUTPUT_PAIR]);
    assert!(pcm.frames.iter().any(|pair| *pair != [0; 2]));
    assert_eq!(
        play.machine().memory.ram[board::SOUND_RAM].bytes()[0x8000],
        0x34
    );
}

#[test]
fn play_matches_single_step_across_raster_irq_and_reload() {
    let fixture = || {
        let mut sys = boot(&[0x46fc, 0x2000, 0x60fe]);
        tamper(&mut sys, |m| {
            let video = &mut m.memory.video;
            video.port_write(6, 0xf0, 0);
            video.port_write(10, 200, 0);
        });
        sys
    };
    let period = 200 * Grid::DOT;
    let reload = top_lspc::LINE_SAMPLE;
    let expiry = reload - reload % Grid::DOT + period;
    let (play, _) = lockstep(fixture, &[period, reload, expiry], &[]);
    let m = play.machine();
    assert_eq!(m.controls.irq.level(), 3);
    assert_eq!(m.memory.video.timer_deadline(), expiry + period);
}

#[test]
fn play_matches_single_step_across_drive_and_decoder_irqs() {
    let fixture = || {
        let mut sys = cd_tests::mounted_mode1(&[0x46fc, 0x2000, 0x60fe]);
        tamper(&mut sys, |m| {
            write(m, 0xff_0002, Size::Word, 0x0550);
            write(m, 0xff_0181, Size::Byte, 1);
            cd_tests::start_mode1(m, 0);
        });
        sys
    };
    let (mut play, _) = lockstep(fixture, &[Grid::DATA_SECTOR], &[]);
    tamper(&mut play, |m| {
        let c = &mut m.controls;
        assert_eq!(c.irq.status, 0x30);
        assert_eq!(c.irq.acknowledge(2), Some(0x15));
        assert_eq!(c.irq.acknowledge(2), Some(0x16));
        assert_eq!(c.next_data, 2 * Grid::DATA_SECTOR);
    });
}

#[test]
fn play_matches_single_step_with_pad_and_tray_inside_a_batch() {
    let pad = 7 * u64::from(Grid::M68000.get()) + 1;
    let tray = pad + 2 * u64::from(Grid::M68000.get());
    let fixture = || {
        let mut sys = cd_tests::mounted_mode1(&[0x1039, 0x30, 0, 0x60f8]);
        sys.submit_ngcd(
            Time::ngcd(pad),
            Input::Pad {
                port: 0,
                pressed: 0x51,
            },
        )
        .unwrap();
        sys.submit_ngcd(Time::ngcd(tray), Input::TrayOpen(true))
            .unwrap();
        sys
    };
    // Also let one run cross both off-grid inputs without intermediate cuts.
    lockstep(fixture, &[pad, tray], &[]);
    let (play, _) = lockstep(fixture, &[Grid::OUTPUT_PAIR], &[]);
    assert_eq!(play.machine().controls.pads[0], 0x51);
    assert!(play.machine().controls.open);
}

pub(super) fn sound_rig_parity_program() -> Vec<u8> {
    fn wr(code: &mut Vec<u8>, bank: u8, reg: u8, value: u8) {
        code.extend_from_slice(&[
            0x3e,
            reg,
            0xd3,
            4 + 2 * bank,
            0x3e,
            value,
            0xd3,
            5 + 2 * bank,
        ]);
    }

    fn fm(code: &mut Vec<u8>, bank: u8, pitch_high: u8, pan: u8, key: u8) {
        wr(code, bank, 0xa5, pitch_high);
        wr(code, bank, 0xa1, 0);
        wr(code, bank, 0xb1, 7);
        wr(code, bank, 0xb5, pan);
        for offset in [0, 4, 8, 12] {
            wr(code, bank, 0x31 + offset, 1);
            wr(code, bank, 0x51 + offset, 31);
            wr(code, bank, 0x81 + offset, 0x0f);
        }
        wr(code, 0, 0x28, key);
    }

    let mut code = Vec::new();
    // FM voices on both banks, hard-left and hard-right.
    fm(&mut code, 0, 0x24, 0x80, 0xf1);
    fm(&mut code, 1, 0x28, 0x40, 0xf5);
    // SSG tone A plus noise through the shared envelope.
    wr(&mut code, 0, 0x00, 0x22);
    wr(&mut code, 0, 0x06, 0x08);
    wr(&mut code, 0, 0x07, 0x36);
    wr(&mut code, 0, 0x08, 0x10);
    wr(&mut code, 0, 0x0b, 0x10);
    wr(&mut code, 0, 0x0d, 0x0a);
    // Ignored ADPCM-B programming on bank A.
    for (reg, value) in [(0x10, 0xd0), (0x11, 0xc0), (0x1b, 0xff)] {
        wr(&mut code, 0, reg, value);
    }
    // ADPCM-A voice 0 from the synthetic PCM RAM block, stereo at full level.
    wr(&mut code, 1, 0x01, 0x3f);
    wr(&mut code, 1, 0x08, 0xdf);
    wr(&mut code, 1, 0x10, 0);
    wr(&mut code, 1, 0x18, 0);
    wr(&mut code, 1, 0x20, 0);
    wr(&mut code, 1, 0x28, 0);
    wr(&mut code, 1, 0x00, 0x01);
    code.push(0x76);
    code
}

#[test]
fn core_pcm_matches_sound_rig_replay_bit_for_bit() {
    let mut sys = boot(&[0x60fe]);
    let pcm_ram = tamper(&mut sys, |m| {
        let pattern: Vec<_> = (0..=u8::MAX)
            .map(|i| i.wrapping_mul(0x35).wrapping_add(0x11))
            .collect();
        assert!(m.memory.ram[PCM].write(0, &pattern));
        let pcm_ram = m.memory.ram[PCM].bytes().to_vec();
        sound_program(m, 0, &sound_rig_parity_program());
        pcm_ram
    });

    let end = 32 * Grid::OUTPUT_PAIR;
    let mut slot = sys.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut core_pcm = Samples::default();
    capture(&mut sys, &mut trace, end, &mut slot, &mut core_pcm);
    assert_eq!(
        core_pcm.frames.len() as u64,
        end.div_ceil(Grid::OUTPUT_PAIR)
    );
    assert!(
        core_pcm
            .frames
            .iter()
            .any(|&[l, r]| l != 0 && r != 0 && l != r),
        "parity fixture must produce non-zero stereo output with L != R"
    );

    let mut seq = 0;
    let timed: Vec<TimedWrite<NgcdWrite>> = trace
        .obs
        .events
        .iter()
        .filter_map(|(master, event)| match event {
            Event::Cycle {
                kind: CycleKind::IoWrite,
                addr,
                data,
                effect,
                ..
            } if *master == SOUND => {
                let value = u8::try_from(*data).unwrap();
                let write = match addr & 0xff {
                    4 => NgcdWrite::OpnbAddress {
                        bank: OpnbBank::A,
                        reg: value,
                    },
                    5 => NgcdWrite::OpnbData {
                        bank: OpnbBank::A,
                        value,
                    },
                    6 => NgcdWrite::OpnbAddress {
                        bank: OpnbBank::B,
                        reg: value,
                    },
                    7 => NgcdWrite::OpnbData {
                        bank: OpnbBank::B,
                        value,
                    },
                    _ => return None,
                };
                let timed = TimedWrite {
                    tick: *effect,
                    seq,
                    write,
                };
                seq += 1;
                Some(timed)
            }
            _ => None,
        })
        .collect();
    assert!(!timed.is_empty());
    assert!(timed.iter().any(|event| matches!(
        event.write,
        NgcdWrite::OpnbAddress {
            bank: OpnbBank::A,
            reg: 0x10
        }
    )));

    let log = EventLog::new(timed).unwrap();
    let mut rig = NgcdRig::new(&log, &pcm_ram);
    let mut rig_frames = Vec::new();
    rig.render_until(end, |_at, frame| rig_frames.push(frame));
    assert_eq!(rig_frames, core_pcm.frames);

    let mut split = NgcdRig::new(&log, &pcm_ram);
    let mut split_frames = Vec::new();
    for cut in [
        0,
        1,
        Grid::OUTPUT_PAIR - 1,
        Grid::OUTPUT_PAIR,
        5 * Grid::OUTPUT_PAIR + 123,
        end - 1,
    ] {
        split.render_until(cut, |_at, frame| split_frames.push(frame));
    }
    split.render_until(end, |_at, frame| split_frames.push(frame));
    assert_eq!(split_frames, core_pcm.frames);
}
