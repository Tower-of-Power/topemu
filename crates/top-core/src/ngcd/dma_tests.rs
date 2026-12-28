// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{RenderError, VideoHacks};
use decoder::DecoderTransfer;
use top_bus::SourceId;

const CONTROL: u32 = 0xff_0061;
const A1: u32 = 0xff_0064;
const A2: u32 = 0xff_0068;
const FILL: u32 = 0xff_006c;
const COUNT: u32 = 0xff_0070;
const PROGRAM_WORD: u32 = 0xff_007e;
const M: u64 = Grid::M68000.get() as u64;
const SECTOR_CHARGE: u64 = 7_225_344;
const IRQ_TAIL: u64 = 150_000;
const SOURCE: u32 = 0x400;
const TARGET: u32 = 0x800;
const SAMPLE: [u8; 6] = [0x12, 0x34, 0x23, 0x45, 0x34, 0x56];
const START_CODE: [u16; 5] = [0x13fc, 0x0040, 0xff, 0x0061, 0x60fe];

fn word(m: &mut NgcdMachine, addr: u32, data: u16) {
    write(m, addr, Size::Word, u32::from(data));
}

fn byte(m: &mut NgcdMachine, addr: u32, data: u8) {
    write(m, addr, Size::Byte, u32::from(data));
}

fn long(m: &mut NgcdMachine, addr: u32, data: u32) {
    let [high_hi, high_lo, low_hi, low_lo] = data.to_be_bytes();
    word(m, addr, u16::from_be_bytes([high_hi, high_lo]));
    word(m, addr + 2, u16::from_be_bytes([low_hi, low_lo]));
}

pub(super) fn program(m: &mut NgcdMachine, first: u16, a1: u32, a2: u32, count: u32) {
    long(m, A1, a1);
    long(m, A2, a2);
    long(m, FILL, 0x1234_5678);
    long(m, COUNT, count);
    word(m, PROGRAM_WORD, first);
    for extension in 0..8 {
        word(m, 0xff_0080 + 2 * u32::from(extension), 0xace0 | extension);
    }
}

fn arm(m: &mut NgcdMachine, dac: u16, dbc: u16, bytes: &[u8]) {
    let ring = &mut m.memory.ram[board::DECODER_RAM];
    for (offset, &value) in bytes.iter().enumerate() {
        assert!(ring.set(
            usize::from(dac.wrapping_add(u16::try_from(offset).unwrap())),
            value
        ));
    }
    m.controls.decoder.transfer = DecoderTransfer {
        dac,
        dbc,
        armed: true,
        end: false,
    };
}

fn start_tick(trace: &Trace) -> u64 {
    trace
        .effects
        .iter()
        .find(|e| {
            e.class == top_bus::Class::Change
                && matches!(e.addr, 0xff_0060 | CONTROL)
                && e.written & 0xff == 0x40
        })
        .unwrap()
        .at
        .edge
}

fn assert_grant(trace: &Trace, at: u64, release: u64) {
    let grant = trace
        .grants
        .iter()
        .find(|g| g.master == MAIN && g.grant.edge >= at);
    assert_eq!(grant.map(|g| g.grant.edge), Some(release));
}

#[test]
fn known_programs_commit_words_and_charge_each_mode() {
    // System §5.2. The full-width expansion results and ignored extension
    // words are single-source (Geolith).
    let cases: &[(u16, u64, &[u16])] = &[
        (0xffcd, 4, &[0x1234, 0x1234, 0x1234]),
        (0xffdd, 4, &[0x1234, 0x1234, 0x1234]),
        (0xfe3d, 8, &[0x1234, 0x2345, 0x3456]),
        (0xfe6d, 8, &[0x1234, 0x2345, 0x3456]),
        (
            0xe2dd,
            12,
            &[0x3412, 0x1234, 0x4523, 0x2345, 0x5634, 0x3456],
        ),
        (
            0xf2dd,
            12,
            &[0x3412, 0x1234, 0x4523, 0x2345, 0x5634, 0x3456],
        ),
        (0xffc5, 12, &[0x1234, 0x2345, 0x3456]),
        (0xff89, 12, &[0x1234, 0x2345, 0x3456]),
        (
            0xfc2d,
            16,
            &[0x0012, 0x1234, 0x0023, 0x2345, 0x0034, 0x3456],
        ),
        (0xfef5, 8, &[0, 0x0800, 0, 0x0804, 0, 0x0808]),
        (
            0xcffd,
            16,
            &[0, 0, 8, 0x0800, 0, 0, 8, 0x0808, 0, 0, 8, 0x0810],
        ),
    ];
    for &(mode, clocks, expected) in cases {
        let mut sys = boot(&START_CODE);
        let decoder_mode = tamper(&mut sys, |m| {
            let a1 = if matches!(mode, 0xfe3d | 0xfe6d | 0xe2dd | 0xf2dd) {
                SOURCE
            } else {
                TARGET
            };
            // dbc+1 is seven bytes. Cap the decoder modes to three words,
            // discarding the odd leftover byte while advancing DAC by seven.
            let decoder_mode = matches!(mode, 0xffc5 | 0xff89 | 0xfc2d);
            program(m, mode, a1, TARGET, if decoder_mode { 9 } else { 3 });
            assert!(m.memory.ram[board::PROGRAM].write(SOURCE as usize, &SAMPLE));
            arm(m, 0xffff, 6, &SAMPLE);
            decoder_mode
        });
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sys, &mut trace, 100_000, &mut slot);
        let at = start_tick(&trace.obs);
        assert_grant(&trace.obs, at, at + 3 * clocks * M);
        tamper(&mut sys, |m| {
            for (i, &value) in (0u32..).zip(expected) {
                assert_eq!(
                    read(m, TARGET + 2 * i, Size::Word),
                    u32::from(value),
                    "mode {mode:04x}"
                );
            }
            assert_eq!(read(m, A1, Size::Word), 0);
            assert_eq!(read(m, 0xff_0080, Size::Word), 0);
            assert_eq!(read(m, CONTROL, Size::Byte), 0);
            assert_eq!(m.controls.decoder.transfer.end, decoder_mode);
            assert_eq!(m.controls.decoder.transfer.armed, !decoder_mode);
            assert_eq!(
                m.controls.decoder.transfer.dac,
                if decoder_mode { 6 } else { 0xffff }
            );
            assert_eq!(
                m.controls.decoder.transfer.dbc,
                if decoder_mode { 0 } else { 6 }
            );
            assert_eq!(m.controls.irq.status, 0);
            assert_eq!(m.controls.irq.level(), 0);
        });
        assert!(sys.ngcd_fired_hacks().used(dma::HYPOTHESIS));
    }
}

#[test]
fn decoder_byte_bound_allows_more_than_the_geolith_option_limit() {
    let mut sys = boot(&START_CODE);
    let source = tamper(&mut sys, |m| {
        program(m, 0xffc5, TARGET, 0, 0x800);
        let source: Vec<_> = (0u16..=0x401).flat_map(u16::to_be_bytes).collect();
        arm(m, 0xfbff, 0x801, &source);
        source
    });
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut slot = sys.slot();
    run(&mut sys, &mut trace, 8_000_000, &mut slot);
    let t = start_tick(&trace.obs);
    assert_grant(&trace.obs, t, t + 0x401 * 12 * M);
    tamper(&mut sys, |m| {
        let written = &m.memory.ram[board::PROGRAM].bytes()[TARGET as usize..][..0x804];
        assert_eq!(&written[..0x802], &source[..0x802]);
        assert_eq!(&written[0x802..], &[0, 0]);
        assert_eq!(m.controls.decoder.transfer.dac, 0x0401);
    });
}

#[test]
fn upload_requests_gate_cpu_but_dma_uses_selected_bank_and_lanes() {
    // The DMA bypass and expansion lanes follow the Geolith baseline.
    for (area, request, release, last, first, narrow) in [
        (0, 0xff_0121, 0xff_0131, 0xef_fffe, 0xe0_0000, false),
        (1, 0xff_0123, 0xff_0133, 0xef_fffe, 0xe0_0000, true),
        (4, 0xff_0127, 0xff_0147, 0xe1_fffe, 0xe0_0000, true),
        (5, 0xff_0129, 0xff_0149, 0xe3_fffe, 0xe0_0000, true),
    ] {
        for mode in [0xe2dd, 0xfc2d] {
            let mut sys = boot(&START_CODE);
            tamper(&mut sys, |m| {
                byte(m, 0xff_0105, area);
                byte(m, 0xff_01a1, 3);
                byte(m, 0xff_01a3, 1);
                program(m, mode, if mode == 0xe2dd { SOURCE } else { last }, last, 1);
                word(m, SOURCE, 0x1234);
                arm(m, 0, 1, &SAMPLE);
                word(m, last, 0xcafe); // CPU store while unrequested.
                assert_eq!(read(m, last, Size::Word), 0xffff);
            });
            let mut slot = sys.slot();
            let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
            run(&mut sys, &mut trace, 80_000, &mut slot);
            let t = start_tick(&trace.obs);
            let clocks = if mode == 0xe2dd { 12 } else { 16 };
            assert_grant(&trace.obs, t, t + clocks * M);
            tamper(&mut sys, |m| {
                assert_eq!(read(m, first, Size::Word), 0xffff);
                byte(m, request, 0);
                let (last_word, first_word) = if narrow {
                    (0xff12, 0xff34)
                } else if mode == 0xe2dd {
                    (0x3412, 0x1234)
                } else {
                    (0x0012, 0x1234)
                };
                assert_eq!(read(m, last, Size::Word), last_word);
                assert_eq!(read(m, first, Size::Word), first_word);
                byte(m, first, 0xbc);
                assert_eq!(
                    read(m, first, Size::Word),
                    if narrow { 0xff34 } else { 0xbc34 }
                );
                byte(m, first + 1, 0x6a);
                assert_eq!(
                    read(m, first, Size::Word),
                    if narrow { 0xff6a } else { 0xbc6a }
                );
                if area <= 1 {
                    byte(m, 0xff_01a1, 0);
                    byte(m, 0xff_01a3, 0);
                    assert_eq!(read(m, first, Size::Word), if narrow { 0xff00 } else { 0 });
                }
                byte(m, release, 0xff);
                assert_eq!(read(m, last, Size::Word), 0xffff);
            });
        }
    }
}

#[test]
fn dma_wraps_in_the_selected_bank_and_reads_its_prior_writes() {
    for (from, to, indices, values) in [
        (0x1f_fffc, 0x1f_fffe, [0x1f_fffe, 0, 2], [0x1234; 3]),
        (
            0x1f_fffe,
            TARGET,
            [TARGET, TARGET + 2, TARGET + 4],
            [0x2345, 0xabcd, 0x0000],
        ),
        (
            0x00_0000,
            0x40_1ffe,
            [0x40_1ffe, 0x40_0000, 0x40_0002],
            [0xabcd, 0, 0],
        ),
        (
            0x40_0400,
            TARGET,
            [TARGET, TARGET + 2, TARGET + 4],
            [0x1234, 0x2345, 0x3456],
        ),
    ] {
        let mut sys = boot(&START_CODE);
        tamper(&mut sys, |m| {
            word(m, 0, 0xabcd);
            word(m, 0x1f_fffc, 0x1234);
            word(m, 0x1f_fffe, 0x2345);
            assert!(m.memory.ram[board::PROGRAM].write(SOURCE as usize, &SAMPLE));
            byte(m, 0x3a_000f, 0);
            program(m, 0xfe3d, from, to, 3);
        });
        let mut slot = sys.slot();
        run(&mut sys, &mut Play, 100_000, &mut slot);
        tamper(&mut sys, |m| {
            // The DMA source/target sees the RAM under the BIOS vector overlay.
            byte(m, 0x3a_0013, 0);
            for (address, value) in indices.into_iter().zip(values) {
                assert_eq!(read(m, address, Size::Word), value);
            }
            byte(m, 0x3a_001f, 0);
            assert_eq!(read(m, 0x40_1ffe, Size::Word), 0);
        });
    }
}

#[test]
fn rejected_and_unarmed_starts_report_without_writes_or_charge() {
    for (mode, a1, a2, armed, rejected) in [
        (0x1234, TARGET, 0, true, true),
        (0xffc5, 0xc0_0000, 0, true, true),
        (0xfe3d, 0xd0_0000, TARGET, true, true),
        (0xfe3d, SOURCE, 0x80_0000, false, true),
        (0xffc5, TARGET, 0, false, false),
        (0xfc2d, TARGET, 0, false, false),
    ] {
        let mut sys = boot(&START_CODE);
        tamper(&mut sys, |m| {
            program(m, mode, a1, a2, 1);
            byte(m, 0xff_0105, 7);
            if armed {
                arm(m, 11, 1, &SAMPLE);
            }
        });
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sys, &mut trace, 80_000, &mut slot);
        let t = start_tick(&trace.obs);
        assert_grant(&trace.obs, t, t);
        let events: Vec<_> = trace
            .obs
            .events
            .iter()
            .filter_map(|(_, event)| {
                if let Event::NgcdDmaRejected {
                    at,
                    addresses,
                    fill,
                    count,
                    program,
                } = *event
                {
                    Some((at, addresses, fill, count, program))
                } else {
                    None
                }
            })
            .collect();
        if rejected {
            assert_eq!(
                events,
                [(
                    t,
                    [a1, a2],
                    [0x1234, 0x5678],
                    1,
                    [
                        mode, 0xace0, 0xace1, 0xace2, 0xace3, 0xace4, 0xace5, 0xace6, 0xace7
                    ]
                )]
            );
        } else {
            assert!(events.is_empty());
        }
        tamper(&mut sys, |m| {
            assert_eq!(read(m, CONTROL, Size::Byte), 0);
            assert_eq!(read(m, TARGET, Size::Word), 0);
            assert!(!m.controls.decoder.transfer.end);
            assert_eq!(m.controls.decoder.transfer.armed, armed);
            assert_eq!(m.controls.irq.level(), 0);
        });
        assert!(!sys.ngcd_fired_hacks().used(dma::HYPOTHESIS));
    }
}

#[test]
fn zero_count_and_clear_follow_the_low_lane() {
    // Program through ordinary word mirrors and start on the low lane of a
    // word. High-lane-only and other values do not start the controller.
    let mut code = Vec::new();
    for (op, value, address) in [
        (0x33fc, 0xffdd, 0xf0_007e),
        (0x33fc, 0x0800, 0xf0_0066),
        (0x33fc, 0x1234, 0xf0_006c),
        (0x13fc, 0x0040, 0xf0_0060),
        (0x13fc, 0x0041, 0xff_0061),
        (0x33fc, 0xa040, 0xff_0060),
    ] {
        immediate_move(&mut code, op, value, address);
    }
    code.push(0x60fe);
    let mut sys = boot(&code);
    tamper(&mut sys, |m| arm(m, 11, 1, &SAMPLE));
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut slot = sys.slot();
    run(&mut sys, &mut trace, 125_000, &mut slot);
    let t = start_tick(&trace.obs);
    assert_grant(&trace.obs, t, t);
    assert!(!sys.ngcd_fired_hacks().used(dma::HYPOTHESIS));
    assert_eq!(tamper(&mut sys, |m| read(m, CONTROL, Size::Byte)), 0x40);
    assert_eq!(
        tamper(&mut sys, |m| read(m, CONTROL - 1, Size::Word)),
        0x0040
    );
    assert_eq!(tamper(&mut sys, |m| read(m, TARGET, Size::Word)), 0);
    assert!(sys.machine().controls.decoder.transfer.armed);
    sys.save(&mut slot).unwrap();
    let mut scratch = sys.state_scratch();
    let mut image = vec![0; sys.ngcd_positional_size()];
    sys.save_ngcd_positional(&mut image, &mut scratch).unwrap();
    let saved = hash(&mut sys);

    tamper(&mut sys, |m| byte(m, CONTROL, 0));
    assert_eq!(tamper(&mut sys, |m| read(m, CONTROL, Size::Byte)), 0);
    assert!(sys.machine().controls.decoder.transfer.armed);
    sys.load_ngcd_positional(&image, &mut scratch).unwrap();
    assert_eq!(hash(&mut sys), saved);

    sys.submit_ngcd(sys.cut(), Input::Reset).unwrap();
    run(&mut sys, &mut trace, 125_001, &mut slot);
    assert_eq!(tamper(&mut sys, |m| read(m, CONTROL, Size::Byte)), 0);
    assert!(!sys.machine().controls.decoder.transfer.armed);
    sys.load(&mut slot).unwrap();
    assert_eq!(hash(&mut sys), saved);
    assert_eq!(tamper(&mut sys, |m| read(m, CONTROL, Size::Byte)), 0x40);
}

fn decoder_machine(code: &[u16]) -> System<Ngcd> {
    let mut sys = boot(code);
    tamper(&mut sys, |m| {
        program(m, 0xffc5, TARGET, 0, 1024);
        // DBC=0 computes a zero bound. A subsequent publication replaces it
        // with an ordinary 2,048-byte bound and newer ring bytes.
        arm(m, 0, 0, &[0x12, 0x34]);
        assert!(m.memory.ram[board::DECODER_RAM].write(0x1000, &[0x56, 0x78]));
        byte(m, 0xff_0183, 1);
        word(m, 0xff_0002, 0x0550);
        word(m, 0xff_0004, 0x0030);
        byte(m, 0xff_0181, 1);
    });
    sys
}

#[test]
fn controller_snapshot_tracks_dma_hold_without_bus_capture() {
    let mut sys = decoder_machine(&START_CODE);
    let mut slot = sys.slot();
    let initial = sys.ngcd_debug_controller();
    assert!(initial.decoder.armed);
    assert_eq!(initial.release_edge, None);
    run(&mut sys, &mut Play, 80_000, &mut slot);
    let held = sys.ngcd_debug_controller();
    assert!(held.decoder.end);
    assert!(!held.decoder.armed);
    assert_eq!(held.dma_status, 0);
    let release = held.release_edge.unwrap();
    assert!(release > sys.cut().edge);
    assert_eq!(sys.ngcd_debug_controller(), held);
    run(&mut sys, &mut Play, release + 1, &mut slot);
    assert_eq!(sys.ngcd_debug_controller().release_edge, None);
}

fn publish<X: Exec>(sys: &mut System<Ngcd>, trace: &mut X, at: u64, expected_before: u16) {
    let mut exec = Execution::new_reference(trace, Time::ngcd(at + 1), &TABLE);
    tamper(sys, |machine| {
        machine.step_with(&mut exec, at, |c, m| {
            assert_eq!(
                &m.ram[board::PROGRAM].bytes()[TARGET as usize..][..2],
                &expected_before.to_be_bytes()
            );
            c.decoder.transfer = DecoderTransfer {
                dac: 0x1000,
                dbc: 0x07ff,
                armed: true,
                end: false,
            };
            c.irq.decoder();
        });
    });
    tamper(sys, |m| m.audio.mixer.advance(at + 1));
    set_cut(sys, Time::ngcd(at + 1));
}

fn audio_to<X: Exec>(
    sys: &mut System<Ngcd>,
    trace: &mut X,
    slot: &mut Slot<NgcdMachine>,
    pcm: &mut Pcm,
    at: u64,
) where
    X::Obs: Rewind,
{
    assert!(
        matches!(sys.run_ngcd_with_audio(trace, Time::ngcd(at), slot, pcm),
            RunOutcome::Reached(cut) if cut == Time::ngcd(at))
    );
}

fn uninterrupted_dma_trace(
    mut base: System<Ngcd>,
    publication: u64,
    t: u64,
    old_word: u16,
    expected_word: u32,
) -> (crate::StateHash, Trace) {
    let mut slot = base.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    let mut pcm = Pcm::default();
    let release = t + SECTOR_CHARGE;
    let end = release + IRQ_TAIL;
    audio_to(&mut base, &mut trace, &mut slot, &mut pcm, publication);
    publish(&mut base, &mut trace, publication, old_word);
    // This injected slot is well away from a canonical output edge.
    assert_ne!(publication % Grid::OUTPUT_PAIR, 0);
    audio_to(&mut base, &mut trace, &mut slot, &mut pcm, end);
    assert_eq!(
        tamper(&mut base, |m| read(m, TARGET, Size::Word)),
        expected_word
    );
    assert_eq!(pcm.0, end.div_ceil(Grid::OUTPUT_PAIR));
    assert_grant(&trace.obs, t, release);

    assert!(
        trace
            .obs
            .grants
            .iter()
            .any(|g| g.master == SOUND && (t..release).contains(&g.grant.edge))
    );
    let vectors: Vec<_> = trace
        .obs
        .events
        .iter()
        .filter_map(|(_, event)| match *event {
            Event::Cycle {
                kind: CycleKind::Iack,
                data,
                effect,
                ..
            } => {
                assert!(effect > release);
                Some(data)
            }
            _ => None,
        })
        .collect();
    assert_eq!(vectors, [0x15, 0x16, 0x1a]);
    (hash(&mut base), trace.obs)
}

#[test]
fn palette_dma_follows_a_same_tick_device_fetch() {
    let machine = || {
        let mut sys = boot(&START_CODE);
        tamper(&mut sys, |m| {
            byte(m, 0x3a_000f, 0);
            word(m, 0x40_0000, 0x5678);
            program(m, 0xffcd, 0x40_0000, 0, 1);
        });
        sys
    };
    let end = 80_000;
    let mut baseline = machine();
    let mut slot = baseline.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    run(&mut baseline, &mut trace, end, &mut slot);
    let t = start_tick(&trace.obs);
    let expected_hash = hash(&mut baseline);
    for at in [t - 1, t, t + 1] {
        let mut sys = machine();
        let mut recovery = sys.slot();
        let mut saved = sys.slot();
        run(&mut sys, &mut Play, at, &mut recovery);
        sys.save(&mut saved).unwrap();
        for replay in [false, true] {
            if replay {
                sys.load(&mut saved).unwrap();
            }
            let mut play = Play;
            let mut exec = Execution::new_reference(&mut play, Time::ngcd(at + 1), &TABLE);
            tamper(&mut sys, |machine| {
                machine.step_with(&mut exec, at, |_, m| {
                    let expected = if at <= t { 0x5678u16 } else { 0x1234 };
                    assert_eq!(
                        &m.video.palette_bytes()[0x2000..0x2002],
                        &expected.to_be_bytes()
                    );
                });
            });
            tamper(&mut sys, |m| m.audio.mixer.advance(at + 1));
            set_cut(&mut sys, Time::ngcd(at + 1));
            run(&mut sys, &mut Play, end, &mut recovery);
            assert_eq!(hash(&mut sys), expected_hash);
        }
    }
}

#[test]
fn publication_and_dma_cuts_replay_while_other_devices_advance() {
    let code = [0x13fc, 0x0040, 0xff, 0x0061, 0x46fc, 0x2000, 0x60fe];
    let mut baseline = decoder_machine(&code);
    let mut slot = baseline.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    run(&mut baseline, &mut trace, 80_000, &mut slot);
    let delay = Grid.align_up(&MAIN_CLOCK, Time::ngcd(Grid::IDLE_COMM));
    let t = delay + start_tick(&trace.obs);
    let release = t + SECTOR_CHARGE;
    let end = release + IRQ_TAIL;
    let hold_cut = t + 8 * Grid::LINE;
    for publication in [t - 1, t, t + 1] {
        let machine = || {
            let mut sys = decoder_machine(&code);
            tamper(&mut sys, |m| {
                delay_main(m, delay);
                drive_service_at(m, publication);
            });
            sys
        };
        let expected_word = if publication <= t { 0x5678 } else { 0x1234 };
        let old_word = if publication <= t { 0 } else { 0x1234 };
        let (expected_hash, trace) =
            uninterrupted_dma_trace(machine(), publication, t, old_word, expected_word);
        let mut sys = machine();
        let mut slot = sys.slot();
        let mut restored = sys.slot();
        let mut scratch = sys.state_scratch();
        let mut image = vec![0; sys.ngcd_positional_size()];
        let mut split = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut pcm = Pcm::default();
        let pre = t.min(publication) - 1;
        audio_to(&mut sys, &mut split, &mut slot, &mut pcm, pre);
        assert!(sys.machine().controls.decoder.transfer.armed);
        sys.save(&mut restored).unwrap();
        let mark = split.obs.mark();
        let pcm_at_pre = pcm.0;
        for replay in [false, true] {
            if replay {
                sys.load(&mut restored).unwrap();
                split.obs.rewind(&mark);
                pcm.0 = pcm_at_pre;
            }
            if publication >= t {
                audio_to(&mut sys, &mut split, &mut slot, &mut pcm, t);
                assert_eq!(tamper(&mut sys, |m| read(m, TARGET, Size::Word)), 0);
            }
            audio_to(&mut sys, &mut split, &mut slot, &mut pcm, publication);
            publish(&mut sys, &mut split, publication, old_word);
            if publication <= t {
                audio_to(&mut sys, &mut split, &mut slot, &mut pcm, t + 1);
                let d = sys.machine().controls.decoder.transfer;
                assert!(d.end && !d.armed);
                assert_eq!((d.dac, d.dbc), (0x1800, 0));
            }
            assert_eq!(sys.machine().controls.irq.status, 0x30);
            assert_eq!(sys.machine().controls.irq.level(), 2);
            assert_eq!(
                tamper(&mut sys, |m| read(m, TARGET, Size::Word)),
                expected_word
            );
            assert_eq!(sys.machine().controls.dma.release, Some(release));
            // Restore a positional cut after the end callback with the
            // decoder and communication IRQs still pending.
            sys.save_ngcd_positional(&mut image, &mut scratch).unwrap();
            sys.load_ngcd_positional(&image, &mut scratch).unwrap();
            audio_to(&mut sys, &mut split, &mut slot, &mut pcm, hold_cut);
            assert_eq!(
                sys.machine().controls.records[0].phase(),
                RecordPhase::Posted
            );
            assert!(tamper(&mut sys, |m| m.memory.video.port_read(6, hold_cut)) >> 7 != 248);
            sys.save_ngcd_positional(&mut image, &mut scratch).unwrap();
            let hold_mark = split.obs.mark();
            let hold_pcm = pcm.0;
            audio_to(&mut sys, &mut split, &mut slot, &mut pcm, end);
            assert_eq!(hash(&mut sys), expected_hash);
            sys.load_ngcd_positional(&image, &mut scratch).unwrap();
            split.obs.rewind(&hold_mark);
            pcm.0 = hold_pcm;
            audio_to(&mut sys, &mut split, &mut slot, &mut pcm, release - 1);
            audio_to(&mut sys, &mut split, &mut slot, &mut pcm, release);
            assert_eq!(sys.machine().controls.dma.release, Some(release));
            audio_to(&mut sys, &mut split, &mut slot, &mut pcm, release + 1);
            assert_eq!(sys.machine().controls.dma.release, None);
            audio_to(&mut sys, &mut split, &mut slot, &mut pcm, end);
            assert_eq!(hash(&mut sys), expected_hash);
            assert_eq!(pcm.0, end.div_ceil(Grid::OUTPUT_PAIR));
            assert_eq!(split.obs.events, trace.events);
            assert_eq!(split.obs.grants, trace.grants);
            assert_eq!(split.obs.effects, trace.effects);
        }
    }
}

#[test]
fn reset_cancels_the_bus_hold_and_preserves_committed_ram() {
    let mut sys = decoder_machine(&START_CODE);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut slot = sys.slot();
    run(&mut sys, &mut trace, 60_000, &mut slot);
    let start = start_tick(&trace.obs);
    let at = sys.cut();
    assert!(start < at.edge);
    assert_eq!(
        sys.machine().controls.records[0].phase(),
        RecordPhase::Posted
    );
    sys.submit_ngcd(at, Input::Reset).unwrap();
    let end = at.edge + 60 * M;
    run(&mut sys, &mut trace, end, &mut slot);
    assert_eq!(sys.machine().controls.dma.release, None);
    assert_ne!(
        sys.machine().controls.records[0].phase(),
        RecordPhase::Posted
    );
    assert_eq!(tamper(&mut sys, |m| read(m, TARGET, Size::Word)), 0x1234);
    let mut baseline = boot(&START_CODE);
    let mut baseline_slot = baseline.slot();
    let mut baseline_trace = Inspect::trace(Trace::default(), TableKind::Fast);
    baseline.submit_ngcd(at, Input::Reset).unwrap();
    run(&mut baseline, &mut baseline_trace, end, &mut baseline_slot);
    let first = baseline_trace
        .obs
        .grants
        .iter()
        .find(|g| g.master == MAIN && g.grant.edge >= at.edge)
        .unwrap()
        .grant
        .edge;
    assert_grant(&trace.obs, at.edge, first);
}

#[test]
fn strict_stops_before_a_charged_strobe_and_reports_the_hypothesis() {
    let mut normal = boot(&START_CODE);
    tamper(&mut normal, |m| program(m, 0xffcd, TARGET, 0, 1));
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut slot = normal.slot();
    run(&mut normal, &mut trace, 80_000, &mut slot);
    let t = start_tick(&trace.obs);
    assert!(normal.ngcd_configured_hacks().used(dma::HYPOTHESIS));
    assert_eq!(trace.obs.events.iter().filter(|(_, event)|
        matches!(event, Event::HardwareHypothesis { id, at } if *id == dma::HYPOTHESIS && *at == t)).count(), 1);
    let mut scratch = normal.state_scratch();
    let mut image = vec![0; normal.ngcd_positional_size()];
    normal
        .save_ngcd_positional(&mut image, &mut scratch)
        .unwrap();

    let mut strict = boot_with_policy(&START_CODE, true);
    tamper(&mut strict, |m| program(m, 0xffcd, TARGET, 0, 1));
    assert_eq!(strict.ngcd_configured_hacks(), VideoHacks::STRICT);
    let mut scratch = strict.state_scratch();
    assert!(strict.load_ngcd_positional(&image, &mut scratch).is_err());
    let mut slot = strict.slot();
    let mut prefix = strict.slot();
    let mut endpoint = strict.slot();
    strict.save(&mut prefix).unwrap();
    let mut inspect = Inspect::trace(Trace::default(), TableKind::Exact);
    let errors = vec![(
        SourceId::Master(MAIN),
        RenderError::DisabledHacks(VideoHacks::STRICT.with(dma::HYPOTHESIS, true)),
    )];
    assert_eq!(
        strict.run_until(&mut inspect, Time::ngcd(80_000), &mut slot),
        RunOutcome::DeviceStopped {
            cut: Time::ngcd(t),
            errors: errors.clone(),
            stops: Vec::new()
        }
    );
    let retained = hash(&mut strict);
    assert_eq!(tamper(&mut strict, |m| read(m, TARGET, Size::Word)), 0);
    assert!(inspect.obs.effects.iter().all(|effect| effect.at.edge < t));
    strict.load(&mut prefix).unwrap();
    inspect.obs = Trace::default();
    inspect.stopping = true;
    assert_eq!(
        strict.run_ngcd_stoppable(&mut inspect, Time::ngcd(80_000), &mut slot, &mut endpoint),
        RunOutcome::DeviceStopped {
            cut: Time::ngcd(t),
            errors,
            stops: Vec::new()
        }
    );
    assert_eq!(hash(&mut strict), retained);
    assert!(inspect.obs.effects.iter().all(|effect| effect.at.edge < t));
    assert_eq!(strict.ngcd_fired_hacks(), VideoHacks::STRICT);
}

#[test]
fn huge_address_fill_and_decoder_copy_charge_all_accepted_iterations() {
    for mode in [0xcffd, 0xffc5] {
        let mut sys = boot(&START_CODE);
        let address = tamper(&mut sys, |m| {
            let address = 0xfe40_1ffe;
            program(m, mode, address, 0, u32::MAX);
            if mode == 0xffc5 {
                // DBC zero leaves the programmed count intact. Place distinctive
                // data at the final two source words, accounting for ring wrap.
                arm(m, 0, 0, &[]);
                assert!(
                    m.memory.ram[board::DECODER_RAM]
                        .write(0xfffa, &[0x12, 0x34, 0x56, 0x78, 0xde, 0xf0])
                );
            }
            address
        });
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sys, &mut trace, 100_000, &mut slot);
        tamper(&mut sys, |m| {
            let charge = if mode == 0xcffd { 16 } else { 12 };
            assert_eq!(
                m.controls.dma.release,
                Some(start_tick(&trace.obs) + u64::from(u32::MAX) * charge * M)
            );
            assert_eq!(m.controls.dma.status(), 0);
            if mode == 0xcffd {
                let last = address.wrapping_add((u32::MAX - 1).wrapping_mul(8));
                // Last group lands at aperture $1FEE after its wrapped offset.
                for (shift, offset) in [24, 16, 8, 0]
                    .into_iter()
                    .zip([0x1fee, 0x1ff0, 0x1ff2, 0x1ff4])
                {
                    let [_, _, hi, lo] = (last >> shift).to_be_bytes();
                    assert_eq!(
                        read(m, 0x40_0000 + offset, Size::Word),
                        u32::from(u16::from_be_bytes([hi, lo]))
                    );
                }
            } else {
                assert_eq!(read(m, 0x40_1ffa, Size::Word), 0x5678);
                assert_eq!(m.controls.decoder.transfer.dac, 1);
                assert!(m.controls.decoder.transfer.end);
            }
        });
    }
}

#[test]
fn huge_program_copy_propagates_an_overlap_through_the_full_ram() {
    let mut sys = boot(&START_CODE);
    tamper(&mut sys, |m| {
        write(m, 0, Size::Word, 0x5973);
        program(m, 0xfe3d, 0, 2, u32::MAX);
    });
    let mut slot = sys.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut sys, &mut trace, 100_000, &mut slot);
    let m = sys.machine();
    assert!(
        m.memory.ram[board::PROGRAM]
            .bytes()
            .chunks_exact(2)
            .all(|word| word == [0x59, 0x73])
    );
    assert_eq!(
        m.controls.dma.release,
        Some(start_tick(&trace.obs) + u64::from(u32::MAX) * 8 * M)
    );
}

/// Subscribed to the Neo bus telemetry, keeping only the program DMA's facts (T-NGCD-DMA).
#[derive(Default)]
struct DmaFacts(Vec<top_bus::NeoBusEvent>);

impl Observer for DmaFacts {
    const ENABLED: bool = true;
    const NEO_BUS_TELEMETRY: bool = true;
    type Reason = ();

    fn wants_neo_bus(&self) -> bool {
        true
    }

    fn neo_bus(&mut self, event: top_bus::NeoBusEvent) {
        if matches!(event, top_bus::NeoBusEvent::CdDma { .. }) {
            self.0.push(event);
        }
    }

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

impl Rewind for DmaFacts {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.0.len()
    }

    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

fn dma_facts(setup: impl FnOnce(&mut NgcdMachine)) -> Vec<top_bus::NeoBusEvent> {
    let mut sys = boot(&START_CODE);
    tamper(&mut sys, setup);
    let mut slot = sys.slot();
    let mut trace = Inspect::trace(DmaFacts::default(), TableKind::Exact);
    run(&mut sys, &mut trace, 100_000, &mut slot);
    trace.obs.0
}

#[test]
fn an_observer_is_told_where_a_dma_read_from_and_wrote_to() {
    use top_bus::{NeoBusEvent, NeoDmaMode, NeoDmaOutcome, NeoDmaSource, NeoDmaTarget};

    // A decoder copy capped by the armed byte count: 9 programmed, 3 used.
    let facts = dma_facts(|m| {
        program(m, 0xffc5, TARGET, TARGET, 9);
        arm(m, 0xffff, 6, &SAMPLE);
    });
    let [
        NeoBusEvent::CdDma {
            outcome: NeoDmaOutcome::Applied,
            mode: Some(NeoDmaMode::DecoderCopy),
            target: Some(NeoDmaTarget::Program),
            source:
                NeoDmaSource::Decoder {
                    dac: 0xffff,
                    dbc: 6,
                },
            destination: TARGET,
            programmed: 9,
            words: 3,
            release,
            at,
        },
    ] = facts[..]
    else {
        panic!("one applied decoder copy expected, got {facts:?}");
    };
    assert_eq!(release - at, 3 * 12 * M);

    // A program-RAM copy names its source address.
    let facts = dma_facts(|m| {
        program(m, 0xfe3d, SOURCE, TARGET, 3);
        assert!(m.memory.ram[board::PROGRAM].write(SOURCE as usize, &SAMPLE));
    });
    let [
        NeoBusEvent::CdDma {
            outcome: NeoDmaOutcome::Applied,
            mode: Some(NeoDmaMode::Copy),
            source: NeoDmaSource::Memory { address: SOURCE },
            destination: TARGET,
            programmed: 3,
            words: 3,
            release,
            at,
            ..
        },
    ] = facts[..]
    else {
        panic!("one applied copy expected, got {facts:?}");
    };
    assert_eq!(release - at, 3 * 8 * M);

    // A fill generates its own words.
    let facts = dma_facts(|m| program(m, 0xffcd, TARGET, 0, 2));
    assert!(matches!(
        facts[..],
        [NeoBusEvent::CdDma {
            outcome: NeoDmaOutcome::Applied,
            mode: Some(NeoDmaMode::Fill),
            source: NeoDmaSource::Generated,
            ..
        }]
    ));
}

#[test]
fn an_observer_is_told_of_a_start_that_stores_nothing() {
    use top_bus::{NeoBusEvent, NeoDmaMode, NeoDmaOutcome, NeoDmaSource};

    // A decoder program with no armed transfer: the board does nothing and says nothing.
    let facts = dma_facts(|m| program(m, 0xffc5, TARGET, 0, 3));
    let [
        NeoBusEvent::CdDma {
            outcome: NeoDmaOutcome::Unarmed,
            mode: Some(NeoDmaMode::DecoderCopy),
            target: None,
            source: NeoDmaSource::Decoder { dac: 0, dbc: 0 },
            destination: TARGET,
            programmed: 3,
            words: 0,
            release,
            at,
        },
    ] = facts[..]
    else {
        panic!("one unarmed start expected, got {facts:?}");
    };
    assert_eq!(release, at);

    // A first word the board does not run.
    let facts = dma_facts(|m| program(m, 0x1234, TARGET, 0, 3));
    assert!(matches!(
        facts[..],
        [NeoBusEvent::CdDma {
            outcome: NeoDmaOutcome::Unsupported,
            mode: None,
            target: None,
            words: 0,
            ..
        }]
    ));

    // A zero count.
    let facts = dma_facts(|m| program(m, 0xffcd, TARGET, 0, 0));
    assert!(matches!(
        facts[..],
        [NeoBusEvent::CdDma {
            outcome: NeoDmaOutcome::ZeroCount,
            mode: Some(NeoDmaMode::Fill),
            programmed: 0,
            words: 0,
            ..
        }]
    ));
}
